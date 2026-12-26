//! WebDAV servers, and Nextcloud with what it can do beyond that.

use super::http::{self, SHORT, encode, encode_path, send, time_for};
use super::{
    Control, Entry, Error, Kind, Listing, Mark, Result, Rules, Space, Store, crawl, join, key,
    name, parent, unique,
};
use reqwest::Method;
use reqwest::blocking::{Client, RequestBuilder};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Larger files go to Nextcloud in parts of this size, since servers and the
/// proxies before them limit how much one request may bring.
const PART: u64 = 50 * 1024 * 1024;
/// Parts of a large file that are sent at once.
const PARTS: usize = 4;
/// Up to here a file is sent again without regret.
const SMALL: u64 = 4 * 1024 * 1024;
const PROPERTIES: &str = r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/><d:getetag/></d:prop></d:propfind>"#;

pub struct WebDav {
    client: Client,
    /// Without a slash at the end.
    base: String,
    /// Where Nextcloud collects the parts of large files.
    uploads: Option<String>,
    user: String,
    password: String,
    root: String,
    part: u64,
}

const QUOTA: &str = r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:quota-available-bytes/><d:quota-used-bytes/></d:prop></d:propfind>"#;

struct Found {
    path: String,
    dir: bool,
    mark: Mark,
}

impl From<Found> for Entry {
    fn from(found: Found) -> Self {
        Self {
            path: found.path,
            dir: found.dir,
            mark: found.mark,
            id: String::new(),
        }
    }
}

/// The mark of a version without what servers write around it differently.
fn bare(tag: &str) -> String {
    tag.trim_start_matches("W/")
        .replace("-gzip", "")
        .trim_matches('"')
        .to_owned()
}

fn method(name: &'static str) -> Method {
    Method::from_bytes(name.as_bytes()).expect("a valid method")
}

/// Some servers, WsgiDAV for one, read the target of a move wrongly when it
/// has one of these, and move the file somewhere else.
fn hard_to_move(path: &str) -> bool {
    path.contains(['#', '?', ';', '%'])
}

/// An address the user typed, with https unless it says otherwise.
pub fn address(text: &str) -> Result<String> {
    let text = text.trim().trim_end_matches('/');
    let text = if text.contains("://") {
        text.to_owned()
    } else {
        format!("https://{text}")
    };
    match reqwest::Url::parse(&text) {
        Ok(url) if matches!(url.scheme(), "http" | "https") && url.has_host() => Ok(text),
        _ => Err(Error::other("The server address is not valid")),
    }
}

impl WebDav {
    pub fn new(
        server: &str,
        user: &str,
        password: &str,
        any_certificate: bool,
        root: &str,
    ) -> Result<Self> {
        Ok(Self {
            client: http::client(any_certificate)?,
            base: address(server)?,
            uploads: None,
            user: user.to_owned(),
            password: password.to_owned(),
            root: root.trim_matches('/').to_owned(),
            part: PART,
        })
    }

    /// `id` names the account in addresses; `user` signs in and can be an
    /// e-mail address.
    pub fn nextcloud(
        server: &str,
        id: &str,
        user: &str,
        password: &str,
        any_certificate: bool,
        root: &str,
    ) -> Result<Self> {
        let server = address(server)?;
        let mut store = Self::new(
            &format!("{server}/remote.php/dav/files/{}", encode(id)),
            user,
            password,
            any_certificate,
            root,
        )?;
        store.uploads = Some(format!("{server}/remote.php/dav/uploads/{}", encode(id)));
        Ok(store)
    }

    #[cfg(test)]
    pub fn with_parts_of(mut self, size: u64) -> Self {
        self.part = size;
        self
    }

    fn url(&self, path: &str) -> String {
        let path = encode_path(&join(&self.root, path));
        if path.is_empty() {
            format!("{}/", self.base)
        } else {
            format!("{}/{path}", self.base)
        }
    }

    fn request(&self, name: &'static str, url: &str) -> RequestBuilder {
        self.client
            .request(method(name), url)
            .basic_auth(&self.user, Some(&self.password))
            .timeout(SHORT)
    }

    /// What a folder has in it, or with `alone` only the thing itself.
    fn find(&self, path: &str, alone: bool, control: &Control) -> Result<Vec<Found>> {
        // Folders are asked for with a slash, to avoid a redirect.
        let mut url = self.url(path);
        if !alone && !url.ends_with('/') {
            url.push('/');
        }
        let answer = send(control, || {
            Ok(self
                .request("PROPFIND", &url)
                .header("Depth", if alone { "0" } else { "1" })
                .header("Content-Type", "application/xml")
                .body(PROPERTIES))
        })?;
        let answer = http::check(answer)?;
        if answer.status().as_u16() != 207 {
            return Err(Error::fatal("This address is not a WebDAV folder"));
        }
        let text = answer
            .text()
            .map_err(|_| Error::other("The answer of the server was interrupted"))?;
        let here = join(&self.root, path);
        let top = reqwest::Url::parse(&format!("{}/", self.base))
            .map(|url| http::decode(url.path()))
            .unwrap_or_default();
        parse(&text, &top)?
            .into_iter()
            .filter(|found| alone || found.path != here)
            .map(|mut found| {
                if !alone && parent(&found.path) != here {
                    return Err(Error::other("The server listed another folder"));
                }
                found.path = join(path, if alone { "" } else { name(&found.path) });
                Ok(found)
            })
            .collect()
    }

    fn stat(&self, path: &str, control: &Control) -> Result<Found> {
        self.find(path, true, control)?
            .pop()
            .ok_or_else(|| Error::new(Kind::Missing, "Not found"))
    }

    /// Fails when the file is not as `old` says.
    fn verify(&self, path: &str, old: Option<&Entry>, control: &Control) -> Result<()> {
        match (self.stat(path, control), old) {
            (Err(error), None) if error.kind == Kind::Missing => Ok(()),
            (Err(error), Some(_)) if error.kind == Kind::Missing => Err(Error::changed()),
            (Err(error), _) => Err(error),
            (Ok(now), Some(old)) if !now.dir && self.unchanged(&old.mark, &now.mark) => Ok(()),
            _ => Err(Error::changed()),
        }
    }

    fn move_to(
        &self,
        from: &str,
        to: &str,
        replace: bool,
        extra: &[(&'static str, String)],
        size: u64,
    ) -> Result<()> {
        let mut attempt = 0;
        loop {
            let mut request = self
                .request("MOVE", from)
                .header("Destination", to)
                .header("Overwrite", if replace { "T" } else { "F" })
                // Nextcloud puts the parts together before it answers.
                .timeout(time_for(size));
            for (name, value) in extra {
                request = request.header(*name, value);
            }
            // Not again when there is no answer: it could already be done.
            let answer = request
                .send()
                .map_err(|_| Error::other("The server did not finish in time"))?;
            attempt += 1;
            if !matches!(answer.status().as_u16(), 429 | 503) || attempt == 5 {
                return http::check(answer).map(|_| ());
            }
            // Too busy to begin with it.
            Control::default().sleep(std::time::Duration::from_secs(1 << (attempt - 1)))?;
        }
    }

    fn remove(&self, url: &str) {
        let _ = self.request("DELETE", url).send();
    }

    fn put_whole(
        &self,
        url: &str,
        from: &Path,
        size: u64,
        time: i64,
        control: &Arc<Control>,
    ) -> Result<()> {
        let answer = send(control, || {
            Ok(self
                .request("PUT", url)
                .timeout(time_for(size))
                .header("X-OC-Mtime", time.max(1).to_string())
                .header("Content-Type", "application/octet-stream")
                .body(http::part(from, 0, size, control)?))
        })?;
        http::check(answer).map(|_| ())
    }

    #[allow(clippy::too_many_arguments)]
    fn put_in_parts(
        &self,
        uploads: &str,
        path: &str,
        from: &Path,
        size: u64,
        time: i64,
        old: Option<&Entry>,
        control: &Arc<Control>,
    ) -> Result<()> {
        let folder = format!("{uploads}/ltf-{}", unique());
        let target = self.url(path);
        let answer = send(control, || {
            Ok(self
                .request("MKCOL", &folder)
                .header("Destination", &target))
        })?;
        http::check(answer)?;
        let sent = (|| {
            let starts: Vec<u64> = (0..size).step_by(self.part as usize).collect();
            let next = AtomicUsize::new(0);
            let problem = Mutex::new(None);
            let work = || {
                while problem.lock().unwrap().is_none() {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(start) = starts.get(index).copied() else {
                        return;
                    };
                    let length = self.part.min(size - start);
                    let answer = send(control, || {
                        Ok(self
                            .request("PUT", &format!("{folder}/{:05}", index + 1))
                            .timeout(time_for(length))
                            .header("Destination", &target)
                            .header("OC-Total-Length", size.to_string())
                            .body(http::part(from, start, length, control)?))
                    });
                    if let Err(error) = answer.and_then(http::check) {
                        problem.lock().unwrap().get_or_insert(error);
                    }
                }
            };
            std::thread::scope(|scope| {
                for _ in 0..PARTS.min(starts.len()) {
                    scope.spawn(work);
                }
            });
            if let Some(error) = problem.into_inner().unwrap() {
                return Err(error);
            }
            self.verify(path, old, control)?;
            let extra = [
                ("OC-Total-Length", size.to_string()),
                ("X-OC-Mtime", time.max(1).to_string()),
            ];
            self.move_to(&format!("{folder}/.file"), &target, true, &extra, size)
        })();
        if sent.is_err() {
            self.remove(&folder);
        }
        sent
    }
}

fn parse(text: &str, top: &str) -> Result<Vec<Found>> {
    let document = roxmltree::Document::parse(text)
        .map_err(|_| Error::other("The server sent something else than a list of files"))?;
    let dav = |node: &roxmltree::Node, name: &str| node.has_tag_name(("DAV:", name));
    let mut all = Vec::new();
    for item in document
        .root_element()
        .children()
        .filter(|node| dav(node, "response"))
    {
        let href = item
            .children()
            .find(|node| dav(node, "href"))
            .and_then(|node| node.text())
            .unwrap_or_default()
            .trim();
        // Some servers send the whole address, others only the path.
        let href = match href.split_once("://") {
            Some((_, rest)) => rest.find('/').map_or("/", |at| &rest[at..]),
            None => href,
        };
        let full = http::decode(href);
        let Some(path) = full
            .strip_prefix(top)
            .or_else(|| (format!("{}/", full.trim_end_matches('/')) == top).then_some(""))
        else {
            return Err(Error::other("The server listed another folder"));
        };
        let mut found = Found {
            path: path.trim_end_matches('/').to_owned(),
            dir: false,
            mark: Mark::default(),
        };
        for value in item.descendants().filter(|node| node.is_element()) {
            let text = value.text().unwrap_or_default().trim();
            if dav(&value, "collection") {
                found.dir = true;
            } else if dav(&value, "getcontentlength") {
                found.mark.size = text.parse().unwrap_or_default();
            } else if dav(&value, "getlastmodified") {
                found.mark.time =
                    chrono::DateTime::parse_from_rfc2822(text).map_or(0, |time| time.timestamp());
            } else if dav(&value, "getetag") {
                // Apache marks compressed answers.
                found.mark.tag = text.replace("-gzip", "");
            }
        }
        if found.dir {
            found.mark = Mark::default();
        }
        all.push(found);
    }
    Ok(all)
}

impl WebDav {
    /// Asks for a part of a file.
    fn ask_for(
        &self,
        entry: &Entry,
        start: u64,
        length: u64,
    ) -> Result<reqwest::blocking::Response> {
        let answer = send(&Control::default(), || {
            Ok(self
                .request("GET", &self.url(&entry.path))
                .timeout(http::time_to_read(length))
                .header("Range", http::range(start, length))
                .header("Accept-Encoding", "identity"))
        })?;
        let tag = answer
            .headers()
            .get("ETag")
            .and_then(|tag| tag.to_str().ok())
            .map(bare)
            .unwrap_or_default();
        let known = bare(&entry.mark.tag);
        if answer.status().is_success() && !tag.is_empty() && !known.is_empty() && tag != known {
            return Err(Error::changed());
        }
        Ok(answer)
    }
}

impl Store for WebDav {
    fn list(&self, rules: &Rules, control: &Arc<Control>) -> Result<Listing> {
        let listing = Mutex::new(Listing::default());
        crawl(6, String::new(), control, |folder: String| {
            let found = match self.find(&folder, false, control) {
                Err(error) if error.kind == Kind::Missing && folder.is_empty() => {
                    return Err(Error::new(
                        Kind::Missing,
                        format!("The folder /{} was not found", self.root),
                    ));
                }
                found => found?,
            };
            let mut more = Vec::new();
            for Found { path, dir, mark } in found {
                let entry = Entry {
                    path: path.clone(),
                    dir,
                    mark,
                    id: String::new(),
                };
                if listing.lock().unwrap().add(rules, entry) && dir {
                    more.push(path);
                }
            }
            Ok(more)
        })?;
        Ok(listing.into_inner().unwrap())
    }

    fn folders(&self, path: &str) -> Result<Vec<String>> {
        let found = self.find(path, false, &Control::default())?;
        Ok(found
            .into_iter()
            .filter(|found| found.dir)
            .map(|found| name(&found.path).to_owned())
            .collect())
    }

    fn make_root(&self) -> Result<()> {
        let mut url = self.base.clone();
        for part in self.root.split('/').filter(|part| !part.is_empty()) {
            url = format!("{url}/{}", encode(part));
            let answer = send(&Control::default(), || Ok(self.request("MKCOL", &url)))?;
            // 405: it exists.
            if answer.status().as_u16() != 405 {
                http::check(answer)?;
            }
        }
        Ok(())
    }

    fn make_folder(&self, path: &str) -> Result<()> {
        let answer = send(&Control::default(), || {
            Ok(self.request("MKCOL", &self.url(path)))
        })?;
        if answer.status().as_u16() == 405 {
            return Ok(());
        }
        http::check(answer).map(|_| ())
    }

    fn get(&self, entry: &Entry, to: &Path, control: &Arc<Control>) -> Result<()> {
        let answer = send(control, || {
            Ok(self
                .request("GET", &self.url(&entry.path))
                .timeout(time_for(entry.mark.size))
                .header("Accept-Encoding", "identity"))
        })?;
        http::save(http::check(answer)?, to, control)
    }

    fn put(
        &self,
        path: &str,
        from: &Path,
        time: i64,
        old: Option<&Entry>,
        control: &Arc<Control>,
    ) -> Result<Mark> {
        let size = std::fs::metadata(from)?.len();
        let moved = self.uploads.is_none() && !hard_to_move(&join(&self.root, path));
        // Every question takes its time. A small file that is moved in place
        // is looked at only before that.
        if !moved || size > SMALL {
            self.verify(path, old, control)?;
        }
        match &self.uploads {
            Some(uploads) if size > self.part => {
                self.put_in_parts(uploads, path, from, size, time, old, control)?
            }
            // Nextcloud replaces a file only once the new one is complete.
            Some(_) => self.put_whole(&self.url(path), from, size, time, control)?,
            None if !moved => {
                let done = self.put_whole(&self.url(path), from, size, time, control);
                if done.is_err() && old.is_none() {
                    self.remove(&self.url(path));
                }
                done?;
            }
            // Others may leave half a file behind when the line breaks.
            None => {
                let temporary = self.url(&join(parent(path), &format!(".ltf-{}.tmp", unique())));
                let done = self
                    .put_whole(&temporary, from, size, time, control)
                    // Without an old one, the server refuses to replace any.
                    .and_then(|()| match old {
                        Some(_) => self.verify(path, old, control),
                        None => Ok(()),
                    })
                    .and_then(|()| {
                        self.move_to(&temporary, &self.url(path), old.is_some(), &[], size)
                    });
                if let Err(error) = done {
                    self.remove(&temporary);
                    return Err(error);
                }
            }
        }
        let now = self.stat(path, control)?.mark;
        if now.size != size {
            return Err(Error::other("The server did not store the whole file"));
        }
        Ok(now)
    }

    fn delete(&self, entry: &Entry) -> Result<()> {
        let control = Control::default();
        if entry.dir {
            // The server would delete what is in it as well.
            match self.find(&entry.path, false, &control) {
                Ok(found) if found.is_empty() => {}
                Ok(_) => return Err(Error::other("The folder is not empty")),
                Err(error) if error.kind == Kind::Missing => return Ok(()),
                Err(error) => return Err(error),
            }
        } else {
            match self.verify(&entry.path, Some(entry), &control) {
                Ok(()) => {}
                Err(error) => return Err(error),
            }
        }
        let answer = send(&control, || {
            Ok(self.request("DELETE", &self.url(&entry.path)))
        })?;
        match http::check(answer) {
            Err(error) if error.kind == Kind::Missing => Ok(()),
            done => done.map(|_| ()),
        }
    }

    fn rename(&self, entry: &Entry, to: &str) -> Result<Mark> {
        self.verify(&entry.path, Some(entry), &Control::default())?;
        if self.uploads.is_none() && hard_to_move(&join(&self.root, to)) {
            let control: Arc<Control> = Arc::default();
            let file = std::env::temp_dir().join(format!("ltf-{}", unique()));
            let done = self
                .get(entry, &file, &control)
                .and_then(|()| self.put(to, &file, entry.mark.time, None, &control))
                .and_then(|mark| self.delete(entry).map(|()| mark));
            let _ = std::fs::remove_file(file);
            return done;
        }
        self.move_to(
            &self.url(&entry.path),
            &self.url(to),
            false,
            &[],
            entry.mark.size,
        )?;
        Ok(self.stat(to, &Control::default())?.mark)
    }

    fn inside(&self, path: &str) -> Result<Vec<Entry>> {
        let found = self.find(path, false, &Control::default())?;
        Ok(found.into_iter().map(Entry::from).collect())
    }

    fn single(&self, path: &str) -> Result<Entry> {
        self.stat(path, &Control::default()).map(Entry::from)
    }

    fn read(&self, entry: &Entry, start: u64, length: u64) -> Result<Vec<u8>> {
        http::part_of(self.ask_for(entry, start, length)?, start, length)
    }

    fn stream(
        &self,
        entry: &Entry,
        start: u64,
        length: u64,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<()> {
        http::stream_of(self.ask_for(entry, start, length)?, start, length, take)
    }

    fn knows_by_mark(&self) -> bool {
        true
    }

    fn shift(&self, entry: &Entry, to: &str) -> Result<()> {
        // Some servers take a name that only differs in case for one that is
        // there already.
        if key(&entry.path) == key(to) && entry.path != to {
            let between = join(parent(to), &format!("{} {}", name(to), unique()));
            self.shift(entry, &between)?;
            let there = self.single(&between)?;
            let done = self.shift(&there, to);
            if done.is_err() {
                let _ = self.shift(&there, &entry.path);
            }
            return done;
        }
        if !entry.dir {
            return self.rename(entry, to).map(|_| ());
        }
        self.move_to(
            &format!("{}/", self.url(&entry.path)),
            &format!("{}/", self.url(to)),
            false,
            &[],
            0,
        )
    }

    fn space(&self) -> Result<Option<Space>> {
        let answer = send(&Control::default(), || {
            Ok(self
                .request("PROPFIND", &format!("{}/", self.base))
                .header("Depth", "0")
                .header("Content-Type", "application/xml")
                .body(QUOTA))
        })?;
        let text = http::check(answer)?
            .text()
            .map_err(|_| Error::other("The answer of the server was interrupted"))?;
        Ok(quota(&text))
    }
}

/// Servers without a limit leave it out, or answer with a negative number.
fn quota(text: &str) -> Option<Space> {
    let document = roxmltree::Document::parse(text).ok()?;
    let value = |name: &str| -> Option<u64> {
        document
            .descendants()
            .find(|node| node.has_tag_name(("DAV:", name)))?
            .text()?
            .trim()
            .parse()
            .ok()
    };
    let free = value("quota-available-bytes")?;
    let used = value("quota-used-bytes")?;
    Some(Space::new(free.checked_add(used)?, used, free))
}

/// What a browser sign-in to Nextcloud gives: the server, the account in
/// addresses, the name to sign in with, and a password for this app only.
#[derive(Debug)]
pub struct Login {
    pub server: String,
    pub id: String,
    pub user: String,
    pub password: String,
}

/// The address of Nextcloud itself, also from one of its pages or of its
/// WebDAV folder.
fn nextcloud_base(server: &str) -> Result<String> {
    let server = address(server)?;
    let cut = [
        "/index.php",
        "/remote.php",
        "/apps/",
        "/login",
        "/status.php",
    ]
    .iter()
    .filter_map(|part| server.find(part))
    .min();
    Ok(cut.map_or(server.clone(), |at| server[..at].to_owned()))
}

/// Whether the server, or the one of this WebDAV address, is Nextcloud.
pub fn is_nextcloud(server: &str, any_certificate: bool) -> bool {
    let (Ok(base), Ok(client)) = (nextcloud_base(server), http::client(any_certificate)) else {
        return false;
    };
    let answer = client
        .get(format!("{base}/status.php"))
        .timeout(SHORT)
        .send();
    answer
        .ok()
        .filter(|answer| answer.status().is_success())
        .and_then(|answer| answer.json::<serde_json::Value>().ok())
        .is_some_and(|status| {
            status["productname"]
                .as_str()
                .is_some_and(|name| name.contains("Nextcloud"))
                || status["installed"].as_bool() == Some(true)
        })
}

/// Signs in to Nextcloud in the browser, which works with every way the
/// server knows, also with two factors.
pub fn sign_in(
    server: &str,
    any_certificate: bool,
    control: &Control,
    open: impl Fn(&str),
) -> Result<Login> {
    let server = nextcloud_base(server)?;
    let client = http::client(any_certificate)?;
    let bad = || Error::other("This server does not answer like Nextcloud");
    let answer = send(control, || {
        Ok(client
            .post(format!("{server}/index.php/login/v2"))
            .timeout(SHORT))
    })?;
    let start: serde_json::Value =
        http::check(answer).and_then(|answer| answer.json().map_err(|_| bad()))?;
    let text = |value: &serde_json::Value| value.as_str().map(str::to_owned).ok_or_else(bad);
    let (page, token, endpoint) = (
        text(&start["login"])?,
        text(&start["poll"]["token"])?,
        text(&start["poll"]["endpoint"])?,
    );
    // Both come from the server: nothing but web pages is opened.
    address(&page)?;
    address(&endpoint)?;
    open(&page);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(15 * 60);
    while std::time::Instant::now() < end {
        control.sleep(std::time::Duration::from_secs(2))?;
        let answer = client
            .post(&endpoint)
            .form(&[("token", &token)])
            .timeout(SHORT)
            .send();
        let Ok(answer) = answer else { continue };
        if !answer.status().is_success() {
            continue;
        }
        let done: serde_json::Value = answer.json().map_err(|_| bad())?;
        let (user, password) = (text(&done["loginName"])?, text(&done["appPassword"])?);
        // Behind a proxy the server may not know its own address.
        let id = nextcloud_id(&client, &server, &user, &password)?;
        return Ok(Login {
            server,
            id,
            user,
            password,
        });
    }
    Err(Error::other("Nobody signed in within 15 minutes"))
}

fn nextcloud_id(client: &Client, server: &str, user: &str, password: &str) -> Result<String> {
    let answer = send(&Control::default(), || {
        Ok(client
            .get(format!("{server}/ocs/v2.php/cloud/user?format=json"))
            .basic_auth(user, Some(password))
            .header("OCS-APIRequest", "true")
            .timeout(SHORT))
    })?;
    let data: serde_json::Value = http::check(answer)?
        .json()
        .map_err(|_| Error::other("This server does not answer like Nextcloud"))?;
    data["ocs"]["data"]["id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::other("This server does not answer like Nextcloud"))
}

#[cfg(test)]
mod parsing {
    use super::*;

    #[test]
    fn nextcloud_is_found_from_any_of_its_addresses() {
        for text in [
            "cloud.example.com",
            "https://cloud.example.com/",
            "https://cloud.example.com/index.php/apps/files/?dir=/",
            "https://cloud.example.com/remote.php/dav/files/alex",
        ] {
            assert_eq!(nextcloud_base(text).unwrap(), "https://cloud.example.com");
        }
        assert_eq!(
            nextcloud_base("http://nas:8080/nextcloud/apps/files").unwrap(),
            "http://nas:8080/nextcloud"
        );
    }

    #[test]
    fn answers_of_different_servers_are_understood() {
        let text = r#"<?xml version="1.0"?><D:multistatus xmlns:D="DAV:">
            <D:response><D:href>https://host.example/dav/a%20b/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat></D:response>
            <D:response><D:href>/dav/a%20b/%C3%A9.txt</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>12</D:getcontentlength><D:getlastmodified>Mon, 12 Jan 1998 09:25:56 GMT</D:getlastmodified><D:getetag>"x-gzip"</D:getetag></D:prop></D:propstat></D:response>
        </D:multistatus>"#;
        let found = parse(text, "/dav/").unwrap();
        assert!(found[0].dir && found[0].path == "a b");
        assert_eq!(found[1].path, "a b/é.txt");
        assert_eq!(
            found[1].mark,
            Mark {
                size: 12,
                time: 884_597_156,
                tag: "\"x\"".into()
            }
        );
        assert!(parse(text, "/other/").is_err());
        assert!(parse("<html>", "/").is_err());
        let limit = |free: &str| {
            quota(&format!(
                r#"<d:a xmlns:d="DAV:"><d:quota-available-bytes>{free}</d:quota-available-bytes><d:quota-used-bytes>5</d:quota-used-bytes></d:a>"#
            ))
        };
        assert_eq!(limit("10"), Some(Space::new(15, 5, 10)));
        assert_eq!(limit("-3"), None);
    }
}

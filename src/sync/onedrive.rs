//! OneDrive, personal and for work or school, through Microsoft Graph.

use super::http::{self, SHORT, encode, encode_path, send, time_for};
use super::{
    Control, Entry, Error, Kind, Listing, Mark, Result, Rules, Skipped, Space, Store, crawl, join,
    name, parent,
};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use reqwest::blocking::{Client, RequestBuilder, Response};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Must be a multiple of 320 KiB.
const PART: u64 = 32 * 320 * 1024;
const SCOPES: &str = "offline_access User.Read Files.ReadWrite";
const FIELDS: &str = "id,name,size,file,folder,package,remoteItem,cTag,fileSystemInfo";

fn setting(name: &str, normal: &str) -> String {
    // Debug builds only: a server for tests.
    if cfg!(debug_assertions)
        && let Ok(value) = std::env::var(name)
    {
        return value;
    }
    normal.to_owned()
}

fn graph() -> String {
    setting("LTF_GRAPH_URL", "https://graph.microsoft.com/v1.0")
}

/// The app's registration in Microsoft Entra: public, for work, school, and
/// personal accounts, with the redirect address http://localhost.
pub const CLIENT_ID: &str = "2e7f22ae-3f9e-489d-b3f2-4fb0a3373a17";

fn authority(tenant: &str) -> String {
    let tenant = if tenant.trim().is_empty() {
        "organizations"
    } else {
        tenant.trim()
    };
    format!(
        "{}/{}/oauth2/v2.0",
        setting("LTF_LOGIN_URL", "https://login.microsoftonline.com"),
        encode(tenant)
    )
}

/// Gives out access tokens and gets a new one before the old one ends.
pub struct Tokens {
    pub client_id: String,
    pub tenant: String,
    pub refresh: String,
    /// Keeps a new refresh token, as each one can replace the last.
    pub renewed: Box<dyn Fn(&str) + Send + Sync>,
}

struct Access {
    tokens: Tokens,
    current: Option<(String, Instant)>,
}

pub struct OneDrive {
    client: Client,
    graph: String,
    access: Mutex<Access>,
    root: String,
}

/// The reason Microsoft gives, without its codes and numbers.
fn refusal(data: &Value) -> Error {
    let code = data["error"].as_str().unwrap_or_default();
    let text = data["error_description"]
        .as_str()
        .unwrap_or("Microsoft refused the sign-in");
    let text = text.lines().next().unwrap_or_default();
    let text = text
        .split_once(": ")
        .filter(|(code, _)| code.starts_with("AADSTS"))
        .map_or(text, |(_, text)| text);
    match code {
        "invalid_grant" | "interaction_required" => {
            Error::fatal("Microsoft wants you to sign in again")
        }
        _ => Error::fatal(text.to_owned()),
    }
}

fn token(
    client: &Client,
    tenant: &str,
    form: &[(&str, &str)],
) -> Result<(String, Duration, Option<String>)> {
    let answer = send(&Control::default(), || {
        Ok(client
            .post(format!("{}/token", authority(tenant)))
            .form(form)
            .timeout(SHORT))
    })?;
    let good = answer.status().is_success();
    let data: Value = answer
        .json()
        .map_err(|_| Error::fatal("Microsoft did not answer the sign-in"))?;
    match data["access_token"].as_str() {
        Some(access) if good => Ok((
            access.to_owned(),
            Duration::from_secs(data["expires_in"].as_u64().unwrap_or(3600)),
            data["refresh_token"].as_str().map(str::to_owned),
        )),
        _ => Err(refusal(&data)),
    }
}

fn mark(item: &Value) -> Mark {
    if item["folder"].is_object() {
        return Mark::default();
    }
    Mark {
        size: item["size"].as_u64().unwrap_or_default(),
        time: item["fileSystemInfo"]["lastModifiedDateTime"]
            .as_str()
            .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
            .map_or(0, |time| time.timestamp()),
        tag: item["cTag"].as_str().unwrap_or_default().to_owned(),
    }
}

/// Notebooks and links to files of others are neither files nor folders here.
fn entry(folder: &str, item: &Value) -> Option<Entry> {
    if item["package"].is_object() || item["remoteItem"].is_object() {
        return None;
    }
    Some(Entry {
        path: join(folder, item["name"].as_str().unwrap_or_default()),
        dir: item["folder"].is_object(),
        mark: mark(item),
        id: item["id"].as_str().unwrap_or_default().to_owned(),
    })
}

fn date(time: i64) -> String {
    chrono::DateTime::from_timestamp(time, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

impl OneDrive {
    pub fn new(tokens: Tokens, root: &str) -> Result<Self> {
        Ok(Self {
            client: http::client(false)?,
            graph: graph(),
            access: Mutex::new(Access {
                tokens,
                current: None,
            }),
            root: root.trim_matches('/').to_owned(),
        })
    }

    fn token(&self) -> Result<String> {
        // One thread renews it, the others wait for the result.
        let mut access = self.access.lock().unwrap();
        if let Some((token, end)) = &access.current
            && Instant::now() < *end
        {
            return Ok(token.clone());
        }
        let Tokens {
            client_id,
            tenant,
            refresh,
            ..
        } = &access.tokens;
        let form = [
            ("client_id", client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("scope", SCOPES),
        ];
        let (token, lasts, renewed) = token(&self.client, tenant, &form)?;
        if let Some(renewed) = renewed {
            (access.tokens.renewed)(&renewed);
            access.tokens.refresh = renewed;
        }
        access.current = Some((
            token.clone(),
            Instant::now() + lasts.saturating_sub(Duration::from_secs(300)),
        ));
        Ok(token)
    }

    fn send(
        &self,
        control: &Control,
        make: impl Fn(&Client) -> Result<RequestBuilder>,
    ) -> Result<Response> {
        let once = || {
            send(control, || {
                Ok(make(&self.client)?.bearer_auth(self.token()?))
            })
        };
        let answer = once()?;
        if answer.status().as_u16() != 401 {
            return Ok(answer);
        }
        // Withdrawn before its time.
        self.access.lock().unwrap().current = None;
        once()
    }

    fn json(answer: Response) -> Result<Value> {
        http::check(answer)?
            .json()
            .map_err(|_| Error::other("The answer of OneDrive was interrupted"))
    }

    /// Address of something in the synced folder; `then` is what to do there.
    fn url(&self, path: &str, then: &str) -> String {
        self.at(&join(&self.root, path), then)
    }

    fn at(&self, path: &str, then: &str) -> String {
        match (path.is_empty(), then.is_empty()) {
            (true, _) => format!("{}/me/drive/root{then}", self.graph),
            (_, true) => format!("{}/me/drive/root:/{}", self.graph, encode_path(path)),
            _ => format!("{}/me/drive/root:/{}:{then}", self.graph, encode_path(path)),
        }
    }

    fn children(&self, first: String, control: &Control) -> Result<Vec<Value>> {
        let mut all = Vec::new();
        let mut next = Some(first);
        while let Some(url) = next {
            // The token must not go anywhere else.
            if !url.starts_with(&self.graph) {
                return Err(Error::fatal("OneDrive sent an address that is not its own"));
            }
            let mut page =
                Self::json(self.send(control, |client| Ok(client.get(&url).timeout(SHORT)))?)?;
            match page["value"].take() {
                Value::Array(items) => all.extend(items),
                _ => {
                    return Err(Error::other(
                        "OneDrive sent something else than a list of files",
                    ));
                }
            }
            next = page["@odata.nextLink"].as_str().map(str::to_owned);
        }
        Ok(all)
    }

    fn stat(&self, path: &str, control: &Control) -> Result<Value> {
        let url = format!("{}?$select={FIELDS}", self.url(path, ""));
        Self::json(self.send(control, |client| Ok(client.get(&url).timeout(SHORT)))?)
    }

    fn verify(&self, path: &str, old: Option<&Entry>, control: &Control) -> Result<()> {
        match (self.stat(path, control), old) {
            (Err(error), None) if error.kind == Kind::Missing => Ok(()),
            (Err(error), Some(_)) if error.kind == Kind::Missing => Err(Error::changed()),
            (Err(error), _) => Err(error),
            (Ok(now), Some(old))
                if !now["folder"].is_object() && self.unchanged(&old.mark, &mark(&now)) =>
            {
                Ok(())
            }
            _ => Err(Error::changed()),
        }
    }

    fn create(&self, parent: &str, name: &str) -> Result<()> {
        let body = json!({"name": name, "folder": {}, "@microsoft.graph.conflictBehavior": "fail"});
        let url = self.at(parent, "/children");
        let answer = self.send(&Control::default(), |client| {
            Ok(client.post(&url).json(&body).timeout(SHORT))
        })?;
        // 409: it exists.
        if answer.status().as_u16() == 409 {
            return Ok(());
        }
        http::check(answer).map(|_| ())
    }

    fn patch(&self, id: &str, body: &Value) -> Result<Value> {
        let url = format!("{}/me/drive/items/{}", self.graph, encode(id));
        Self::json(self.send(&Control::default(), |client| {
            Ok(client.patch(&url).json(body).timeout(SHORT))
        })?)
    }

    fn upload(
        &self,
        session: &str,
        from: &Path,
        size: u64,
        control: &Arc<Control>,
    ) -> Result<Value> {
        let mut start = 0;
        loop {
            let length = PART.min(size - start);
            // The address is the permission; a token must not go with it.
            let answer = send(control, || {
                Ok(self
                    .client
                    .put(session)
                    .timeout(time_for(length))
                    .header(
                        "Content-Range",
                        format!("bytes {start}-{}/{size}", start + length - 1),
                    )
                    .body(http::part(from, start, length, control)?))
            })?;
            let status = answer.status().as_u16();
            if status == 409 {
                return Err(Error::changed());
            }
            if status == 416 {
                return Err(Error::other("The upload was interrupted"));
            }
            let data = Self::json(answer)?;
            if status != 202 {
                return Ok(data);
            }
            start += length;
            if start >= size {
                return Err(Error::other("OneDrive did not finish the upload"));
            }
        }
    }
}

impl Store for OneDrive {
    fn list(&self, rules: &Rules, control: &Arc<Control>) -> Result<Listing> {
        let listing = Mutex::new(Listing::default());
        let query = format!("/children?$top=999&$select={FIELDS}");
        crawl(
            4,
            (String::new(), String::new()),
            control,
            |(folder, id): (String, String)| {
                let url = if id.is_empty() {
                    self.url("", &query)
                } else {
                    format!("{}/me/drive/items/{}{query}", self.graph, encode(&id))
                };
                let items = match self.children(url, control) {
                    Err(error) if error.kind == Kind::Missing && id.is_empty() => {
                        return Err(Error::new(
                            Kind::Missing,
                            format!("The folder /{} was not found", self.root),
                        ));
                    }
                    items => items?,
                };
                let mut more = Vec::new();
                for item in items {
                    let path = join(&folder, item["name"].as_str().unwrap_or_default());
                    let mut listing = listing.lock().unwrap();
                    // Notebooks and links to files of others cannot be copied.
                    if item["package"].is_object() || item["remoteItem"].is_object() {
                        listing.skipped.push(Skipped { path, reason: None });
                        continue;
                    }
                    let dir = item["folder"].is_object();
                    let id = item["id"].as_str().unwrap_or_default().to_owned();
                    let entry = Entry {
                        path: path.clone(),
                        dir,
                        mark: mark(&item),
                        id: id.clone(),
                    };
                    if listing.add(rules, entry) && dir {
                        more.push((path, id));
                    }
                }
                Ok(more)
            },
        )?;
        Ok(listing.into_inner().unwrap())
    }

    fn folders(&self, path: &str) -> Result<Vec<String>> {
        let items = self.children(
            self.url(path, "/children?$top=999&$select=name,folder"),
            &Control::default(),
        )?;
        let folders = items.iter().filter(|item| item["folder"].is_object());
        Ok(folders
            .filter_map(|item| item["name"].as_str().map(str::to_owned))
            .collect())
    }

    fn make_root(&self) -> Result<()> {
        let mut above = String::new();
        for part in self.root.split('/').filter(|part| !part.is_empty()) {
            self.create(&above, part)?;
            above = join(&above, part);
        }
        Ok(())
    }

    fn make_folder(&self, path: &str) -> Result<()> {
        self.create(&join(&self.root, parent(path)), name(path))
    }

    fn get(&self, entry: &Entry, to: &Path, control: &Arc<Control>) -> Result<()> {
        let url = format!(
            "{}/me/drive/items/{}/content",
            self.graph,
            encode(&entry.id)
        );
        let answer = self.send(control, |client| {
            Ok(client.get(&url).timeout(time_for(entry.mark.size)))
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
        self.verify(path, old, control)?;
        let behavior = if old.is_some() { "replace" } else { "fail" };
        let dates = json!({"lastModifiedDateTime": date(time)});
        let item = if size == 0 {
            // An upload in parts cannot be empty.
            let url = self.url(
                path,
                &format!("/content?@microsoft.graph.conflictBehavior={behavior}"),
            );
            let answer = self.send(control, |client| {
                Ok(client
                    .put(&url)
                    .header("Content-Type", "application/octet-stream")
                    .body(Vec::new())
                    .timeout(SHORT))
            })?;
            let item = Self::json(answer)?;
            self.patch(
                item["id"].as_str().unwrap_or_default(),
                &json!({"fileSystemInfo": dates}),
            )?
        } else {
            let url = self.url(path, "/createUploadSession");
            let body = json!({"item": {"@microsoft.graph.conflictBehavior": behavior, "name": name(path), "fileSystemInfo": dates}});
            let answer = self.send(control, |client| {
                Ok(client.post(&url).json(&body).timeout(SHORT))
            })?;
            if answer.status().as_u16() == 409 {
                return Err(Error::changed());
            }
            let session = Self::json(answer)?;
            let session = session["uploadUrl"]
                .as_str()
                .ok_or_else(|| Error::other("OneDrive did not take the file"))?;
            let sent = self.upload(session, from, size, control);
            if sent.is_err() {
                let _ = self.client.delete(session).timeout(SHORT).send();
            }
            sent?
        };
        Ok(mark(&item))
    }

    fn delete(&self, entry: &Entry) -> Result<()> {
        let control = Control::default();
        let url = format!("{}/me/drive/items/{}", self.graph, encode(&entry.id));
        if entry.dir {
            match self.children(format!("{url}/children?$top=1&$select=id"), &control) {
                Ok(found) if found.is_empty() => {}
                Ok(_) => return Err(Error::other("The folder is not empty")),
                Err(error) if error.kind == Kind::Missing => return Ok(()),
                Err(error) => return Err(error),
            }
        } else {
            self.verify(&entry.path, Some(entry), &control)?;
        }
        match http::check(self.send(&control, |client| Ok(client.delete(&url).timeout(SHORT)))?) {
            Err(error) if error.kind == Kind::Missing => Ok(()),
            done => done.map(|_| ()),
        }
    }

    fn rename(&self, entry: &Entry, to: &str) -> Result<Mark> {
        self.verify(&entry.path, Some(entry), &Control::default())?;
        Ok(mark(&self.patch(&entry.id, &json!({"name": name(to)}))?))
    }

    fn inside(&self, path: &str) -> Result<Vec<Entry>> {
        let url = self.url(path, &format!("/children?$top=999&$select={FIELDS}"));
        let items = self.children(url, &Control::default())?;
        Ok(items.iter().filter_map(|item| entry(path, item)).collect())
    }

    fn single(&self, path: &str) -> Result<Entry> {
        entry(parent(path), &self.stat(path, &Control::default())?)
            .ok_or_else(|| Error::new(Kind::Missing, "Not found"))
    }

    fn read(&self, entry: &Entry, start: u64, length: u64) -> Result<Vec<u8>> {
        let url = format!(
            "{}/me/drive/items/{}/content",
            self.graph,
            encode(&entry.id)
        );
        let answer = self.send(&Control::default(), |client| {
            Ok(client
                .get(&url)
                .header("Range", http::range(start, length))
                .timeout(time_for(length)))
        })?;
        http::part_of(answer, start, length)
    }

    fn shift(&self, entry: &Entry, to: &str) -> Result<()> {
        if !entry.dir {
            self.verify(&entry.path, Some(entry), &Control::default())?;
        }
        let mut body = json!({"name": name(to)});
        if parent(to) != parent(&entry.path) {
            let above = self.stat(parent(to), &Control::default())?;
            body["parentReference"] = json!({"id": above["id"]});
        }
        self.patch(&entry.id, &body).map(|_| ())
    }

    fn space(&self) -> Result<Option<Space>> {
        let url = format!("{}/me/drive?$select=quota", self.graph);
        let drive = Self::json(self.send(&Control::default(), |client| {
            Ok(client.get(&url).timeout(SHORT))
        })?)?;
        let quota = &drive["quota"];
        Ok(quota["total"]
            .as_u64()
            .filter(|total| *total > 0)
            .map(|total| {
                let free = quota["remaining"].as_u64().unwrap_or_default();
                // The recycle bin takes space as well, so this can be less.
                let used = quota["used"].as_u64().unwrap_or(total.saturating_sub(free));
                Space::new(total, used, free)
            }))
    }

    /// OneDrive for Business writes its own properties into Office files
    /// after an upload. That changes size and tag, but not the date.
    fn unchanged(&self, before: &Mark, now: &Mark) -> bool {
        (!now.tag.is_empty() && before.tag == now.tag) || before.time == now.time
    }

    fn windows_names(&self) -> bool {
        true
    }
}

pub struct Login {
    pub user: String,
    pub refresh: String,
}

/// Signs in with the browser, which comes back to an address on this PC.
pub fn sign_in(
    client_id: &str,
    tenant: &str,
    control: &Control,
    open: impl Fn(&str),
) -> Result<Login> {
    use ring::digest::{SHA256, digest};
    let client = http::client(false)?;
    let failed = |_| Error::other("The browser could not be waited for");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(failed)?;
    listener.set_nonblocking(true).map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    let redirect = format!("http://localhost:{port}");
    let state = super::unique();
    let verifier: String = (0..4).map(|_| super::unique()).collect();
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
    let query = [
        ("client_id", client_id),
        ("response_type", "code"),
        ("redirect_uri", &redirect),
        ("response_mode", "query"),
        ("scope", SCOPES),
        ("state", &state),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("prompt", "select_account"),
    ];
    let query = query
        .map(|(name, value)| format!("{name}={}", encode(value)))
        .join("&");
    open(&format!("{}/authorize?{query}", authority(tenant)));

    let end = Instant::now() + Duration::from_secs(15 * 60);
    let code = loop {
        if Instant::now() > end {
            return Err(Error::other("Nobody signed in within 15 minutes"));
        }
        let Ok((stream, _)) = listener.accept() else {
            control.sleep(Duration::from_millis(200))?;
            continue;
        };
        if let Some(answer) = answer_browser(stream, &state) {
            break answer?;
        }
    };
    let form = [
        ("client_id", client_id),
        ("grant_type", "authorization_code"),
        ("code", &code),
        ("redirect_uri", &redirect),
        ("code_verifier", &verifier),
        ("scope", SCOPES),
    ];
    let (access, _, refresh) = token(&client, tenant, &form)?;
    let refresh =
        refresh.ok_or_else(|| Error::other("Microsoft did not allow staying signed in"))?;
    let me = send(control, || {
        Ok(client
            .get(format!("{}/me", graph()))
            .bearer_auth(&access)
            .timeout(SHORT))
    })?;
    let me = OneDrive::json(me)?;
    let user = me["userPrincipalName"]
        .as_str()
        .or(me["mail"].as_str())
        .unwrap_or("OneDrive")
        .to_owned();
    Ok(Login { user, refresh })
}

/// Reads what the browser brings back. `None` for something else, such as
/// its question for an icon.
fn answer_browser(stream: std::net::TcpStream, state: &str) -> Option<Result<String>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut line = String::new();
    std::io::BufReader::new(std::io::Read::take(&stream, 16_384))
        .read_line(&mut line)
        .ok()?;
    let query = line
        .split_whitespace()
        .nth(1)?
        .split_once('?')
        .map_or("", |(_, query)| query)
        .to_owned();
    let value = |wanted: &str| {
        query.split('&').find_map(|part| {
            let (name, value) = part.split_once('=')?;
            (name == wanted).then(|| http::decode(&value.replace('+', " ")))
        })
    };
    let ours = value("state").as_deref() == Some(state);
    let result = match (value("code"), value("error")) {
        (Some(code), _) if ours => Some(Ok(code)),
        (_, Some(error)) if ours => Some(Err(refusal(
            &json!({"error": error, "error_description": value("error_description")}),
        ))),
        _ => None,
    };
    let text = match &result {
        Some(Ok(_)) => "You are signed in. You can close this page.",
        Some(Err(_)) => "The sign-in did not work. LTF Folder Sync shows why.",
        None => "",
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>LTF Folder Sync</title><body style=\"font-family:Segoe UI,sans-serif;text-align:center;margin-top:20vh\">{text}"
    );
    let head = if result.is_some() {
        "200 OK"
    } else {
        "404 Not Found"
    };
    let _ = write!(
        &stream,
        "HTTP/1.1 {head}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    result
}

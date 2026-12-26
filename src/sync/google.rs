//! Google Drive, personal and of Google Workspace, with its shared drives.
//!
//! Files have ids there and not paths: names can be there twice, and a folder
//! is found by looking for it in the one above. Lists can be some seconds
//! behind, so what was changed here is remembered for a while.

use super::http::{self, SHORT, encode, time_for};
use super::oauth;
use super::{
    Control, Entry, Error, Kind, Listing, Mark, Metered, Result, Rules, Skipped, Space, Store,
    crawl, join, name, parent,
};
use reqwest::blocking::{Body, Client, RequestBuilder, Response};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Must be a multiple of 256 KiB.
const PART: u64 = 160 * 256 * 1024;
/// Smaller files are sent with their name and date in one request.
const SMALL: u64 = 4 * 1024 * 1024;
const SCOPE: &str = "https://www.googleapis.com/auth/drive";
const FIELDS: &str = "id,name,mimeType,size,md5Checksum,createdTime,modifiedTime,parents,trashed";
const FOLDER: &str = "application/vnd.google-apps.folder";
/// Documents without content, and links to files, start with it.
const NATIVE: &str = "application/vnd.google-apps.";
/// Where the shared drives are, when a folder of an account is chosen.
pub const SHARED: &str = "Shared drives";
/// How long lists of Google may be behind.
const LATE: Duration = Duration::from_secs(120);
/// How long a folder is taken to be where it was.
const KEPT: Duration = Duration::from_secs(20);
const ATTEMPTS: u32 = 6;

fn setting(name: &str, normal: &str) -> String {
    // Debug builds only: a server for tests.
    if cfg!(debug_assertions)
        && let Ok(value) = std::env::var(name)
    {
        return value;
    }
    normal.to_owned()
}

/// The registration of the app with Google. It comes from a file that is not
/// in the repository, as Google does not allow that; see `build.rs`.
fn registration() -> (String, String) {
    (
        setting(
            "LTF_GOOGLE_CLIENT",
            option_env!("GOOGLE_CLIENT_ID").unwrap_or_default(),
        ),
        setting(
            "LTF_GOOGLE_SECRET",
            option_env!("GOOGLE_CLIENT_SECRET").unwrap_or_default(),
        ),
    )
}

/// Whether this build can sign in.
pub fn available() -> bool {
    !registration().0.is_empty()
}

fn api() -> String {
    setting("LTF_GOOGLE_API", "https://www.googleapis.com")
}

struct Access {
    refresh: String,
    current: Option<(String, Instant)>,
}

/// Where the synced folder starts.
struct Top {
    /// My Drive, or a shared drive.
    id: String,
    /// The shared drive, if it is one.
    drive: Option<String>,
    /// The rest of the way to the synced folder.
    path: String,
}

pub struct Google {
    client: Client,
    api: String,
    access: Mutex<Access>,
    root: String,
    top: OnceLock<Top>,
    /// Ids of folders by their path from the top.
    folders: Mutex<HashMap<String, (String, Instant)>>,
    /// Ids for new files, so that asking twice does not make two of them.
    ids: Mutex<Vec<String>>,
    /// Google would create the same folder twice.
    making: Mutex<()>,
}

/// What was changed here lately, by id; nothing for what was deleted.
static RECENT: Mutex<Option<Recent>> = Mutex::new(None);
type Recent = HashMap<String, (Option<Value>, Instant)>;

fn remember(id: &str, item: Option<&Value>) {
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    let recent = recent.get_or_insert_default();
    recent.retain(|_, (_, since)| since.elapsed() < LATE);
    recent.insert(id.to_owned(), (item.cloned(), Instant::now()));
}

fn recent() -> HashMap<String, Option<Value>> {
    let recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    let recent = recent.iter().flatten();
    recent
        .filter(|(_, (_, since))| since.elapsed() < LATE)
        .map(|(id, (item, _))| (id.clone(), item.clone()))
        .collect()
}

fn text<'a>(item: &'a Value, field: &str) -> &'a str {
    item[field].as_str().unwrap_or_default()
}

fn is_folder(item: &Value) -> bool {
    text(item, "mimeType") == FOLDER
}

/// Neither a document without content nor a link.
fn is_real(item: &Value) -> bool {
    is_folder(item) || !text(item, "mimeType").starts_with(NATIVE)
}

fn is_in(item: &Value, folder: &str) -> bool {
    item["trashed"].as_bool() != Some(true)
        && item["parents"]
            .as_array()
            .is_some_and(|all| all.iter().any(|one| one.as_str() == Some(folder)))
}

fn mark(item: &Value) -> Mark {
    if is_folder(item) {
        return Mark::default();
    }
    Mark {
        // Numbers of this length are text in its answers.
        size: text(item, "size").parse().unwrap_or_default(),
        time: chrono::DateTime::parse_from_rfc3339(text(item, "modifiedTime"))
            .map_or(0, |time| time.timestamp()),
        tag: text(item, "md5Checksum").to_owned(),
    }
}

fn entry(folder: &str, item: &Value) -> Entry {
    Entry {
        path: join(folder, text(item, "name")),
        dir: is_folder(item),
        mark: mark(item),
        id: text(item, "id").to_owned(),
    }
}

fn date(time: i64) -> String {
    chrono::DateTime::from_timestamp(time, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// Text in a search.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn refusal(data: &Value) -> Error {
    match text(data, "error") {
        "invalid_grant" => Error::fatal("Google wants you to sign in again"),
        "access_denied" => Error::fatal("The access was not allowed"),
        "admin_policy_enforced" => {
            Error::fatal("The administrator of this Google account does not allow the app")
        }
        code => Error::fatal(match text(data, "error_description") {
            "" => format!("Google refused the sign-in ({code})"),
            text => format!("Google refused the sign-in: {text}"),
        }),
    }
}

fn token(client: &Client, form: &[(&str, &str)]) -> Result<Value> {
    let (id, secret) = registration();
    let mut form = form.to_vec();
    form.extend([
        ("client_id", id.as_str()),
        ("client_secret", secret.as_str()),
    ]);
    let url = setting("LTF_GOOGLE_TOKEN", "https://oauth2.googleapis.com/token");
    let answer = http::send(&Control::default(), || {
        Ok(client.post(&url).form(&form).timeout(SHORT))
    })?;
    let good = answer.status().is_success();
    let data: Value = answer
        .json()
        .map_err(|_| Error::fatal("Google did not answer the sign-in"))?;
    if good && data["access_token"].is_string() {
        Ok(data)
    } else {
        Err(refusal(&data))
    }
}

/// Why something was refused, and whether it is only too much at once.
fn denied(data: &Value) -> (bool, Error) {
    let error = &data["error"];
    let reason = text(&error["errors"][0], "reason");
    let error = match reason {
        "storageQuotaExceeded" | "teamDriveFileLimitExceeded" => {
            Error::fatal("The account is full")
        }
        "accessNotConfigured" => Error::fatal("The Google Drive API is not enabled for this app"),
        "insufficientPermissions" => Error::fatal(
            "Sign in again and allow access to the files: the box for it was not checked",
        ),
        "domainPolicy" => {
            Error::fatal("The administrator of this Google account does not allow the app")
        }
        "insufficientFilePermissions" | "" => Error::other("No permission"),
        _ => Error::other(format!("Google refused it: {}", text(error, "message"))),
    };
    let busy = matches!(
        reason,
        "rateLimitExceeded" | "userRateLimitExceeded" | "sharingRateLimitExceeded"
    );
    (busy, error)
}

impl Google {
    pub fn new(refresh: String, root: &str) -> Result<Self> {
        Ok(Self {
            client: http::client(false)?,
            api: api(),
            access: Mutex::new(Access {
                refresh,
                current: None,
            }),
            root: root.trim_matches('/').to_owned(),
            top: OnceLock::new(),
            folders: Mutex::default(),
            ids: Mutex::default(),
            making: Mutex::default(),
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
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", access.refresh.as_str()),
        ];
        let data = token(&self.client, &form)?;
        let token = text(&data, "access_token").to_owned();
        let lasts = data["expires_in"].as_u64().unwrap_or(3600);
        let end = Instant::now() + Duration::from_secs(lasts.saturating_sub(300));
        access.current = Some((token.clone(), end));
        Ok(token)
    }

    /// Sends a request until there is an answer that is not about being busy.
    fn send(
        &self,
        control: &Control,
        make: impl Fn(&Client) -> Result<RequestBuilder>,
    ) -> Result<Response> {
        let mut renewed = false;
        let mut attempt = 0;
        loop {
            let answer = http::send(control, || {
                Ok(make(&self.client)?.bearer_auth(self.token()?))
            })?;
            attempt += 1;
            match answer.status().as_u16() {
                // Withdrawn before its time.
                401 if !std::mem::replace(&mut renewed, true) => {
                    self.access.lock().unwrap().current = None;
                    continue;
                }
                403 => {
                    let (busy, error) = denied(&answer.json().unwrap_or_default());
                    if !busy || attempt >= ATTEMPTS {
                        return Err(error);
                    }
                }
                500 if attempt < ATTEMPTS => {}
                409 => return Err(Error::changed()),
                _ => return http::check(answer),
            }
            control.sleep(Duration::from_secs(1 << (attempt - 1)))?;
        }
    }

    fn json(answer: Response) -> Result<Value> {
        answer
            .json()
            .map_err(|_| Error::other("The answer of Google Drive was interrupted"))
    }

    fn ask(
        &self,
        control: &Control,
        make: impl Fn(&Client) -> Result<RequestBuilder>,
    ) -> Result<Value> {
        Self::json(self.send(control, make)?)
    }

    fn files(&self, rest: &str) -> String {
        format!("{}/drive/v3/files{rest}", self.api)
    }

    /// One file as it is right now, wherever it is.
    fn by_id(&self, id: &str, control: &Control) -> Result<Value> {
        let url = self.files(&format!(
            "/{}?supportsAllDrives=true&fields={FIELDS}",
            encode(id)
        ));
        self.ask(control, |client| Ok(client.get(&url).timeout(SHORT)))
    }

    /// The names and ids of the shared drives, as far as there are any.
    fn shared(&self) -> Result<Vec<(String, String)>> {
        let mut all = Vec::new();
        let mut page = String::new();
        loop {
            let url = format!(
                "{}/drive/v3/drives?pageSize=100&fields=nextPageToken,drives(id,name)&pageToken={}",
                self.api,
                encode(&page)
            );
            let data = self.ask(&Control::default(), |client| {
                Ok(client.get(&url).timeout(SHORT))
            })?;
            for drive in data["drives"].as_array().into_iter().flatten() {
                all.push((text(drive, "name").to_owned(), text(drive, "id").to_owned()));
            }
            page = text(&data, "nextPageToken").to_owned();
            if page.is_empty() {
                return Ok(all);
            }
        }
    }

    fn top(&self) -> Result<&Top> {
        if let Some(top) = self.top.get() {
            return Ok(top);
        }
        let mut parts = self.root.splitn(3, '/');
        let shared = if parts.next() == Some(SHARED) {
            self.shared()?
        } else {
            Vec::new()
        };
        // Without shared drives it is a folder like any other.
        let top = if shared.is_empty() {
            let id = self.by_id("root", &Control::default())?;
            Top {
                id: text(&id, "id").to_owned(),
                drive: None,
                path: self.root.clone(),
            }
        } else {
            let Some(wanted) = parts.next() else {
                return Err(Error::fatal("Choose one of the shared drives"));
            };
            let (_, id) = shared
                .into_iter()
                .find(|(name, _)| name == wanted)
                .ok_or_else(|| {
                    Error::new(
                        Kind::Missing,
                        format!("The shared drive {wanted} was not found"),
                    )
                })?;
            Top {
                drive: Some(id.clone()),
                id,
                path: parts.next().unwrap_or_default().to_owned(),
            }
        };
        Ok(self.top.get_or_init(|| top))
    }

    fn search(&self, query: &str, control: &Control) -> Result<Vec<Value>> {
        let drive = match &self.top()?.drive {
            Some(id) => format!("&corpora=drive&driveId={}", encode(id)),
            None => String::new(),
        };
        let mut all = Vec::new();
        let mut page = String::new();
        loop {
            let url = self.files(&format!(
                "?pageSize=1000&supportsAllDrives=true&includeItemsFromAllDrives=true{drive}&fields=nextPageToken,files({FIELDS})&q={}&pageToken={}",
                encode(query),
                encode(&page)
            ));
            let mut data = self.ask(control, |client| Ok(client.get(&url).timeout(SHORT)))?;
            match data["files"].take() {
                Value::Array(items) => all.extend(items),
                _ => {
                    return Err(Error::other(
                        "Google Drive sent something else than a list of files",
                    ));
                }
            }
            page = text(&data, "nextPageToken").to_owned();
            if page.is_empty() {
                return Ok(all);
            }
        }
    }

    /// What is in a folder, or only what is called `wanted`. The oldest comes
    /// first, so that of equal names it is always the same one.
    fn children(&self, id: &str, wanted: Option<&str>, control: &Control) -> Result<Vec<Value>> {
        let mut query = format!("{} in parents and trashed=false", quoted(id));
        if let Some(wanted) = wanted {
            query += &format!(" and name={}", quoted(wanted));
        }
        let called = |item: &Value| {
            wanted.is_none_or(|wanted| super::key(wanted) == super::key(text(item, "name")))
        };
        let mut listed = self.search(&query, control)?;
        let mut known = recent();
        // The list may not know yet what was done here: then ask for the file.
        let mut unsure = Vec::new();
        listed.retain(|item| match known.remove(text(item, "id")) {
            None => true,
            Some(None) => false,
            Some(Some(new)) => {
                let same = ["name", "md5Checksum", "modifiedTime", "parents"]
                    .iter()
                    .all(|field| item[field] == new[field]);
                if !same {
                    unsure.push(text(item, "id").to_owned());
                }
                same
            }
        });
        let unlisted = known.into_iter().filter(|(_, item)| {
            item.as_ref()
                .is_some_and(|item| is_in(item, id) && called(item))
        });
        unsure.extend(unlisted.map(|(id, _)| id));
        for one in unsure {
            match self.by_id(&one, control) {
                Ok(item) if is_in(&item, id) && called(&item) => listed.push(item),
                Ok(_) => {}
                Err(error) if error.kind == Kind::Missing => {}
                Err(error) => return Err(error),
            }
        }
        listed.sort_by(|one, two| {
            let age = |item: &Value| {
                (
                    text(item, "createdTime").to_owned(),
                    text(item, "id").to_owned(),
                )
            };
            age(one).cmp(&age(two))
        });
        Ok(listed)
    }

    fn find(&self, folder: &str, name: &str, only_folders: bool) -> Result<Value> {
        let mut found = self.children(folder, Some(name), &Control::default())?;
        found.retain(|item| is_real(item) && (!only_folders || is_folder(item)));
        let exact = found.iter().position(|item| text(item, "name") == name);
        match exact.or((!found.is_empty()).then_some(0)) {
            Some(place) => Ok(found.swap_remove(place)),
            None => Err(Error::new(Kind::Missing, "Not found")),
        }
    }

    /// Id of a folder by its path from the top.
    fn folder_at(&self, path: &str) -> Result<String> {
        let top = self.top()?;
        if path.is_empty() {
            return Ok(top.id.clone());
        }
        if let Some((id, since)) = self.folders.lock().unwrap().get(path)
            && since.elapsed() < KEPT
        {
            return Ok(id.clone());
        }
        let above = self.folder_at(parent(path))?;
        let found = self.find(&above, name(path), true)?;
        let id = text(&found, "id").to_owned();
        self.keep(path, &id);
        Ok(id)
    }

    fn keep(&self, path: &str, id: &str) {
        let mut folders = self.folders.lock().unwrap();
        folders.insert(path.to_owned(), (id.to_owned(), Instant::now()));
    }

    /// Id of a folder in the synced one.
    fn folder(&self, path: &str) -> Result<String> {
        self.folder_at(&join(&self.top()?.path, path))
    }

    fn at(&self, path: &str) -> Result<Value> {
        if path.is_empty() {
            return self.by_id(&self.folder("")?, &Control::default());
        }
        self.find(&self.folder(parent(path))?, name(path), false)
    }

    /// The file that is replaced, as long as it is still what it was.
    fn verify(&self, path: &str, old: Option<&Entry>, control: &Control) -> Result<Option<Value>> {
        let found = match old {
            Some(old) if !old.id.is_empty() => {
                let folder = self.folder(parent(path))?;
                self.by_id(&old.id, control).and_then(|item| {
                    if is_in(&item, &folder) && text(&item, "name") == name(&old.path) {
                        Ok(item)
                    } else {
                        Err(Error::new(Kind::Missing, "Not found"))
                    }
                })
            }
            _ => self.at(path),
        };
        match (found, old) {
            (Err(error), None) if error.kind == Kind::Missing => Ok(None),
            (Err(error), Some(_)) if error.kind == Kind::Missing => Err(Error::changed()),
            (Err(error), _) => Err(error),
            (Ok(now), Some(old)) if !is_folder(&now) && self.unchanged(&old.mark, &mark(&now)) => {
                Ok(Some(now))
            }
            _ => Err(Error::changed()),
        }
    }

    fn new_id(&self) -> Result<String> {
        let mut ids = self.ids.lock().unwrap();
        if ids.is_empty() {
            let url = self.files("/generateIds?count=50&fields=ids");
            let data = self.ask(&Control::default(), |client| {
                Ok(client.get(&url).timeout(SHORT))
            })?;
            let found = data["ids"].as_array().into_iter().flatten();
            ids.extend(found.filter_map(|id| id.as_str().map(str::to_owned)));
        }
        ids.pop()
            .ok_or_else(|| Error::other("Google Drive gave no id for a new file"))
    }

    fn create(&self, path: &str) -> Result<()> {
        let _one = self.making.lock().unwrap_or_else(|e| e.into_inner());
        let above = self.folder_at(parent(path))?;
        match self.find(&above, name(path), true) {
            Ok(found) => {
                self.keep(path, text(&found, "id"));
                return Ok(());
            }
            Err(error) if error.kind == Kind::Missing => {}
            Err(error) => return Err(error),
        }
        let id = self.new_id()?;
        let body = json!({"id": id, "name": name(path), "mimeType": FOLDER, "parents": [above]});
        let url = self.files(&format!("?supportsAllDrives=true&fields={FIELDS}"));
        let made = self.ask(&Control::default(), |client| {
            Ok(client.post(&url).json(&body).timeout(SHORT))
        });
        let made = match made {
            // It was made already, only the answer did not arrive.
            Err(error) if error.kind == Kind::Changed => self.by_id(&id, &Control::default())?,
            made => made?,
        };
        remember(&id, Some(&made));
        self.keep(path, &id);
        Ok(())
    }

    fn patch(&self, id: &str, query: &str, body: &Value) -> Result<Value> {
        let url = self.files(&format!(
            "/{}?supportsAllDrives=true&fields={FIELDS}{query}",
            encode(id)
        ));
        let item = self.ask(&Control::default(), |client| {
            Ok(client.patch(&url).json(body).timeout(SHORT))
        })?;
        remember(id, Some(&item));
        Ok(item)
    }

    /// Name, date, and content in one request.
    fn upload_small(
        &self,
        id: Option<&str>,
        body: &Value,
        from: &Path,
        control: &Arc<Control>,
    ) -> Result<Value> {
        let line = format!("ltf{}", super::unique());
        let mut data = format!(
            "--{line}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{body}\r\n--{line}\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        data.extend(std::fs::read(from)?);
        data.extend(format!("\r\n--{line}--\r\n").into_bytes());
        let length = data.len() as u64;
        let answer = self.send(control, |client| {
            Ok(self
                .begin(client, id, "multipart")
                .header(
                    "Content-Type",
                    format!("multipart/related; boundary={line}"),
                )
                .body(Body::sized(
                    Metered::new(std::io::Cursor::new(data.clone()), control),
                    length,
                ))
                .timeout(time_for(length)))
        })?;
        Self::json(answer)
    }

    fn begin(&self, client: &Client, id: Option<&str>, how: &str) -> RequestBuilder {
        let query = format!("?uploadType={how}&supportsAllDrives=true&fields={FIELDS}");
        match id {
            Some(id) => client.patch(format!(
                "{}/upload/drive/v3/files/{}{query}",
                self.api,
                encode(id)
            )),
            None => client.post(format!("{}/upload/drive/v3/files{query}", self.api)),
        }
    }

    fn upload_large(
        &self,
        id: Option<&str>,
        body: &Value,
        from: &Path,
        size: u64,
        control: &Arc<Control>,
    ) -> Result<Value> {
        let answer = self.send(control, |client| {
            Ok(self
                .begin(client, id, "resumable")
                .header("X-Upload-Content-Length", size)
                .header("X-Upload-Content-Type", "application/octet-stream")
                .json(body)
                .timeout(SHORT))
        })?;
        let session = answer
            .headers()
            .get("Location")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| Error::other("Google Drive did not take the file"))?
            .to_owned();
        let sent = self.send_parts(&session, from, size, control);
        if sent.is_err() {
            let _ = self.client.delete(&session).timeout(SHORT).send();
        }
        sent
    }

    fn send_parts(
        &self,
        session: &str,
        from: &Path,
        size: u64,
        control: &Arc<Control>,
    ) -> Result<Value> {
        let mut start = 0;
        let mut failures = 0;
        // After a failure it first tells how much of it arrived.
        let mut lost = false;
        loop {
            control.check()?;
            // The address is the permission; a token need not go with it.
            let request = self.client.put(session);
            let request = if lost {
                request
                    .header("Content-Range", format!("bytes */{size}"))
                    .header("Content-Length", 0)
                    .timeout(SHORT)
            } else {
                let length = PART.min(size - start);
                let end = start + length - 1;
                request
                    .header("Content-Range", format!("bytes {start}-{end}/{size}"))
                    .body(http::part(from, start, length, control)?)
                    .timeout(time_for(length))
            };
            let problem = match request.send() {
                Ok(answer) => match answer.status().as_u16() {
                    200 | 201 => return Self::json(answer),
                    308 => {
                        let range = answer.headers().get("Range");
                        let arrived = range
                            .and_then(|range| range.to_str().ok()?.rsplit_once('-')?.1.parse().ok())
                            .map_or(0, |last: u64| last + 1);
                        if arrived > start {
                            failures = 0;
                        } else if !lost {
                            failures += 1;
                        }
                        if arrived >= size || failures >= ATTEMPTS {
                            return Err(Error::other("Google Drive did not finish the upload"));
                        }
                        start = arrived;
                        lost = false;
                        continue;
                    }
                    403 => {
                        let (busy, error) = denied(&answer.json().unwrap_or_default());
                        if !busy {
                            return Err(error);
                        }
                        error
                    }
                    409 => return Err(Error::changed()),
                    429 | 500..=599 => Error::other("Google Drive is too busy"),
                    404 | 410 => return Err(Error::other("The upload was interrupted")),
                    _ => http::check(answer).err().unwrap_or_else(Error::changed),
                },
                Err(_) => Error::fatal("Google Drive cannot be reached"),
            };
            control.check()?;
            failures += 1;
            if failures >= ATTEMPTS {
                return Err(problem);
            }
            lost = true;
            control.sleep(Duration::from_secs(1 << (failures - 1)))?;
        }
    }
}

impl Google {
    /// Asks for a part of a file.
    fn ask_for(
        &self,
        entry: &Entry,
        start: u64,
        length: u64,
    ) -> Result<reqwest::blocking::Response> {
        let url = self.files(&format!(
            "/{}?alt=media&supportsAllDrives=true",
            encode(&entry.id)
        ));
        self.send(&Control::default(), |client| {
            Ok(client
                .get(&url)
                .header("Range", http::range(start, length))
                .timeout(http::time_to_read(length)))
        })
    }
}

impl Store for Google {
    fn list(&self, rules: &Rules, control: &Arc<Control>) -> Result<Listing> {
        let listing = Mutex::new(Listing::default());
        let first = self.folder("").map_err(|error| match error.kind {
            Kind::Missing => Error::new(
                Kind::Missing,
                format!("The folder /{} was not found", self.root),
            ),
            _ => error,
        })?;
        crawl(
            8,
            (String::new(), first),
            control,
            |(folder, id): (String, String)| {
                let items = self.children(&id, None, control)?;
                let mut more = Vec::new();
                let mut listing = listing.lock().unwrap();
                for item in items {
                    let called = text(&item, "name");
                    if called.contains('/') {
                        listing.skipped.push(Skipped {
                            path: join(&folder, &called.replace('/', "_")),
                            reason: Some("The name is not allowed".into()),
                        });
                        continue;
                    }
                    let entry = entry(&folder, &item);
                    if !is_real(&item) {
                        listing.skipped.push(Skipped {
                            path: entry.path,
                            reason: None,
                        });
                        continue;
                    }
                    let next = (entry.path.clone(), entry.id.clone());
                    let dir = entry.dir;
                    if listing.add(rules, entry) && dir {
                        more.push(next);
                    }
                }
                Ok(more)
            },
        )?;
        Ok(listing.into_inner().unwrap())
    }

    fn folders(&self, path: &str) -> Result<Vec<String>> {
        let whole = join(&self.root, path);
        let shared = if whole.is_empty() || whole == SHARED {
            self.shared()?
        } else {
            Vec::new()
        };
        if whole == SHARED && !shared.is_empty() {
            return Ok(shared.into_iter().map(|(name, _)| name).collect());
        }
        let items = self.children(&self.folder(path)?, None, &Control::default())?;
        let mut names: Vec<String> = items
            .iter()
            .filter(|item| is_folder(item))
            .map(|item| text(item, "name").to_owned())
            .filter(|name| !name.contains('/') && (shared.is_empty() || name != SHARED))
            .collect();
        names.dedup();
        if !shared.is_empty() {
            names.push(SHARED.to_owned());
        }
        Ok(names)
    }

    fn make_root(&self) -> Result<()> {
        let mut path = String::new();
        for part in self.top()?.path.split('/').filter(|part| !part.is_empty()) {
            path = join(&path, part);
            self.create(&path)?;
        }
        Ok(())
    }

    fn make_folder(&self, path: &str) -> Result<()> {
        self.create(&join(&self.top()?.path, path))
    }

    fn get(&self, entry: &Entry, to: &Path, control: &Arc<Control>) -> Result<()> {
        let url = self.files(&format!(
            "/{}?alt=media&supportsAllDrives=true",
            encode(&entry.id)
        ));
        let answer = self.send(control, |client| {
            Ok(client.get(&url).timeout(time_for(entry.mark.size)))
        })?;
        http::save(answer, to, control)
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
        let there = self.verify(path, old, control)?;
        let replaced = there.as_ref().map(|item| text(item, "id"));
        let mut body = json!({"modifiedTime": date(time)});
        let id = match replaced {
            Some(id) => id.to_owned(),
            None => {
                let id = self.new_id()?;
                body["id"] = json!(id);
                body["name"] = json!(name(path));
                body["parents"] = json!([self.folder(parent(path))?]);
                id
            }
        };
        let sent = if size <= SMALL {
            self.upload_small(replaced, &body, from, control)
        } else {
            self.upload_large(replaced, &body, from, size, control)
        };
        let item = match sent {
            // It got there the first time, only the answer did not.
            Err(error) if error.kind == Kind::Changed && replaced.is_none() => {
                self.by_id(&id, control)?
            }
            sent => sent?,
        };
        remember(&id, Some(&item));
        Ok(mark(&item))
    }

    fn delete(&self, entry: &Entry) -> Result<()> {
        let control = Control::default();
        if entry.dir {
            match self.children(&entry.id, None, &control) {
                // Also documents that are not shown keep it.
                Ok(found) if found.is_empty() => {}
                Ok(_) => return Err(Error::other("The folder is not empty")),
                Err(error) if error.kind == Kind::Missing => return Ok(()),
                Err(error) => return Err(error),
            }
        } else {
            self.verify(&entry.path, Some(entry), &control)?;
        }
        match self.patch(&entry.id, "", &json!({"trashed": true})) {
            Err(error) if error.kind != Kind::Missing => return Err(error),
            _ => {}
        }
        remember(&entry.id, None);
        if entry.dir {
            self.folders.lock().unwrap().clear();
        }
        Ok(())
    }

    fn rename(&self, entry: &Entry, to: &str) -> Result<Mark> {
        self.verify(&entry.path, Some(entry), &Control::default())?;
        let body = json!({"name": name(to), "modifiedTime": date(entry.mark.time)});
        Ok(mark(&self.patch(&entry.id, "", &body)?))
    }

    fn inside(&self, path: &str) -> Result<Vec<Entry>> {
        let items = self.children(&self.folder(path)?, None, &Control::default())?;
        let mut seen = std::collections::HashSet::new();
        Ok(items
            .iter()
            .filter(|item| {
                let name = text(item, "name");
                is_real(item) && !name.contains('/') && seen.insert(super::key(name))
            })
            .map(|item| entry(path, item))
            .collect())
    }

    fn single(&self, path: &str) -> Result<Entry> {
        let mut found = entry(parent(path), &self.at(path)?);
        if path.is_empty() {
            found.path.clear();
        }
        Ok(found)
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

    fn shift(&self, entry: &Entry, to: &str) -> Result<()> {
        let mut body = json!({"name": name(to)});
        if !entry.dir {
            self.verify(&entry.path, Some(entry), &Control::default())?;
            body["modifiedTime"] = json!(date(entry.mark.time));
        }
        let mut query = String::new();
        if parent(to) != parent(&entry.path) {
            let (old, new) = (self.folder(parent(&entry.path))?, self.folder(parent(to))?);
            query = format!(
                "&addParents={}&removeParents={}",
                encode(&new),
                encode(&old)
            );
        }
        self.patch(&entry.id, &query, &body)?;
        if entry.dir {
            self.folders.lock().unwrap().clear();
        }
        Ok(())
    }

    fn space(&self) -> Result<Option<Space>> {
        // The space of a shared drive is the one of the whole organization.
        if self.top()?.drive.is_some() {
            return Ok(None);
        }
        let url = format!("{}/drive/v3/about?fields=storageQuota", self.api);
        let data = self.ask(&Control::default(), |client| {
            Ok(client.get(&url).timeout(SHORT))
        })?;
        let number = |field: &str| text(&data["storageQuota"], field).parse::<u64>().ok();
        // Without a limit there is no number for it.
        Ok(number("limit")
            .map(|limit| Space::new(limit, number("usage").unwrap_or_default(), u64::MAX)))
    }
}

pub struct Login {
    pub user: String,
    pub refresh: String,
}

pub fn sign_in(control: &Control, open: impl Fn(&str)) -> Result<Login> {
    let client = http::client(false)?;
    let start = setting(
        "LTF_GOOGLE_LOGIN",
        "https://accounts.google.com/o/oauth2/v2/auth",
    );
    let (id, _) = registration();
    let granted = oauth::ask(
        control,
        open,
        |request| {
            oauth::address(
                &start,
                &[
                    ("client_id", &id),
                    ("response_type", "code"),
                    ("redirect_uri", request.redirect),
                    ("scope", SCOPE),
                    ("state", request.state),
                    ("code_challenge", request.challenge),
                    ("code_challenge_method", "S256"),
                    ("access_type", "offline"),
                    // Only then it always gives a lasting permission.
                    ("prompt", "consent select_account"),
                ],
            )
        },
        refusal,
    )?;
    let form = [
        ("grant_type", "authorization_code"),
        ("code", granted.code.as_str()),
        ("redirect_uri", &granted.redirect),
        ("code_verifier", &granted.verifier),
    ];
    let data = token(&client, &form)?;
    // The user can leave out what the app asks for.
    if !text(&data, "scope").split(' ').any(|scope| scope == SCOPE) {
        return Err(Error::other(
            "Sign in again and allow access to the files: the box for it was not checked",
        ));
    }
    let refresh = match text(&data, "refresh_token") {
        "" => return Err(Error::other("Google did not allow staying signed in")),
        refresh => refresh.to_owned(),
    };
    let google = Google::new(refresh.clone(), "")?;
    let url = format!("{}/drive/v3/about?fields=user(emailAddress)", google.api);
    let about = google.ask(control, |client| Ok(client.get(&url).timeout(SHORT)))?;
    let user = match text(&about["user"], "emailAddress") {
        "" => "Google Drive",
        user => user,
    };
    Ok(Login {
        user: user.to_owned(),
        refresh,
    })
}

//! Keeps two folders the same. `plan` decides what to do from what is on both
//! sides and what was there last time, `run` does it, and a `Store` is one
//! kind of place where files can be.

pub mod baseline;
pub mod google;
pub mod http;
pub mod local;
pub mod mega;
pub mod oauth;
pub mod onedrive;
pub mod plan;
pub mod run;
#[cfg(test)]
mod tests;
pub mod webdav;

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Folder for unfinished and deleted files, at the top of a synced folder.
/// It is never synced itself.
pub const OWN_FOLDER: &str = ".LTF Folder Sync";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The user stopped it.
    Stopped,
    /// Nothing else can work either: signed out, offline, out of space.
    Fatal,
    /// The file is not as it was listed.
    Changed,
    Missing,
    Other,
}

#[derive(Clone, Debug)]
pub struct Error {
    pub kind: Kind,
    pub text: String,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(kind: Kind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
        }
    }
    pub fn other(text: impl Into<String>) -> Self {
        Self::new(Kind::Other, text)
    }
    pub fn fatal(text: impl Into<String>) -> Self {
        Self::new(Kind::Fatal, text)
    }
    pub fn stopped() -> Self {
        Self::new(Kind::Stopped, "Stopped")
    }
    pub fn changed() -> Self {
        Self::new(
            Kind::Changed,
            "Changed during the sync, will be checked again next time",
        )
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        use std::io::ErrorKind as E;
        match (error.kind(), error.raw_os_error()) {
            (E::Interrupted, None) => Self::stopped(),
            (E::NotFound, _) => Self::new(Kind::Missing, "Not found"),
            (E::PermissionDenied, _) => Self::other("No permission"),
            (_, Some(32 | 33)) => Self::other("In use by another program"),
            (_, Some(39 | 112)) => Self::fatal("The disk is full"),
            (_, Some(53 | 55 | 59 | 64 | 67 | 121 | 1231)) => {
                Self::fatal("The network location cannot be reached")
            }
            (_, Some(86 | 1326)) => Self::fatal("Wrong user name or password"),
            _ => Self::other(error.to_string()),
        }
    }
}

/// What tells whether a file changed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    #[serde(rename = "s", default)]
    pub size: u64,
    /// Seconds since 1970.
    #[serde(rename = "t", default)]
    pub time: i64,
    /// Changes with the content, where the place has something like that.
    #[serde(rename = "g", default, skip_serializing_if = "String::is_empty")]
    pub tag: String,
}

impl Mark {
    /// The same content as far as size and time tell. File systems and
    /// servers round the time differently.
    pub fn alike(&self, other: &Mark) -> bool {
        self.size == other.size && (self.time - other.time).abs() <= 2
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// From the top of the synced folder, with `/`, as written there.
    pub path: String,
    pub dir: bool,
    pub mark: Mark,
    /// How the place itself calls it, if it does.
    pub id: String,
}

/// Left out of the sync, with everything below it. It is not deleted either.
#[derive(Clone, Debug)]
pub struct Skipped {
    pub path: String,
    /// Worth telling the user.
    pub reason: Option<String>,
}

#[derive(Debug, Default)]
pub struct Listing {
    pub entries: HashMap<String, Entry>,
    pub skipped: Vec<Skipped>,
}

/// Names that only differ in case are the same file for Windows.
pub fn key(path: &str) -> String {
    path.to_lowercase()
}

pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub fn name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

pub fn join(parent: &str, name: &str) -> String {
    match (parent.is_empty(), name.is_empty()) {
        (true, _) => name.to_owned(),
        (_, true) => parent.to_owned(),
        _ => format!("{parent}/{name}"),
    }
}

impl Listing {
    /// Adds what was found. False when it is left out, so it need not be
    /// looked into.
    pub fn add(&mut self, rules: &Rules, entry: Entry) -> bool {
        let last = name(&entry.path);
        // Also what an interrupted upload left on a server.
        if last == OWN_FOLDER || (last.starts_with(".ltf-") && last.ends_with(".tmp")) {
            return false;
        }
        let reason = match rules.refuses(&entry.path) {
            Some(reason) => reason,
            None => {
                let key = key(&entry.path);
                match self.entries.get(&key) {
                    None => {
                        self.entries.insert(key, entry);
                        return true;
                    }
                    // Google Drive allows that.
                    Some(other) if other.path == entry.path => {
                        Some("Another file here has the same name".to_owned())
                    }
                    Some(_) => Some("Another name differs only in upper and lower case".to_owned()),
                }
            }
        };
        self.skipped.push(Skipped {
            path: entry.path,
            reason,
        });
        false
    }
}

/// What is left out of a sync.
#[derive(Clone, Debug, Default)]
pub struct Rules {
    patterns: Vec<String>,
    /// One side takes only names that Windows allows.
    pub windows_names: bool,
}

impl Rules {
    /// `text` has names with `*` and `?`, separated by semicolons. One with a
    /// slash is compared with the whole path.
    pub fn new(text: &str, windows_names: bool) -> Self {
        let patterns = text
            .split([';', '\n', '\r'])
            .map(|part| {
                part.trim()
                    .replace('\\', "/")
                    .trim_matches('/')
                    .to_lowercase()
            })
            .filter(|part| !part.is_empty())
            .collect();
        Self {
            patterns,
            windows_names,
        }
    }

    pub fn patterns(&self) -> &[String] {
        &self.patterns
    }

    /// The outer option tells whether, the inner one why.
    fn refuses(&self, path: &str) -> Option<Option<String>> {
        let last = name(path);
        // Never let the name from a server lead out of the folder.
        if last.is_empty() || last == "." || last == ".." || last.contains(['\\', '\0']) {
            return Some(Some("The name is not allowed".into()));
        }
        if self.windows_names && !windows_allows(last) {
            return Some(Some("Windows does not allow this name".into()));
        }
        let (path, last) = (path.to_lowercase(), last.to_lowercase());
        self.patterns
            .iter()
            .any(|pattern| {
                crate::badges::status::matches(
                    pattern,
                    if pattern.contains('/') { &path } else { &last },
                )
            })
            .then_some(None)
    }
}

fn windows_allows(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let numbered = |start: &str| {
        stem.strip_prefix(start)
            .is_some_and(|rest| matches!(rest.as_bytes(), [b'1'..=b'9']))
    };
    !(name.ends_with(['.', ' '])
        || name.contains(['<', '>', ':', '"', '|', '?', '*', '/'])
        || name.chars().any(|c| (c as u32) < 32)
        || name.encode_utf16().count() > 255
        || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || numbered("COM")
        || numbered("LPT"))
}

/// Shared with the threads of a sync: how far it is, and whether to stop.
#[derive(Debug, Default)]
pub struct Control {
    pub cancel: AtomicBool,
    pub files_done: AtomicU64,
    pub files: AtomicU64,
    pub bytes_done: AtomicU64,
    pub bytes: AtomicU64,
    pub current: Mutex<String>,
    /// Keys of what is still to be done.
    pub pending: Mutex<HashSet<String>>,
}

impl Control {
    pub fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Error::stopped())
        } else {
            Ok(())
        }
    }

    /// Waits, but not longer than until the user stops it.
    pub fn sleep(&self, time: std::time::Duration) -> Result<()> {
        let end = std::time::Instant::now() + time;
        while std::time::Instant::now() < end {
            self.check()?;
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        self.check()
    }
}

/// Counts what goes through, and ends it when the user stops the sync.
pub struct Metered<T> {
    inner: T,
    control: Arc<Control>,
    counted: u64,
    kept: bool,
}

impl<T> Metered<T> {
    /// The bytes no longer count when this is dropped before its end or
    /// before `keep`.
    pub fn new(inner: T, control: &Arc<Control>) -> Self {
        Self {
            inner,
            control: control.clone(),
            counted: 0,
            kept: false,
        }
    }
    pub fn keep(&mut self) {
        self.kept = true;
    }
    fn count(&mut self, bytes: usize) {
        self.counted += bytes as u64;
        self.control
            .bytes_done
            .fetch_add(bytes as u64, Ordering::Relaxed);
    }
    fn check(&self) -> std::io::Result<()> {
        self.control
            .check()
            .map_err(|_| std::io::ErrorKind::Interrupted.into())
    }
}

impl<T> Drop for Metered<T> {
    fn drop(&mut self) {
        if !self.kept {
            self.control
                .bytes_done
                .fetch_sub(self.counted, Ordering::Relaxed);
        }
    }
}

impl<T: std::io::Read> std::io::Read for Metered<T> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        // `Interrupted` would be tried again by the readers of the library.
        self.check().map_err(|_| std::io::Error::other("stopped"))?;
        let read = self.inner.read(buffer)?;
        self.count(read);
        if read == 0 {
            self.kept = true;
        }
        Ok(read)
    }
}

impl<T: std::io::Write> std::io::Write for Metered<T> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.check().map_err(|_| std::io::Error::other("stopped"))?;
        let written = self.inner.write(buffer)?;
        self.count(written);
        Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Size of an account, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Space {
    pub total: u64,
    pub free: u64,
    /// What the account allows, when there is more than that in it. Nothing
    /// can be added then.
    pub limit: Option<u64>,
}

impl Space {
    pub fn new(allowed: u64, used: u64, free: u64) -> Self {
        Self {
            total: allowed.max(used),
            free: free.min(allowed.saturating_sub(used)),
            limit: (used > allowed).then_some(allowed),
        }
    }
}

/// One place with files. Paths start at the synced folder in it.
pub trait Store: Send + Sync {
    /// Everything in the folder. An error means that nothing is known about
    /// it, never that it is empty.
    fn list(&self, rules: &Rules, control: &Arc<Control>) -> Result<Listing>;
    /// Names of the folders in a folder, to choose one.
    fn folders(&self, path: &str) -> Result<Vec<String>>;
    /// Creates the synced folder itself, with its parents.
    fn make_root(&self) -> Result<()>;
    /// The parent is there already.
    fn make_folder(&self, path: &str) -> Result<()>;
    fn get(&self, entry: &Entry, to: &Path, control: &Arc<Control>) -> Result<()>;
    /// `old` is what it replaces. When something else is there, it fails with
    /// `Kind::Changed` and leaves that alone.
    fn put(
        &self,
        path: &str,
        from: &Path,
        time: i64,
        old: Option<&Entry>,
        control: &Arc<Control>,
    ) -> Result<Mark>;
    /// A folder is deleted only when it is empty, as far as that is known.
    fn delete(&self, entry: &Entry) -> Result<()>;
    fn rename(&self, entry: &Entry, to: &str) -> Result<Mark>;
    /// What is directly in a folder.
    fn inside(&self, path: &str) -> Result<Vec<Entry>>;
    /// One file or folder as it is right now.
    fn single(&self, path: &str) -> Result<Entry>;
    /// Part of a file, shorter only at its end. When the place can tell that
    /// the file is another one by now, it fails with `Kind::Changed`.
    fn read(&self, entry: &Entry, start: u64, length: u64) -> Result<Vec<u8>>;
    /// As `read`, but gives each piece away as soon as it is there, until
    /// `take` wants no more. Fewer pieces than there should be are no error.
    fn stream(
        &self,
        entry: &Entry,
        start: u64,
        length: u64,
        take: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<()> {
        const PIECE: u64 = 4 * 1024 * 1024;
        for at in (start..start + length).step_by(PIECE as usize) {
            if !take(&self.read(entry, at, PIECE.min(start + length - at))?) {
                break;
            }
        }
        Ok(())
    }
    /// Whether an entry is known with what `put` returns, without an id.
    fn knows_by_mark(&self) -> bool {
        false
    }
    /// Moves a file or folder with all that is in it. Nothing is at `to`, and
    /// the folder for it is there.
    fn shift(&self, entry: &Entry, to: &str) -> Result<()>;
    /// `None` when the place has no limit or does not tell.
    fn space(&self) -> Result<Option<Space>> {
        Ok(None)
    }
    /// The file itself, where it can be opened without a download.
    fn file(&self, _path: &str) -> Option<PathBuf> {
        None
    }
    /// What a file is like right now, where that costs nothing.
    fn look(&self, _path: &str) -> Option<Result<Mark>> {
        None
    }
    /// Where a download should go, to be moved in place by `put`.
    fn scratch(&self) -> Option<PathBuf> {
        None
    }
    /// Takes away what a sync leaves behind.
    fn tidy(&self) {}
    fn unchanged(&self, before: &Mark, now: &Mark) -> bool {
        if before.tag.is_empty() || now.tag.is_empty() {
            before.alike(now)
        } else {
            before.tag == now.tag && before.size == now.size
        }
    }
    fn windows_names(&self) -> bool {
        false
    }
}

/// Visits folders with several threads; `visit` returns the ones found.
pub fn crawl<T: Send>(
    threads: usize,
    first: T,
    control: &Control,
    visit: impl Fn(T) -> Result<Vec<T>> + Sync,
) -> Result<()> {
    struct Work<T> {
        waiting: VecDeque<T>,
        active: usize,
        failed: Option<Error>,
    }
    let work = Mutex::new(Work {
        waiting: VecDeque::from([first]),
        active: 0,
        failed: None,
    });
    let more = Condvar::new();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut state = work.lock().unwrap();
                loop {
                    if state.failed.is_some() {
                        return;
                    }
                    let Some(next) = state.waiting.pop_front() else {
                        if state.active == 0 {
                            more.notify_all();
                            return;
                        }
                        state = more.wait(state).unwrap();
                        continue;
                    };
                    state.active += 1;
                    drop(state);
                    let found = control.check().and_then(|()| {
                        // A thread that dies would leave the others waiting.
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| visit(next)))
                            .unwrap_or_else(|_| Err(Error::other("Internal error while listing")))
                    });
                    state = work.lock().unwrap();
                    state.active -= 1;
                    match found {
                        Ok(found) => state.waiting.extend(found),
                        Err(error) => state.failed = Some(error),
                    }
                    more.notify_all();
                }
            });
        }
    });
    work.into_inner().unwrap().failed.map_or(Ok(()), Err)
}

/// Text that is not used by anything else.
pub fn unique() -> String {
    use ring::rand::SecureRandom;
    let mut bytes = [0u8; 8];
    let _ = ring::rand::SystemRandom::new().fill(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

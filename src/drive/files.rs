//! The files of an account as a drive shows them. Folders are listed when
//! somebody looks into them, files are read piece by piece as they are needed,
//! and what is written goes to a file on this PC first and to the account once
//! the program is done with it. What still has to go there survives the end of
//! the app.

use crate::sync::{
    Control, Entry, Error, Kind, Listing, Result, Rules, Space, Store, join, key, name, now,
    parent, unique,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// How long the content of a folder is taken for granted.
const FRESH: Duration = Duration::from_secs(30);
/// After a failure the account is left alone for this long.
const DOWN: Duration = Duration::from_secs(10);
const BLOCK: u64 = 1024 * 1024;
/// Blocks that are asked for at once. They arrive one after the other, so a
/// server that takes its time to answer does so only once for all of them.
const LARGEST: usize = 8;
/// Connections that load what is read next.
const LOADERS: usize = 8;
/// Who read this much in a row goes on with it, such as a video player.
const WATCHED: u64 = BLOCK;
/// Smaller files are read as a whole, and often one after the other.
const SMALL: u64 = 8 * BLOCK;
/// How many of those that come next in a folder are loaded ahead.
const NEXT: usize = 16;
/// How often a part is asked for before the program hears about it.
const TRIES: u32 = 4;
/// Bytes of files that are kept to be read again.
const KEPT: u64 = 4 * 1024 * 1024 * 1024;
const UPLOADS: usize = 6;
/// Programs often write a file several times in a row.
const SETTLE: Duration = Duration::from_millis(1500);
const SPACE_EVERY: Duration = Duration::from_secs(300);

/// Why something cannot be done, as a drive says it.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Missing,
    /// The folder it should be in is missing.
    NoFolder,
    Exists,
    NotEmpty,
    /// A folder is in the way, or something that must stay.
    Denied,
    EndOfFile,
    Full,
    Offline,
    Failed,
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        match error.kind {
            Kind::Missing => Refusal::Missing,
            Kind::Fatal if error.text.contains("full") => Refusal::Full,
            Kind::Fatal | Kind::Stopped => Refusal::Offline,
            _ => Refusal::Failed,
        }
    }
}

impl From<std::io::Error> for Refusal {
    fn from(error: std::io::Error) -> Self {
        Error::from(error).into()
    }
}

type Answer<T> = std::result::Result<T, Refusal>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// Seconds since 1970, zero when unknown.
    pub time: i64,
}

struct Folder {
    /// By `key` of the whole path.
    entries: HashMap<String, Entry>,
    since: Instant,
}

struct State {
    folders: HashMap<String, Folder>,
    /// Being listed right now, so that nobody asks twice.
    listing: HashSet<String>,
    /// Counts the changes made here, and the last one of each folder: a list
    /// from before a change must not hide it.
    round: u64,
    touched: HashMap<String, u64>,
    /// Files that are open, kept, or on their way.
    nodes: HashMap<String, Arc<Node>>,
    down: Option<(Instant, Error)>,
    space: Option<Space>,
    space_since: Option<Instant>,
    stop: bool,
}

struct Meta {
    path: String,
    /// What the account has. `None` for a new file.
    remote: Option<Entry>,
    size: u64,
    time: i64,
    /// Not in the account as it is here.
    dirty: bool,
    opens: u32,
    /// Open handles that changed it.
    writers: u32,
    /// Operations during which it must not be uploaded.
    held: u32,
    upload: Option<Arc<Control>>,
    due: Instant,
    tries: u32,
    trouble: String,
    gone: bool,
    /// Another version of the file makes what was read before useless.
    version: u64,
    used: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    Missing,
    /// Somebody is getting it.
    Coming,
    Here,
}

#[derive(Default)]
struct Data {
    file: Option<File>,
    blocks: Vec<Block>,
    whole: bool,
    version: u64,
}

struct Node {
    /// Itself.
    own: Weak<Node>,
    id: String,
    meta: Mutex<Meta>,
    // Taken before `meta` and the state, never after them. Nobody waits for
    // the network with it.
    data: Mutex<Data>,
    /// Told when blocks are no longer `Coming`.
    arrived: Condvar,
}

/// Blocks of a file that one thread gets. Those that did not arrive are
/// missing again when this is dropped.
struct Part {
    node: Arc<Node>,
    entry: Entry,
    size: u64,
    version: u64,
    blocks: std::ops::Range<usize>,
}

impl Part {
    /// From `first` on, as many as are missing in a row before `end`.
    fn claim(node: &Node, data: &mut Data, first: usize, end: usize) -> Answer<Self> {
        let (entry, size) = {
            let meta = node.meta.lock().unwrap();
            (meta.remote.clone(), meta.size)
        };
        let entry = entry.ok_or(Refusal::Failed)?;
        let count = data.blocks[first..end]
            .iter()
            .take_while(|block| **block == Block::Missing)
            .count();
        let blocks = first..first + count;
        data.blocks[blocks.clone()].fill(Block::Coming);
        Ok(Self {
            node: node.own.upgrade().ok_or(Refusal::Failed)?,
            entry,
            size,
            version: data.version,
            blocks,
        })
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let mut data = self.node.data();
        if data.version == self.version
            && let Some(blocks) = data.blocks.get_mut(self.blocks.clone())
        {
            for block in blocks.iter_mut().filter(|block| **block == Block::Coming) {
                *block = Block::Missing;
            }
        }
        drop(data);
        self.node.arrived.notify_all();
    }
}

/// Where a program reads a file from front to back.
struct Stream {
    /// Of the handle.
    id: u64,
    node: Arc<Node>,
    /// The block it is at, and how many to have from there on.
    at: usize,
    window: usize,
    /// Failures in a row, and until when to leave it alone after some.
    failures: u32,
    pause: Option<Instant>,
}

impl Stream {
    /// The next part to get, if there is one.
    fn next(&self) -> Option<Part> {
        let mut data = self.node.data();
        if data.whole || data.file.is_none() || data.version != self.node.meta().version {
            return None;
        }
        let end = self.at.saturating_add(self.window).min(data.blocks.len());
        let first = (self.at..end).find(|block| data.blocks[*block] == Block::Missing)?;
        // What is needed soon is spread over more connections.
        let most = if first - self.at < 16 { 4 } else { LARGEST };
        Part::claim(&self.node, &mut data, first, end.min(first + most)).ok()
    }
}

/// How a handle reads.
#[derive(Default)]
struct Reading {
    next: u64,
    /// Bytes in a row.
    run: u64,
    /// What `streams` knows.
    told: (usize, usize),
    /// All of a small file was read.
    whole: bool,
}
/// What is written down about a file that still has to be uploaded.
#[derive(Serialize, Deserialize)]
struct Waiting {
    path: String,
    time: i64,
    old: Option<Entry>,
}

/// An open file or folder.
pub struct Handle {
    path: Mutex<String>,
    node: Option<Arc<Node>>,
    wrote: AtomicBool,
    id: u64,
    reading: Mutex<Reading>,
    /// The content of a folder as this handle lists it.
    pub list: Mutex<Option<Arc<Vec<Info>>>>,
}

/// How the uploads are doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub waiting: usize,
    pub trouble: String,
    pub space: Option<Space>,
}

pub struct Files {
    store: Box<dyn Store>,
    folder: PathBuf,
    state: Mutex<State>,
    changed: Condvar,
    /// Files that are read from front to back. Never taken with another lock
    /// held; the last one is read right now.
    streams: Mutex<Vec<Stream>>,
    more: Condvar,
    ended: AtomicBool,
    /// Small files that are most likely read next.
    soon: Mutex<VecDeque<Arc<Node>>>,
    /// The folder of the small file that was read last, and when.
    last: Mutex<Option<(String, Instant)>>,
    /// One change to folders and names at a time.
    structure: Mutex<()>,
    /// Told when `progress` is another one.
    report: Box<dyn Fn() + Send + Sync>,
    settle: Duration,
}

/// Keeps a file from being uploaded while it lives.
struct Hold<'a> {
    files: &'a Files,
    node: Arc<Node>,
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        let _state = self.files.state();
        self.node.meta.lock().unwrap().held -= 1;
        self.files.changed.notify_all();
    }
}

/// `conflict_name("a/b.txt")` is something like `a/b (conflict 2026-01-31 120000).txt`.
fn conflict_name(path: &str) -> String {
    let last = name(path);
    let (stem, end) = match last.rfind('.') {
        Some(at) if at > 0 => last.split_at(at),
        _ => (last, ""),
    };
    let time = chrono::Local::now().format("%Y-%m-%d %H%M%S");
    join(parent(path), &format!("{stem} (conflict {time}){end}"))
}

/// Whether `path` is in `folder`, by their keys.
fn below(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn moved(path: &str, from: &str, to: &str) -> String {
    // Upper and lower case can differ, and then even the length.
    let depth = from.split('/').count();
    let rest = path.split('/').skip(depth).collect::<Vec<_>>().join("/");
    join(to, &rest)
}

fn sparse(file: &File) {
    use std::os::windows::io::AsRawHandle;
    const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;
    let mut done = 0;
    unsafe {
        windows_sys::Win32::System::IO::DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut done,
            std::ptr::null_mut(),
        )
    };
}

fn write_at(file: &File, mut data: &[u8], mut at: u64) -> std::io::Result<()> {
    while !data.is_empty() {
        let written = file.seek_write(data, at)?;
        data = &data[written..];
        at += written as u64;
    }
    Ok(())
}

impl Files {
    /// `folder` is for the files on this PC. It belongs to this account only.
    pub fn open(
        store: Box<dyn Store>,
        folder: &Path,
        report: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        std::fs::create_dir_all(folder)?;
        let mut nodes = HashMap::new();
        let found = std::fs::read_dir(folder)?.flatten().map(|file| file.path());
        for file in found.filter(|file| file.extension().is_some_and(|end| end == "dat")) {
            let note = file.with_extension("json");
            let waiting = std::fs::read(&note)
                .ok()
                .and_then(|data| serde_json::from_slice::<Waiting>(&data).ok());
            let Some(waiting) = waiting else {
                // Only read before, or not finished.
                let _ = std::fs::remove_file(&file);
                continue;
            };
            let size = std::fs::metadata(&file)?.len();
            let stem = file.file_stem().unwrap_or_default().to_string_lossy();
            let node = Node::new(waiting.path.clone(), waiting.old, stem.into_owned());
            {
                let mut meta = node.meta.lock().unwrap();
                (meta.size, meta.time, meta.dirty) = (size, waiting.time, true);
                node.data.lock().unwrap().whole = true;
            }
            nodes.insert(key(&waiting.path), node);
        }
        let files = Self {
            store,
            folder: folder.to_owned(),
            state: Mutex::new(State {
                folders: HashMap::new(),
                listing: HashSet::new(),
                round: 0,
                touched: HashMap::new(),
                nodes,
                down: None,
                space: None,
                space_since: None,
                stop: false,
            }),
            changed: Condvar::new(),
            streams: Mutex::default(),
            more: Condvar::new(),
            ended: AtomicBool::new(false),
            soon: Mutex::default(),
            last: Mutex::default(),
            structure: Mutex::new(()),
            report,
            settle: SETTLE,
        };
        // Fails when the account cannot be used at all.
        files.fetch("")?;
        files.measure();
        Ok(files)
    }

    #[cfg(test)]
    pub fn settling(mut self, time: Duration) -> Self {
        self.settle = time;
        self
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    // ----------------------------------------------------------- Folders

    /// Lists a folder, unless that was done a moment ago.
    fn fetch(&self, path: &str) -> Result<()> {
        let folder = key(path);
        let mut state = self.state();
        loop {
            let known = state.folders.get(&folder);
            if known.is_some_and(|known| known.since.elapsed() < FRESH) {
                return Ok(());
            }
            if let Some((since, error)) = &state.down
                && since.elapsed() < DOWN
            {
                return if known.is_some() {
                    Ok(())
                } else {
                    Err(error.clone())
                };
            }
            if state.listing.insert(folder.clone()) {
                break;
            }
            state = self.wait(state, Duration::from_secs(1));
        }
        let mut tries = 0;
        let result = loop {
            let round = state.round;
            drop(state);
            let found =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.store.inside(path)))
                    .unwrap_or_else(|_| Err(Error::other("Internal error while listing")));
            state = self.state();
            tries += 1;
            // Something changed here in the meantime: this can be old.
            if found.is_ok()
                && tries < 4
                && state.touched.get(&folder).is_some_and(|at| *at > round)
            {
                continue;
            }
            break found;
        };
        state.listing.remove(&folder);
        self.changed.notify_all();
        match result {
            Ok(found) => {
                state.down = None;
                let mut listing = Listing::default();
                let rules = Rules::new("", true);
                for entry in found {
                    listing.add(&rules, entry);
                }
                state.folders.insert(
                    folder,
                    Folder {
                        entries: listing.entries,
                        since: Instant::now(),
                    },
                );
                Ok(())
            }
            Err(error) => {
                if error.kind == Kind::Missing {
                    state.folders.remove(&folder);
                    return Err(error);
                }
                state.down = Some((Instant::now(), error.clone()));
                // Better what was there before than nothing.
                if state.folders.contains_key(&folder) {
                    Ok(())
                } else {
                    Err(error)
                }
            }
        }
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, time: Duration) -> MutexGuard<'a, State> {
        self.changed
            .wait_timeout(state, time)
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0
    }

    /// What is known about something, after a look at the account if needed.
    fn find(&self, path: &str) -> Answer<(Info, Option<Entry>)> {
        if path.is_empty() {
            let info = Info {
                path: String::new(),
                dir: true,
                size: 0,
                time: 0,
            };
            return Ok((info, None));
        }
        let here = key(path);
        let own = |state: &State| {
            let node = state.nodes.get(&here)?;
            let meta = node.meta.lock().unwrap();
            // An open one is as its handles see it.
            (meta.dirty || meta.opens > 0).then(|| (meta.info(), meta.remote.clone()))
        };
        if let Some(found) = own(&self.state()) {
            return Ok(found);
        }
        self.fetch(parent(path)).map_err(|error| {
            if error.kind == Kind::Missing {
                Refusal::NoFolder
            } else {
                error.into()
            }
        })?;
        let state = self.state();
        if let Some(found) = own(&state) {
            return Ok(found);
        }
        let entry = state
            .folders
            .get(&key(parent(path)))
            .and_then(|folder| folder.entries.get(&here))
            .ok_or(Refusal::Missing)?;
        Ok((info(entry), Some(entry.clone())))
    }

    pub fn look(&self, path: &str) -> Answer<Info> {
        self.find(path).map(|(info, _)| info)
    }

    /// Everything in a folder, sorted by name.
    pub fn list(&self, path: &str) -> Answer<Vec<Info>> {
        self.fetch(path)?;
        let state = self.state();
        let here = key(path);
        let mut found: HashMap<String, Info> = state
            .folders
            .get(&here)
            .ok_or(Refusal::Missing)?
            .entries
            .iter()
            .map(|(key, entry)| (key.clone(), info(entry)))
            .collect();
        for (key, node) in state.nodes.iter().filter(|(path, _)| parent(path) == here) {
            let meta = node.meta.lock().unwrap();
            if meta.dirty {
                found.insert(key.clone(), meta.info());
            }
        }
        let mut found: Vec<_> = found.into_iter().collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(found.into_iter().map(|(_, info)| info).collect())
    }

    /// Notes a change that was made in a folder.
    fn touch(state: &mut State, folder: &str) {
        state.round += 1;
        let round = state.round;
        state.touched.insert(key(folder), round);
    }

    fn remember(state: &mut State, entry: Entry) {
        let folder = parent(&entry.path).to_owned();
        Self::touch(state, &folder);
        if let Some(folder) = state.folders.get_mut(&key(&folder)) {
            folder.entries.insert(key(&entry.path), entry);
        }
    }

    fn forget(state: &mut State, path: &str) {
        let (folder, here) = (parent(path).to_owned(), key(path));
        Self::touch(state, &folder);
        if let Some(folder) = state.folders.get_mut(&key(&folder)) {
            folder.entries.remove(&here);
        }
        state
            .folders
            .retain(|path, _| *path != here && !below(path, &here));
    }

    /// The next look at a folder asks the account.
    fn doubt(&self, folder: &str) {
        let mut state = self.state();
        Self::touch(&mut state, folder);
        state.folders.remove(&key(folder));
    }

    // ------------------------------------------------------------- Files

    pub fn open_path(&self, path: &str) -> Answer<Handle> {
        let (info, entry) = self.find(path)?;
        if info.dir {
            return Ok(Handle::new(info.path, None));
        }
        let mut state = self.state();
        let node = state
            .nodes
            .entry(key(path))
            .or_insert_with(|| Node::new(info.path.clone(), None, unique()))
            .clone();
        let mut meta = node.meta.lock().unwrap();
        if !meta.dirty && meta.opens == 0 {
            let Some(entry) = entry else {
                return Err(Refusal::Missing);
            };
            self.renew(&mut meta, entry);
        }
        meta.opens += 1;
        meta.used = Instant::now();
        let path = meta.path.clone();
        drop(meta);
        Ok(Handle::new(path, Some(node)))
    }

    /// Takes over how a file is in the account.
    fn renew(&self, meta: &mut Meta, entry: Entry) {
        let same = meta.remote.as_ref().is_some_and(|old| {
            old.mark.size == entry.mark.size && self.store.unchanged(&old.mark, &entry.mark)
        });
        if !same {
            meta.version += 1;
        }
        meta.size = entry.mark.size;
        meta.time = entry.mark.time;
        meta.remote = Some(entry);
    }

    pub fn info(&self, handle: &Handle) -> Info {
        match &handle.node {
            Some(node) => node.meta.lock().unwrap().info(),
            None => Info {
                path: handle.path.lock().unwrap().clone(),
                dir: true,
                size: 0,
                time: 0,
            },
        }
    }

    pub fn close(&self, handle: Handle) {
        let Some(node) = handle.node else { return };
        self.streams().retain(|stream| stream.id != handle.id);
        let mut remove = None;
        {
            let _state = self.state();
            let mut meta = node.meta.lock().unwrap();
            meta.opens -= 1;
            meta.used = Instant::now();
            if handle.wrote.load(Ordering::Relaxed) {
                meta.writers -= 1;
                if meta.writers == 0 && meta.dirty && !meta.gone {
                    // From now on it is uploaded, whatever happens.
                    meta.due = Instant::now() + self.settle;
                    meta.tries = 0;
                    self.write_down(&node.id, &meta);
                }
            }
            if meta.gone && meta.opens == 0 {
                remove = Some(node.id.clone());
            }
            self.changed.notify_all();
        }
        if let Some(id) = remove {
            node.data.lock().unwrap().file = None;
            self.erase(&id);
        }
        (self.report)();
    }

    fn data_file(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.dat"))
    }

    fn write_down(&self, id: &str, meta: &Meta) {
        let waiting = Waiting {
            path: meta.path.clone(),
            time: meta.time,
            old: meta.remote.clone(),
        };
        let file = self.folder.join(format!("{id}.json"));
        let written = serde_json::to_vec(&waiting).is_ok_and(|data| {
            atomicwrites::AtomicFile::new(file, atomicwrites::AllowOverwrite)
                .write(|file| std::io::Write::write_all(file, &data))
                .is_ok()
        });
        if !written {
            crate::log::line("A waiting upload could not be written down");
        }
    }

    fn strike_out(&self, id: &str) {
        let _ = std::fs::remove_file(self.folder.join(format!("{id}.json")));
    }

    fn erase(&self, id: &str) {
        self.strike_out(id);
        let _ = std::fs::remove_file(self.data_file(id));
    }

    /// Opens the file on this PC, empty if what it had is of no use any more.
    fn prepare<'a>(&self, node: &Node, data: &'a mut Data) -> Answer<&'a File> {
        let (version, size) = {
            let meta = node.meta.lock().unwrap();
            (meta.version, meta.size)
        };
        if data.file.is_none() {
            let file = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(self.data_file(&node.id))?;
            sparse(&file);
            data.file = Some(file);
        }
        let file = data.file.as_ref().ok_or(Refusal::Failed)?;
        if data.version != version || (!data.whole && data.blocks.is_empty()) {
            file.set_len(0)?;
            file.set_len(size)?;
            data.whole = false;
            data.blocks = vec![Block::Missing; size.div_ceil(BLOCK) as usize];
            data.version = version;
        }
        Ok(file)
    }

    /// Gets what is missing between two places of a file. Others can use the
    /// file in the meantime, so everything about it can be different after.
    fn need<'a>(
        &self,
        node: &'a Node,
        mut data: MutexGuard<'a, Data>,
        from: u64,
        to: u64,
    ) -> Answer<MutexGuard<'a, Data>> {
        let mut tries = 0;
        loop {
            self.prepare(node, &mut data)?;
            if data.whole {
                return Ok(data);
            }
            let last = (to.div_ceil(BLOCK) as usize).min(data.blocks.len());
            let missing = (from / BLOCK) as usize..last;
            let Some(block) = missing
                .clone()
                .find(|block| data.blocks[*block] != Block::Here)
            else {
                return Ok(data);
            };
            if data.blocks[block] == Block::Coming {
                let waited = node.arrived.wait_timeout(data, Duration::from_secs(10));
                data = waited.unwrap_or_else(|error| error.into_inner()).0;
                continue;
            }
            let part = Part::claim(node, &mut data, block, last.min(block + LARGEST))?;
            drop(data);
            let loaded = self.load(&part, &|_| true);
            drop(part);
            if let Err(error) = loaded {
                tries += 1;
                // A line that broke off is no reason to disturb the program.
                if error.kind != Kind::Other || tries == TRIES {
                    crate::log::line(&format!("A file could not be read: {}", error.text));
                    // Not the file that was listed: look again next time.
                    let path = node.meta.lock().unwrap().path.clone();
                    self.doubt(parent(&path));
                    return Err(error.into());
                }
                std::thread::sleep(Duration::from_millis(400 * u64::from(tries)));
            }
            data = node.data();
        }
    }

    /// Gets a part, as long as the blocks are `wanted`. Each can be read as
    /// soon as it is there.
    fn load(&self, part: &Part, wanted: &dyn Fn(usize) -> bool) -> Result<()> {
        let start = part.blocks.start as u64 * BLOCK;
        let length = (part.blocks.end as u64 * BLOCK).min(part.size) - start;
        let mut bytes: Vec<u8> = Vec::with_capacity(BLOCK as usize);
        let (mut arrived, mut block) = (0, part.blocks.start);
        let mut done = Ok(true);
        self.store
            .stream(&part.entry, start, length, &mut |mut piece| {
                while !piece.is_empty() {
                    let (now, rest) = piece.split_at(piece.len().min(BLOCK as usize - bytes.len()));
                    bytes.extend_from_slice(now);
                    piece = rest;
                    arrived += now.len() as u64;
                    if bytes.len() as u64 == BLOCK || arrived == length {
                        done = self.keep(part, block, &bytes);
                        bytes.clear();
                        block += 1;
                        let more = matches!(done, Ok(true));
                        if !more || (block < part.blocks.end && !wanted(block)) {
                            done = done.clone().map(|_| false);
                            return false;
                        }
                    }
                }
                true
            })?;
        // It ended without anybody wanting it to.
        if done? && arrived != length {
            return Err(Error::other("The download was interrupted"));
        }
        Ok(())
    }

    /// Writes a block down. Returns whether the next one is of any use.
    fn keep(&self, part: &Part, block: usize, bytes: &[u8]) -> Result<bool> {
        let mut data = part.node.data();
        // Written to in the meantime, or another version by now.
        if data.whole || data.version != part.version {
            return Ok(false);
        }
        let Some(file) = &data.file else {
            return Ok(false);
        };
        write_at(file, bytes, block as u64 * BLOCK)?;
        data.blocks[block] = Block::Here;
        data.whole = data.blocks.iter().all(|block| *block == Block::Here);
        drop(data);
        part.node.arrived.notify_all();
        Ok(true)
    }

    /// Notes where a program reads, so that `ahead` can be there first.
    fn follow(&self, handle: &Handle, node: &Arc<Node>, start: u64, length: u64) {
        let (at, window) = {
            let mut reading = handle.reading.lock().unwrap();
            let next = reading.next;
            // Sound and picture can be a bit apart.
            if start + 4 * BLOCK >= next && start <= next + 4 * BLOCK {
                reading.run += length;
                reading.next = next.max(start + length);
            } else {
                // Who jumps in a film goes on from there.
                reading.run = if reading.run >= WATCHED {
                    WATCHED
                } else {
                    length
                };
                reading.next = start + length;
            }
            let window = match reading.run {
                run if run >= 32 * WATCHED => 128,
                run if run >= 4 * WATCHED => 64,
                run if run >= WATCHED => 16,
                run if run >= WATCHED / 4 => 8,
                // Most likely all of it is going to be read.
                _ if start == 0 && node.meta().size <= SMALL => 8,
                _ => 0,
            };
            let place = ((reading.next / BLOCK) as usize, window);
            if reading.told == place {
                return;
            }
            reading.told = place;
            place
        };
        let mut streams = self.streams();
        let old = streams.iter().position(|stream| stream.id == handle.id);
        let old = old.map(|index| streams.remove(index));
        if window > 0 {
            streams.push(Stream {
                id: handle.id,
                node: node.clone(),
                at,
                window,
                failures: old.as_ref().map_or(0, |old| old.failures),
                pause: old.and_then(|old| old.pause),
            });
            self.more.notify_all();
        }
    }

    fn streams(&self) -> MutexGuard<'_, Vec<Stream>> {
        self.streams
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Loads what is going to be read next, over several connections: many
    /// servers give each of them only a part of the speed.
    fn ahead(&self) {
        let mut streams = self.streams();
        loop {
            if self.ended.load(Ordering::Relaxed) {
                return;
            }
            // The one that read last goes first.
            let part = streams
                .iter()
                .rev()
                .filter(|stream| stream.pause.is_none_or(|end| end < Instant::now()))
                .find_map(|stream| Some((stream.id, stream.next()?)));
            let Some((id, part)) = part else {
                // Nobody waits for anything, so there is time for these.
                if let Some(part) = self.next_small() {
                    drop(streams);
                    // Whoever opens it tries again, and hears about it.
                    let _ = self.load(&part, &|_| !self.ended.load(Ordering::Relaxed));
                    drop(part);
                    streams = self.streams();
                    continue;
                }
                let waited = self.more.wait_timeout(streams, Duration::from_secs(2));
                streams = waited.unwrap_or_else(|error| error.into_inner()).0;
                continue;
            };
            drop(streams);
            // Not when the file was closed or is read somewhere else by now.
            let wanted = |block: usize| {
                !self.ended.load(Ordering::Relaxed)
                    && self.streams().iter().any(|stream| {
                        let end = stream.at.saturating_add(stream.window);
                        stream.id == id && (stream.at.saturating_sub(LARGEST)..end).contains(&block)
                    })
            };
            let loaded = self.load(&part, &wanted);
            drop(part);
            streams = self.streams();
            if let Some(stream) = streams.iter_mut().find(|stream| stream.id == id) {
                match loaded {
                    Ok(()) => stream.failures = 0,
                    // A line that broke off once is no reason to stop. Whoever
                    // needs the part tries again too, and hears about it.
                    Err(error) => {
                        stream.failures += 1;
                        if error.kind != Kind::Other || stream.failures >= TRIES {
                            stream.pause = Some(Instant::now() + Duration::from_secs(3));
                        }
                    }
                }
            }
        }
    }

    /// Notes that a small file was read as a whole. With the second one in a
    /// row, those that come next in the folder are loaded ahead.
    fn finished(&self, path: &str) {
        let (folder, here) = (key(parent(path)), key(path));
        {
            let mut last = self.last.lock().unwrap();
            let before = last.replace((folder.clone(), Instant::now()));
            if !before.is_some_and(|(before, since)| {
                before == folder && since.elapsed() < Duration::from_secs(15)
            }) {
                return;
            }
        }
        let mut state = self.state();
        let Some(known) = state.folders.get(&folder) else {
            return;
        };
        let mut next: Vec<(String, Entry)> = known
            .entries
            .iter()
            .filter(|(key, entry)| {
                **key > here && !entry.dir && (1..=SMALL).contains(&entry.mark.size)
            })
            .map(|(key, entry)| (key.clone(), entry.clone()))
            .collect();
        next.sort_by(|a, b| a.0.cmp(&b.0));
        next.truncate(NEXT);
        let mut nodes = VecDeque::new();
        for (key, entry) in next {
            let node = state
                .nodes
                .entry(key)
                .or_insert_with(|| Node::new(entry.path.clone(), None, unique()))
                .clone();
            {
                let mut meta = node.meta();
                if meta.dirty || meta.opens > 0 {
                    continue;
                }
                self.renew(&mut meta, entry);
                meta.used = Instant::now();
            }
            nodes.push_back(node);
        }
        drop(state);
        let _streams = self.streams();
        *self.soon.lock().unwrap() = nodes;
        self.more.notify_all();
    }

    /// What to load of the files that are read soon.
    fn next_small(&self) -> Option<Part> {
        loop {
            let node = self.soon.lock().unwrap().pop_front()?;
            let mut data = node.data();
            if node.meta().gone || self.prepare(&node, &mut data).is_err() || data.whole {
                continue;
            }
            let end = data.blocks.len();
            let Some(first) = data.blocks.iter().position(|one| *one == Block::Missing) else {
                continue;
            };
            if let Ok(part) = Part::claim(&node, &mut data, first, end) {
                return Some(part);
            }
        }
    }

    pub fn read(&self, handle: &Handle, start: u64, buffer: &mut [u8]) -> Answer<usize> {
        let node = handle.node.as_ref().ok_or(Refusal::Denied)?;
        let size = node.meta.lock().unwrap().size;
        if start >= size {
            return if buffer.is_empty() {
                Ok(0)
            } else {
                Err(Refusal::EndOfFile)
            };
        }
        let length = buffer.len().min((size - start) as usize);
        self.follow(handle, node, start, length as u64);
        let whole = {
            let mut reading = handle.reading.lock().unwrap();
            let whole = !reading.whole && size <= SMALL && reading.run >= size;
            reading.whole |= whole;
            whole
        };
        if whole {
            let path = node.meta().path.clone();
            self.finished(&path);
        }
        let data = self.need(node, node.data(), start, start + length as u64)?;
        let file = data.file.as_ref().ok_or(Refusal::Failed)?;
        let mut done = 0;
        while done < length {
            match file.seek_read(&mut buffer[done..length], start + done as u64)? {
                0 => break,
                read => done += read,
            }
        }
        Ok(done)
    }
    /// Ends an upload of the file and lets no new one begin.
    fn hold(&self, node: &Arc<Node>) -> Hold<'_> {
        let mut state = self.state();
        node.meta.lock().unwrap().held += 1;
        loop {
            let upload = node.meta.lock().unwrap().upload.clone();
            let Some(control) = upload else { break };
            control.cancel.store(true, Ordering::Relaxed);
            state = self.wait(state, Duration::from_secs(1));
        }
        drop(state);
        Hold {
            files: self,
            node: node.clone(),
        }
    }

    /// Prepares a file to be written to, with what it has or without.
    /// Others can use the file in the meantime, as with `need`.
    fn begin<'a>(
        &self,
        handle: &Handle,
        node: &'a Arc<Node>,
        mut data: MutexGuard<'a, Data>,
        keep: bool,
    ) -> Answer<MutexGuard<'a, Data>> {
        let _hold = self.hold(node);
        let dirty = node.meta().dirty;
        if !dirty && keep {
            drop(data);
            let size = node.meta.lock().unwrap().size;
            // All of it, so let the others help.
            self.streams().push(Stream {
                id: handle.id,
                node: node.clone(),
                at: 0,
                window: usize::MAX / 2,
                failures: 0,
                pause: None,
            });
            self.more.notify_all();
            let all = self.need(node, node.data(), 0, size).map(drop);
            self.streams().retain(|stream| stream.id != handle.id);
            all?;
            // Nothing is left to do, except if it changed right now.
            data = self.need(node, node.data(), 0, size)?;
        }
        // Another handle can have been faster.
        if !dirty && keep && !node.meta().dirty {
            // Parts of two versions must not end up in one file.
            let (path, remote) = {
                let meta = node.meta.lock().unwrap();
                (meta.path.clone(), meta.remote.clone())
            };
            let now = self.store.single(&path)?;
            if !remote.is_some_and(|old| self.store.unchanged(&old.mark, &now.mark)) {
                let mut meta = node.meta.lock().unwrap();
                meta.version += 1;
                meta.size = now.mark.size;
                meta.time = now.mark.time;
                meta.remote = Some(now);
                return Err(Refusal::Failed);
            }
        }
        self.prepare(node, &mut data)?;
        data.whole = true;
        let mut meta = node.meta.lock().unwrap();
        meta.dirty = true;
        if !handle.wrote.swap(true, Ordering::Relaxed) {
            meta.writers += 1;
        }
        drop(meta);
        // A half-written file must not be uploaded after a crash.
        self.strike_out(&node.id);
        Ok(data)
    }

    /// `start` is `None` to write at the end. With `inside` the file does not
    /// grow.
    pub fn write(
        &self,
        handle: &Handle,
        start: Option<u64>,
        inside: bool,
        bytes: &[u8],
    ) -> Answer<usize> {
        let node = handle.node.as_ref().ok_or(Refusal::Denied)?;
        let mut data = node.data();
        if !handle.wrote.load(Ordering::Relaxed) && !bytes.is_empty() {
            let size = node.meta().size;
            if inside && start.unwrap_or(size) >= size {
                return Ok(0);
            }
            data = self.begin(handle, node, data, true)?;
        }
        let size = node.meta().size;
        let start = start.unwrap_or(size);
        let bytes = if inside {
            &bytes[..bytes.len().min(size.saturating_sub(start) as usize)]
        } else {
            bytes
        };
        if bytes.is_empty() {
            return Ok(0);
        }
        write_at(data.file.as_ref().ok_or(Refusal::Failed)?, bytes, start)?;
        let mut meta = node.meta.lock().unwrap();
        meta.size = meta.size.max(start + bytes.len() as u64);
        meta.time = now();
        Ok(bytes.len())
    }

    pub fn set_size(&self, handle: &Handle, size: u64) -> Answer<()> {
        let node = handle.node.as_ref().ok_or(Refusal::Denied)?;
        let mut data = node.data.lock().unwrap_or_else(|error| error.into_inner());
        if node.meta.lock().unwrap().size == size && size > 0 {
            return Ok(());
        }
        if !handle.wrote.load(Ordering::Relaxed) {
            data = self.begin(handle, node, data, size > 0)?;
        }
        data.file.as_ref().ok_or(Refusal::Failed)?.set_len(size)?;
        let mut meta = node.meta.lock().unwrap();
        meta.size = size;
        meta.time = now();
        Ok(())
    }

    /// Only for files that are uploaded anyway: accounts take no other dates.
    pub fn set_time(&self, handle: &Handle, time: i64) {
        let Some(node) = &handle.node else { return };
        if !node.meta.lock().unwrap().dirty {
            return;
        }
        let _hold = self.hold(node);
        let mut meta = node.meta.lock().unwrap();
        if meta.dirty {
            meta.time = time;
            if meta.writers == 0 {
                self.write_down(&node.id, &meta);
            }
        }
    }

    // ------------------------------------------------- Names and folders

    pub fn create(&self, path: &str, dir: bool) -> Answer<Handle> {
        // Explorer would move deleted files there, and upload them again.
        // Without it, they go where the account keeps deleted files.
        let refused = ["$recycle.bin", "system volume information"];
        if refused.contains(&key(path).as_str()) {
            return Err(Refusal::Denied);
        }
        let _one = self.structure.lock().unwrap_or_else(|e| e.into_inner());
        match self.find(path) {
            Ok(_) => return Err(Refusal::Exists),
            Err(Refusal::Missing) => {}
            Err(refusal) => return Err(refusal),
        }
        if dir {
            self.store.make_folder(path)?;
            let made = self.store.single(path);
            match made {
                Ok(entry) => Self::remember(&mut self.state(), entry),
                Err(_) => self.doubt(parent(path)),
            }
            return Ok(Handle::new(path.to_owned(), None));
        }
        let node = Node::new(path.to_owned(), None, unique());
        {
            let mut data = node.data.lock().unwrap();
            data.whole = true;
            self.prepare(&node, &mut data)?;
            let mut meta = node.meta.lock().unwrap();
            (meta.dirty, meta.opens, meta.writers, meta.time) = (true, 1, 1, now());
        }
        let old = self.state().nodes.insert(key(path), node.clone());
        if let Some(old) = old {
            self.discard(&old);
        }
        let handle = Handle::new(path.to_owned(), Some(node));
        handle.wrote.store(true, Ordering::Relaxed);
        Ok(handle)
    }

    /// Lets go of a file that is not in the list any more.
    fn discard(&self, node: &Arc<Node>) {
        let unused = {
            let mut meta = node.meta.lock().unwrap();
            meta.gone = true;
            meta.dirty = false;
            meta.opens == 0
        };
        self.strike_out(&node.id);
        if unused {
            node.data
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .file = None;
            self.erase(&node.id);
        }
    }

    /// Whether something may be deleted.
    pub fn can_delete(&self, path: &str) -> Answer<()> {
        if path.is_empty() {
            return Err(Refusal::Denied);
        }
        if self.look(path)?.dir {
            // What others added would be deleted with it.
            self.doubt(path);
            if !self.list(path)?.is_empty() {
                return Err(Refusal::NotEmpty);
            }
        }
        Ok(())
    }

    pub fn delete(&self, path: &str) -> Answer<()> {
        let _one = self.structure.lock().unwrap_or_else(|e| e.into_inner());
        let node = self.state().nodes.get(&key(path)).cloned();
        let _hold = node.as_ref().map(|node| self.hold(node));
        let (_, entry) = self.find(path)?;
        if let Some(entry) = entry
            && let Err(error) = self.store.delete(&entry)
            && error.kind != Kind::Missing
        {
            crate::log::line(&format!("{path} could not be deleted: {}", error.text));
            self.doubt(parent(path));
            return Err(error.into());
        }
        let mut state = self.state();
        state.nodes.remove(&key(path));
        Self::forget(&mut state, path);
        // Old enough to be asked for again soon.
        state.space_since = None;
        drop(state);
        if let Some(node) = &node {
            self.discard(node);
        }
        (self.report)();
        Ok(())
    }

    pub fn rename(&self, handle: &Handle, to: &str, replace: bool) -> Answer<()> {
        let _one = self.structure.lock().unwrap_or_else(|e| e.into_inner());
        let from = self.info(handle).path;
        if from.is_empty() || to.is_empty() || below(&key(to), &key(&from)) {
            return Err(Refusal::Denied);
        }
        if from == to {
            return Ok(());
        }
        let same = key(&from) == key(to);
        let target = if same {
            None
        } else {
            match self.find(to) {
                Ok((found, _)) if !replace => {
                    let _ = found;
                    return Err(Refusal::Exists);
                }
                Ok((found, _)) if found.dir || handle.node.is_none() => {
                    return Err(Refusal::Denied);
                }
                Ok((_, entry)) => Some(entry),
                Err(Refusal::Missing) => None,
                Err(refusal) => return Err(refusal),
            }
        };
        let affected: Vec<Arc<Node>> = {
            let (state, here, there) = (self.state(), key(&from), key(to));
            let nodes = state.nodes.iter();
            nodes
                .filter(|(path, _)| **path == here || **path == there || below(path, &here))
                .map(|(_, node)| node.clone())
                .collect()
        };
        let _holds: Vec<_> = affected.iter().map(|node| self.hold(node)).collect();
        // Again, since an upload may have ended by now.
        let (_, entry) = self.find(&from)?;
        let mut inherited = None;
        if let Some(target) = target {
            let target = self.find(to).map_or(target, |(_, entry)| entry);
            match (&entry, target) {
                // Something new takes the place: the upload replaces it.
                (None, there) => inherited = there,
                (Some(_), Some(there)) => self.store.delete(&there)?,
                (Some(_), None) => {}
            }
        }
        let mut now_there = None;
        if let Some(entry) = &entry {
            if let Err(error) = self.store.shift(entry, to) {
                crate::log::line(&format!("{from} could not be renamed: {}", error.text));
                self.doubt(parent(&from));
                self.doubt(parent(to));
                return Err(error.into());
            }
            now_there = Some(self.store.single(to).unwrap_or_else(|_| Entry {
                path: to.to_owned(),
                ..entry.clone()
            }));
        }
        let mut state = self.state();
        let replaced = if same {
            None
        } else {
            state.nodes.remove(&key(to))
        };
        let here = key(&from);
        let paths: Vec<String> = state
            .nodes
            .keys()
            .filter(|path| **path == here || below(path, &here))
            .cloned()
            .collect();
        for path in paths {
            let Some(node) = state.nodes.remove(&path) else {
                continue;
            };
            let mut meta = node.meta.lock().unwrap();
            meta.path = moved(&meta.path, &from, to);
            if path == here {
                meta.remote = now_there.clone().or(inherited.take());
            } else if let Some(remote) = &mut meta.remote {
                remote.path = moved(&remote.path, &from, to);
            }
            if meta.dirty && meta.writers == 0 {
                self.write_down(&node.id, &meta);
            }
            let path = key(&meta.path);
            drop(meta);
            state.nodes.insert(path, node);
        }
        Self::forget(&mut state, &from);
        Self::forget(&mut state, to);
        if let Some(entry) = now_there {
            Self::remember(&mut state, entry);
        }
        drop(state);
        *handle.path.lock().unwrap() = to.to_owned();
        if let Some(node) = replaced {
            self.discard(&node);
        }
        Ok(())
    }

    // ----------------------------------------------------------- Uploads

    /// Uploads what is waiting until `stop`. For a thread of its own.
    pub fn upload(&self) {
        loop {
            let mut state = self.state();
            let (node, control) = loop {
                if state.stop {
                    return;
                }
                let time = Instant::now();
                let mut pause = Duration::from_secs(60);
                let mut next = None;
                for node in state.nodes.values() {
                    let mut meta = node.meta.lock().unwrap();
                    if !meta.dirty
                        || meta.writers > 0
                        || meta.held > 0
                        || meta.gone
                        || meta.upload.is_some()
                    {
                        continue;
                    }
                    if meta.due > time {
                        pause = pause.min(meta.due - time);
                        continue;
                    }
                    let control: Arc<Control> = Arc::default();
                    meta.upload = Some(control.clone());
                    next = Some((node.clone(), control));
                    break;
                }
                match next {
                    Some(next) => break next,
                    None => state = self.wait(state, pause.max(Duration::from_millis(10))),
                }
            };
            drop(state);
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.send(&node, &control)
            }));
            if done.is_err() {
                self.postpone(&node, &Error::other("Internal error during the upload"));
            }
            (self.report)();
        }
    }

    fn send(&self, node: &Arc<Node>, control: &Arc<Control>) {
        let (path, remote, time, size) = {
            let meta = node.meta.lock().unwrap();
            (meta.path.clone(), meta.remote.clone(), meta.time, meta.size)
        };
        let file = self.data_file(&node.id);
        let mut guessed = false;
        let sent = self
            .store
            .put(&path, &file, time, remote.as_ref(), control)
            .map(|mark| {
                if self.store.knows_by_mark() {
                    return Entry {
                        path: path.clone(),
                        dir: false,
                        mark,
                        id: String::new(),
                    };
                }
                self.store.single(&path).unwrap_or_else(|_| {
                    guessed = true;
                    Entry {
                        path: path.clone(),
                        dir: false,
                        mark,
                        id: remote
                            .as_ref()
                            .map(|old| old.id.clone())
                            .unwrap_or_default(),
                    }
                })
            });
        match sent {
            Ok(entry) => {
                self.arrived(node, entry);
                if guessed {
                    // Its id is not known: the next look at the folder tells.
                    self.doubt(parent(&path));
                }
            }
            Err(error) if error.kind == Kind::Changed => match self.store.single(&path) {
                // It got there, only the answer did not.
                Ok(there)
                    if !there.dir
                        && there.mark.size == size
                        && (there.mark.time - time).abs() <= 2 =>
                {
                    self.arrived(node, there);
                }
                Ok(_) => self.keep_both(node, &path),
                Err(error) if error.kind == Kind::Missing => {
                    // Deleted by somebody else. A change is worth more.
                    let _state = self.state();
                    let mut meta = node.meta.lock().unwrap();
                    meta.remote = None;
                    meta.upload = None;
                    meta.due = Instant::now();
                    self.write_down(&node.id, &meta);
                    self.changed.notify_all();
                }
                Err(error) => self.postpone(node, &error),
            },
            Err(error) if error.kind == Kind::Missing => {
                // The folder was deleted by somebody else.
                let mut above = String::new();
                for part in parent(&path).split('/').filter(|part| !part.is_empty()) {
                    above = join(&above, part);
                    let _ = self.store.make_folder(&above);
                }
                self.doubt(parent(&path));
                self.postpone(node, &error);
            }
            Err(error) => self.postpone(node, &error),
        }
    }

    fn arrived(&self, node: &Arc<Node>, entry: Entry) {
        let mut state = self.state();
        {
            let mut meta = node.meta.lock().unwrap();
            meta.upload = None;
            meta.dirty = false;
            meta.tries = 0;
            meta.trouble.clear();
            meta.time = entry.mark.time;
            // SharePoint writes its own properties into Office files.
            if meta.size != entry.mark.size {
                meta.size = entry.mark.size;
                meta.version += 1;
            }
            meta.remote = Some(entry.clone());
        }
        self.strike_out(&node.id);
        Self::remember(&mut state, entry);
        if state
            .space_since
            .is_some_and(|since| since.elapsed() > Duration::from_secs(20))
        {
            state.space_since = None;
        }
        self.changed.notify_all();
    }

    /// Somebody else changed the file as well: this one gets another name.
    fn keep_both(&self, node: &Arc<Node>, path: &str) {
        let new = conflict_name(path);
        crate::log::line(&format!("{path} was changed elsewhere too: kept as {new}"));
        let mut state = self.state();
        let mut meta = node.meta.lock().unwrap();
        meta.path = new.clone();
        meta.remote = None;
        meta.upload = None;
        meta.due = Instant::now();
        self.write_down(&node.id, &meta);
        drop(meta);
        state.nodes.remove(&key(path));
        state.nodes.insert(key(&new), node.clone());
        let folder = parent(path).to_owned();
        Self::touch(&mut state, &folder);
        state.folders.remove(&key(&folder));
        self.changed.notify_all();
    }

    fn postpone(&self, node: &Arc<Node>, error: &Error) {
        let _state = self.state();
        let mut meta = node.meta.lock().unwrap();
        meta.upload = None;
        if error.kind == Kind::Stopped {
            meta.due = Instant::now() + self.settle;
        } else {
            meta.tries += 1;
            let pause = 5 * (1 << meta.tries.min(6));
            meta.due = Instant::now() + Duration::from_secs(pause).min(self.settle * 200);
            if meta.trouble != error.text {
                crate::log::line(&format!(
                    "{} could not be uploaded: {}",
                    meta.path, error.text
                ));
            }
            meta.trouble.clone_from(&error.text);
        }
        self.changed.notify_all();
    }

    pub fn progress(&self) -> Progress {
        let state = self.state();
        let mut progress = Progress {
            space: self.room(&state),
            ..Progress::default()
        };
        for node in state.nodes.values() {
            let meta = node.meta.lock().unwrap();
            if meta.dirty {
                progress.waiting += 1;
                if progress.trouble.is_empty() {
                    progress.trouble.clone_from(&meta.trouble);
                }
            }
        }
        progress
    }

    /// Files that are not in the account yet, and whether that failed so far.
    pub fn waiting(&self) -> Vec<(String, bool)> {
        let state = self.state();
        let nodes = state.nodes.values();
        nodes
            .filter_map(|node| {
                let meta = node.meta();
                (meta.dirty && !meta.gone).then(|| (meta.path.clone(), !meta.trouble.is_empty()))
            })
            .collect()
    }

    /// Whether a program is writing to a file.
    pub fn busy(&self) -> bool {
        let state = self.state();
        let mut nodes = state.nodes.values();
        nodes.any(|node| node.meta.lock().unwrap().writers > 0)
    }

    // ------------------------------------------------------------- Space

    fn room(&self, state: &State) -> Option<Space> {
        let mut space = state.space?;
        // What is on its way takes its place already.
        let waiting: u64 = state
            .nodes
            .values()
            .map(|node| {
                let meta = node.meta.lock().unwrap();
                let there = meta.remote.as_ref().map_or(0, |entry| entry.mark.size);
                if meta.dirty {
                    meta.size.saturating_sub(there)
                } else {
                    0
                }
            })
            .sum();
        space.free = space.free.saturating_sub(waiting);
        Some(space)
    }

    /// Total and free bytes, if the account tells them.
    pub fn space(&self) -> Option<Space> {
        self.room(&self.state())
    }

    fn measure(&self) {
        let found = self.store.space();
        let mut state = self.state();
        state.space_since = Some(Instant::now());
        if let Ok(space) = found {
            state.space = space;
        }
    }

    /// Asks for the space now and then and frees what is not needed on this
    /// PC, until `stop`. For a thread of its own.
    pub fn tend(&self) {
        loop {
            let mut state = self.state();
            if !state.stop {
                state = self.wait(state, Duration::from_secs(5));
            }
            if state.stop {
                return;
            }
            let old = state
                .space_since
                .is_none_or(|since| since.elapsed() > SPACE_EVERY);
            drop(state);
            if old {
                self.measure();
                (self.report)();
            }
            self.make_room(KEPT);
        }
    }

    fn make_room(&self, limit: u64) {
        let mut kept: Vec<(Instant, u64, Arc<Node>)> = Vec::new();
        let state = self.state();
        for node in state.nodes.values() {
            let meta = node.meta.lock().unwrap();
            if !meta.dirty && meta.opens == 0 {
                kept.push((meta.used, meta.size, node.clone()));
            }
        }
        drop(state);
        kept.sort_by_key(|(used, ..)| std::cmp::Reverse(*used));
        let mut total = 0;
        for (_, size, node) in kept {
            total += size;
            if total <= limit {
                continue;
            }
            let mut state = self.state();
            let path = {
                let meta = node.meta.lock().unwrap();
                if meta.dirty || meta.opens > 0 || meta.held > 0 {
                    continue;
                }
                key(&meta.path)
            };
            if state
                .nodes
                .get(&path)
                .is_some_and(|other| Arc::ptr_eq(other, &node))
            {
                state.nodes.remove(&path);
                drop(state);
                self.discard(&node);
            }
        }
    }

    /// Ends the threads. What was not uploaded waits for the next time.
    pub fn stop(&self) {
        {
            // Under the lock, so that nobody starts to wait after it.
            let _streams = self.streams();
            self.ended.store(true, Ordering::Relaxed);
            self.more.notify_all();
        }
        let mut state = self.state();
        state.stop = true;
        for node in state.nodes.values() {
            if let Some(control) = &node.meta.lock().unwrap().upload {
                control.cancel.store(true, Ordering::Relaxed);
            }
        }
        self.changed.notify_all();
    }

    /// Deletes what was only read, after all threads have ended.
    pub fn clear(&self) {
        let nodes: Vec<_> = self.state().nodes.values().cloned().collect();
        for node in nodes {
            if !node.meta.lock().unwrap().dirty {
                node.data
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .file = None;
                self.erase(&node.id);
            }
        }
    }

    pub fn threads(self: &Arc<Self>) -> Vec<std::thread::JoinHandle<()>> {
        let mut all = Vec::new();
        for _ in 0..UPLOADS {
            let files = self.clone();
            all.push(std::thread::spawn(move || files.upload()));
        }
        for _ in 0..LOADERS {
            let files = self.clone();
            all.push(std::thread::spawn(move || files.ahead()));
        }
        let files = self.clone();
        all.push(std::thread::spawn(move || files.tend()));
        all
    }
}

fn info(entry: &Entry) -> Info {
    Info {
        path: entry.path.clone(),
        dir: entry.dir,
        size: entry.mark.size,
        time: entry.mark.time,
    }
}

impl Meta {
    fn info(&self) -> Info {
        Info {
            path: self.path.clone(),
            dir: false,
            size: self.size,
            time: self.time,
        }
    }
}

impl Node {
    fn data(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn meta(&self) -> MutexGuard<'_, Meta> {
        self.meta.lock().unwrap()
    }

    fn new(path: String, remote: Option<Entry>, id: String) -> Arc<Self> {
        let time = Instant::now();
        Arc::new_cyclic(|own| Self {
            own: own.clone(),
            id,
            meta: Mutex::new(Meta {
                path,
                remote,
                size: 0,
                time: 0,
                dirty: false,
                opens: 0,
                writers: 0,
                held: 0,
                upload: None,
                due: time,
                tries: 0,
                trouble: String::new(),
                gone: false,
                version: 0,
                used: time,
            }),
            data: Mutex::default(),
            arrived: Condvar::new(),
        })
    }
}

impl Handle {
    fn new(path: String, node: Option<Arc<Node>>) -> Self {
        static LAST: AtomicU64 = AtomicU64::new(1);
        Self {
            path: Mutex::new(path),
            node,
            wrote: AtomicBool::new(false),
            id: LAST.fetch_add(1, Ordering::Relaxed),
            reading: Mutex::default(),
            list: Mutex::new(None),
        }
    }
}

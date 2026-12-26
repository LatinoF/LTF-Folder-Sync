//! Badges on the synced folders and their files in Explorer. A thread of its
//! own keeps what Explorer reads up to date, see `status` and `dll`.

pub mod install;
// The reading half is for the library.
#[cfg_attr(not(test), allow(dead_code))]
pub mod status;

use crate::settings;
use crate::sync::baseline::Baseline;
use crate::sync::{key, parent};
use status::{Badge, FOLDER, Known, Root, hash, normal};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, SystemTime};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE,
    UnmapViewOfFile,
};

/// With more changes than this, Explorer looks at everything anew.
const MANY: usize = 2000;
/// Explorer compares with each of the uploads.
const MOST: usize = 5000;

/// How a sync is doing.
#[derive(Clone, Debug, PartialEq)]
pub struct Sync {
    pub id: String,
    /// The file with what was synced, and the places it has to be about.
    pub state: PathBuf,
    pub places: String,
    /// The folders that Explorer can show.
    pub left: Option<PathBuf>,
    pub right: Option<PathBuf>,
    /// Files that are only on the right side stay as they are.
    pub extras: bool,
    pub badge: Badge,
    pub exclude: String,
    pub failed: Vec<String>,
    pub pending: Vec<String>,
}

/// Files on drives that are not in their account yet.
pub type Uploads = Vec<(PathBuf, Badge)>;

enum Order {
    Show(Vec<Sync>, Uploads),
    End,
}

/// The thread, as long as the badges are switched on.
#[derive(Default)]
pub struct Badges {
    orders: Option<mpsc::Sender<Order>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Badges {
    pub fn show(&mut self, now: impl FnOnce() -> (Vec<Sync>, Uploads)) {
        if !install::is_on() {
            self.end();
            return;
        }
        let orders = self.orders.get_or_insert_with(|| {
            let (orders, received) = mpsc::channel();
            self.thread = Some(std::thread::spawn(move || work(&received)));
            orders
        });
        let (syncs, uploads) = now();
        let _ = orders.send(Order::Show(syncs, uploads));
    }

    /// Nobody knows how the files are after this, so nothing is shown.
    pub fn end(&mut self) {
        if let Some(orders) = self.orders.take() {
            let _ = orders.send(Order::End);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn work(orders: &mpsc::Receiver<Order>) {
    let mut publisher = Publisher::new(name());
    while let Ok(mut order) = orders.recv() {
        // Only the latest one counts.
        while let Ok(newer) = orders.try_recv() {
            order = newer;
        }
        match order {
            Order::Show(syncs, uploads) => {
                let changed = publisher.show(&syncs, uploads);
                tell(&changed);
            }
            Order::End => break,
        }
    }
    let shown = publisher.header.is_some();
    drop(publisher);
    if shown {
        tell(&Changed::Everything);
    }
}

/// Copies for tests have a name of their own.
fn name() -> String {
    if settings::is_separate() {
        format!("{} test {}", status::SHARED, std::process::id())
    } else {
        status::SHARED.to_owned()
    }
}

/// What Explorer has to look at again.
#[derive(Debug, PartialEq)]
enum Changed {
    Everything,
    Paths(Vec<PathBuf>),
}

fn tell(changed: &Changed) {
    use windows_sys::Win32::UI::Shell::{
        SHCNE_ASSOCCHANGED, SHCNE_UPDATEITEM, SHCNF_FLUSHNOWAIT, SHCNF_IDLIST, SHCNF_PATHW,
        SHChangeNotify,
    };
    if settings::is_separate() {
        return;
    }
    match changed {
        Changed::Everything => unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST | SHCNF_FLUSHNOWAIT,
                std::ptr::null(),
                std::ptr::null(),
            )
        },
        Changed::Paths(paths) => {
            for path in paths {
                let path = wide(path);
                unsafe {
                    SHChangeNotify(
                        SHCNE_UPDATEITEM as i32,
                        SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
                        path.as_ptr().cast(),
                        std::ptr::null(),
                    )
                };
            }
        }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Shared memory, gone when this is dropped.
struct Shared {
    map: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

impl Shared {
    fn new(name: &str, size: usize) -> Option<Self> {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        unsafe {
            let map = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                std::ptr::null(),
                PAGE_READWRITE,
                (size as u64 >> 32) as u32,
                size as u32,
                name.as_ptr(),
            );
            if map.is_null() {
                return None;
            }
            let view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, size);
            if view.Value.is_null() {
                CloseHandle(map);
                return None;
            }
            Some(Self { map, view })
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.map);
        }
    }
}

/// What was synced, on one side of a sync.
type Side = Vec<Known>;

struct Table {
    /// When the file was written, and what it is about.
    made: Option<SystemTime>,
    places: String,
    left: Side,
    right: Side,
}

struct Publisher {
    name: String,
    /// Has the number of the round, which is in the name of the data.
    header: Option<Shared>,
    /// This round and the one before, which may be in the middle of being read.
    data: Vec<Shared>,
    round: u64,
    /// Of what is there now.
    content: u64,
    tables: HashMap<String, Table>,
    before: Vec<Sync>,
    uploads: Uploads,
}

impl Publisher {
    fn new(name: String) -> Self {
        // Never one that was there before, also after a crash.
        let round = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(1, |time| time.as_nanos() as u64);
        Self {
            name,
            header: None,
            data: Vec::new(),
            round,
            content: 0,
            tables: HashMap::new(),
            before: Vec::new(),
            uploads: Vec::new(),
        }
    }

    fn show(&mut self, syncs: &[Sync], mut uploads: Uploads) -> Changed {
        uploads.truncate(MOST);
        let old: HashSet<_> = self.uploads.iter().collect();
        let new: HashSet<_> = uploads.iter().collect();
        let mut changed: Vec<PathBuf> = old
            .symmetric_difference(&new)
            .map(|(path, _)| path.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        self.tables
            .retain(|id, _| syncs.iter().any(|sync| sync.id == *id));
        for sync in syncs {
            let mut keys: HashSet<String> = self.renew(sync).into_iter().collect();
            let before = self.before.iter().find(|old| old.id == sync.id);
            for (old, new) in [
                (before.map(|old| &old.failed), &sync.failed),
                (before.map(|old| &old.pending), &sync.pending),
            ] {
                let old = above(old.map_or(&[], Vec::as_slice));
                let new = above(new);
                keys.extend(old.symmetric_difference(&new).cloned());
            }
            if before.is_none_or(|old| old.badge != sync.badge) {
                keys.insert(String::new());
            }
            for folder in [&sync.left, &sync.right].into_iter().flatten() {
                changed.extend(keys.iter().map(|key| {
                    if key.is_empty() {
                        folder.clone()
                    } else {
                        folder.join(key.replace('/', "\\"))
                    }
                }));
            }
        }
        // Then it is about files that nobody has in a list.
        let shape = |syncs: &[Sync]| -> Vec<_> {
            let one = |sync: &Sync| {
                let places = (sync.left.clone(), sync.right.clone());
                let off = sync.badge == Badge::Off;
                (sync.id.clone(), places, off, sync.exclude.clone())
            };
            syncs.iter().map(one).collect()
        };
        let everything = self.header.is_none() || shape(&self.before) != shape(syncs);
        self.before = syncs.to_vec();
        let letters = letters();
        let roots: Vec<Root> = syncs
            .iter()
            .flat_map(|sync| {
                let table = &self.tables[&sync.id];
                [
                    root(sync, sync.left.as_deref(), &table.left, false, &letters),
                    root(
                        sync,
                        sync.right.as_deref(),
                        &table.right,
                        sync.extras,
                        &letters,
                    ),
                ]
            })
            .flatten()
            .chain(uploads.iter().filter_map(upload))
            .collect();
        self.uploads = uploads;
        self.publish(&status::write(&roots));
        if everything || changed.len() > MANY {
            Changed::Everything
        } else {
            Changed::Paths(changed)
        }
    }

    /// Reads what was synced, if that is new. Returns what changed in it.
    fn renew(&mut self, sync: &Sync) -> Vec<String> {
        let made = std::fs::metadata(&sync.state)
            .and_then(|data| data.modified())
            .ok();
        if self
            .tables
            .get(&sync.id)
            .is_some_and(|table| table.made == made && table.places == sync.places)
        {
            return Vec::new();
        }
        let base = std::fs::read(&sync.state)
            .ok()
            .and_then(|data| serde_json::from_slice::<Baseline>(&data).ok())
            .filter(|base| base.places == sync.places)
            .unwrap_or_default();
        let side = |right: bool| {
            let mut side: Side = base
                .files
                .iter()
                .map(|(key, pair)| {
                    let mark = if right { &pair.right } else { &pair.left };
                    Known {
                        hash: hash(key.as_bytes()),
                        size: if pair.dir { FOLDER } else { mark.size },
                        time: mark.time,
                    }
                })
                .collect();
            side.sort_unstable_by_key(|known| known.hash);
            side
        };
        let table = Table {
            made,
            places: sync.places.clone(),
            left: side(false),
            right: side(true),
        };
        let find = |side: &Side, hash: u64| {
            side.binary_search_by_key(&hash, |known| known.hash)
                .ok()
                .map(|at| side[at])
        };
        let old = self.tables.insert(sync.id.clone(), table);
        let new = &self.tables[&sync.id];
        base.files
            .into_keys()
            .filter(|key| {
                let hash = hash(key.as_bytes());
                old.as_ref().is_none_or(|old| {
                    find(&old.left, hash) != find(&new.left, hash)
                        || find(&old.right, hash) != find(&new.right, hash)
                })
            })
            .collect()
    }

    fn publish(&mut self, data: &[u8]) {
        let content = hash(data);
        if self.header.is_some() && self.content == content {
            return;
        }
        self.round += 1;
        let Some(shared) = Shared::new(&format!("{} {}", self.name, self.round), data.len()) else {
            return;
        };
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), shared.view.Value.cast(), data.len())
        };
        if self.header.is_none() {
            self.header = Shared::new(&self.name, 8);
        }
        let Some(header) = &self.header else {
            return;
        };
        // Views start at a whole page.
        unsafe { AtomicU64::from_ptr(header.view.Value.cast()) }
            .store(self.round, Ordering::Release);
        self.content = content;
        self.data.push(shared);
        if self.data.len() > 2 {
            self.data.remove(0);
        }
    }
}

/// These files, and the folders they are in.
fn above(paths: &[String]) -> HashSet<String> {
    let mut all = HashSet::new();
    for path in paths {
        let mut path = key(path);
        while !path.is_empty() {
            let next = parent(&path).to_owned();
            if !all.insert(path) {
                break;
            }
            path = next;
        }
    }
    all
}

fn hashes(paths: &[String]) -> Vec<u64> {
    let mut all: Vec<u64> = above(paths)
        .iter()
        .map(|path| hash(path.as_bytes()))
        .collect();
    all.sort_unstable();
    all
}

fn root(
    sync: &Sync,
    folder: Option<&Path>,
    known: &Side,
    extras: bool,
    letters: &[(String, String)],
) -> Option<Root> {
    let path = normal(folder?.to_str()?);
    if path.is_empty() {
        return None;
    }
    // The same share can be a drive, or the other way round.
    let mut paths = vec![path.clone()];
    for (letter, share) in letters {
        for (from, to) in [(letter, share), (share, letter)] {
            if let Some(rest) = path.strip_prefix(from.as_str())
                && (rest.is_empty() || rest.starts_with('/'))
            {
                paths.push(format!("{to}{rest}"));
            }
        }
    }
    let far = path.starts_with("//") || letters.iter().any(|(letter, _)| path.starts_with(letter));
    Some(Root {
        near: !far && !is_remote(&path),
        paths,
        badge: sync.badge,
        extras,
        exclude: patterns(&sync.exclude),
        known: known.clone(),
        failed: hashes(&sync.failed),
        pending: hashes(&sync.pending),
    })
}

/// A file alone, without anything else on its drive.
fn upload((path, badge): &(PathBuf, Badge)) -> Option<Root> {
    Some(Root {
        paths: vec![normal(path.to_str()?)],
        badge: *badge,
        near: false,
        extras: true,
        exclude: Vec::new(),
        known: Vec::new(),
        failed: Vec::new(),
        pending: Vec::new(),
    })
}

fn patterns(text: &str) -> Vec<String> {
    crate::sync::Rules::new(text, false).patterns().to_vec()
}

fn is_remote(path: &str) -> bool {
    const DRIVE_REMOTE: u32 = 4;
    let Some(drive) = path.get(..2).filter(|start| start.ends_with(':')) else {
        return true;
    };
    let drive = wide(Path::new(&format!("{drive}\\")));
    unsafe { GetDriveTypeW(drive.as_ptr()) == DRIVE_REMOTE }
}

/// Network drives with the share they show, both as normal paths.
fn letters() -> Vec<(String, String)> {
    use windows_sys::Win32::NetworkManagement::WNet::WNetGetConnectionW;
    let mut all = Vec::new();
    for letter in 'a'..='z' {
        let drive = format!("{letter}:");
        let mut name = [0u16; 1024];
        let mut size = name.len() as u32;
        let local = wide(Path::new(&drive));
        if unsafe { WNetGetConnectionW(local.as_ptr(), name.as_mut_ptr(), &mut size) } == 0 {
            let end = name.iter().position(|unit| *unit == 0).unwrap_or(0);
            let share = normal(&String::from_utf16_lossy(&name[..end]));
            if !share.is_empty() {
                all.push((drive, share));
            }
        }
    }
    all
}

/// Closes Explorer; Windows starts it again, with the badges.
pub fn restart_explorer() -> Result<(), String> {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetShellWindow;
    const FAILED: &str = "Explorer could not be restarted: sign out and in again";
    let process = unsafe { OpenProcess(PROCESS_TERMINATE, 0, install::explorer()) };
    if process.is_null() {
        return Err(FAILED.into());
    }
    // Any other end would count as one the user asked for.
    let ended = unsafe { TerminateProcess(process, 1) } != 0;
    unsafe { CloseHandle(process) };
    if !ended {
        return Err(FAILED.into());
    }
    let there = || {
        (0..40).any(|_| {
            std::thread::sleep(Duration::from_millis(200));
            !unsafe { GetShellWindow() }.is_null()
        })
    };
    std::thread::sleep(Duration::from_millis(500));
    if !there() {
        let _ = std::process::Command::new("explorer.exe").spawn();
        if !there() {
            return Err(FAILED.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

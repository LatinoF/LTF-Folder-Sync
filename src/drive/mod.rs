//! Shows accounts as drives. Each drive has a thread that signs in, puts the
//! drive in place, and tries again when something is in the way.

pub mod files;
#[cfg(test)]
pub mod tests;
pub mod winfsp;

use crate::badges::status::Badge;
use crate::events::{self, AppEvent};
use crate::settings::{self, CloudDrive};
use crate::sync::{Kind, Space};
use crate::{accounts, log};
use files::Files;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const TRY_AGAIN: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Connecting,
    Ready,
    Failed,
}

/// How a drive is doing, for the window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub phase: Phase,
    /// Why it failed, or why files cannot be uploaded.
    pub note: String,
    /// Files that still have to be uploaded.
    pub waiting: usize,
    /// If the account tells it.
    pub space: Option<Space>,
}

#[derive(Default)]
struct Shared {
    status: Status,
    files: Option<Arc<Files>>,
}

enum Order {
    Stop,
    /// Now, and not after the pause.
    TryAgain,
}

struct Drive {
    letter: String,
    shared: Arc<Mutex<Shared>>,
    orders: Sender<Order>,
    thread: Arc<JoinHandle<()>>,
}

/// A drive that goes away. Another one with its files or its letter waits.
struct Ending {
    key: String,
    letter: String,
    thread: Arc<JoinHandle<()>>,
}

#[derive(Default)]
pub struct Drives {
    /// By `CloudDrive::key`.
    running: HashMap<String, Drive>,
    ending: Vec<Ending>,
}

/// Where the files of a drive are until they are uploaded, and those that
/// were read. Not in the folder that Windows takes along to other PCs.
fn folder(key: &str) -> Option<PathBuf> {
    let base = if settings::is_separate() {
        settings::config_path().ok()?.parent()?.join("Drives")
    } else {
        directories::BaseDirs::new()?
            .data_local_dir()
            .join(r"LTF\LTF Folder Sync\Drives")
    };
    Some(base.join(key))
}

/// How many files of a drive that is off were not uploaded. Each has a note.
pub fn left_behind(key: &str) -> usize {
    let files = folder(key).and_then(|folder| std::fs::read_dir(folder).ok());
    files.map_or(0, |files| {
        files
            .flatten()
            .filter(|file| file.path().extension().is_some_and(|end| end == "json"))
            .count()
    })
}

/// Letters that can be used for a drive, as `O:`. `own` is one already.
pub fn free_letters(own: &str) -> Vec<String> {
    let used = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
    ('D'..='Z')
        .map(|letter| format!("{letter}:"))
        .enumerate()
        .filter(|(index, letter)| used & (1 << (index + 3)) == 0 || letter == own)
        .map(|(_, letter)| letter)
        .collect()
}

impl Drives {
    /// Takes over the drives as the user set them up.
    pub fn configure(&mut self, all: &[CloudDrive]) {
        let wanted: Vec<_> = all.iter().filter(|drive| drive.enabled).collect();
        self.ending.retain(|old| !old.thread.is_finished());
        let old: Vec<String> = self
            .running
            .iter()
            .filter(|(key, drive)| {
                !wanted
                    .iter()
                    .any(|want| want.key() == **key && want.letter == drive.letter)
            })
            .map(|(key, _)| key.clone())
            .collect();
        old.iter().for_each(|key| self.end(key));
        for want in &wanted {
            let key = want.key();
            if !self.running.contains_key(&key) {
                let before = self
                    .ending
                    .iter()
                    .filter(|old| old.key == key || old.letter == want.letter)
                    .map(|old| old.thread.clone())
                    .collect();
                self.running.insert(key, Drive::start(want, before));
            }
        }
    }

    fn end(&mut self, key: &str) {
        if let Some(drive) = self.running.remove(key) {
            let _ = drive.orders.send(Order::Stop);
            self.ending.push(Ending {
                key: key.to_owned(),
                letter: drive.letter,
                thread: drive.thread,
            });
        }
    }

    /// After a sign-in: those that do not work get another chance.
    pub fn renew(&mut self) {
        for drive in self.running.values() {
            let status = &drive.shared.lock().unwrap().status;
            if status.phase != Phase::Ready || !status.note.is_empty() {
                let _ = drive.orders.send(Order::TryAgain);
            }
        }
    }

    pub fn statuses(&self) -> HashMap<String, Status> {
        self.running
            .iter()
            .map(|(key, drive)| {
                let (mut status, files) = {
                    let shared = drive.shared.lock().unwrap();
                    (shared.status.clone(), shared.files.clone())
                };
                if let Some(files) = files {
                    let progress = files.progress();
                    status.waiting = progress.waiting;
                    status.note = progress.trouble;
                    status.space = progress.space;
                }
                (key.clone(), status)
            })
            .collect()
    }

    /// The files that are on their way to an account, for the badges.
    pub fn uploads(&self) -> Vec<(PathBuf, Badge)> {
        let mut all: Vec<_> = self
            .running
            .values()
            .filter_map(|drive| {
                let files = drive.shared.lock().unwrap().files.clone()?;
                Some((drive.letter.clone(), files.waiting()))
            })
            .flat_map(|(letter, waiting)| {
                waiting.into_iter().map(move |(path, failed)| {
                    let path = PathBuf::from(format!("{letter}\\{}", path.replace('/', "\\")));
                    (
                        path,
                        if failed {
                            Badge::Problem
                        } else {
                            Badge::Syncing
                        },
                    )
                })
            })
            .collect();
        all.sort();
        all
    }

    /// Whether a program is writing to one of the drives.
    pub fn busy(&self) -> bool {
        self.running.values().any(|drive| {
            let files = drive.shared.lock().unwrap().files.clone();
            files.is_some_and(|files| files.busy())
        })
    }

    /// For the end of the app. Waits a moment, so that no drive stays behind.
    pub fn shut_down(&mut self) {
        let all: Vec<String> = self.running.keys().cloned().collect();
        all.iter().for_each(|key| self.end(key));
        let end = Instant::now() + Duration::from_secs(8);
        for old in self.ending.drain(..) {
            while !old.thread.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

impl Drive {
    fn start(want: &CloudDrive, before: Vec<Arc<JoinHandle<()>>>) -> Self {
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let (orders, inbox) = channel();
        let (want, there) = (want.clone(), shared.clone());
        let letter = want.letter.clone();
        let thread = std::thread::spawn(move || {
            while before.iter().any(|thread| !thread.is_finished()) {
                std::thread::sleep(Duration::from_millis(20));
            }
            run(&want, &there, &inbox);
            *there.lock().unwrap() = Shared::default();
        });
        Self {
            letter,
            shared,
            orders,
            thread: Arc::new(thread),
        }
    }
}

fn run(want: &CloudDrive, shared: &Mutex<Shared>, inbox: &Receiver<Order>) {
    let mut told = String::new();
    loop {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| show(want, shared, inbox)))
                .unwrap_or_else(|_| Err("An internal error stopped it, see crash.log".into()));
        let note = match result {
            Ok(Order::Stop) => return,
            Ok(Order::TryAgain) => continue,
            Err(note) => note,
        };
        if note != told {
            log::line(&format!("Drive {}: {note}", want.letter));
            told.clone_from(&note);
        }
        *shared.lock().unwrap() = Shared {
            status: Status {
                phase: Phase::Failed,
                note,
                ..Status::default()
            },
            files: None,
        };
        events::send(AppEvent::Drives);
        match inbox.recv_timeout(TRY_AGAIN) {
            Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Order::TryAgain) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Shows the drive until there is an order.
fn show(
    want: &CloudDrive,
    shared: &Mutex<Shared>,
    inbox: &Receiver<Order>,
) -> Result<Order, String> {
    if !winfsp::installed() {
        return Err("Install WinFsp to show accounts as drives".into());
    }
    let known = accounts::list();
    let account = known
        .iter()
        .find(|account| account.id == want.account)
        .ok_or("The account was removed")?;
    let folder = folder(&want.key()).ok_or("No folder for the files of the drive")?;
    let store =
        accounts::open_store(&want.account, &want.path, true).map_err(|error| error.text)?;
    if !want.path.is_empty() {
        store.inside("").map_err(|error| match error.kind {
            Kind::Missing => format!("/{} is not in the account any more", want.path),
            _ => error.text,
        })?;
    }
    let label = match crate::sync::name(&want.path) {
        "" => account.kind.name(),
        name => name,
    };
    let report = Box::new(|| events::send(AppEvent::Drives));
    let files = Arc::new(Files::open(store, &folder, report).map_err(|error| error.text)?);
    let mounted = winfsp::Mounted::new(files.clone(), &want.letter, label)?;
    let threads = files.threads();
    *shared.lock().unwrap() = Shared {
        status: Status {
            phase: Phase::Ready,
            ..Status::default()
        },
        files: Some(files.clone()),
    };
    events::send(AppEvent::Drives);
    let order = inbox.recv().unwrap_or(Order::Stop);
    drop(mounted);
    files.stop();
    for thread in threads {
        let _ = thread.join();
    }
    files.clear();
    shared.lock().unwrap().files = None;
    Ok(order)
}

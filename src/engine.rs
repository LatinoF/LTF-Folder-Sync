//! Decides when each sync runs, runs it in threads of its own, and knows how
//! it went.

use crate::badges::{self, status::Badge};
use crate::events::{self, AppEvent};
use crate::settings::{self, SyncJob};
use crate::sync::run::{Event, Job, Outcome, What, run};
use crate::sync::{Control, Kind, now};
use crate::{accounts, log, watch};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Lines of the activity that are kept.
const LINES: usize = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    New,
    Waiting,
    Running,
    Stopping,
    Done,
    /// Done, but not with all files.
    Partly,
    Failed,
    Stopped,
    /// Waits until the user agrees to delete files.
    Asking,
}

/// How a sync is doing, for the window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub phase: Phase,
    /// When it ended last time, in seconds since 1970.
    pub ended: i64,
    /// Why it failed.
    pub note: String,
    /// Files that were not synced, or that would be deleted.
    pub count: usize,
    pub files_done: u64,
    pub files: u64,
    /// Of the bytes to copy, 0 to 100.
    pub percent: u8,
    /// The file it is at.
    pub current: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub time: i64,
    pub job: String,
    #[serde(flatten)]
    pub event: Event,
}

struct Running {
    control: Arc<Control>,
    thread: std::thread::JoinHandle<()>,
}

#[derive(Default)]
pub struct Engine {
    jobs: Vec<SyncJob>,
    transfers: usize,
    at_once: usize,
    /// Seconds after the last change, so that a program can finish saving.
    settle: i64,
    look_again: i64,
    /// The problem last told about, by the id of the sync.
    problems: HashMap<String, String>,
    pub paused: bool,
    pub statuses: HashMap<String, Status>,
    running: HashMap<String, Running>,
    waiting: VecDeque<String>,
    /// Changed on this PC, with the time to sync.
    changed: HashMap<String, i64>,
    /// The user agreed to delete files, once.
    approved: HashSet<String>,
    watchers: HashMap<String, watch::Watcher>,
    activity: Arc<Mutex<Activity>>,
    /// What could not be synced, by the id of the sync.
    failed: HashMap<String, Arc<Mutex<Vec<String>>>>,
}

/// What is kept between two starts.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    paused: bool,
    statuses: HashMap<String, Status>,
}

#[derive(Default)]
struct Activity {
    lines: VecDeque<Line>,
    changed: bool,
    /// Grows with each file written, so the window knows when to read it.
    round: u64,
}

fn file(name: &str) -> Option<PathBuf> {
    settings::config_path()
        .ok()
        .map(|path| path.with_file_name(name))
}

fn state_file(id: &str) -> Option<PathBuf> {
    file("state").map(|folder| folder.join(format!("{id}.json")))
}

fn write(name: &str, data: &impl Serialize) {
    if let (Some(file), Ok(data)) = (file(name), serde_json::to_vec(data)) {
        let _ = atomicwrites::AtomicFile::new(file, atomicwrites::AllowOverwrite)
            .write(|file| std::io::Write::write_all(file, &data));
    }
}

fn read<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(file(name)?).ok()?).ok()
}

/// The activity, newest first, for the window.
pub fn read_activity() -> Vec<Line> {
    read("activity.json").unwrap_or_default()
}

/// Seconds between two syncs, if there is a plan. `look_again` is for those
/// on every change: servers do not tell about changes, and sometimes neither do
/// network drives.
fn interval(when: &str, look_again: i64) -> Option<i64> {
    match when {
        "change" => Some(look_again),
        "manual" => None,
        minutes => minutes
            .parse::<i64>()
            .ok()
            .filter(|minutes| *minutes > 0)
            .map(|minutes| minutes * 60),
    }
}

impl Engine {
    pub fn start(settings: &settings::AppSettings) -> Self {
        let Memory { paused, statuses } = read("status.json").unwrap_or_default();
        let mut engine = Self {
            paused,
            statuses,
            activity: Arc::new(Mutex::new(Activity {
                lines: read_activity().into(),
                changed: false,
                round: 1,
            })),
            ..Self::default()
        };
        for status in engine.statuses.values_mut() {
            // It ended with the app.
            if matches!(
                status.phase,
                Phase::Running | Phase::Stopping | Phase::Waiting
            ) {
                status.phase = Phase::Stopped;
            }
        }
        engine.configure(settings);
        engine
    }

    pub fn activity_round(&self) -> u64 {
        self.activity.lock().unwrap().round
    }

    /// Takes over the syncs as the user set them up.
    pub fn configure(&mut self, settings: &settings::AppSettings) {
        self.transfers = settings.transfers.clamp(1, 16) as usize;
        self.at_once = settings.syncs_at_once.clamp(1, 8) as usize;
        self.settle = i64::from(settings.settle_seconds.clamp(1, 600));
        self.look_again = i64::from(settings.server_minutes.clamp(1, 1440)) * 60;
        let first = self.jobs.is_empty();
        let before = std::mem::replace(&mut self.jobs, settings.jobs.clone());
        for old in before {
            match self.jobs.iter().find(|job| job.id == old.id) {
                None => {
                    self.stop(&old.id);
                    self.statuses.remove(&old.id);
                    self.watchers.remove(&old.id);
                    if !self.running.contains_key(&old.id)
                        && let Some(file) = state_file(&old.id)
                    {
                        let _ = std::fs::remove_file(file);
                    }
                }
                Some(new)
                    if (&new.left, &new.right, new.mode) != (&old.left, &old.right, old.mode) =>
                {
                    self.stop(&new.id.clone());
                    self.statuses.remove(&old.id);
                    self.watchers.remove(&old.id);
                }
                Some(new) if !new.enabled && old.enabled => {
                    let id = new.id.clone();
                    self.stop(&id);
                    self.changed.remove(&id);
                }
                Some(_) => {}
            }
        }
        if !first {
            self.save();
        }
    }

    fn job(&self, id: &str) -> Option<&SyncJob> {
        self.jobs.iter().find(|job| job.id == id)
    }

    fn save(&self) {
        write(
            "status.json",
            &Memory {
                paused: self.paused,
                statuses: self.statuses.clone(),
            },
        );
    }

    /// Puts a sync in the queue, unless it is there or runs already.
    pub fn request(&mut self, id: &str) {
        if self.job(id).is_none()
            || self.running.contains_key(id)
            || self.waiting.iter().any(|other| other == id)
        {
            return;
        }
        self.changed.remove(id);
        self.waiting.push_back(id.to_owned());
        self.statuses.entry(id.to_owned()).or_default().phase = Phase::Waiting;
    }

    pub fn request_all(&mut self) {
        let ids: Vec<String> = self
            .jobs
            .iter()
            .filter(|job| job.enabled)
            .map(|job| job.id.clone())
            .collect();
        ids.iter().for_each(|id| self.request(id));
    }

    pub fn approve(&mut self, id: &str) {
        self.approved.insert(id.to_owned());
        self.request(id);
    }

    pub fn stop(&mut self, id: &str) {
        self.changed.remove(id);
        if let Some(running) = self.running.get(id) {
            running.control.cancel.store(true, Ordering::Relaxed);
            self.statuses.entry(id.to_owned()).or_default().phase = Phase::Stopping;
        } else if self.waiting.iter().any(|other| other == id) {
            self.waiting.retain(|other| other != id);
            self.statuses.entry(id.to_owned()).or_default().phase = Phase::Stopped;
        }
    }

    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            let ids: Vec<String> = self
                .running
                .keys()
                .chain(self.waiting.iter())
                .cloned()
                .collect();
            ids.iter().for_each(|id| self.stop(id));
        }
        self.save();
    }

    /// Something changed in a watched folder.
    pub fn noticed(&mut self, id: &str) {
        if self.job(id).is_some_and(|job| job.when == "change") {
            self.changed.insert(id.to_owned(), now() + self.settle);
        }
    }

    /// Ends everything, for the end of the app. Waits a moment, so that what
    /// was done is written down.
    pub fn shut_down(&mut self) {
        for running in self.running.values() {
            running.control.cancel.store(true, Ordering::Relaxed);
        }
        self.watchers.clear();
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end
            && self
                .running
                .values()
                .any(|running| !running.thread.is_finished())
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.write_activity();
        self.save();
    }

    /// Starts what is due, and tells in how many seconds to look again.
    pub fn work(&mut self) -> Option<u64> {
        self.watch();
        let time = now();
        let mut next: Option<i64> = None;
        if !self.paused {
            let mut due = Vec::new();
            for job in self
                .jobs
                .iter()
                .filter(|job| job.enabled && !self.running.contains_key(&job.id))
            {
                let status = self.statuses.get(&job.id);
                // It would only ask the same thing again.
                if status.is_some_and(|status| status.phase == Phase::Asking) {
                    continue;
                }
                let planned = interval(&job.when, self.look_again).map(|seconds| {
                    let ended = status.map_or(0, |status| status.ended);
                    // A clock that was wrong must not stop it for long.
                    if ended > time { time } else { ended + seconds }
                });
                let at = planned
                    .into_iter()
                    .chain(self.changed.get(&job.id).copied())
                    .min();
                match at {
                    Some(at) if at <= time => due.push(job.id.clone()),
                    Some(at) => next = Some(next.map_or(at, |next| next.min(at))),
                    None => {}
                }
            }
            due.iter().for_each(|id| self.request(id));
        }
        while self.running.len() < self.at_once
            && let Some(id) = self.waiting.pop_front()
        {
            self.launch(&id);
        }
        next.map(|at| (at - time).clamp(1, 3600) as u64)
    }

    fn watch(&mut self) {
        let wanted: Vec<(String, Vec<PathBuf>)> = self
            .jobs
            .iter()
            .filter(|job| job.enabled && job.when == "change" && !self.paused)
            .map(|job| {
                let places = [
                    Some(&job.left),
                    (job.mode == crate::sync::plan::Mode::TwoWay).then_some(&job.right),
                ];
                let folders = places
                    .into_iter()
                    .flatten()
                    .filter_map(|place| accounts::watchable(&place.account, &place.path));
                (job.id.clone(), folders.collect())
            })
            .collect();
        self.watchers.retain(|id, watcher| {
            watcher.is_alive()
                && wanted
                    .iter()
                    .any(|(other, folders)| other == id && *folders == watcher.folders)
        });
        for (id, folders) in wanted {
            // One that ended, because a drive went away, is tried again when
            // the sync has found the folder.
            let there = self
                .statuses
                .get(&id)
                .is_some_and(|status| matches!(status.phase, Phase::Done | Phase::Partly));
            if !folders.is_empty() && there && !self.watchers.contains_key(&id) {
                self.watchers.insert(
                    id.clone(),
                    watch::Watcher::new(folders, move || {
                        events::send(AppEvent::Noticed(id.clone()))
                    }),
                );
            }
        }
    }

    fn launch(&mut self, id: &str) {
        let Some(job) = self.job(id).cloned() else {
            return;
        };
        let approved = self.approved.remove(id);
        let control: Arc<Control> = Arc::default();
        let activity = self.activity.clone();
        let transfers = self.transfers;
        let shared = control.clone();
        let failed: Arc<Mutex<Vec<String>>> = Arc::default();
        self.failed.insert(id.to_owned(), failed.clone());
        let thread = std::thread::spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                carry_out(&job, &shared, approved, transfers, &activity, &failed)
            }))
            .unwrap_or_else(|_| failure("An internal error stopped it, see crash.log"));
            events::send(AppEvent::Synced(job.id, outcome));
        });
        let ended = self.statuses.get(id).map_or(0, |status| status.ended);
        self.statuses.insert(
            id.to_owned(),
            Status {
                phase: Phase::Running,
                ended,
                ..Status::default()
            },
        );
        self.running
            .insert(id.to_owned(), Running { control, thread });
    }

    /// What Explorer shows on the folders.
    pub fn badges(&self) -> Vec<badges::Sync> {
        let one = |job: &SyncJob| {
            let folder = |place: &settings::Place| {
                accounts::watchable(&place.account, &place.path)
                    .filter(|folder| folder.is_absolute())
            };
            let phase = self
                .statuses
                .get(&job.id)
                .map_or(Phase::New, |status| status.phase);
            let badge = match phase {
                Phase::Waiting | Phase::Running | Phase::Stopping => Badge::Syncing,
                _ if self.paused || !job.enabled => Badge::Off,
                Phase::Done => Badge::InSync,
                Phase::New | Phase::Stopped => Badge::Syncing,
                Phase::Partly | Phase::Failed | Phase::Asking => Badge::Problem,
            };
            let mut pending: Vec<String> = self
                .running
                .get(&job.id)
                .map(|running| {
                    let pending = running.control.pending.lock().unwrap();
                    pending.iter().cloned().collect()
                })
                .unwrap_or_default();
            // Many are new files, which show it by themselves.
            if pending.len() > 2000 {
                let folders: HashSet<&str> = pending
                    .iter()
                    .map(|path| crate::sync::parent(path))
                    .collect();
                pending = folders.into_iter().map(str::to_owned).collect();
            }
            let failed = self.failed.get(&job.id);
            badges::Sync {
                id: job.id.clone(),
                state: state_file(&job.id).unwrap_or_default(),
                places: places(job),
                left: folder(&job.left),
                right: folder(&job.right),
                extras: job.mode == crate::sync::plan::Mode::Backup,
                badge,
                exclude: job.exclude.clone(),
                failed: failed.map_or_else(Vec::new, |failed| failed.lock().unwrap().clone()),
                pending,
            }
        };
        self.jobs.iter().map(one).collect()
    }

    pub fn is_busy(&self) -> bool {
        !self.running.is_empty()
    }

    /// Takes over how far the running ones are.
    pub fn progress(&mut self) {
        for (id, running) in &self.running {
            let Some(status) = self.statuses.get_mut(id) else {
                continue;
            };
            let control = &running.control;
            let of = |value: &std::sync::atomic::AtomicU64| value.load(Ordering::Relaxed);
            status.files_done = of(&control.files_done);
            status.files = of(&control.files);
            let bytes = of(&control.bytes);
            status.percent = (of(&control.bytes_done) * 100)
                .checked_div(bytes)
                .or_else(|| (status.files_done * 100).checked_div(status.files))
                .unwrap_or(0)
                .min(100) as u8;
            status.current = control.current.lock().unwrap().clone();
        }
        self.write_activity();
    }

    fn write_activity(&self) {
        let mut activity = self.activity.lock().unwrap();
        if std::mem::take(&mut activity.changed) {
            write("activity.json", &activity.lines);
            activity.round += 1;
        }
    }

    /// Takes over the result. Returns a problem the user was not told about.
    pub fn ended(&mut self, id: &str, outcome: &Outcome) -> Option<String> {
        self.running.remove(id);
        self.write_activity();
        let Some(job) = self.job(id) else {
            // It was deleted while it ran.
            self.statuses.remove(id);
            if let Some(file) = state_file(id) {
                let _ = std::fs::remove_file(file);
            }
            return None;
        };
        let name = job.name.clone();
        let (phase, note, count) = match outcome {
            Outcome {
                error: Some(error), ..
            } if error.kind == Kind::Stopped => (Phase::Stopped, String::new(), 0),
            Outcome {
                error: Some(error), ..
            } => (Phase::Failed, error.text.clone(), 0),
            Outcome {
                approval: Some(count),
                ..
            } => (Phase::Asking, String::new(), *count),
            Outcome { failed: 0, .. } => (Phase::Done, String::new(), 0),
            Outcome { failed, .. } => (Phase::Partly, String::new(), *failed),
        };
        if outcome.copied + outcome.deleted + outcome.failed > 0 || phase != Phase::Done {
            // No names: the log can be sent to somebody.
            log::line(&format!(
                "Sync {id}: {phase:?}, {} copied, {} deleted, {} failed",
                outcome.copied, outcome.deleted, outcome.failed
            ));
        }
        let problem = match phase {
            Phase::Failed => Some(format!("{name}: {note}")),
            Phase::Partly if count == 1 => Some(format!("{name}: 1 file could not be synced")),
            Phase::Partly => Some(format!("{name}: {count} files could not be synced")),
            Phase::Asking => Some(format!(
                "{name} waits for you: it would delete {count} files"
            )),
            _ => None,
        };
        let told = match &problem {
            Some(problem) => self.problems.insert(id.to_owned(), problem.clone()),
            None => self.problems.remove(id),
        };
        if phase == Phase::Failed {
            let event = Event {
                what: What::Failed,
                path: String::new(),
                right: false,
                note: note.clone(),
            };
            let mut activity = self.activity.lock().unwrap();
            // Not the same line again every few minutes.
            if activity
                .lines
                .front()
                .is_none_or(|line| line.job != name || line.event != event)
            {
                activity.add(Line {
                    time: now(),
                    job: name,
                    event,
                });
            }
        }
        self.write_activity();
        self.statuses.insert(
            id.to_owned(),
            Status {
                phase,
                ended: now(),
                note,
                count,
                ..Status::default()
            },
        );
        self.save();
        problem.filter(|problem| told.as_ref() != Some(problem))
    }
}

impl Activity {
    fn add(&mut self, line: Line) {
        self.lines.push_front(line);
        self.lines.truncate(LINES);
        self.changed = true;
    }
}

fn failure(text: &str) -> Outcome {
    Outcome {
        error: Some(crate::sync::Error::fatal(text)),
        ..Outcome::default()
    }
}

/// What the memory of a sync is about.
fn places(job: &SyncJob) -> String {
    format!(
        "{}|{}|{}|{}",
        job.left.account, job.left.path, job.right.account, job.right.path
    )
}

fn carry_out(
    job: &SyncJob,
    control: &Arc<Control>,
    approved: bool,
    transfers: usize,
    activity: &Mutex<Activity>,
    failed: &Mutex<Vec<String>>,
) -> Outcome {
    let Some(state) = state_file(&job.id) else {
        return failure("Cannot locate the data folder");
    };
    let open = |place: &settings::Place| {
        accounts::open_store(&place.account, &place.path, job.keep_deleted)
    };
    let (left, right) = match (open(&job.left), open(&job.right)) {
        (Ok(left), Ok(right)) => (left, right),
        (Err(error), _) | (_, Err(error)) => {
            return Outcome {
                error: Some(error),
                ..Outcome::default()
            };
        }
    };
    let places = places(job);
    let report = |event: Event| {
        if event.what == What::Failed {
            failed.lock().unwrap().push(event.path.clone());
        }
        activity.lock().unwrap().add(Line {
            time: now(),
            job: job.name.clone(),
            event,
        });
    };
    run(
        &Job {
            mode: job.mode,
            conflicts: job.conflicts,
            exclude: &job.exclude,
            left: &*left,
            right: &*right,
            threads: transfers,
            approved,
            state: &state,
            places: &places,
            report: &report,
        },
        control,
    )
}

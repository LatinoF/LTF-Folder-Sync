//! Carries out a sync.

use super::baseline::{Baseline, Pair};
use super::plan::{Mode, Plan, Side, Sides, Step, plan};
use super::{
    Control, Entry, Error, Kind, Listing, Mark, Result, Rules, Store, join, key, name, parent,
    unique,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What to do when a file changed on both sides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Conflicts {
    #[default]
    KeepBoth,
    Newest,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    Copied,
    Deleted,
    /// Changed on both sides, and both are kept.
    Conflict,
    Failed,
}

/// One line of the activity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub what: What,
    pub path: String,
    /// It went to the right side, or was deleted there.
    pub right: bool,
    /// Why it failed, or the new name after a conflict.
    pub note: String,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub copied: usize,
    pub deleted: usize,
    pub failed: usize,
    /// This many files would be deleted; the user has to agree first.
    pub approval: Option<usize>,
    /// Why it ended early.
    pub error: Option<Error>,
}

pub struct Job<'a> {
    pub mode: Mode,
    pub conflicts: Conflicts,
    pub exclude: &'a str,
    pub left: &'a dyn Store,
    pub right: &'a dyn Store,
    pub threads: usize,
    /// The user agreed to delete many files.
    pub approved: bool,
    /// Where to keep what was synced, and which places that is about.
    pub state: &'a Path,
    pub places: &'a str,
    pub report: &'a (dyn Fn(Event) + Sync),
}

struct Run<'a> {
    job: &'a Job<'a>,
    control: &'a Arc<Control>,
    left: Listing,
    right: Listing,
    base: Mutex<(Baseline, Instant, bool)>,
    outcome: Mutex<Outcome>,
}

/// A download that goes away by itself.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub fn run(job: &Job, control: &Arc<Control>) -> Outcome {
    match start(job, control) {
        Ok(outcome) => outcome,
        Err(error) => Outcome {
            error: Some(error),
            ..Outcome::default()
        },
    }
}

fn start(job: &Job, control: &Arc<Control>) -> Result<Outcome> {
    let base = Baseline::load(job.state, job.places).map_err(Error::fatal)?;
    let rules = Rules::new(
        job.exclude,
        job.left.windows_names() || job.right.windows_names(),
    );
    let list = |store: &dyn Store, source: bool| match store.list(&rules, control) {
        // Create the folder the first time. Later on, a missing one can be a
        // drive that is not connected, and never means that all was deleted.
        Err(error) if error.kind == Kind::Missing && base.files.is_empty() && !source => {
            store.make_root()?;
            store.list(&rules, control)
        }
        Err(error) if error.kind == Kind::Missing => Err(Error::fatal(error.text)),
        listing => listing,
    };
    job.left.tidy();
    job.right.tidy();
    let one_way = job.mode != Mode::TwoWay;
    let (left, mut right) = std::thread::scope(|scope| {
        let left = scope.spawn(|| list(job.left, one_way));
        let right = list(job.right, one_way);
        (
            left.join()
                .unwrap_or_else(|_| Err(Error::other("Internal error while listing"))),
            right,
        )
    });
    // Nothing is created for a source that is not there.
    if one_way && left.is_ok() && right.is_err() {
        right = list(job.right, false);
    }
    let run = Run {
        job,
        control,
        left: left?,
        right: right?,
        base: Mutex::new((base, Instant::now(), false)),
        outcome: Mutex::new(Outcome::default()),
    };
    let result = run.all();
    job.left.tidy();
    job.right.tidy();
    run.save(true)?;
    let mut outcome = run.outcome.into_inner().unwrap();
    if let Err(error) = result {
        outcome.error = Some(error);
    }
    Ok(outcome)
}

impl Run<'_> {
    fn store(&self, side: Side) -> &dyn Store {
        match side {
            Side::Left => self.job.left,
            Side::Right => self.job.right,
        }
    }

    fn all(&self) -> Result<()> {
        let unchanged = |side, before: &Mark, now: &Mark| self.store(side).unchanged(before, now);
        let sides = Sides {
            left: &self.left,
            right: &self.right,
            unchanged: &unchanged,
        };
        let plan = {
            let mut base = self.base.lock().unwrap();
            let mut plan = plan(self.job.mode, &sides, &base.0);
            base.2 = !plan.record.is_empty() || !plan.forget.is_empty();
            for key in plan.forget.drain(..) {
                base.0.files.remove(&key);
            }
            // Before `suspicious`, which must know a first sync.
            if let Some(count) = plan.suspicious(&sides, &base.0)
                && !self.job.approved
            {
                self.outcome.lock().unwrap().approval = Some(count);
                return Ok(());
            }
            base.0.files.extend(plan.record.drain(..));
            plan
        };
        for (path, reason) in &plan.issues {
            self.failed(path, Side::Right, reason);
        }
        self.count(&plan, &sides);
        for (side, key) in &plan.folders {
            self.control.check()?;
            let path = sides.path_on(*side, &self.entry(side.other(), key)?.path);
            match self.store(*side).make_folder(&path) {
                Ok(()) => {
                    self.finished(key);
                    self.remember(key, Pair::folder());
                }
                Err(error) => self.note_failure(&path, *side, error)?,
            }
        }
        self.parallel(&plan.steps, |step| {
            let entry = self
                .left
                .entries
                .get(step.key())
                .or_else(|| self.right.entries.get(step.key()));
            let path = entry.map_or(step.key(), |entry| &entry.path);
            *self.control.current.lock().unwrap() = path.to_owned();
            let side = if matches!(
                step,
                Step::Copy {
                    from: Side::Right,
                    ..
                }
            ) {
                Side::Left
            } else {
                Side::Right
            };
            let done = self.step(step, &sides);
            self.control.files_done.fetch_add(1, Ordering::Relaxed);
            self.finished(step.key());
            done.or_else(|error| self.note_failure(path, side, error))
        })?;
        self.parallel(&plan.delete_files, |(side, key)| self.delete(*side, key))?;
        for (side, key) in &plan.delete_folders {
            self.control.check()?;
            self.delete(*side, key)?;
        }
        Ok(())
    }

    fn count(&self, plan: &Plan, sides: &Sides) {
        let size = |side, key: &str| {
            sides
                .listing(side)
                .entries
                .get(key)
                .map_or(0, |entry: &Entry| entry.mark.size)
        };
        let gone = plan.delete_files.iter().chain(&plan.delete_folders);
        let keys = plan.steps.iter().map(Step::key);
        let keys = keys.chain(plan.folders.iter().chain(gone).map(|(_, key)| key.as_str()));
        *self.control.pending.lock().unwrap() = keys.map(str::to_owned).collect();
        let bytes = plan.steps.iter().map(|step| match step {
            // From one server to another it goes through this PC.
            Step::Copy { from, key } => size(*from, key) * self.passes(),
            _ => 0,
        });
        self.control.bytes.store(bytes.sum(), Ordering::Relaxed);
        self.control
            .files
            .store(plan.steps.len() as u64, Ordering::Relaxed);
    }

    fn finished(&self, key: &str) {
        self.control.pending.lock().unwrap().remove(key);
    }

    fn passes(&self) -> u64 {
        if self.job.left.file("").is_none() && self.job.right.file("").is_none() {
            2
        } else {
            1
        }
    }

    /// Does all the work with several threads. Ends at the first error, which
    /// is one that concerns everything.
    fn parallel<T: Sync>(&self, items: &[T], work: impl Fn(&T) -> Result<()> + Sync) -> Result<()> {
        let next = AtomicUsize::new(0);
        let failed: Mutex<Option<Error>> = Mutex::new(None);
        std::thread::scope(|scope| {
            for _ in 0..self.job.threads.clamp(1, 16).min(items.len()) {
                scope.spawn(|| {
                    while failed.lock().unwrap().is_none()
                        && let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        if let Err(error) = self.control.check().and_then(|()| work(item)) {
                            failed.lock().unwrap().get_or_insert(error);
                        }
                    }
                });
            }
        });
        failed.into_inner().unwrap().map_or(Ok(()), Err)
    }

    fn entry(&self, side: Side, key: &str) -> Result<&Entry> {
        let listing = if side == Side::Left {
            &self.left
        } else {
            &self.right
        };
        listing
            .entries
            .get(key)
            .ok_or_else(|| Error::new(Kind::Missing, "Not found"))
    }

    fn step(&self, step: &Step, sides: &Sides) -> Result<()> {
        match step {
            Step::Copy { from, key } => self.copy(*from, key, sides),
            Step::Compare { key } => {
                let (left, right) = (self.entry(Side::Left, key)?, self.entry(Side::Right, key)?);
                if self.same_content(left, right)? {
                    self.remember(key, Pair::of(left, right));
                    Ok(())
                } else {
                    self.conflict(key, sides)
                }
            }
            Step::Conflict { key } => self.conflict(key, sides),
        }
    }

    /// The file itself, or a copy of it from the server, with what it was
    /// like when that was made.
    fn open(&self, side: Side, entry: &Entry) -> Result<(PathBuf, Mark, Option<Temporary>)> {
        let store = self.store(side);
        if let (Some(file), Some(mark)) = (store.file(&entry.path), store.look(&entry.path)) {
            return Ok((file, mark?, None));
        }
        let folder = match self.store(side.other()).scratch() {
            Some(folder) => folder,
            None => {
                let folder = std::env::temp_dir().join("LTF Folder Sync");
                std::fs::create_dir_all(&folder)?;
                folder
            }
        };
        let file = Temporary(folder.join(unique()));
        store.get(entry, &file.0, self.control)?;
        Ok((file.0.clone(), entry.mark.clone(), Some(file)))
    }

    fn copy(&self, from: Side, key: &str, sides: &Sides) -> Result<()> {
        let to = from.other();
        let entry = self.entry(from, key)?;
        let old = self.entry(to, key).ok();
        let path = sides.path_on(to, &entry.path);
        let (file, source, _temporary) = self.open(from, entry)?;
        let target = self
            .store(to)
            .put(&path, &file, source.time, old, self.control)?;
        self.remember(key, pair(from, source, target));
        self.outcome.lock().unwrap().copied += 1;
        self.report(What::Copied, &path, to, "");
        Ok(())
    }

    fn same_content(&self, left: &Entry, right: &Entry) -> Result<bool> {
        use std::io::Read;
        let (one, _, _one) = self.open(Side::Left, left)?;
        let (two, _, _two) = self.open(Side::Right, right)?;
        let mut one = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(one)?);
        let mut two = std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(two)?);
        let (mut first, mut second) = (vec![0u8; 1 << 16], Vec::with_capacity(1 << 16));
        loop {
            self.control.check()?;
            let read = one.read(&mut first)?;
            second.clear();
            (&mut two)
                .take(read.max(1) as u64)
                .read_to_end(&mut second)?;
            if first[..read] != second[..] {
                return Ok(false);
            }
            if read == 0 {
                return Ok(true);
            }
        }
    }

    fn conflict(&self, key: &str, sides: &Sides) -> Result<()> {
        let (left, right) = (self.entry(Side::Left, key)?, self.entry(Side::Right, key)?);
        let newest = if left.mark.time >= right.mark.time {
            Side::Left
        } else {
            Side::Right
        };
        let winner = match self.job.conflicts {
            Conflicts::Left => Side::Left,
            Conflicts::Right => Side::Right,
            Conflicts::Newest => newest,
            Conflicts::KeepBoth => return self.keep_both(key, newest),
        };
        self.copy(winner, key, sides)
    }

    /// The newest file keeps its name, and the other one gets a new one, on
    /// both sides.
    fn keep_both(&self, at: &str, newest: Side) -> Result<()> {
        let older = newest.other();
        let (winner, loser) = (self.entry(newest, at)?, self.entry(older, at)?);
        let new_name = conflict_name(name(&loser.path), &self.names(parent(at)));
        let (there, here) = (
            join(parent(&winner.path), &new_name),
            join(parent(&loser.path), &new_name),
        );

        let (file, mark, temporary) = self.open(older, loser)?;
        let copied = self
            .store(newest)
            .put(&there, &file, mark.time, None, self.control)?;
        drop(temporary);
        let renamed = self.store(older).rename(loser, &here)?;
        self.remember(&key(&here), pair(older, renamed, copied));

        let (file, mark, _temporary) = self.open(newest, winner)?;
        let target = self
            .store(older)
            .put(&loser.path, &file, mark.time, None, self.control)?;
        self.remember(at, pair(newest, mark, target));
        self.outcome.lock().unwrap().copied += 1;
        self.report(What::Conflict, &winner.path, older, &new_name);
        Ok(())
    }

    /// Whether a name in this folder is used on one of the sides.
    fn names(&self, folder: &str) -> impl Fn(&str) -> bool {
        let folder = folder.to_owned();
        move |name| {
            let key = key(&join(&folder, name));
            self.left.entries.contains_key(&key) || self.right.entries.contains_key(&key)
        }
    }

    fn delete(&self, side: Side, key: &str) -> Result<()> {
        let entry = self.entry(side, key)?;
        match self.store(side).delete(entry) {
            Ok(()) => {
                self.finished(key);
                self.forget(key);
                if !entry.dir {
                    self.outcome.lock().unwrap().deleted += 1;
                    self.report(What::Deleted, &entry.path, side, "");
                }
                Ok(())
            }
            Err(error) => self.note_failure(&entry.path, side, error),
        }
    }

    /// Goes on after a problem with one file, but not after others.
    fn note_failure(&self, path: &str, side: Side, error: Error) -> Result<()> {
        self.control.check()?;
        if matches!(error.kind, Kind::Fatal | Kind::Stopped) {
            return Err(error);
        }
        self.failed(path, side, &error.text);
        Ok(())
    }

    fn failed(&self, path: &str, side: Side, reason: &str) {
        self.outcome.lock().unwrap().failed += 1;
        self.report(What::Failed, path, side, reason);
    }

    fn report(&self, what: What, path: &str, side: Side, note: &str) {
        (self.job.report)(Event {
            what,
            path: path.to_owned(),
            right: side == Side::Right,
            note: note.to_owned(),
        });
    }

    fn remember(&self, key: &str, pair: Pair) {
        self.base
            .lock()
            .unwrap()
            .0
            .files
            .insert(key.to_owned(), pair);
        self.changed();
    }

    fn forget(&self, key: &str) {
        self.base.lock().unwrap().0.files.remove(key);
        self.changed();
    }

    fn changed(&self) {
        self.base.lock().unwrap().2 = true;
        // A failure shows at the end, where it is tried again.
        let _ = self.save(false);
    }

    /// From time to time, so that little is lost when the PC goes off.
    fn save(&self, now: bool) -> Result<()> {
        let mut base = self.base.lock().unwrap();
        if base.2 && (now || base.1.elapsed() > Duration::from_secs(10)) {
            base.0.save(self.job.state).map_err(Error::fatal)?;
            base.1 = Instant::now();
            base.2 = false;
        }
        Ok(())
    }
}

fn pair(from: Side, source: Mark, target: Mark) -> Pair {
    match from {
        Side::Left => Pair {
            dir: false,
            left: source,
            right: target,
        },
        Side::Right => Pair {
            dir: false,
            left: target,
            right: source,
        },
    }
}

fn conflict_name(name: &str, used: &dyn Fn(&str) -> bool) -> String {
    let (stem, end) = match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    };
    let time = chrono::Local::now().format("%Y-%m-%d %H%M%S");
    let first = format!("{stem} (conflict {time}){end}");
    if !used(&first) {
        return first;
    }
    (2..)
        .map(|number| format!("{stem} (conflict {time} {number}){end}"))
        .find(|name| !used(name))
        .unwrap_or(first)
}

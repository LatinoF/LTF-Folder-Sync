//! Decides what to do. No file is touched here.

use super::baseline::{Baseline, Pair};
use super::{Entry, Listing, Mark, key, parent};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Changes go both ways.
    #[default]
    TwoWay,
    /// The right side becomes like the left one.
    Mirror,
    /// Like a mirror that never deletes.
    Backup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Self {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// From this side to the other one.
    Copy {
        from: Side,
        key: String,
    },
    /// Size alike but not the time, and never synced: look at the content.
    Compare {
        key: String,
    },
    Conflict {
        key: String,
    },
}

impl Step {
    pub fn key(&self) -> &str {
        match self {
            Step::Copy { key, .. } | Step::Compare { key } | Step::Conflict { key } => key,
        }
    }
}

#[derive(Debug, Default)]
pub struct Plan {
    /// Folders to create on a side, parents first.
    pub folders: Vec<(Side, String)>,
    pub steps: Vec<Step>,
    pub delete_files: Vec<(Side, String)>,
    /// Children first.
    pub delete_folders: Vec<(Side, String)>,
    /// Already the same on both sides.
    pub record: Vec<(String, Pair)>,
    /// Gone from both sides.
    pub forget: Vec<String>,
    /// Path and reason.
    pub issues: Vec<(String, String)>,
}

pub struct Sides<'a> {
    pub left: &'a Listing,
    pub right: &'a Listing,
    /// Whether a mark still means the same content, by side.
    pub unchanged: &'a (dyn Fn(Side, &Mark, &Mark) -> bool + Sync),
}

impl Sides<'_> {
    pub fn listing(&self, side: Side) -> &Listing {
        match side {
            Side::Left => self.left,
            Side::Right => self.right,
        }
    }

    /// The path to use on a side for something from the other one: folders
    /// that are there already keep the way they are written.
    pub fn path_on(&self, side: Side, path: &str) -> String {
        if let Some(entry) = self.listing(side).entries.get(&key(path)) {
            return entry.path.clone();
        }
        match path.rsplit_once('/') {
            Some((parent, name)) => format!("{}/{name}", self.path_on(side, parent)),
            None => path.to_owned(),
        }
    }
}

/// The folder and all the ones above it.
fn ancestors(key: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(parent(key)), |key| Some(parent(key)))
        .take_while(|key| !key.is_empty())
}

pub fn plan(mode: Mode, sides: &Sides, base: &Baseline) -> Plan {
    let mut plan = Plan::default();
    // Left out on one side means left out on both.
    let mut skipped: HashSet<String> = HashSet::new();
    // Folders with something in them that stays, by side.
    let mut held: HashSet<(Side, String)> = HashSet::new();
    for side in [Side::Left, Side::Right] {
        for item in &sides.listing(side).skipped {
            let key = key(&item.path);
            for folder in ancestors(&key) {
                held.insert((side, folder.to_owned()));
            }
            if let Some(reason) = &item.reason {
                plan.issues.push((item.path.clone(), reason.clone()));
            }
            skipped.insert(key);
        }
    }
    let keys: BTreeSet<&String> = sides
        .left
        .entries
        .keys()
        .chain(sides.right.entries.keys())
        .chain(base.files.keys())
        .collect();
    // A file on one side and a folder on the other.
    for key in &keys {
        if let (Some(left), Some(right)) =
            (sides.left.entries.get(*key), sides.right.entries.get(*key))
            && left.dir != right.dir
            && !skipped.contains(*key)
        {
            plan.issues.push((
                left.path.clone(),
                "A file on one side and a folder on the other".into(),
            ));
            skipped.insert((*key).clone());
        }
    }
    let is_skipped =
        |key: &str| skipped.contains(key) || ancestors(key).any(|folder| skipped.contains(folder));

    // Folders that may go, with the side they are still on.
    let mut leaving: Vec<(Side, &String)> = Vec::new();
    let mut create: Vec<(Side, String)> = Vec::new();
    let hold = |held: &mut HashSet<(Side, String)>, side: Side, key: &str| {
        for folder in ancestors(key) {
            held.insert((side, folder.to_owned()));
        }
    };

    for key in keys {
        let left = sides.left.entries.get(key);
        let right = sides.right.entries.get(key);
        if is_skipped(key) {
            for (side, there) in [(Side::Left, left), (Side::Right, right)] {
                if there.is_some() {
                    hold(&mut held, side, key);
                }
            }
            continue;
        }
        let dir = left.or(right).map(|entry| entry.dir);
        let known = base.files.get(key).filter(|pair| Some(pair.dir) == dir);
        match (left, right) {
            (None, None) => plan.forget.push(key.clone()),
            (Some(left), Some(right)) if left.dir => {
                if known.is_none() {
                    plan.record.push((key.clone(), Pair::of(left, right)));
                }
            }
            (Some(left), Some(right)) => {
                hold(&mut held, Side::Left, key);
                hold(&mut held, Side::Right, key);
                match both(mode, sides, known, left, right) {
                    Both::Same if known.is_some() => {}
                    Both::Same | Both::Record => {
                        plan.record.push((key.clone(), Pair::of(left, right)))
                    }
                    Both::Copy(from) => plan.steps.push(Step::Copy {
                        from,
                        key: key.clone(),
                    }),
                    Both::Compare => plan.steps.push(Step::Compare { key: key.clone() }),
                    Both::Conflict => plan.steps.push(Step::Conflict { key: key.clone() }),
                }
            }
            (one, two) => {
                let (side, entry) = if let Some(entry) = one {
                    (Side::Left, entry)
                } else {
                    (Side::Right, two.unwrap())
                };
                let goes = match (mode, side) {
                    (Mode::Backup, Side::Right) => {
                        // Not in the source, and not our business.
                        hold(&mut held, side, key);
                        continue;
                    }
                    (Mode::Mirror, Side::Right) => true,
                    (Mode::Mirror | Mode::Backup, Side::Left) => false,
                    // Deleted on the other side, unless it was changed here
                    // since: the change is worth more.
                    (Mode::TwoWay, _) => known.is_some_and(|pair| {
                        entry.dir
                            || match side {
                                Side::Left => (sides.unchanged)(side, &pair.left, &entry.mark),
                                Side::Right => (sides.unchanged)(side, &pair.right, &entry.mark),
                            }
                    }),
                };
                match (entry.dir, goes) {
                    (true, true) => leaving.push((side, key)),
                    (true, false) => create.push((side.other(), key.clone())),
                    (false, true) => plan.delete_files.push((side, key.clone())),
                    (false, false) => {
                        hold(&mut held, side, key);
                        plan.steps.push(Step::Copy {
                            from: side,
                            key: key.clone(),
                        });
                    }
                }
            }
        }
    }

    // New folders are needed on both sides, also below ones that would go.
    for (side, key) in &create {
        hold(&mut held, side.other(), key);
    }
    let depth = |key: &str| key.matches('/').count();
    leaving.sort_by_key(|(_, key)| std::cmp::Reverse(depth(key)));
    for (side, key) in leaving {
        if !held.contains(&(side, key.clone())) {
            plan.delete_folders.push((side, key.clone()));
        } else if mode == Mode::TwoWay {
            hold(&mut held, side, key);
            create.push((side.other(), key.clone()));
        }
    }
    create.sort_by_key(|(_, key)| depth(key));
    plan.folders = create;
    plan
}

enum Both {
    /// Nothing changed since the last sync.
    Same,
    /// Alike, but not known as such yet.
    Record,
    Copy(Side),
    Compare,
    Conflict,
}

fn both(mode: Mode, sides: &Sides, known: Option<&Pair>, left: &Entry, right: &Entry) -> Both {
    let changed = |side, before: &Mark, now: &Mark| !(sides.unchanged)(side, before, now);
    if let Some(pair) = known {
        let left_changed = changed(Side::Left, &pair.left, &left.mark);
        let right_changed = changed(Side::Right, &pair.right, &right.mark);
        match (left_changed, right_changed) {
            (false, false) => return Both::Same,
            (true, false) if mode == Mode::TwoWay => return Both::Copy(Side::Left),
            (false, true) if mode == Mode::TwoWay => return Both::Copy(Side::Right),
            _ => {}
        }
    }
    // A time that is only nearly the same can be rounded, or another change
    // made in the same moment. Nothing must be lost, so that is looked at.
    if left.mark.alike(&right.mark) && (mode != Mode::TwoWay || left.mark.time == right.mark.time) {
        Both::Record
    } else if mode != Mode::TwoWay {
        Both::Copy(Side::Left)
    } else if left.mark.size == right.mark.size {
        Both::Compare
    } else {
        Both::Conflict
    }
}

impl Plan {
    /// Number of files that would be deleted, if that looks like a mistake:
    /// an empty drive in place of the right one, or a mirror into a folder
    /// that has other things in it.
    pub fn suspicious(&self, sides: &Sides, base: &Baseline) -> Option<usize> {
        let mut by_side: HashMap<Side, usize> = HashMap::new();
        for (side, _) in &self.delete_files {
            *by_side.entry(*side).or_default() += 1;
        }
        let files = |side| {
            sides
                .listing(side)
                .entries
                .values()
                .filter(|entry| !entry.dir)
                .count()
        };
        let odd = by_side.iter().any(|(side, count)| {
            let there = files(*side);
            base.files.is_empty()
                || (*count >= 3 && files(side.other()) == 0)
                || (*count > 10 && count * 2 > there)
        });
        odd.then_some(self.delete_files.len())
    }
}

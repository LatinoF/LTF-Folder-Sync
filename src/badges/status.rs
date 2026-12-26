//! What Explorer shows on the synced folders. The app writes it and the part
//! in Explorer reads it, so this file is in both and uses nothing but `std`.

/// Name of what both share; the number changes with the format.
pub const SHARED: &str = "Local\\LTF Folder Sync badges 1";
const MARK: u32 = 0x4c42_0001;

/// The classes Explorer knows them by, in the order of `Badge::ALL`.
pub const CLASSES: [(u32, u16, u16, [u8; 8]); 4] = [
    (
        0x4116_ff36,
        0xf1c2,
        0x48cf,
        [0xb5, 0x70, 0x18, 0xbb, 0x88, 0x1b, 0xf4, 0x3d],
    ),
    (
        0xa9c5_2332,
        0xbe64,
        0x4e8f,
        [0x83, 0x23, 0xa5, 0xc9, 0xfa, 0x0a, 0x35, 0xe0],
    ),
    (
        0x19c2_5909,
        0x09bb,
        0x4696,
        [0xbd, 0x2d, 0xd8, 0x48, 0x0b, 0x31, 0x12, 0xcb],
    ),
    (
        0x1ae2_eaab,
        0x9c13,
        0x4d44,
        [0x91, 0x9e, 0xd5, 0xd8, 0xdf, 0x05, 0xc4, 0xa0],
    ),
];

/// From the least to the most important, for a folder in several syncs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Badge {
    Off = 1,
    InSync = 2,
    /// Being synced, or changed and waiting for it.
    Syncing = 3,
    Problem = 4,
}

impl Badge {
    pub const ALL: [Badge; 4] = [Badge::Off, Badge::InSync, Badge::Syncing, Badge::Problem];

    /// What the file is called next to the library. Windows keeps pictures by
    /// their names, so another picture needs another name.
    pub fn icon(self) -> &'static str {
        match self {
            Badge::Off => "off-right.ico",
            Badge::InSync => "in-sync-right.ico",
            Badge::Syncing => "syncing-right.ico",
            Badge::Problem => "problem-right.ico",
        }
    }
}

/// A file or folder as it was after the last sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    pub hash: u64,
    /// The largest number for a folder.
    pub size: u64,
    pub time: i64,
}

pub const FOLDER: u64 = u64::MAX;

#[derive(Clone, Debug, PartialEq)]
pub struct Root {
    /// Normal paths that lead to it, see `normal`.
    pub paths: Vec<String>,
    /// Of the folder itself.
    pub badge: Badge,
    /// Size and date of its files can be asked for quickly.
    pub near: bool,
    /// Files that are only here are of no interest to the sync.
    pub extras: bool,
    /// Patterns that are left out, in lowercase.
    pub exclude: Vec<String>,
    /// These three are sorted.
    pub known: Vec<Known>,
    pub failed: Vec<u64>,
    pub pending: Vec<u64>,
}

/// One way to write a path.
pub fn normal(path: &str) -> String {
    let path = path.replace('\\', "/").to_lowercase();
    let path = match path.strip_prefix("//?/") {
        Some(rest) => match rest.strip_prefix("unc/") {
            Some(share) => format!("//{share}"),
            None => rest.to_owned(),
        },
        None => path,
    };
    path.trim_end_matches('/').to_owned()
}

/// FNV-1a.
pub fn hash(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Compares with `*` and `?`.
pub fn matches(pattern: &str, text: &str) -> bool {
    let (pattern, text): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), text.chars().collect());
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if let Some((at, from)) = star {
            star = Some((at, from + 1));
            p = at + 1;
            t = from + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

impl Root {
    fn excludes(&self, path: &str) -> bool {
        let mut end = 0;
        path.split('/').any(|part| {
            end += part.len();
            let whole = &path[..end];
            end += 1;
            part == ".ltf folder sync"
                || (part.starts_with(".ltf-") && part.ends_with(".tmp"))
                || self.exclude.iter().any(|pattern| {
                    matches(pattern, if pattern.contains('/') { whole } else { part })
                })
        })
    }

    /// For what is in it; `path` starts here. `look` tells size and time.
    fn inside(
        &self,
        path: &str,
        dir: bool,
        link: bool,
        look: &mut dyn FnMut() -> Option<(u64, i64)>,
    ) -> Option<Badge> {
        if self.excludes(path) {
            return None;
        }
        let hash = hash(path.as_bytes());
        let known = self
            .known
            .binary_search_by_key(&hash, |known| known.hash)
            .ok()
            .map(|at| self.known[at]);
        if known.is_none() && (link || self.extras) {
            return None;
        }
        if self.badge == Badge::Off {
            return Some(Badge::Off);
        }
        if self.failed.binary_search(&hash).is_ok() {
            return Some(Badge::Problem);
        }
        if self.pending.binary_search(&hash).is_ok() {
            return Some(Badge::Syncing);
        }
        let same = known.is_some_and(|known| match (known.size == FOLDER, dir) {
            (true, true) => true,
            (false, false) => {
                !self.near
                    || look().is_none_or(|(size, time)| {
                        size == known.size && time.abs_diff(known.time) <= 2
                    })
            }
            _ => false,
        });
        Some(if same { Badge::InSync } else { Badge::Syncing })
    }
}

/// The badge of a file or folder, if it has one.
pub fn find(
    roots: &[Root],
    path: &str,
    dir: bool,
    link: bool,
    look: &mut dyn FnMut() -> Option<(u64, i64)>,
) -> Option<Badge> {
    let path = normal(path);
    roots
        .iter()
        .filter_map(|root| {
            root.paths.iter().find_map(|top| {
                let rest = path.strip_prefix(top.as_str())?;
                if rest.is_empty() {
                    return Some(Some(root.badge));
                }
                let inside = rest.strip_prefix('/')?;
                Some(root.inside(inside, dir, link, look))
            })?
        })
        .max()
}

fn put(data: &mut Vec<u8>, number: u64) {
    data.extend(number.to_le_bytes());
}

fn put_texts(data: &mut Vec<u8>, texts: &[String]) {
    put(data, texts.len() as u64);
    for text in texts {
        put(data, text.len() as u64);
        data.extend(text.as_bytes());
    }
}

fn put_all(data: &mut Vec<u8>, numbers: &[u64]) {
    put(data, numbers.len() as u64);
    numbers.iter().for_each(|number| put(data, *number));
}

pub fn write(roots: &[Root]) -> Vec<u8> {
    let mut data = Vec::new();
    put(&mut data, u64::from(MARK));
    put(&mut data, roots.len() as u64);
    for root in roots {
        put_texts(&mut data, &root.paths);
        put(&mut data, root.badge as u64);
        put(&mut data, u64::from(root.near));
        put(&mut data, u64::from(root.extras));
        put_texts(&mut data, &root.exclude);
        put(&mut data, root.known.len() as u64);
        for known in &root.known {
            put(&mut data, known.hash);
            put(&mut data, known.size);
            put(&mut data, known.time as u64);
        }
        put_all(&mut data, &root.failed);
        put_all(&mut data, &root.pending);
    }
    data
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn number(&mut self) -> Option<u64> {
        let (first, rest) = self.0.split_first_chunk::<8>()?;
        self.0 = rest;
        Some(u64::from_le_bytes(*first))
    }

    /// A count of things that take at least `size` bytes each: never more
    /// than there can be, as it decides how much memory is taken.
    fn count(&mut self, size: usize) -> Option<usize> {
        let count = usize::try_from(self.number()?).ok()?;
        (count <= self.0.len() / size).then_some(count)
    }

    fn texts(&mut self) -> Option<Vec<String>> {
        (0..self.count(8)?)
            .map(|_| {
                let length = self.count(1)?;
                let (text, rest) = self.0.split_at(length);
                self.0 = rest;
                String::from_utf8(text.to_vec()).ok()
            })
            .collect()
    }

    fn all(&mut self) -> Option<Vec<u64>> {
        (0..self.count(8)?).map(|_| self.number()).collect()
    }
}

/// Nothing when it is damaged. There can be more after the end.
pub fn read(data: &[u8]) -> Option<Vec<Root>> {
    let mut data = Reader(data);
    if data.number()? != u64::from(MARK) {
        return None;
    }
    (0..data.count(64)?)
        .map(|_| {
            let paths = data.texts()?;
            let badge = data.number()?;
            Some(Root {
                paths,
                badge: Badge::ALL.into_iter().find(|one| *one as u64 == badge)?,
                near: data.number()? == 1,
                extras: data.number()? == 1,
                exclude: data.texts()?,
                known: (0..data.count(24)?)
                    .map(|_| {
                        Some(Known {
                            hash: data.number()?,
                            size: data.number()?,
                            time: data.number()? as i64,
                        })
                    })
                    .collect::<Option<_>>()?,
                failed: data.all()?,
                pending: data.all()?,
            })
        })
        .collect()
}

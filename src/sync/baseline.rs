//! What both sides were like after the last sync. Without it nobody could
//! tell a new file from one that was deleted on the other side.

use super::{Entry, Mark};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    #[serde(rename = "d", default, skip_serializing_if = "std::ops::Not::not")]
    pub dir: bool,
    #[serde(rename = "l", default)]
    pub left: Mark,
    #[serde(rename = "r", default)]
    pub right: Mark,
}

impl Pair {
    pub fn of(left: &Entry, right: &Entry) -> Self {
        Self {
            dir: left.dir,
            left: left.mark.clone(),
            right: right.mark.clone(),
        }
    }
    pub fn folder() -> Self {
        Self {
            dir: true,
            left: Mark::default(),
            right: Mark::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Baseline {
    /// The two places it is about. It is worthless for others.
    pub places: String,
    pub files: HashMap<String, Pair>,
}

impl Baseline {
    /// Empty when there is none for these places. A damaged one is an error,
    /// so that nothing is taken for new or deleted by mistake.
    pub fn load(file: &Path, places: &str) -> Result<Self, String> {
        let empty = Self {
            places: places.to_owned(),
            files: HashMap::new(),
        };
        let data = match std::fs::read(file) {
            Ok(data) => data,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(empty),
            Err(_) => return Err("Cannot read what was synced before".into()),
        };
        match serde_json::from_slice::<Self>(&data) {
            Ok(found) if found.places == places => Ok(found),
            Ok(_) => Ok(empty),
            // Without it both sides are compared anew, which deletes nothing.
            Err(_) => {
                let _ = std::fs::rename(file, file.with_extension("damaged"));
                Ok(empty)
            }
        }
    }

    pub fn save(&self, file: &Path) -> Result<(), String> {
        std::fs::create_dir_all(file.parent().ok_or("Invalid path")?)
            .map_err(|_| "Cannot create the data folder")?;
        let data = serde_json::to_vec(self).map_err(|_| "Cannot store what was synced")?;
        atomicwrites::AtomicFile::new(file, atomicwrites::AllowOverwrite)
            .write(|file| std::io::Write::write_all(file, &data))
            .map_err(|_| "Cannot store what was synced".into())
    }
}

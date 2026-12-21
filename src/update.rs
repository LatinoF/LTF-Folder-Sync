//! Updates from the releases of the GitHub repository. A release carries the
//! executable and a file with its SHA-256; the download is installed only
//! when the two match.

use serde_json::Value;
use std::path::{Path, PathBuf};

const LATEST: &str = "https://api.github.com/repos/LatinoF/LTF-Folder-Sync/releases/latest";
/// Name of the executable in each release.
const ASSET: &str = "LTF-Folder-Sync.exe";
/// The executable that was replaced, removed at the next start.
const REPLACED: &str = "LTF-Folder-Sync.old.exe";

/// Before the number of the process that was updated.
pub const ARGUMENT: &str = "--after-update";
/// Starts in the tray, where the updated copy was.
pub const HIDDEN: &str = "--hidden";

/// A newer version on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub executable: String,
    pub checksum: String,
}

/// "v1.2.3" or "1.2.3" as numbers.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim().trim_start_matches(['v', 'V']).split('.');
    let mut next = || parts.next()?.parse::<u64>().ok();
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// The release described by the GitHub answer, when it is newer than
/// `current` and carries both files.
fn newer_release(answer: &Value, current: &str) -> Option<Release> {
    let tag = answer["tag_name"].as_str()?;
    if answer["draft"].as_bool() == Some(true) || answer["prerelease"].as_bool() == Some(true) {
        return None;
    }
    if parse_version(tag)? <= parse_version(current)? {
        return None;
    }
    let link = |name: &str| {
        answer["assets"].as_array()?.iter().find_map(|asset| {
            if asset["name"].as_str()?.eq_ignore_ascii_case(name) {
                asset["browser_download_url"].as_str().map(str::to_owned)
            } else {
                None
            }
        })
    };
    Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_owned(),
        executable: link(ASSET)?,
        checksum: link(&format!("{ASSET}.sha256"))?,
    })
}

/// Where to ask; debug tests answer themselves.
fn latest() -> String {
    #[cfg(debug_assertions)]
    if let Ok(link) = std::env::var("LTF_UPDATE_URL") {
        return link;
    }
    LATEST.into()
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent(concat!("LTF Folder Sync/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|_| "Cannot check for updates".into())
}

/// Ask GitHub for the latest release; `None` when this version is current.
pub fn check() -> Result<Option<Release>, String> {
    let answer = client()?
        .get(latest())
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|_| "Cannot reach GitHub to check for updates")?;
    // No release published yet.
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !answer.status().is_success() {
        return Err(format!(
            "GitHub answered {} to the update check",
            answer.status().as_u16()
        ));
    }
    let answer = answer
        .json::<Value>()
        .map_err(|_| "Unexpected answer from GitHub")?;
    Ok(newer_release(&answer, env!("CARGO_PKG_VERSION")))
}

/// The checksum file holds the hash, optionally followed by the file name.
fn expected_hash(text: &str) -> Option<String> {
    let hash = text.split_whitespace().next()?.to_ascii_lowercase();
    (hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(hash)
}

fn hash_of(data: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, data)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Download the release next to `executable` and check it. Returns the
/// downloaded file, ready for [install].
pub fn download(release: &Release, executable: &Path) -> Result<PathBuf, String> {
    let client = client()?;
    let fetch = |link: &str| -> Result<Vec<u8>, String> {
        let answer = client
            .get(link)
            .send()
            .and_then(reqwest::blocking::Response::error_for_status)
            .map_err(|_| "Cannot download the update")?;
        Ok(answer
            .bytes()
            .map_err(|_| "The update download was interrupted")?
            .to_vec())
    };
    let expected = expected_hash(&String::from_utf8_lossy(&fetch(&release.checksum)?))
        .ok_or("The update has no valid checksum")?;
    let data = fetch(&release.executable)?;
    if hash_of(&data) != expected {
        return Err("The downloaded update is damaged; nothing was changed".into());
    }
    let target = executable.with_extension("exe.download");
    std::fs::write(&target, data).map_err(|_| "Cannot save the update next to the app")?;
    Ok(target)
}

/// Put the downloaded file in place of the running executable. Windows lets
/// a running program be renamed, not overwritten, so it steps aside first.
pub fn install(downloaded: &Path, executable: &Path) -> Result<(), String> {
    let folder = executable.parent().ok_or("Invalid app folder")?;
    let replaced = folder.join(REPLACED);
    if replaced.exists() && std::fs::remove_file(&replaced).is_err() {
        return Err("An earlier update is still being finished; restart the app first".into());
    }
    std::fs::rename(executable, &replaced).map_err(|_| "Cannot replace the app")?;
    if std::fs::rename(downloaded, executable).is_err() {
        // Back as it was.
        let _ = std::fs::rename(&replaced, executable);
        return Err("Cannot replace the app".into());
    }
    Ok(())
}

/// Remove what an update left behind, once the new version runs.
pub fn clean_up(executable: &Path) {
    if let Some(folder) = executable.parent() {
        let _ = std::fs::remove_file(folder.join(REPLACED));
        let _ = std::fs::remove_file(executable.with_extension("exe.download"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str) -> Value {
        serde_json::json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name": "LTF-Folder-Sync.exe", "browser_download_url": "https://x/exe"},
                {"name": "LTF-Folder-Sync.exe.sha256", "browser_download_url": "https://x/sum"}
            ]
        })
    }

    #[test]
    fn only_newer_complete_releases_count() {
        assert_eq!(parse_version("v1.29.0"), Some((1, 29, 0)));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        let release = newer_release(&answer("v1.10.0"), "1.9.9").unwrap();
        assert_eq!(release.version, "1.10.0");
        assert_eq!(release.checksum, "https://x/sum");
        assert!(newer_release(&answer("v1.9.9"), "1.9.9").is_none());
        assert!(newer_release(&answer("v1.9.0"), "1.10.0").is_none());
        let mut partial = answer("v2.0.0");
        partial["assets"].as_array_mut().unwrap().pop();
        assert!(newer_release(&partial, "1.0.0").is_none());
        let mut early = answer("v2.0.0");
        early["prerelease"] = true.into();
        assert!(newer_release(&early, "1.0.0").is_none());
    }

    #[test]
    fn checksum_file_is_read_with_or_without_a_name() {
        let hash = hash_of(b"abc");
        assert_eq!(
            hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let line = format!("{} *LTF-Folder-Sync.exe", hash.to_uppercase());
        assert_eq!(expected_hash(&line), Some(hash.clone()));
        assert_eq!(expected_hash(&hash), Some(hash));
        assert_eq!(expected_hash("xyz"), None);
    }

    /// Downloads the published release into a temporary folder. Run with
    /// `--ignored`.
    #[test]
    #[ignore]
    fn the_published_release_can_be_downloaded() {
        let answer = client()
            .unwrap()
            .get(LATEST)
            .send()
            .unwrap()
            .json::<Value>()
            .unwrap();
        let release = newer_release(&answer, "0.0.1").unwrap();
        let folder = tempfile::tempdir().unwrap();
        let file = download(&release, &folder.path().join(ASSET)).unwrap();
        println!(
            "{} {}",
            release.version,
            std::fs::metadata(file).unwrap().len()
        );
    }

    #[test]
    fn install_swaps_the_files_and_clean_up_removes_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let executable = folder.path().join("LTF-Folder-Sync.exe");
        let downloaded = executable.with_extension("exe.download");
        std::fs::write(&executable, b"old").unwrap();
        std::fs::write(&downloaded, b"new").unwrap();
        install(&downloaded, &executable).unwrap();
        assert_eq!(std::fs::read(&executable).unwrap(), b"new");
        assert_eq!(std::fs::read(folder.path().join(REPLACED)).unwrap(), b"old");
        assert!(!downloaded.exists());
        clean_up(&executable);
        assert!(!folder.path().join(REPLACED).exists());
    }
}

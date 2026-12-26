//! Folders on this PC, network drives, and shares.

use super::{
    Control, Entry, Error, Kind, Listing, Mark, OWN_FOLDER, Result, Rules, Skipped, Store, crawl,
    join, unique,
};
use std::fs::Metadata;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

pub struct Local {
    root: PathBuf,
    /// Deleted and replaced files are kept for a while.
    keep: bool,
}

const KEPT_DAYS: u64 = 30;
const READ_ONLY: u32 = 1;

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn mark(data: &Metadata) -> Mark {
    if data.is_dir() {
        return Mark::default();
    }
    // Windows counts tenths of a microsecond since 1601.
    let time = data.last_write_time();
    Mark {
        size: data.len(),
        time: (time / 10_000_000) as i64 - 11_644_473_600,
        tag: format!("{time:x}"),
    }
}

fn set_time(file: &Path, time: i64) -> std::io::Result<()> {
    let time = u64::try_from(time).unwrap_or_default();
    std::fs::File::options()
        .write(true)
        .open(file)?
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(time))
}

fn allow_writing(file: &Path) {
    if let Ok(data) = std::fs::metadata(file)
        && data.file_attributes() & READ_ONLY != 0
    {
        let mut rights = data.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        let _ = std::fs::set_permissions(file, rights);
    }
}

fn hide(folder: &Path) {
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, SetFileAttributesW};
    unsafe { SetFileAttributesW(wide(folder).as_ptr(), FILE_ATTRIBUTE_HIDDEN) };
}

/// Copies as the Explorer does, with attributes, and on the server when both
/// files are there.
fn copy(from: &Path, to: &Path, control: &Arc<Control>) -> Result<()> {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::CopyFileExW;
    struct Progress<'a> {
        control: &'a Control,
        counted: u64,
    }
    unsafe extern "system" fn progress(
        _size: i64,
        done: i64,
        _stream_size: i64,
        _stream_done: i64,
        _stream: u32,
        _reason: u32,
        _from: HANDLE,
        _to: HANDLE,
        data: *const core::ffi::c_void,
    ) -> u32 {
        const CONTINUE: u32 = 0;
        const CANCEL: u32 = 1;
        let progress = unsafe { &mut *data.cast::<Progress>().cast_mut() };
        let done = done as u64;
        progress
            .control
            .bytes_done
            .fetch_add(done.saturating_sub(progress.counted), Ordering::Relaxed);
        progress.counted = progress.counted.max(done);
        if progress.control.cancel.load(Ordering::Relaxed) {
            CANCEL
        } else {
            CONTINUE
        }
    }
    let mut state = Progress {
        control,
        counted: 0,
    };
    let done = unsafe {
        CopyFileExW(
            wide(&long(from)).as_ptr(),
            wide(&long(to)).as_ptr(),
            Some(progress),
            (&raw mut state).cast(),
            std::ptr::null_mut(),
            0,
        )
    };
    if done == 0 {
        let error = std::io::Error::last_os_error();
        control
            .bytes_done
            .fetch_sub(state.counted, Ordering::Relaxed);
        control.check()?;
        return Err(error.into());
    }
    Ok(())
}

/// Paths over 260 characters need another form for functions of Windows. The
/// ones of Rust do that by themselves.
fn long(path: &Path) -> PathBuf {
    let text = path.as_os_str().to_string_lossy();
    if text.len() < 240 || text.starts_with(r"\\?\") {
        path.to_owned()
    } else if let Some(share) = text.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{share}"))
    } else {
        PathBuf::from(format!(r"\\?\{text}"))
    }
}

impl Local {
    pub fn new(root: impl Into<PathBuf>, keep: bool) -> Self {
        Self {
            root: root.into(),
            keep,
        }
    }

    fn full(&self, path: &str) -> PathBuf {
        let mut full = self.root.clone();
        full.extend(path.split('/').filter(|part| !part.is_empty()));
        full
    }

    fn own(&self, name: &str) -> Result<PathBuf> {
        let own = self.root.join(OWN_FOLDER);
        let new = !own.exists();
        std::fs::create_dir_all(own.join(name))?;
        if new {
            hide(&own);
        }
        Ok(own.join(name))
    }

    /// Fails when the file is not as `old` says.
    fn check(&self, file: &Path, old: Option<&Entry>) -> Result<()> {
        match (std::fs::symlink_metadata(file), old) {
            (Err(error), None) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            (Err(error), Some(_)) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(Error::changed())
            }
            (Err(error), _) => Err(error.into()),
            (Ok(data), Some(old)) if data.is_file() && self.unchanged(&old.mark, &mark(&data)) => {
                Ok(())
            }
            _ => Err(Error::changed()),
        }
    }

    /// Moves a file out of the way, to be found again for some time.
    fn put_away(&self, path: &str) -> Result<()> {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let folder = self.own("deleted")?.join(today);
        let mut target = folder.clone();
        target.extend(path.split('/'));
        std::fs::create_dir_all(target.parent().unwrap_or(&folder))?;
        if target.exists() {
            let time = chrono::Local::now().format("%H%M%S");
            let name = target
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            target.set_file_name(format!("{time}-{}-{name}", &unique()[..4]));
        }
        std::fs::rename(self.full(path), target)?;
        Ok(())
    }
}

impl Store for Local {
    fn list(&self, rules: &Rules, control: &Arc<Control>) -> Result<Listing> {
        match std::fs::metadata(&self.root) {
            Ok(data) if data.is_dir() => {}
            Ok(_) => {
                return Err(Error::fatal(format!(
                    "{} is not a folder",
                    self.root.display()
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::new(
                    Kind::Missing,
                    format!("{} was not found", self.root.display()),
                ));
            }
            Err(error) => {
                let error = Error::from(error);
                return Err(Error::fatal(format!(
                    "{}: {}",
                    self.root.display(),
                    error.text
                )));
            }
        }
        let listing = Mutex::new(Listing::default());
        crawl(4, String::new(), control, |folder: String| {
            let entries = match std::fs::read_dir(self.full(&folder)) {
                Ok(entries) => entries,
                // Not a part we may see, such as the folders of the system.
                Err(error)
                    if error.kind() == std::io::ErrorKind::PermissionDenied
                        && !folder.is_empty() =>
                {
                    let mut listing = listing.lock().unwrap();
                    listing.entries.remove(&super::key(&folder));
                    listing.skipped.push(Skipped {
                        path: folder,
                        reason: Some("No permission".into()),
                    });
                    return Ok(Vec::new());
                }
                Err(error) => return Err(error.into()),
            };
            let mut found = Vec::new();
            for entry in entries {
                let entry = entry?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    let path = join(&folder, &entry.file_name().to_string_lossy());
                    let reason = Some("The name is damaged".into());
                    listing
                        .lock()
                        .unwrap()
                        .skipped
                        .push(Skipped { path, reason });
                    continue;
                };
                let path = join(&folder, &name);
                let data = entry.metadata()?;
                if data.file_type().is_symlink() {
                    // It can lead anywhere, also in circles.
                    listing
                        .lock()
                        .unwrap()
                        .skipped
                        .push(Skipped { path, reason: None });
                    continue;
                }
                let dir = data.is_dir();
                let item = Entry {
                    path: path.clone(),
                    dir,
                    mark: mark(&data),
                    id: String::new(),
                };
                if listing.lock().unwrap().add(rules, item) && dir {
                    found.push(path);
                }
            }
            Ok(found)
        })?;
        Ok(listing.into_inner().unwrap())
    }

    fn folders(&self, path: &str) -> Result<Vec<String>> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(self.full(path))? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                found.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        Ok(found)
    }

    fn make_root(&self) -> Result<()> {
        std::fs::create_dir_all(&self.root).map_err(|error| {
            Error::fatal(format!(
                "{} cannot be created: {error}",
                self.root.display()
            ))
        })
    }

    fn make_folder(&self, path: &str) -> Result<()> {
        match std::fs::create_dir(self.full(path)) {
            Err(error)
                if error.kind() == std::io::ErrorKind::AlreadyExists
                    && self.full(path).is_dir() =>
            {
                Ok(())
            }
            done => Ok(done?),
        }
    }

    fn get(&self, entry: &Entry, to: &Path, control: &Arc<Control>) -> Result<()> {
        copy(&self.full(&entry.path), to, control)
    }

    fn put(
        &self,
        path: &str,
        from: &Path,
        time: i64,
        old: Option<&Entry>,
        control: &Arc<Control>,
    ) -> Result<Mark> {
        let target = self.full(path);
        self.check(&target, old)?;
        let scratch = self.own("temp")?;
        let ready = if from.starts_with(&scratch) {
            from.to_owned()
        } else {
            let ready = scratch.join(unique());
            if let Err(error) = copy(from, &ready, control) {
                allow_writing(&ready);
                let _ = std::fs::remove_file(&ready);
                return Err(error);
            }
            ready
        };
        let placed = (|| {
            let there = mark(&std::fs::metadata(&ready)?);
            if (there.time - time).abs() > 2 {
                allow_writing(&ready);
                set_time(&ready, time)?;
            }
            // Again, since the copy can have taken long.
            self.check(&target, old)?;
            if old.is_some() {
                allow_writing(&target);
                if self.keep {
                    self.put_away(path)?;
                }
            }
            std::fs::rename(&ready, &target)?;
            Ok(mark(&std::fs::metadata(&target)?))
        })();
        if placed.is_err() {
            allow_writing(&ready);
            let _ = std::fs::remove_file(&ready);
        }
        placed
    }

    fn delete(&self, entry: &Entry) -> Result<()> {
        let target = self.full(&entry.path);
        if entry.dir {
            return match std::fs::remove_dir(&target) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                done => Ok(done?),
            };
        }
        if !target.exists() {
            return Ok(());
        }
        self.check(&target, Some(entry))?;
        allow_writing(&target);
        if self.keep {
            return self.put_away(&entry.path);
        }
        Ok(std::fs::remove_file(target)?)
    }

    fn rename(&self, entry: &Entry, to: &str) -> Result<Mark> {
        let from = self.full(&entry.path);
        let to = self.full(to);
        self.check(&from, Some(entry))?;
        self.check(&to, None)?;
        std::fs::rename(from, &to)?;
        Ok(mark(&std::fs::metadata(to)?))
    }

    fn inside(&self, path: &str) -> Result<Vec<Entry>> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(self.full(path))? {
            let entry = entry?;
            let data = entry.metadata()?;
            found.push(Entry {
                path: join(path, &entry.file_name().to_string_lossy()),
                dir: data.is_dir(),
                mark: if data.is_dir() {
                    Mark::default()
                } else {
                    mark(&data)
                },
                id: String::new(),
            });
        }
        Ok(found)
    }

    fn single(&self, path: &str) -> Result<Entry> {
        let data = std::fs::metadata(self.full(path))?;
        Ok(Entry {
            path: path.to_owned(),
            dir: data.is_dir(),
            mark: if data.is_dir() {
                Mark::default()
            } else {
                mark(&data)
            },
            id: String::new(),
        })
    }

    fn read(&self, entry: &Entry, start: u64, length: u64) -> Result<Vec<u8>> {
        use std::io::{Read, Seek};
        let mut file = std::fs::File::open(self.full(&entry.path))?;
        file.seek(std::io::SeekFrom::Start(start))?;
        let mut data = Vec::new();
        file.take(length).read_to_end(&mut data)?;
        Ok(data)
    }

    fn shift(&self, entry: &Entry, to: &str) -> Result<()> {
        Ok(std::fs::rename(self.full(&entry.path), self.full(to))?)
    }

    fn file(&self, path: &str) -> Option<PathBuf> {
        Some(self.full(path))
    }

    fn look(&self, path: &str) -> Option<Result<Mark>> {
        Some(
            std::fs::metadata(self.full(path))
                .map(|data| mark(&data))
                .map_err(Into::into),
        )
    }

    fn scratch(&self) -> Option<PathBuf> {
        self.own("temp").ok()
    }

    fn tidy(&self) {
        let own = self.root.join(OWN_FOLDER);
        let old = |file: &Path, days: u64| {
            std::fs::metadata(file)
                .and_then(|data| data.created())
                .ok()
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age.as_secs() > days * 86_400)
        };
        let inside = |name: &str| {
            std::fs::read_dir(own.join(name))
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
        };
        for file in inside("temp").filter(|file| old(file, 1)) {
            allow_writing(&file);
            let _ = std::fs::remove_file(file);
        }
        for day in inside("deleted").filter(|day| old(day, KEPT_DAYS)) {
            let _ = std::fs::remove_dir_all(day);
        }
        // Only what is empty by now.
        for folder in [own.join("temp"), own.join("deleted"), own] {
            let _ = std::fs::remove_dir(folder);
        }
    }

    fn windows_names(&self) -> bool {
        true
    }
}

/// Signs in to a share such as `\\server\share`.
pub fn connect(share: &str, user: &str, password: &str) -> Result<()> {
    use windows_sys::Win32::NetworkManagement::WNet::{
        CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_DISK, WNetAddConnection2W,
    };
    let text = |value: &str| value.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (mut name, user_name, secret) = (
        text(share.trim_end_matches('\\')),
        text(user),
        text(password),
    );
    let mut place: NETRESOURCEW = unsafe { std::mem::zeroed() };
    place.dwType = RESOURCETYPE_DISK;
    place.lpRemoteName = name.as_mut_ptr();
    let pointer = |value: &str, text: &Vec<u16>| {
        if value.is_empty() {
            std::ptr::null()
        } else {
            text.as_ptr()
        }
    };
    let result = unsafe {
        WNetAddConnection2W(
            &place,
            pointer(password, &secret),
            pointer(user, &user_name),
            CONNECT_TEMPORARY,
        )
    };
    match result {
        0 => Ok(()),
        // Windows allows one user for each server, and somebody is signed in.
        1219 if std::fs::read_dir(share).is_ok() => Ok(()),
        1219 => Err(Error::fatal(
            "Windows is already connected to this server as another user",
        )),
        5 | 86 | 1326 => Err(Error::fatal("Wrong user name or password")),
        53 | 67 => Err(Error::fatal(format!("{share} was not found"))),
        code => Err(Error::fatal(
            std::io::Error::from_raw_os_error(code as i32).to_string(),
        )),
    }
}

/// The shared folders of a server, like `\\\\server`, without the hidden ones.
/// With a user name, Windows signs in to the server first.
pub fn shares(server: &str, user: &str, password: &str) -> Result<Vec<String>> {
    use windows_sys::Win32::NetworkManagement::NetManagement::{
        MAX_PREFERRED_LENGTH, NetApiBufferFree,
    };
    use windows_sys::Win32::NetworkManagement::WNet::{
        CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_ANY, WNetAddConnection2W,
    };
    use windows_sys::Win32::Storage::FileSystem::{NetShareEnum, SHARE_INFO_1, STYPE_DISKTREE};
    let text = |value: &str| value.encode_utf16().chain([0]).collect::<Vec<u16>>();
    if server.trim_start_matches('\\').is_empty() {
        return Err(Error::other("Enter the name of the server first"));
    }
    if !user.is_empty() {
        let (mut name, user, secret) =
            (text(&format!("{server}\\IPC$")), text(user), text(password));
        let mut place: NETRESOURCEW = unsafe { std::mem::zeroed() };
        place.dwType = RESOURCETYPE_ANY;
        place.lpRemoteName = name.as_mut_ptr();
        match unsafe {
            WNetAddConnection2W(&place, secret.as_ptr(), user.as_ptr(), CONNECT_TEMPORARY)
        } {
            // Already connected, maybe as another user, which is tried below.
            0 | 1219 => {}
            5 | 86 | 1326 => return Err(Error::other("Wrong user name or password")),
            53 | 67 => return Err(Error::other(format!("{server} was not found"))),
            _ => {}
        }
    }
    let name = text(server);
    let mut buffer: *mut u8 = std::ptr::null_mut();
    let (mut read, mut total) = (0u32, 0u32);
    let result = unsafe {
        NetShareEnum(
            name.as_ptr(),
            1,
            &mut buffer,
            MAX_PREFERRED_LENGTH,
            &mut read,
            &mut total,
            std::ptr::null_mut(),
        )
    };
    let mut found = Vec::new();
    if result == 0 && !buffer.is_null() {
        let infos =
            unsafe { std::slice::from_raw_parts(buffer.cast::<SHARE_INFO_1>(), read as usize) };
        for info in infos {
            // The low bits tell the kind; special ones have more set.
            if info.shi1_type == STYPE_DISKTREE && !info.shi1_netname.is_null() {
                let name = unsafe { widestring(info.shi1_netname) };
                if !name.ends_with('$') {
                    found.push(name);
                }
            }
        }
    }
    if !buffer.is_null() {
        unsafe { NetApiBufferFree(buffer.cast()) };
    }
    match result {
        0 => {
            found.sort_by_key(|name| name.to_lowercase());
            Ok(found)
        }
        5 => Err(Error::other(
            "Enter a user name and password to see the shares",
        )),
        53 | 67 | 2114 => Err(Error::other(format!("{server} was not found"))),
        code => Err(Error::other(
            std::io::Error::from_raw_os_error(code as i32).to_string(),
        )),
    }
}

/// Text that Windows ends with a zero.
unsafe fn widestring(text: *const u16) -> String {
    let mut length = 0;
    while unsafe { *text.add(length) } != 0 {
        length += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shares_of_a_server_are_listed() {
        assert!(super::shares("", "", "").is_err());
        // This PC may share nothing, but it answers.
        let found = super::shares(r"\\localhost", "", "").unwrap();
        assert!(found.iter().all(|name| !name.ends_with('$')));
    }
}

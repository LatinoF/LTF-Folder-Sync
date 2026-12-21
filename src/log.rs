//! app.log in the app data folder: what the app did since it started. Never
//! write secrets or personal data to it.

use std::io::Write;
use std::sync::Mutex;

struct Log {
    file: Option<std::fs::File>,
    lines: usize,
}

/// The log never grows without end.
const MOST: usize = 20_000;
static LOG: Mutex<Option<Log>> = Mutex::new(None);

/// Adds to the log. Two processes write to it, always at its end.
pub fn join() {
    let file = crate::settings::config_path().ok().and_then(|path| {
        let _ = std::fs::create_dir_all(path.parent()?);
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path.with_file_name("app.log"))
            .ok()
    });
    if let Ok(mut log) = LOG.lock() {
        *log = Some(Log { file, lines: 0 });
    }
}

/// Begins a new log.
pub fn start() {
    if let Ok(path) = crate::settings::config_path() {
        let _ = std::fs::remove_file(path.with_file_name("app.log"));
    }
    join();
    line(concat!("LTF Folder Sync ", env!("CARGO_PKG_VERSION")));
}

pub fn line(text: &str) {
    let mut time: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time) };
    if let Ok(mut log) = LOG.lock()
        && let Some(log) = log.as_mut()
        && log.lines < MOST
        && let Some(file) = log.file.as_mut()
    {
        log.lines += 1;
        let _ = writeln!(
            file,
            "{:02}:{:02}:{:02}.{:03} {text}",
            time.wHour, time.wMinute, time.wSecond, time.wMilliseconds
        );
    }
}

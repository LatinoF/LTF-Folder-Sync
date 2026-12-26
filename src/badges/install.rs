//! Puts the badges into Explorer, and takes them out again. Windows wants
//! them in the part of the registry for all users, so the app starts itself
//! once more as an administrator for it.

use super::status::{Badge, CLASSES};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, FILETIME, GetLastError, HWND};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

/// Asks for one of the two when the app is started as an administrator.
const ON: &str = "--badges-on";
const OFF: &str = "--badges-off";

const LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ltf-badges.dll"));
const ICONS: [&[u8]; 4] = [
    include_bytes!("../../assets/badges/off.ico"),
    include_bytes!("../../assets/badges/in-sync.ico"),
    include_bytes!("../../assets/badges/syncing.ico"),
    include_bytes!("../../assets/badges/problem.ico"),
];
const LIST: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellIconOverlayIdentifiers";

/// Windows takes the first 15 of all programs by their names, so everybody
/// starts with spaces.
fn listed(badge: Badge) -> String {
    format!("{LIST}\\  LTF Folder Sync {}", badge as usize)
}

fn class(badge: Badge) -> String {
    let (a, b, c, d) = CLASSES[badge as usize - 1];
    let end: String = d[2..].iter().map(|byte| format!("{byte:02X}")).collect();
    format!("{{{a:08X}-{b:04X}-{c:04X}-{:02X}{:02X}-{end}}}", d[0], d[1])
}

/// Whether Explorer knows the badges, or will after its next start.
pub fn is_on() -> bool {
    // Debug builds only: for tests, which must not change Windows.
    if crate::settings::is_separate() {
        return std::env::var_os("LTF_BADGES").is_some();
    }
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    Badge::ALL
        .into_iter()
        .all(|badge| machine.open_subkey(listed(badge)).is_ok())
}

/// Windows has the pictures of an earlier version. Only an administrator can
/// change them.
pub fn is_old() -> bool {
    if crate::settings::is_separate() {
        return std::env::var_os("LTF_BADGES").is_some_and(|value| value == "old");
    }
    is_on()
        && folder().is_ok_and(|folder| {
            Badge::ALL
                .into_iter()
                .any(|badge| !folder.join(badge.icon()).exists())
        })
}

/// The process with the desktop and the taskbar.
pub fn explorer() -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(GetShellWindow(), &mut id) };
    id
}

/// Explorer started before the badges were switched on, and only looks for
/// them then.
pub fn waits_for_explorer() -> bool {
    if crate::settings::is_separate() {
        return std::env::var_os("LTF_BADGES").is_some_and(|value| value == "new");
    }
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(added) = machine
        .open_subkey(listed(Badge::Problem))
        .and_then(|key| key.query_info())
    else {
        return false;
    };
    let whole =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let none = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut started, mut other) = (none, [none; 3]);
    let [ended, kernel, user] = &mut other;
    let known = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, explorer());
        let known =
            !process.is_null() && GetProcessTimes(process, &mut started, ended, kernel, user) != 0;
        if !process.is_null() {
            CloseHandle(process);
        }
        known
    };
    let added = FILETIME {
        dwLowDateTime: added.last_write_time.dwLowDateTime,
        dwHighDateTime: added.last_write_time.dwHighDateTime,
    };
    known && whole(started) < whole(added)
}

/// Asks for an administrator and waits until it is done.
pub fn ask(on: bool, window: isize) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    let failed = || "The badges could not be changed".to_owned();
    if crate::settings::is_separate() {
        return Err(failed());
    }
    let text = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let app = std::env::current_exe().map_err(|_| failed())?;
    let (verb, app) = (text("runas"), super::wide(&app));
    let argument = text(if on { ON } else { OFF });
    unsafe {
        let mut start: SHELLEXECUTEINFOW = std::mem::zeroed();
        start.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        start.fMask = SEE_MASK_NOCLOSEPROCESS;
        start.hwnd = window as HWND;
        start.lpVerb = verb.as_ptr();
        start.lpFile = app.as_ptr();
        start.lpParameters = argument.as_ptr();
        if ShellExecuteExW(&mut start) == 0 {
            return Err(if GetLastError() == ERROR_CANCELLED {
                "This needs the approval of an administrator".into()
            } else {
                failed()
            });
        }
        let mut code = 1;
        if !start.hProcess.is_null() {
            WaitForSingleObject(start.hProcess, INFINITE);
            GetExitCodeProcess(start.hProcess, &mut code);
            CloseHandle(start.hProcess);
        }
        if code == 0 { Ok(()) } else { Err(failed()) }
    }
}

/// Does what `ask` started the app for. Returns how it went, if it was that.
pub fn carry_out() -> Option<i32> {
    let work = match std::env::args().nth(1)?.as_str() {
        ON => add,
        OFF => remove,
        _ => return None,
    };
    Some(i32::from(work().is_err()))
}

/// Every program with a window to open files loads what is in here, also
/// those of administrators: so it has to be a folder that only they can
/// change. The variable for it could be anything.
fn folder() -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};
    let mut path = std::ptr::null_mut();
    unsafe {
        if SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, std::ptr::null_mut(), &mut path) != 0 {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        // A few bytes that stay until this short process ends.
        let length = (0..).take_while(|at| *path.add(*at) != 0).count();
        let path = std::ffi::OsString::from_wide(std::slice::from_raw_parts(path, length));
        Ok(PathBuf::from(path).join("LTF Folder Sync Badges"))
    }
}

fn add() -> std::io::Result<()> {
    let folder = folder()?;
    std::fs::create_dir_all(&folder)?;
    let put = |name: &str, data: &[u8]| {
        let file = folder.join(name);
        // Explorer has the ones that are there open.
        if std::fs::read(&file).is_ok_and(|there| there == data) {
            return Ok(file);
        }
        std::fs::write(&file, data).map(|()| file)
    };
    for (badge, icon) in Badge::ALL.into_iter().zip(ICONS) {
        put(badge.icon(), icon)?;
    }
    // Another version gets another name, as the old one is in use.
    let hash = super::status::hash(LIBRARY);
    let library = put(&format!("ltf-badges-{hash:016x}.dll"), LIBRARY)?;
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    for badge in Badge::ALL {
        let class = class(badge);
        let path = format!(r"SOFTWARE\Classes\CLSID\{class}");
        let (key, _) = machine.create_subkey(&path)?;
        key.set_value("", &"LTF Folder Sync badge")?;
        let (server, _) = machine.create_subkey(format!(r"{path}\InprocServer32"))?;
        server.set_value("", &library.as_os_str())?;
        server.set_value("ThreadingModel", &"Apartment")?;
    }
    // Last, as `is_on` looks here.
    for badge in Badge::ALL {
        let (key, _) = machine.create_subkey(listed(badge))?;
        key.set_value("", &class(badge))?;
    }
    Ok(())
}

fn remove() -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    for badge in Badge::ALL {
        for key in [
            listed(badge),
            format!(r"SOFTWARE\Classes\CLSID\{}", class(badge)),
        ] {
            match machine.delete_subkey_all(key) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    let folder = folder()?;
    let later = |path: &std::path::Path| unsafe {
        MoveFileExW(
            super::wide(path).as_ptr(),
            std::ptr::null(),
            MOVEFILE_DELAY_UNTIL_REBOOT,
        );
    };
    for file in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        // Explorer still has them open.
        if std::fs::remove_file(file.path()).is_err() {
            later(&file.path());
        }
    }
    if folder.exists() && std::fs::remove_dir(&folder).is_err() {
        later(&folder);
    }
    Ok(())
}

#[cfg(test)]
pub fn library() -> &'static [u8] {
    LIBRARY
}

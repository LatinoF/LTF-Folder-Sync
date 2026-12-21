//! Keeps one background process and one window.

use crate::{link, startup, update};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM},
    System::Threading::CreateMutexW,
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GetClassNameW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SetForegroundWindow,
    },
};

const BACKGROUND: &str = "LTF.Folder.Sync.Background";
const WINDOW: &str = "LTF.Folder.Sync.Window";
/// Time for another copy to start or to end.
const PATIENCE: Duration = Duration::from_secs(4);

/// The handle to keep, or nothing when another process has the name.
fn take(name: &str) -> Option<HANDLE> {
    // Tests run next to the installed app.
    // Each has its own data folder, and must not wait for one that hangs.
    let kind = if crate::settings::is_separate() {
        let folder = crate::settings::config_path().unwrap_or_default();
        let mut hasher = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&folder, &mut hasher);
        format!(".Test{:x}\0", std::hash::Hasher::finish(&hasher))
    } else {
        "\0".to_owned()
    };
    let name: Vec<u16> = name.encode_utf16().chain(kind.encode_utf16()).collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if !handle.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(handle);
            return None;
        }
        Some(handle)
    }
}

/// Returns false when another background process already runs. The handle stays
/// open until the process ends, which releases the claim.
pub fn claim() -> bool {
    take(BACKGROUND).is_some()
}

unsafe extern "system" fn find(window: HWND, found: LPARAM) -> i32 {
    let mut title = [0u16; 128];
    let mut class = [0u16; 64];
    let (title, class) = unsafe {
        let title_length = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
        let class_length = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
        (
            String::from_utf16_lossy(&title[..title_length.max(0) as usize]),
            String::from_utf16_lossy(&class[..class_length.max(0) as usize]),
        )
    };
    if class == "WinUIDesktopWin32WindowClass" && crate::ui::is_window_title(&title) {
        unsafe { *(found as *mut HWND) = window };
        return 0;
    }
    1
}

fn find_window() -> HWND {
    let mut window: HWND = std::ptr::null_mut();
    unsafe { EnumWindows(Some(find), (&raw mut window) as LPARAM) };
    window
}

/// The window shows itself, since only it knows whether it is minimized.
pub fn bring_to_front(window: HWND) {
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(window, &mut id);
        AllowSetForegroundWindow(id);
        SetForegroundWindow(window);
        PostMessageW(window, link::SHOW, 0, 0);
    }
}

/// Starts the background process.
pub fn start_background() {
    let _ = std::env::current_exe()
        .and_then(|app| std::process::Command::new(app).arg(update::HIDDEN).spawn());
}

/// Readies this process to be the window. False when it is not needed, since
/// another window is open.
pub fn claim_window() -> bool {
    let started = Instant::now();
    while link::background().is_null() {
        // Free: nothing runs yet.
        if let Some(handle) = take(BACKGROUND) {
            if !handle.is_null() {
                unsafe { CloseHandle(handle) };
            }
            start_background();
            break;
        }
        if started.elapsed() > PATIENCE {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let started = Instant::now();
    loop {
        if take(WINDOW).is_some() {
            return true;
        }
        let window = find_window();
        // One that is fading out is about to free the name.
        if !window.is_null() && unsafe { IsWindowVisible(window) } != 0 {
            bring_to_front(window);
            return false;
        }
        if started.elapsed() > PATIENCE {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What this process was started for.
pub fn runs_in_background() -> bool {
    std::env::args().any(|argument| argument == startup::ARGUMENT || argument == update::HIDDEN)
}

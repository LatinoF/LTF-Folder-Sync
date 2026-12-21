//! The window opens where it was closed, at the same size and maximized or
//! not, and closing it fades it out as Windows does for other windows.

use serde::{Deserialize, Serialize};

/// Normal rectangle of the window in screen pixels, and whether it was
/// maximized.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub maximized: bool,
}

fn path() -> Result<std::path::PathBuf, String> {
    let settings = crate::settings::config_path()?;
    Ok(settings
        .parent()
        .ok_or("Cannot locate application settings")?
        .join("window.json"))
}

/// Where the window was last time.
pub fn load() -> Option<Placement> {
    serde_json::from_slice(&std::fs::read(path().ok()?).ok()?).ok()
}

fn save(placement: Placement) {
    if load() == Some(placement) {
        return;
    }
    if let (Ok(path), Ok(data)) = (path(), serde_json::to_vec(&placement)) {
        let _ = atomicwrites::AtomicFile::new(path, atomicwrites::AllowOverwrite)
            .write(|file| std::io::Write::write_all(file, &data));
    }
}

#[cfg(windows)]
mod native {
    use super::{Placement, save};
    use crate::link::{self, State};
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    };

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(window: HWND, attribute: u32, value: *const i32, size: u32)
        -> i32;
    }

    const ID: usize = 0x4c5447;
    const FADE_TIMER: usize = 0x4c54;
    /// Time for the fade of Windows before the window really closes.
    const FADE_MS: u32 = 250;
    const TRANSITIONS_FORCE_DISABLED: u32 = 3;
    const MINIMIZED: u32 = WM_APP + 0x392;
    static ATTACHED: AtomicBool = AtomicBool::new(false);
    /// The fade has played; the next close goes through.
    static CLOSING: AtomicBool = AtomicBool::new(false);
    /// Whether closing and minimizing leave the app in the tray.
    static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(true);
    static MINIMIZE_TO_TRAY: AtomicBool = AtomicBool::new(false);
    /// The window closes because it was minimized, or the whole app ends.
    static NO_EXIT: AtomicBool = AtomicBool::new(false);

    type Handler = Box<dyn Fn(State)>;
    thread_local! {
        static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn find(hwnd: HWND, found: LPARAM) -> i32 {
        let mut process = 0;
        let mut title = [0u16; 128];
        let length = unsafe {
            GetWindowThreadProcessId(hwnd, &mut process);
            if process != std::process::id() {
                return 1;
            }
            GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32)
        };
        if length > 0
            && crate::ui::is_window_title(&String::from_utf16_lossy(&title[..length as usize]))
        {
            unsafe { *(found as *mut HWND) = hwnd };
            return 0;
        }
        1
    }

    /// The window of this process, null before it exists.
    pub fn window() -> HWND {
        let mut hwnd: HWND = std::ptr::null_mut();
        unsafe { EnumWindows(Some(find), (&raw mut hwnd) as LPARAM) };
        hwnd
    }

    fn placement(hwnd: HWND) -> Option<Placement> {
        let mut current: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        current.length = size_of::<WINDOWPLACEMENT>() as u32;
        if unsafe { GetWindowPlacement(hwnd, &mut current) } == 0 {
            return None;
        }
        let show = current.showCmd as i32;
        let maximized = show == SW_SHOWMAXIMIZED
            || (show == SW_SHOWMINIMIZED && current.flags & WPF_RESTORETOMAXIMIZED != 0);
        let rect = current.rcNormalPosition;
        Some(Placement {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
            maximized,
        })
    }

    /// Save where the window is, while it is on screen.
    fn remember(hwnd: HWND) {
        let shown = unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 };
        if shown && let Some(current) = placement(hwnd) {
            save(current);
        }
    }

    unsafe extern "system" fn subclass(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        match msg {
            WM_COPYDATA => {
                if let Some(state) = unsafe { link::receive::<State>(lparam) } {
                    HANDLER.with_borrow(|handler| {
                        if let Some(handler) = handler {
                            handler(state);
                        }
                    });
                    return 1;
                }
            }
            link::SHOW => {
                unsafe {
                    if IsIconic(hwnd) != 0 {
                        ShowWindow(hwnd, SW_RESTORE);
                    }
                    SetForegroundWindow(hwnd);
                }
                return 0;
            }
            link::LEAVE => {
                NO_EXIT.store(true, Ordering::Relaxed);
                unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
                return 0;
            }
            WM_SIZE
                if wparam == SIZE_MINIMIZED as usize
                    && MINIMIZE_TO_TRAY.load(Ordering::Relaxed) =>
            unsafe {
                PostMessageW(hwnd, MINIMIZED, 0, 0);
            },
            MINIMIZED => {
                NO_EXIT.store(true, Ordering::Relaxed);
                unsafe {
                    ShowWindow(hwnd, SW_HIDE);
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                return 0;
            }
            WM_EXITSIZEMOVE | WM_SIZE => remember(hwnd),
            WM_CLOSE if !CLOSING.load(Ordering::Relaxed) => {
                remember(hwnd);
                if unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 } {
                    // Hiding plays the fade of Windows, which closing at once
                    // would cut short.
                    let enabled = 0i32;
                    unsafe {
                        DwmSetWindowAttribute(hwnd, TRANSITIONS_FORCE_DISABLED, &enabled, 4);
                        ShowWindow(hwnd, SW_HIDE);
                        SetTimer(hwnd, FADE_TIMER, FADE_MS, None);
                    }
                    return 0;
                }
            }
            WM_TIMER if wparam == FADE_TIMER => {
                unsafe {
                    KillTimer(hwnd, FADE_TIMER);
                }
                CLOSING.store(true, Ordering::Relaxed);
                unsafe {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                return 0;
            }
            WM_NCDESTROY => unsafe {
                RemoveWindowSubclass(hwnd, Some(subclass), ID);
            },
            _ => {}
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    /// Follows the window from now on. `handler` gets what the background
    /// process says. False while the window does not exist yet.
    pub fn attach(handler: impl Fn(State) + 'static) -> bool {
        if ATTACHED.load(Ordering::Relaxed) {
            return true;
        }
        let hwnd = window();
        if hwnd.is_null() || unsafe { SetWindowSubclass(hwnd, Some(subclass), ID, 0) } == 0 {
            return false;
        }
        HANDLER.set(Some(Box::new(handler)));
        ATTACHED.store(true, Ordering::Relaxed);
        set_icon(hwnd);
        true
    }

    /// The app's icon (resource 1 of the exe) in the title bar and taskbar.
    fn set_icon(hwnd: HWND) {
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
                let size = GetSystemMetrics(metric);
                let icon = LoadImageW(module, 1 as _, IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
                if !icon.is_null() {
                    SendMessageW(hwnd, WM_SETICON, kind as WPARAM, icon as LPARAM);
                }
            }
        }
    }

    /// Whether closing and minimizing leave the app in the tray.
    pub fn set_hiding(close: bool, minimize: bool) {
        CLOSE_TO_TRAY.store(close, Ordering::Relaxed);
        MINIMIZE_TO_TRAY.store(minimize, Ordering::Relaxed);
    }

    /// Whether the whole app ends with the window that was just closed.
    pub fn ends_app() -> bool {
        !NO_EXIT.load(Ordering::Relaxed) && !CLOSE_TO_TRAY.load(Ordering::Relaxed)
    }

    /// The app is about to end; its background process must stay ended.
    pub fn is_leaving() -> bool {
        NO_EXIT.load(Ordering::Relaxed)
    }
}

#[cfg(windows)]
pub use native::{attach, ends_app, is_leaving, set_hiding, window};

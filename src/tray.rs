//! Notification area icon: a click opens the window, a right click shows the
//! menu. Everything here runs on the thread of the background window.

use std::cell::Cell;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        Shell::{
            NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_RESPECT_QUIET_TIME,
            NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW,
            Shell_NotifyIconW,
        },
        WindowsAndMessaging::*,
    },
};

/// What the user did in the notification area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Open,
    SyncAll,
    Pause,
    Exit,
}

thread_local! {
    /// The icon on screen, 0 without one.
    static SHOWN: Cell<isize> = const { Cell::new(0) };
    /// The frames of the turning icon, loaded the first time.
    static FRAMES: std::cell::RefCell<Vec<isize>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Frames of the icon shown while a sync runs, see build.rs.
pub const FRAME_COUNT: usize = 8;
const FIRST_FRAME: usize = 101;

fn load_icon(hwnd: HWND, id: usize) -> isize {
    unsafe {
        // In the size of the taskbar.
        let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd).max(96));
        LoadImageW(
            GetModuleHandleW(std::ptr::null()),
            id as _,
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        ) as isize
    }
}

/// Shows a frame of the turning icon, or the app's icon again without one.
pub fn spin(hwnd: HWND, frame: Option<usize>) {
    let icon = SHOWN.get();
    if icon == 0 {
        return;
    }
    let shown = match frame {
        Some(frame) => FRAMES.with_borrow_mut(|frames| {
            if frames.is_empty() {
                frames.extend((0..FRAME_COUNT).map(|index| load_icon(hwnd, FIRST_FRAME + index)));
            }
            frames
                .get(frame % FRAME_COUNT)
                .copied()
                .filter(|frame| *frame != 0)
                .unwrap_or(icon)
        }),
        None => icon,
    };
    let mut data = icon_data(hwnd, shown);
    data.uFlags = NIF_ICON;
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

/// Sent by the icon to its window.
pub const MESSAGE: u32 = WM_APP + 0x391;
const OPEN_COMMAND: usize = 1;
const EXIT_COMMAND: usize = 2;
const SYNC_COMMAND: usize = 3;
const PAUSE_COMMAND: usize = 4;

fn icon_data(hwnd: HWND, icon: isize) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = MESSAGE;
    data.hIcon = icon as _;
    // One less than the room, so the text always ends.
    let room = data.szTip.len() - 1;
    for (target, source) in data.szTip[..room]
        .iter_mut()
        .zip(crate::ui::APP_NAME.encode_utf16())
    {
        *target = source;
    }
    data
}

/// Shows the icon. False when the taskbar did not take it; try again later.
pub fn show(hwnd: HWND) -> bool {
    if SHOWN.get() != 0 {
        return true;
    }
    unsafe {
        // The app's icon, resource 1 of the exe, in the size of the taskbar.
        let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd).max(96));
        let icon = LoadImageW(
            GetModuleHandleW(std::ptr::null()),
            1 as _,
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        );
        if icon.is_null() {
            return false;
        }
        let data = icon_data(hwnd, icon as isize);
        // A busy taskbar may take it and still report a failure.
        let taken = Shell_NotifyIconW(NIM_ADD, &data) != 0
            || Shell_NotifyIconW(NIM_MODIFY, &data) != 0
            || crate::settings::is_hidden_test();
        if taken {
            SHOWN.set(icon as isize);
        } else {
            DestroyIcon(icon);
        }
        taken
    }
}

/// Removes the icon, before the app ends.
pub fn remove(hwnd: HWND) {
    FRAMES.with_borrow_mut(|frames| {
        for frame in frames.drain(..).filter(|frame| *frame != 0) {
            unsafe { DestroyIcon(frame as _) };
        }
    });
    let icon = SHOWN.replace(0);
    if icon != 0 {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd, icon));
            DestroyIcon(icon as _);
        }
    }
}

/// Shows a notification from the icon; a click on it opens the window.
pub fn notify(hwnd: HWND, text: &str) {
    let icon = SHOWN.get();
    if icon == 0 {
        return;
    }
    let mut data = icon_data(hwnd, icon);
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_WARNING | NIIF_RESPECT_QUIET_TIME;
    let copy = |target: &mut [u16], text: &str| {
        let room = target.len() - 1;
        for (target, source) in target[..room].iter_mut().zip(text.encode_utf16()) {
            *target = source;
        }
    };
    copy(&mut data.szInfoTitle, crate::ui::APP_NAME);
    copy(&mut data.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

/// Message sent when the taskbar was created again.
pub fn taskbar_created() -> u32 {
    static MESSAGE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MESSAGE.get_or_init(|| {
        let name: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
        unsafe { RegisterWindowMessageW(name.as_ptr()) }
    })
}

/// Puts the icon on a new taskbar.
pub fn restore(hwnd: HWND) {
    if SHOWN.get() != 0 {
        unsafe { Shell_NotifyIconW(NIM_ADD, &icon_data(hwnd, SHOWN.get())) };
    }
}

/// What a `MESSAGE` asks for. Shows the menu after a right click.
pub fn clicked(hwnd: HWND, lparam: LPARAM, paused: bool) -> Option<Event> {
    match lparam as u32 {
        WM_LBUTTONUP | NIN_BALLOONUSERCLICK => Some(Event::Open),
        WM_RBUTTONUP => menu(hwnd, paused),
        _ => None,
    }
}

fn menu(hwnd: HWND, paused: bool) -> Option<Event> {
    let choice = unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        let add = |flags, command, text: &str| {
            let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
            AppendMenuW(menu, flags, command, text.as_ptr());
        };
        add(
            MF_STRING,
            OPEN_COMMAND,
            &format!("Open {}", crate::ui::APP_NAME),
        );
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, SYNC_COMMAND, "Sync all");
        add(
            MF_STRING,
            PAUSE_COMMAND,
            if paused { "Resume" } else { "Pause" },
        );
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, EXIT_COMMAND, "Exit");
        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);
        // Without this the menu stays open after a click elsewhere.
        SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        choice
    };
    match choice as usize {
        OPEN_COMMAND => Some(Event::Open),
        SYNC_COMMAND => Some(Event::SyncAll),
        PAUSE_COMMAND => Some(Event::Pause),
        EXIT_COMMAND => Some(Event::Exit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_frame_of_the_turning_icon_is_built_in() {
        for frame in 0..super::FRAME_COUNT {
            assert_ne!(super::load_icon(std::ptr::null_mut(), super::FIRST_FRAME + frame), 0);
        }
    }
}

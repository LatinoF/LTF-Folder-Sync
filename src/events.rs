//! What happens in the background part of the app, in one queue. Its window
//! wakes up for each event, so nothing has to look for them.

use crate::link::Command;
use crate::{tray, update};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

#[derive(Debug)]
pub enum AppEvent {
    Tray(tray::Event),
    /// From the window of the app.
    Command(Command),
    /// Something changed in a folder of this sync.
    Noticed(String),
    /// A sync ended.
    Synced(String, crate::sync::run::Outcome),
    SignedIn(crate::sync::Result<()>),
    /// A drive is doing something else than before.
    Drives,
    Folders(crate::settings::Place, Result<Vec<String>, String>),
    /// The shared folders of a server.
    Shares(String, Result<Vec<String>, String>),
    /// The process of the window ended, by its handle.
    WindowEnded(isize),
    Timer(usize),
    /// Whether the user asked, and what GitHub answered.
    UpdateChecked(bool, Result<Option<update::Release>, String>),
    UpdateReady(Result<PathBuf, String>),
}

/// Wakes the background window.
pub const WAKE: u32 = WM_APP + 1;

static QUEUE: Mutex<VecDeque<AppEvent>> = Mutex::new(VecDeque::new());
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// The window to wake from now on.
pub fn wake(window: HWND) {
    WINDOW.store(window as isize, Ordering::Release);
}

pub fn send(event: AppEvent) {
    if let Ok(mut queue) = QUEUE.lock() {
        queue.push_back(event);
    }
    unsafe { PostMessageW(WINDOW.load(Ordering::Acquire) as HWND, WAKE, 0, 0) };
}

pub fn next() -> Option<AppEvent> {
    QUEUE.lock().ok()?.pop_front()
}

/// Returns an event that cannot be handled right now.
pub fn put_back(event: AppEvent) {
    if let Ok(mut queue) = QUEUE.lock() {
        queue.push_front(event);
    }
}

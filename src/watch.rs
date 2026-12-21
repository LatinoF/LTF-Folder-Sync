//! Tells when something changes in folders, without looking for it.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
};

pub struct Watcher {
    pub folders: Vec<PathBuf>,
    end: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Watcher {
    /// Calls `noticed` after changes, at most once a second. Ends by itself
    /// when a folder cannot be watched, such as one on a drive that is gone.
    pub fn new(folders: Vec<PathBuf>, noticed: impl Fn() + Send + 'static) -> Self {
        let end = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) } as isize;
        let watched = folders.clone();
        let thread = std::thread::spawn(move || watch(&watched, end as HANDLE, &noticed));
        Self {
            folders,
            end,
            thread: Some(thread),
        }
    }

    pub fn is_alive(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let end = self.end;
        let thread = self.thread.take();
        unsafe { SetEvent(end as HANDLE) };
        // A server that does not answer must not hold up the app.
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = thread.map(std::thread::JoinHandle::join);
            unsafe { CloseHandle(end as HANDLE) };
        });
    }
}

fn watch(folders: &[PathBuf], end: HANDLE, noticed: &dyn Fn()) {
    let mut handles = vec![end];
    for folder in folders {
        let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let changes = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE;
        let handle = unsafe { FindFirstChangeNotificationW(name.as_ptr(), 1, changes) };
        if handle == INVALID_HANDLE_VALUE {
            break;
        }
        handles.push(handle);
    }
    let all = handles.len() == folders.len() + 1;
    loop {
        if !all {
            break;
        }
        let which =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        let index = which.wrapping_sub(WAIT_OBJECT_0) as usize;
        if index == 0 || index >= handles.len() {
            break;
        }
        noticed();
        std::thread::sleep(Duration::from_secs(1));
        if unsafe { FindNextChangeNotification(handles[index]) } == 0 {
            break;
        }
    }
    for handle in handles.into_iter().skip(1) {
        unsafe { FindCloseChangeNotification(handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_noticed_and_it_ends() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("deep")).unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        let watcher = Watcher::new(vec![folder.path().to_owned()], move || {
            let _ = sender.send(());
        });
        std::thread::sleep(Duration::from_millis(300));
        assert!(receiver.try_recv().is_err());
        std::fs::write(folder.path().join("deep/file"), "x").unwrap();
        receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        drop(watcher);
        // The sender goes away with the thread.
        while receiver.recv_timeout(Duration::from_secs(5)).is_ok() {}
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(5)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );

        let gone = Watcher::new(vec![folder.path().join("none")], || {});
        std::thread::sleep(Duration::from_millis(300));
        assert!(!gone.is_alive());
    }
}

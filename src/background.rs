//! The part of the app that always runs: tray icon, updates, and whatever has
//! to go on without the window. It has no user interface of its own; see
//! `link`.

use crate::badges::{Badges, Uploads};
use crate::drive::Drives;
use crate::engine::Engine;
use crate::events::{self, AppEvent};
use crate::link::{self, Command, State};
use crate::settings::{self, AppSettings};
use crate::sync::Control;
use crate::{accounts, instance, log, startup, tray, update};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM},
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    },
    UI::WindowsAndMessaging::*,
};

/// Tries again to show the tray icon.
const TRAY_TIMER: usize = 1;
/// Tries again to reach the window.
const WINDOW_TIMER: usize = 2;
/// Gives unused memory back once the start is over.
const MEMORY_TIMER: usize = 3;
/// Without a tray icon there must be a window by then.
const ALONE_TIMER: usize = 4;
/// The next sync is due.
const SYNC_TIMER: usize = 5;
/// Shows how far the running ones are.
const PROGRESS_TIMER: usize = 6;
/// Turns the tray icon while a sync runs.
const SPIN_TIMER: usize = 7;
/// Shows how the drives are doing.
const DRIVES_TIMER: usize = 8;

struct Background {
    hwnd: HWND,
    settings: AppSettings,
    state: State,
    /// The state the window knows.
    told: Option<State>,
    /// The window of the app while it is open.
    window: HWND,
    /// The process of a window that did not say hello yet.
    opening: Option<std::process::Child>,
    update: Option<update::Release>,
    engine: Engine,
    drives: Drives,
    badges: Badges,
    /// Files on drives that are not in their account yet.
    uploads: Uploads,
    /// The state of the drives is shown soon.
    drives_changed: bool,
    /// The sign-in that waits for the browser.
    signing_in: Option<Arc<Control>>,
    /// The frame of the turning tray icon, while it turns.
    frame: Option<usize>,
}

thread_local! {
    /// For the menu of the tray icon, which opens in the middle of others.
    static PAUSED: Cell<bool> = const { Cell::new(false) };
    static BACKGROUND: RefCell<Option<Background>> = const { RefCell::new(None) };
}

/// Runs until the app ends. `by_windows` tells a start with Windows from one
/// by the user, who gets a window anyway.
pub fn run(by_windows: bool) {
    if !instance::claim() {
        return;
    }
    log::start();
    let settings = settings::load().unwrap_or_default();
    let Some(hwnd) = create_window() else {
        log::line("The background window could not be created");
        return;
    };
    events::wake(hwnd);
    if let Err(error) = accounts::load() {
        log::line(&error);
    }
    let engine = Engine::start(&settings);
    if !settings::is_separate() {
        startup::update();
    }
    let open = by_windows && !settings.start_minimized;
    if settings.check_updates {
        // After the start, so it never slows it down.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(5));
            events::send(AppEvent::UpdateChecked(false, update::check()));
        });
    }
    let mut background = Background {
        hwnd,
        settings,
        state: State::default(),
        told: None,
        window: std::ptr::null_mut(),
        opening: None,
        update: None,
        engine,
        drives: Drives::default(),
        badges: Badges::default(),
        uploads: Uploads::new(),
        drives_changed: false,
        signing_in: None,
        frame: None,
    };
    background.state.accounts = accounts::list();
    background.drives.configure(&background.settings.drives);
    background.show_tray();
    PAUSED.set(background.engine.paused);
    // Drives and the network may not be ready right after signing in.
    unsafe {
        SetTimer(
            hwnd,
            SYNC_TIMER,
            if by_windows { 30_000 } else { 1000 },
            None,
        )
    };
    if open {
        background.open();
    }
    BACKGROUND.set(Some(background));
    unsafe {
        SetTimer(hwnd, MEMORY_TIMER, 20_000, None);
        if !settings::TRAY {
            SetTimer(hwnd, ALONE_TIMER, 30_000, None);
        }
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
    // Here and not when the process ends: the syncs and the watched folders
    // need threads to end, and Windows starts none by then.
    if let Some(mut background) = BACKGROUND.take() {
        background.engine.shut_down();
        background.drives.shut_down();
        background.badges.end();
    }
}

/// A window that is never shown. It is a normal one, since Windows tells only
/// those about a new taskbar and the end of the session.
fn create_window() -> Option<HWND> {
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    let class: Vec<u16> = link::CLASS.encode_utf16().collect();
    let title: Vec<u16> = "LTF Folder Sync background\0".encode_utf16().collect();
    unsafe {
        // For a tray icon in the right size.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let module = GetModuleHandleW(std::ptr::null());
        let mut description: WNDCLASSW = std::mem::zeroed();
        description.lpfnWndProc = Some(procedure);
        description.hInstance = module;
        description.lpszClassName = class.as_ptr();
        RegisterClassW(&description);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            module,
            std::ptr::null(),
        );
        (!hwnd.is_null()).then_some(hwnd)
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        events::WAKE => handle_events(),
        // Only noted here: this can come in the middle of something else.
        WM_COPYDATA => {
            return match unsafe { link::receive::<Command>(lparam) } {
                Some(command) => {
                    events::send(AppEvent::Command(command));
                    1
                }
                None => 0,
            };
        }
        WM_TIMER => events::send(AppEvent::Timer(wparam)),
        // Light or dark taskbar: the arrows follow.
        WM_SETTINGCHANGE => tray::theme_changed(hwnd),
        link::SHOW => events::send(AppEvent::Tray(tray::Event::Open)),
        tray::MESSAGE => {
            if let Some(event) = tray::clicked(hwnd, lparam, PAUSED.get()) {
                events::send(AppEvent::Tray(event));
            }
        }
        // Windows shuts down or the user signs out: the app is ended right
        // after this. Undo here what must not outlive it.
        WM_ENDSESSION if wparam != 0 => BACKGROUND.with(|background| {
            if let Ok(mut background) = background.try_borrow_mut()
                && let Some(background) = background.as_mut()
            {
                background.engine.shut_down();
                background.drives.shut_down();
                background.badges.end();
            }
        }),
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ if msg == tray::taskbar_created() => tray::restore(hwnd),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    0
}

fn handle_events() {
    while let Some(event) = events::next() {
        let busy = BACKGROUND.with(|background| match background.try_borrow_mut() {
            Ok(mut background) => {
                if let Some(background) = background.as_mut() {
                    background.handle(event);
                    background.tell_window();
                }
                None
            }
            Err(_) => Some(event),
        });
        if let Some(event) = busy {
            events::put_back(event);
            return;
        }
    }
}

impl Background {
    fn handle(&mut self, event: AppEvent) {
        match event {
            AppEvent::Tray(tray::Event::Open) => self.open(),
            AppEvent::Tray(tray::Event::SyncAll) => {
                self.engine.request_all();
                self.schedule();
            }
            AppEvent::Tray(tray::Event::Pause) => self.pause(!self.engine.paused),
            AppEvent::Tray(tray::Event::Exit) => self.exit(),
            AppEvent::Noticed(id) => {
                self.engine.noticed(&id);
                self.schedule();
            }
            AppEvent::Synced(id, outcome) => {
                if let Some(problem) = self.engine.ended(&id, &outcome)
                    && self.settings.notify
                    && !self.window_open()
                {
                    tray::notify(self.hwnd, &problem);
                }
                self.schedule();
                self.release_memory_soon();
            }
            AppEvent::SignedIn(result) => {
                self.signing_in = None;
                self.state.signing_in = false;
                self.state.accounts = accounts::list();
                match result {
                    Ok(()) => {
                        self.state.signed_in += 1;
                        self.drives.renew();
                    }
                    Err(error) if error.kind == crate::sync::Kind::Stopped => {}
                    Err(error) => self.state.sign_in_error = error.text,
                }
                self.release_memory_soon();
            }
            // Every file reports something: not more often than anybody can read.
            AppEvent::Drives => {
                if !std::mem::replace(&mut self.drives_changed, true) {
                    unsafe { SetTimer(self.hwnd, DRIVES_TIMER, 300, None) };
                }
            }
            AppEvent::Shares(server, found) => self.state.shares = Some((server, found)),
            AppEvent::Folders(place, folders) => {
                self.state.folders = Some((place, folders));
                self.release_memory_soon();
            }
            AppEvent::Command(command) => self.obey(command),
            AppEvent::WindowEnded(window) => {
                // Nothing would be left to end the app with.
                if !settings::TRAY && window == self.window as isize {
                    self.exit();
                }
            }
            AppEvent::Timer(id) => {
                unsafe { KillTimer(self.hwnd, id) };
                match id {
                    TRAY_TIMER => self.show_tray(),
                    SYNC_TIMER => self.schedule(),
                    SPIN_TIMER => self.spin(),
                    PROGRESS_TIMER => {
                        self.engine.progress();
                        self.show_syncs();
                    }
                    DRIVES_TIMER => {
                        self.drives_changed = false;
                        self.show_drives();
                    }
                    MEMORY_TIMER => release_memory(),
                    ALONE_TIMER if self.window.is_null() => self.exit(),
                    _ => {}
                }
            }
            AppEvent::UpdateChecked(asked, result) => self.update_checked(asked, result),
            AppEvent::UpdateReady(result) => {
                self.state.update_busy = false;
                if let Err(error) = result.and_then(|file| self.restart_into_update(&file)) {
                    self.state.update_note = error;
                }
                self.release_memory_soon();
            }
        }
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Hello(window) => {
                self.window = window as HWND;
                self.opening = None;
                self.told = None;
                watch(self.window);
            }
            Command::Settings(settings) => {
                self.engine.configure(&settings);
                self.drives.configure(&settings.drives);
                self.show_drives();
                self.settings = *settings;
                self.schedule();
            }
            Command::Sync(id) => {
                self.engine.request(&id);
                self.schedule();
            }
            Command::SyncAll => {
                self.engine.request_all();
                self.schedule();
            }
            Command::Stop(id) => {
                self.engine.stop(&id);
                self.schedule();
            }
            Command::Approve(id) => {
                self.engine.approve(&id);
                self.schedule();
            }
            Command::Pause(paused) => self.pause(paused),
            Command::SignIn(form) => self.sign_in(*form),
            Command::CancelSignIn => {
                if let Some(control) = &self.signing_in {
                    control.cancel.store(true, Ordering::Relaxed);
                }
                self.state.sign_in_error.clear();
            }
            Command::RemoveAccount(id) => {
                if let Err(error) = accounts::remove(&id) {
                    log::line(&error);
                }
                self.state.accounts = accounts::list();
            }
            Command::FindShares(form) => {
                self.state.shares = None;
                std::thread::spawn(move || {
                    let server = accounts::share_address(&form.account.server);
                    let server = server
                        .splitn(4, '\\')
                        .take(3)
                        .collect::<Vec<_>>()
                        .join("\\");
                    let found =
                        crate::sync::local::shares(&server, &form.account.user, &form.password)
                            .map_err(|error| error.text);
                    events::send(AppEvent::Shares(server, found));
                });
            }
            Command::Browse(place) => {
                self.state.folders = None;
                std::thread::spawn(move || {
                    let folders = accounts::open_store(&place.account, &place.path, false)
                        .and_then(|store| store.folders(""))
                        .map(|mut folders| {
                            folders.sort_by_key(|name| name.to_lowercase());
                            folders
                        })
                        .map_err(|error| error.text);
                    events::send(AppEvent::Folders(place, folders));
                });
            }
            Command::Badges => self.show_syncs(),
            Command::CheckUpdate => {
                if !std::mem::replace(&mut self.state.update_busy, true) {
                    self.state.update_note = "Checking for updates…".into();
                    std::thread::spawn(|| {
                        events::send(AppEvent::UpdateChecked(true, update::check()))
                    });
                }
            }
            Command::InstallUpdate => self.install_update(),
            Command::Exit => self.exit(),
        }
    }

    fn pause(&mut self, paused: bool) {
        self.engine.pause(paused);
        PAUSED.set(paused);
        self.schedule();
    }

    /// Starts what is due and wakes up again for the next one.
    fn schedule(&mut self) {
        let next = self.engine.work();
        unsafe {
            KillTimer(self.hwnd, SYNC_TIMER);
            if let Some(seconds) = next {
                SetTimer(self.hwnd, SYNC_TIMER, seconds as u32 * 1000, None);
            }
        }
        self.show_syncs();
    }

    /// Turns the tray icon one step while a sync runs, and stops after.
    fn spin(&mut self) {
        if self.engine.is_busy() {
            let frame = self
                .frame
                .map_or(0, |frame| (frame + 1) % tray::FRAME_COUNT);
            self.frame = Some(frame);
            tray::spin(self.hwnd, Some(frame));
            unsafe { SetTimer(self.hwnd, SPIN_TIMER, 120, None) };
        } else if self.frame.take().is_some() {
            tray::spin(self.hwnd, None);
        }
    }

    fn show_syncs(&mut self) {
        if self.engine.is_busy() && self.frame.is_none() {
            self.spin();
        }
        if self.engine.is_busy() {
            // Slower when nobody looks.
            let pause = if self.window_open() { 500 } else { 5000 };
            unsafe { SetTimer(self.hwnd, PROGRESS_TIMER, pause, None) };
        }
        self.state.statuses.clone_from(&self.engine.statuses);
        self.show_badges();
        self.state.paused = self.engine.paused;
        self.state.activity = self.engine.activity_round();
    }

    fn show_badges(&mut self) {
        let (engine, uploads) = (&self.engine, &self.uploads);
        self.badges.show(|| (engine.badges(), uploads.clone()));
    }

    fn show_drives(&mut self) {
        self.state.drives = self.drives.statuses();
        let uploads = self.drives.uploads();
        if self.uploads != uploads {
            self.uploads = uploads;
            self.show_badges();
        }
    }

    fn sign_in(&mut self, form: accounts::SignIn) {
        if self.signing_in.is_some() {
            return;
        }
        let control: Arc<Control> = Arc::default();
        self.signing_in = Some(control.clone());
        self.state.signing_in = true;
        self.state.sign_in_error.clear();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                accounts::sign_in(form, &control)
            }))
            .unwrap_or_else(|_| {
                Err(crate::sync::Error::other(
                    "An internal error stopped it, see crash.log",
                ))
            });
            events::send(AppEvent::SignedIn(result));
        });
    }

    fn show_tray(&self) {
        if settings::TRAY && !tray::show(self.hwnd) {
            // The taskbar may not be ready yet right after signing in.
            unsafe { SetTimer(self.hwnd, TRAY_TIMER, 3000, None) };
        }
    }

    /// Tells the window what changed since the last time.
    fn tell_window(&mut self) {
        if self.window.is_null() || self.told.as_ref() == Some(&self.state) {
            return;
        }
        if link::send(self.window, &self.state) {
            self.told = Some(self.state.clone());
        } else if unsafe { IsWindow(self.window) } == 0 {
            self.window = std::ptr::null_mut();
        } else {
            // Busy: as soon as it can.
            unsafe { SetTimer(self.hwnd, WINDOW_TIMER, 500, None) };
        }
    }

    fn window_open(&self) -> bool {
        !self.window.is_null() && unsafe { IsWindow(self.window) } != 0
    }

    /// Opens the window, or brings it to the front.
    fn open(&mut self) {
        // One that fades out is not visible: the new one waits for its end.
        if self.window_open() && unsafe { IsWindowVisible(self.window) } != 0 {
            instance::bring_to_front(self.window);
            return;
        }
        // A second click while it starts.
        if self
            .opening
            .as_mut()
            .is_some_and(|window| matches!(window.try_wait(), Ok(None)))
        {
            return;
        }
        let opened =
            std::env::current_exe().and_then(|app| std::process::Command::new(app).spawn());
        match opened {
            Ok(window) => {
                unsafe { AllowSetForegroundWindow(window.id()) };
                self.opening = Some(window);
            }
            Err(error) => log::line(&format!("The window could not be opened: {error}")),
        }
    }

    /// Closes the window and waits for its process, for a moment.
    fn close_window(&mut self) {
        if !self.window_open() {
            return;
        }
        unsafe {
            let mut id = 0;
            GetWindowThreadProcessId(self.window, &mut id);
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
            PostMessageW(self.window, link::LEAVE, 0, 0);
            if !process.is_null() {
                WaitForSingleObject(process, 5000);
                CloseHandle(process);
            }
        }
        self.window = std::ptr::null_mut();
    }

    fn exit(&mut self) {
        if self.window_open() {
            unsafe { PostMessageW(self.window, link::LEAVE, 0, 0) };
        }
        tray::remove(self.hwnd);
        self.engine.shut_down();
        self.drives.shut_down();
        self.badges.end();
        unsafe { DestroyWindow(self.hwnd) };
    }

    fn update_checked(&mut self, asked: bool, result: Result<Option<update::Release>, String>) {
        self.state.update_busy = false;
        match result {
            Ok(Some(release)) => {
                self.state.update_note = format!("Version {} is available", release.version);
                self.state.update = Some(release.version.clone());
                self.update = Some(release);
                if !asked && self.settings.auto_update {
                    self.install_update();
                }
            }
            Ok(None) => {
                self.update = None;
                self.state.update = None;
                // Nobody asked, so nothing to answer.
                if asked {
                    self.state.update_note = "You have the latest version".into();
                }
            }
            Err(error) => self.state.update_note = error,
        }
        self.release_memory_soon();
    }

    fn install_update(&mut self) {
        let Some(release) = self.update.clone().filter(|_| !self.state.update_busy) else {
            return;
        };
        let Ok(executable) = std::env::current_exe() else {
            self.state.update_note = "Cannot locate the app to update it".into();
            return;
        };
        self.state.update_busy = true;
        self.state.update_note = format!("Downloading version {}…", release.version);
        std::thread::spawn(move || {
            events::send(AppEvent::UpdateReady(update::download(
                &release,
                &executable,
            )));
        });
    }

    /// Puts the downloaded version in place and starts it as this one is now:
    /// with the window if it is open, otherwise in the tray.
    fn restart_into_update(&mut self, downloaded: &std::path::Path) -> Result<(), String> {
        // The drives go away for a moment, which would damage such a file.
        if self.drives.busy() {
            return Err("A file on a drive is being written: install the update after that".into());
        }
        let app = std::env::current_exe().map_err(|_| "Cannot locate the app to update it")?;
        update::install(downloaded, &app)?;
        let mut command = std::process::Command::new(&app);
        command
            .arg(update::ARGUMENT)
            .arg(std::process::id().to_string());
        if self.window_open() {
            self.close_window();
        } else {
            command.arg(update::HIDDEN);
        }
        let started = command
            .spawn()
            .map_err(|_| "The update is installed. Close and start the app again to use it.")?;
        unsafe { AllowSetForegroundWindow(started.id()) };
        self.exit();
        Ok(())
    }

    fn release_memory_soon(&self) {
        unsafe { SetTimer(self.hwnd, MEMORY_TIMER, 5000, None) };
    }
}

/// Reports the end of the window's process, also when it crashed.
fn watch(window: HWND) {
    if settings::TRAY {
        return;
    }
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window, &mut id) };
    let window = window as isize;
    std::thread::spawn(move || {
        unsafe {
            let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
            if !process.is_null() {
                WaitForSingleObject(process, INFINITE);
                CloseHandle(process);
            }
        }
        events::send(AppEvent::WindowEnded(window));
    });
}

/// Hands the memory the process is not using back to Windows: its working
/// set shrinks to what it touches next.
fn release_memory() {
    use windows_sys::Win32::System::{
        Memory::{GetProcessHeaps, HeapCompact},
        Threading::{GetCurrentProcess, SetProcessWorkingSetSize},
    };
    unsafe {
        // Free blocks at the end of each heap go back first.
        let mut heaps = [std::ptr::null_mut(); 64];
        let count = GetProcessHeaps(heaps.len() as u32, heaps.as_mut_ptr()) as usize;
        for heap in heaps.iter().take(count.min(heaps.len())) {
            HeapCompact(*heap, 0);
        }
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

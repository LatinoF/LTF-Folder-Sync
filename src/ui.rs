//! The window: its state and what every action does. Pages are in `views`.

use crate::accounts::{self, SignIn};
use crate::badges;
use crate::engine;
use crate::settings::{CloudDrive, Place, SyncJob};
use crate::{
    fonts, instance, layout,
    link::{self, Command, State},
    settings::{self, AppSettings},
    startup, window_state,
};
use std::time::Duration;
use windows_reactor::*;
use windows_sys::Win32::Foundation::HWND;

// Generated: every library has the same icons, not all of them in use.
mod drives;
mod folders;
#[allow(dead_code)]
mod icon_data;
mod icons;
mod picker;
mod views;
// Shared with the other LTF apps, so not all of it is in use.
#[allow(dead_code)]
mod widgets;

use icons::Icon;

pub const APP_NAME: &str = "LTF Folder Sync";
/// Title of the main window, including the version.
pub const WINDOW_TITLE: &str = concat!("LTF Folder Sync (", env!("CARGO_PKG_VERSION"), ")");

/// Recognizes the main window of any version, whose title may differ.
pub fn is_window_title(title: &str) -> bool {
    title
        .strip_prefix(APP_NAME)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(" ("))
}

const DEFAULT_ACCENT: (u8, u8, u8) = (0x28, 0x78, 0xD8);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    Folders,
    Drives,
    Accounts,
    Activity,
    Settings,
}

impl Page {
    const ALL: [Page; 5] = [
        Page::Folders,
        Page::Drives,
        Page::Accounts,
        Page::Activity,
        Page::Settings,
    ];
    /// All pages except Settings, which is a pinned button below them.
    const MENU: [Page; 4] = [Page::Folders, Page::Drives, Page::Accounts, Page::Activity];

    /// The name in the navigation.
    fn tag(self) -> &'static str {
        match self {
            Page::Folders => "Folders",
            Page::Drives => "Drives",
            Page::Accounts => "Accounts",
            Page::Activity => "Activity",
            Page::Settings => "Settings",
        }
    }

    fn from_tag(tag: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.tag() == tag)
    }

    fn icon(self) -> Icon {
        match self {
            Page::Folders => Icon::Folder,
            Page::Drives => Icon::HardDrive,
            Page::Accounts => Icon::Person,
            Page::Activity => Icon::History,
            Page::Settings => Icon::Settings,
        }
    }
}

#[derive(Clone)]
pub enum Message {
    Nothing,
    NavSelection(Option<String>),
    Navigate(&'static str),
    PaneChanged(bool),
    WindowResized(WindowSize),
    ColorScheme(bool),

    /// From the background process.
    State(Box<State>),
    /// Follows the window and finds the background process; tries again by
    /// itself, since neither may be there right after the start.
    Connect,
    StatusExpired(u64),

    StartSync(String),
    /// Turns a sync on or off.
    ToggleSync(String, bool),
    StopSync(String),
    SyncAll,
    Pause(bool),
    /// Opens the editor, for a new one without an id.
    EditSync(Option<String>),
    /// The first value tells whether it is about the left folder.
    DraftAccount(bool, usize),
    DraftPath(bool, String),
    DraftMode(&'static str),
    DraftName(String),
    DraftWhen(&'static str),
    DraftConflicts(&'static str),
    DraftExclude(String),
    DraftKeep(bool),
    SaveSync,
    CloseEditor,
    AskDeleteSync,
    DeleteSyncClosed(ContentDialogResult),
    AskApproval(Option<String>),
    ApprovalClosed(ContentDialogResult),
    Browse(bool),
    BrowseTo(String),
    BrowseClosed(ContentDialogResult),
    FolderChosen(bool, Option<String>),

    /// For a new account, or again for the one with this id.
    OpenSignIn(Option<String>),
    CloseSignIn,
    /// Shows the kinds of account to choose from.
    AddAccount,
    /// The form for a kind of account, by its name, or "local" for this PC.
    ChooseKind(&'static str),
    BackToKinds,
    FindShares,
    PickShare(String),
    UseNextcloud,
    ConnectedDone,
    /// Starts a new sync with a folder of this account.
    SyncWithAccount(String),
    SignInServer(String),
    SignInUser(String),
    SignInPassword(String),
    SignInCode(String),
    SignInClient(String),
    SignInTenant(String),
    SignInCertificate(bool),
    SignIn,
    OpenEntra,
    /// OneDrive: sign in through an app registration of one's own.
    OwnApp(bool),
    AskRemoveAccount(String),
    RemoveAccountClosed(ContentDialogResult),
    /// Opens the editor for the drive with this letter, or for a new one.
    EditDrive(Option<String>),
    ToggleDrive(String, bool),
    DriveAccount(String),
    DrivePath(String),
    DriveLetter(String),
    BrowseDrive,
    SaveDrive,
    CloseDrive,
    AskDeleteDrive,
    DeleteDriveClosed(ContentDialogResult),
    /// Shows it in Explorer.
    OpenDrive(String),
    AccountForDrive,

    ActivityTab(&'static str),

    SetTransfers(&'static str),
    SetSyncsAtOnce(&'static str),
    SetSettle(&'static str),
    SetServerCheck(&'static str),
    SetNotify(bool),
    SettingsTabSelected(&'static str),
    SetStartWithWindows(bool),
    SetBadges(bool),
    BadgesSet(bool, Result<(), String>),
    RestartExplorer,
    ExplorerRestarted(Result<(), String>),
    SetStartMinimized(bool),
    SetCloseToTray(bool),
    SetMinimizeToTray(bool),
    SetCheckUpdates(bool),
    SetAutoUpdate(bool),
    CheckUpdates,
    InstallUpdate,

    SetTheme(&'static str),
    SetFont(&'static str),
    SetIconLibrary(&'static str),
    SetIconType(&'static str),
    /// "table", "tiles", or "rows".
    SetFoldersLayout(&'static str),
    SetAccent(Color),
    OpenColorPicker,
    ColorPicked(Option<Color>),
    /// Saves a changed accent and follows high contrast.
    AppearanceTick(Option<Color>),

    OpenDataFolder,
    ResetPreferences,
    ResetDialogClosed(ContentDialogResult),
}

pub struct MainWindow {
    page: Page,
    pane_open: bool,
    window_width: f64,
    is_dark: bool,

    settings: AppSettings,
    settings_writable: bool,
    /// Beside the title of the page, for a few seconds.
    status: String,
    /// The status that is about to disappear, and the number of that wait.
    expiring: String,
    status_round: u64,
    start_with_windows: bool,
    /// Explorer shows how the synced folders are.
    badges: bool,
    /// Explorer has to start again for it.
    badges_wait: bool,
    badges_old: bool,
    /// Waits for an administrator, or for Explorer.
    badges_busy: bool,

    /// What the background process said last.
    state: State,
    /// Its window, null while there is none.
    background: isize,
    /// It said something already.
    background_known: bool,
    /// The user knows about the update that can be installed.
    update_known: bool,

    /// The sync in the editor.
    draft: Option<SyncJob>,
    draft_error: String,
    deleting: bool,
    /// The sync that waits for a decision about deletions.
    approving: Option<String>,
    /// Whether it is for the left folder, or nothing for a drive, and where
    /// the user is.
    browsing: Option<(Option<bool>, Place)>,
    /// The drive in the editor.
    drive_draft: Option<drives::DriveDraft>,
    drive_error: String,
    disconnecting: bool,
    sign_in: Option<SignIn>,
    /// The kinds of account are shown.
    choosing: bool,
    /// The account that was just added.
    connected: Option<String>,
    /// The editor asked for a new account, for the left folder or not.
    return_to: Option<bool>,
    /// Grows when a list in the editor must be built anew.
    choice_round: u64,
    removing: Option<String>,
    activity: Vec<engine::Line>,
    activity_tab: &'static str,

    settings_tab: &'static str,
    high_contrast_color: Option<Color>,
    /// The accent was changed and is saved with the next appearance check.
    accent_changed: bool,
    /// Color the picker starts with; open while there is one.
    color_pick: Option<(u8, u8, u8)>,
    confirm_reset: bool,
}

fn configured_accent(settings: &AppSettings) -> Color {
    let (r, g, b) = AppSettings::parse_accent(&settings.accent_color).unwrap_or(DEFAULT_ACCENT);
    Color::rgb(r, g, b)
}

fn apply_font(id: &str) -> Result<(), String> {
    let font = fonts::find(id);
    crate::accent::set_font(font.source()?.as_deref())?;
    layout::set_text_scale(font.width);
    Ok(())
}

impl MainWindow {
    fn save_settings(&mut self) {
        if !self.settings_writable {
            self.status =
                "Settings could not be loaded; the existing file was not overwritten.".into();
        } else if let Err(error) = settings::save(&self.settings) {
            self.status = error;
        }
        self.tell(&Command::Settings(Box::new(self.settings.clone())));
    }

    /// Changes one setting. Controls also report values they were just given,
    /// which are not worth a write.
    fn change<T: PartialEq>(
        &mut self,
        field: impl Fn(&mut AppSettings) -> &mut T,
        value: T,
    ) -> bool {
        let field = field(&mut self.settings);
        if *field == value {
            return false;
        }
        *field = value;
        self.save_settings();
        window_state::set_hiding(
            self.settings.closes_to_tray(),
            self.settings.minimizes_to_tray(),
        );
        true
    }

    /// Tells the background process something; nothing in a preview.
    fn tell(&self, command: &Command) {
        if self.background != 0 {
            link::send(self.background as HWND, command);
        }
    }

    /// Takes over what the background process says.
    fn follow(&mut self, state: State) {
        if state.activity != self.state.activity {
            self.activity = engine::read_activity();
        }
        if state.signed_in > self.state.signed_in && self.background_known {
            let again = self
                .sign_in
                .as_ref()
                .is_some_and(|form| !form.account.id.is_empty());
            let new = state
                .accounts
                .iter()
                .find(|account| !self.state.accounts.iter().any(|old| old.id == account.id));
            self.sign_in = None;
            self.choosing = false;
            match (new.map(|account| account.id.clone()), self.return_to.take()) {
                (Some(id), Some(left)) => {
                    if let Some(draft) = &mut self.draft {
                        *(if left {
                            &mut draft.left
                        } else {
                            &mut draft.right
                        }) = Place {
                            account: id,
                            path: String::new(),
                        };
                    }
                    self.choice_round += 1;
                    self.page = Page::Folders;
                    self.status = "Signed in: now choose the folder".into();
                }
                (Some(id), None) => self.connected = Some(id),
                (None, _) => {
                    self.status = if again {
                        "Signed in again".into()
                    } else {
                        "Signed in".into()
                    }
                }
            }
        }
        self.background_known = true;
        self.state = state;
        if let Some(version) = &self.state.update
            && !std::mem::replace(&mut self.update_known, true)
            && !self.settings.auto_update
        {
            self.status =
                format!("Version {version} is available: install it in Settings, General");
        }
    }

    fn draft_place(&mut self, left: bool) -> Option<&mut Place> {
        self.draft_error.clear();
        self.draft.as_mut().map(|draft| {
            if left {
                &mut draft.left
            } else {
                &mut draft.right
            }
        })
    }

    fn change_draft(&mut self, change: impl FnOnce(&mut SyncJob)) {
        if let Some(draft) = &mut self.draft {
            change(draft);
        }
    }

    fn change_form(&mut self, change: impl FnOnce(&mut SignIn)) {
        if let Some(form) = &mut self.sign_in {
            change(form);
        }
    }

    fn save_sync(&mut self) {
        let Some(mut draft) = self.draft.clone() else {
            return;
        };
        if let Some(problem) = folders::problem(&draft) {
            self.draft_error = problem.into();
            return;
        }
        for place in [&mut draft.left, &mut draft.right] {
            place.path = place.path.trim().to_owned();
        }
        if draft.name.trim().is_empty() {
            // The name of the folder, or of the other one for a whole drive.
            let last = |place: &Place| {
                place
                    .path
                    .split(['/', '\\'])
                    .rfind(|part| !part.is_empty() && !part.ends_with(':'))
                    .map(str::to_owned)
            };
            draft.name = last(&draft.left)
                .or_else(|| last(&draft.right))
                .unwrap_or_else(|| "Sync".into());
        }
        match self.settings.jobs.iter_mut().find(|job| job.id == draft.id) {
            Some(job) => *job = draft,
            None => self.settings.jobs.push(draft),
        }
        self.draft = None;
        self.save_settings();
    }

    fn connect(&mut self, context: &ComponentContext<Self>) {
        let sender = context.sender();
        let attached = window_state::attach(move |state| {
            sender.send(Message::State(Box::new(state)));
        });
        self.background = if attached {
            link::background() as isize
        } else {
            0
        };
        if self.background != 0 {
            self.tell(&Command::Hello(window_state::window() as isize));
        } else {
            context.spawn_background(|_| {
                std::thread::sleep(Duration::from_millis(50));
                Message::Connect
            });
        }
    }

    /// Clears the status a few seconds after it appears.
    fn expire_status(&mut self, context: &ComponentContext<Self>) {
        const SHOWN: Duration = Duration::from_secs(6);
        if self.status == self.expiring {
            return;
        }
        // Ends the earlier wait too, so a new message has its full time.
        self.status_round += 1;
        if !self.status.is_empty() {
            let round = self.status_round;
            context.spawn_background(move |_| {
                std::thread::sleep(SHOWN);
                Message::StatusExpired(round)
            });
        }
        self.expiring = self.status.clone();
    }

    fn show_accent(&mut self) {
        let color = self
            .high_contrast_color
            .unwrap_or_else(|| configured_accent(&self.settings));
        if let Err(error) = crate::accent::set_accent(color) {
            self.status = error;
        }
    }

    fn handle(&mut self, message: Message, context: &ComponentContext<Self>) {
        match message {
            Message::Nothing => {}
            Message::NavSelection(tag) => {
                if let Some(page) = tag.as_deref().and_then(Page::from_tag) {
                    self.page = page;
                }
            }
            Message::Navigate(tag) => {
                if let Some(page) = Page::from_tag(tag) {
                    self.page = page;
                }
            }
            Message::PaneChanged(open) => self.pane_open = open,
            Message::WindowResized(size) => self.window_width = size.width,
            Message::ColorScheme(dark) => self.is_dark = dark,

            Message::State(state) => self.follow(*state),
            Message::Connect => self.connect(context),
            Message::StatusExpired(round) => {
                if round == self.status_round {
                    self.status.clear();
                }
            }

            Message::StartSync(id) => self.tell(&Command::Sync(id)),
            Message::ToggleSync(id, on) => {
                if let Some(job) = self.settings.jobs.iter_mut().find(|job| job.id == id)
                    && job.enabled != on
                {
                    job.enabled = on;
                    self.save_settings();
                }
            }
            Message::StopSync(id) => self.tell(&Command::Stop(id)),
            Message::SyncAll => self.tell(&Command::SyncAll),
            Message::Pause(paused) => self.tell(&Command::Pause(paused)),
            Message::EditSync(id) => {
                self.draft_error.clear();
                self.draft = match id {
                    Some(id) => self.settings.jobs.iter().find(|job| job.id == id).cloned(),
                    None => Some(SyncJob { id: crate::sync::unique(), ..SyncJob::default() }),
                };
            }
            Message::DraftAccount(left, index) if index > self.state.accounts.len() => {
                // The last choice: a new account, then back here.
                self.return_to = Some(left);
                self.choice_round += 1;
                self.choosing = true;
                self.sign_in = None;
                self.connected = None;
                self.page = Page::Accounts;
            }
            Message::DraftAccount(left, index) => {
                let account = match index {
                    0 => String::new(),
                    index => self.state.accounts.get(index - 1).map(|account| account.id.clone()).unwrap_or_default(),
                };
                if let Some(place) = self.draft_place(left)
                    && place.account != account
                {
                    *place = Place { account, path: String::new() };
                }
            }
            Message::DraftPath(left, path) => {
                if let Some(place) = self.draft_place(left) {
                    place.path = path;
                }
            }
            Message::DraftMode(id) => self.change_draft(|draft| draft.mode = folders::mode_of(id)),
            Message::DraftName(name) => self.change_draft(|draft| draft.name = name),
            Message::DraftWhen(when) => self.change_draft(|draft| draft.when = when.into()),
            Message::DraftConflicts(id) => self.change_draft(|draft| draft.conflicts = folders::conflicts_of(id)),
            Message::DraftExclude(text) => self.change_draft(|draft| draft.exclude = text),
            Message::DraftKeep(keep) => self.change_draft(|draft| draft.keep_deleted = keep),
            Message::SaveSync => self.save_sync(),
            Message::CloseEditor => self.draft = None,
            Message::AskDeleteSync => self.deleting = true,
            Message::DeleteSyncClosed(result) => {
                if std::mem::take(&mut self.deleting)
                    && result == ContentDialogResult::Primary
                    && let Some(draft) = self.draft.take()
                {
                    self.settings.jobs.retain(|job| job.id != draft.id);
                    self.save_settings();
                }
            }
            Message::AskApproval(id) => self.approving = id,
            Message::ApprovalClosed(result) => {
                if let Some(id) = self.approving.take()
                    && result == ContentDialogResult::Primary
                {
                    self.tell(&Command::Approve(id));
                }
            }
            Message::Browse(left) => {
                let Some(place) = self.draft_place(left).cloned() else { return };
                if place.account.is_empty() {
                    context.spawn_background(move |_| {
                        let mut dialog = rfd::FileDialog::new().set_title("Choose a folder");
                        if std::path::Path::new(&place.path).is_dir() {
                            dialog = dialog.set_directory(&place.path);
                        }
                        let folder = dialog.pick_folder().map(|folder| folder.to_string_lossy().into_owned());
                        Message::FolderChosen(left, folder)
                    });
                } else {
                    let path = place.path.replace('\\', "/").trim_matches('/').to_owned();
                    self.browsing = Some((Some(left), place));
                    self.handle(Message::BrowseTo(path), context);
                }
            }
            Message::BrowseTo(path) => {
                if let Some((_, place)) = &mut self.browsing {
                    place.path = path;
                    let place = place.clone();
                    self.state.folders = None;
                    self.tell(&Command::Browse(place));
                }
            }
            Message::BrowseClosed(result) => {
                if let Some((left, place)) = self.browsing.take()
                    && result == ContentDialogResult::Primary
                {
                    match left {
                        Some(left) => self.handle(Message::FolderChosen(left, Some(place.path)), context),
                        None => self.handle(Message::DrivePath(place.path), context),
                    }
                }
            }
            Message::FolderChosen(left, folder) => {
                if let Some(folder) = folder
                    && let Some(place) = self.draft_place(left)
                {
                    place.path = folder;
                }
            }

            Message::OpenSignIn(id) => {
                let account = id.and_then(|id| self.account(&id).cloned()).unwrap_or_default();
                self.sign_in = Some(SignIn { account, ..SignIn::default() });
                self.tell(&Command::CancelSignIn);
            }
            Message::CloseSignIn => {
                self.sign_in = None;
                self.choosing = false;
                self.tell(&Command::CancelSignIn);
                if self.return_to.take().is_some() {
                    self.page = Page::Folders;
                }
            }
            Message::AddAccount => {
                self.connected = None;
                self.choosing = true;
            }
            Message::BackToKinds => {
                self.sign_in = None;
                self.choosing = true;
                self.tell(&Command::CancelSignIn);
            }
            Message::ChooseKind("local") => {
                self.choosing = false;
                match self.return_to.take() {
                    Some(left) => {
                        if let Some(place) = self.draft_place(left) {
                            *place = Place::default();
                        }
                        self.choice_round += 1;
                    }
                    None => {
                        self.draft = Some(SyncJob { id: crate::sync::unique(), ..SyncJob::default() });
                    }
                }
                self.page = Page::Folders;
            }
            Message::ChooseKind(name) => {
                if let Some(kind) = accounts::Kind::ALL.into_iter().find(|kind| kind.name() == name) {
                    let mut account = accounts::Account { kind, ..Default::default() };
                    // The same registration serves every account.
                    let mut own_app = false;
                    if let Some(other) = self.state.accounts.iter().find(|other| {
                        other.kind == accounts::Kind::OneDrive && other.client_id != crate::sync::onedrive::CLIENT_ID
                    }) && kind == accounts::Kind::OneDrive
                    {
                        account.client_id.clone_from(&other.client_id);
                        account.tenant.clone_from(&other.tenant);
                        own_app = true;
                    }
                    self.sign_in = Some(SignIn { account, own_app, ..SignIn::default() });
                    self.state.shares = None;
                    self.tell(&Command::CancelSignIn);
                }
            }
            Message::FindShares => {
                if let Some(form) = &self.sign_in {
                    self.state.shares = None;
                    self.tell(&Command::FindShares(Box::new(form.clone())));
                }
            }
            Message::PickShare(share) => {
                if let Some((server, _)) = &self.state.shares {
                    let address = format!("{server}\\{share}");
                    self.change_form(|form| form.account.server = address);
                }
            }
            Message::UseNextcloud => {
                if let Some(form) = &self.sign_in {
                    let account = accounts::Account {
                        kind: accounts::Kind::Nextcloud,
                        server: form.account.server.clone(),
                        any_certificate: form.account.any_certificate,
                        ..Default::default()
                    };
                    self.sign_in = Some(SignIn { account, ..SignIn::default() });
                    self.tell(&Command::CancelSignIn);
                }
            }
            Message::ConnectedDone => self.connected = None,
            Message::SyncWithAccount(id) => {
                self.connected = None;
                self.draft_error.clear();
                self.draft = Some(SyncJob {
                    id: crate::sync::unique(),
                    right: Place { account: id, path: String::new() },
                    ..SyncJob::default()
                });
                self.page = Page::Folders;
            }
            Message::SignInServer(text) => self.change_form(|form| form.account.server = text),
            Message::SignInUser(text) => self.change_form(|form| form.account.user = text),
            Message::SignInPassword(text) => self.change_form(|form| form.password = text),
            Message::SignInCode(text) => self.change_form(|form| form.code = text),
            Message::SignInClient(text) => self.change_form(|form| form.account.client_id = text),
            Message::SignInTenant(text) => self.change_form(|form| form.account.tenant = text),
            Message::SignInCertificate(any) => self.change_form(|form| form.account.any_certificate = any),
            Message::SignIn => {
                if let Some(form) = &self.sign_in {
                    self.tell(&Command::SignIn(Box::new(form.clone())));
                }
            }
            Message::OwnApp(own) => self.change_form(|form| {
                form.own_app = own;
                if !own {
                    form.account.client_id.clear();
                    form.account.tenant.clear();
                }
            }),
            Message::OpenEntra => {
                if open::that("https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade").is_err() {
                    self.status = "Cannot open the browser".into();
                }
            }
            Message::AskRemoveAccount(id) => {
                let user = self.settings.jobs.iter().find(|job| job.left.account == id || job.right.account == id);
                let drive = self.settings.drives.iter().find(|drive| drive.account == id);
                match (user, drive) {
                    (Some(job), _) => self.status = format!("{} still uses this account", job.name),
                    (_, Some(drive)) => self.status = format!("It is still drive {}: remove that on the Drives page first", drive.letter),
                    _ => self.removing = Some(id),
                }
            }
            Message::RemoveAccountClosed(result) => {
                if let Some(id) = self.removing.take()
                    && result == ContentDialogResult::Primary
                {
                    self.tell(&Command::RemoveAccount(id));
                }
            }

            Message::ToggleDrive(letter, on) => {
                if let Some(drive) = self.settings.drives.iter_mut().find(|drive| drive.letter == letter)
                    && drive.enabled != on
                {
                    drive.enabled = on;
                    self.save_settings();
                }
            }
            Message::EditDrive(letter) => {
                self.drive_error.clear();
                self.choice_round += 1;
                self.drive_draft = Some(self.drive_draft(letter.as_deref()));
            }
            Message::DriveAccount(account) => {
                if let Some(draft) = &mut self.drive_draft
                    && draft.new.account != account
                {
                    draft.new.account = account;
                    draft.new.path.clear();
                    self.drive_error.clear();
                }
            }
            Message::DrivePath(path) => {
                if let Some(draft) = &mut self.drive_draft {
                    draft.new.path = path;
                    self.drive_error.clear();
                }
            }
            Message::DriveLetter(letter) => {
                if let Some(draft) = &mut self.drive_draft {
                    draft.new.letter = letter;
                    self.drive_error.clear();
                }
            }
            Message::BrowseDrive => {
                let Some(draft) = &self.drive_draft else { return };
                if draft.new.account.is_empty() {
                    self.drive_error = "Choose an account".into();
                    return;
                }
                let path = draft.new.path.replace('\\', "/").trim_matches('/').to_owned();
                self.browsing = Some((None, Place { account: draft.new.account.clone(), path: path.clone() }));
                self.handle(Message::BrowseTo(path), context);
            }
            Message::SaveDrive => self.save_drive(),
            Message::CloseDrive => self.drive_draft = None,
            Message::AskDeleteDrive => self.disconnecting = true,
            Message::DeleteDriveClosed(result) => {
                if std::mem::take(&mut self.disconnecting)
                    && result == ContentDialogResult::Primary
                    && let Some(old) = self.drive_draft.take().and_then(|draft| draft.old)
                {
                    self.settings.drives.retain(|drive| *drive != old);
                    self.save_settings();
                }
            }
            Message::OpenDrive(letter) => {
                if open::that(format!("{letter}\\")).is_err() {
                    self.status = format!("Cannot open {letter}");
                }
            }
            Message::AccountForDrive => {
                self.page = Page::Accounts;
                self.handle(Message::AddAccount, context);
            }

            Message::ActivityTab(tab) => self.activity_tab = tab,

            Message::SetTransfers(count) => {
                self.change(|settings| &mut settings.transfers, count.parse().unwrap_or(4));
            }
            Message::SetSyncsAtOnce(count) => {
                self.change(|settings| &mut settings.syncs_at_once, count.parse().unwrap_or(3));
            }
            Message::SetSettle(seconds) => {
                self.change(|settings| &mut settings.settle_seconds, seconds.parse().unwrap_or(5));
            }
            Message::SetServerCheck(minutes) => {
                self.change(|settings| &mut settings.server_minutes, minutes.parse().unwrap_or(10));
            }
            Message::SetNotify(on) => {
                self.change(|settings| &mut settings.notify, on);
            }
            Message::SettingsTabSelected(tab) => {
                if self.settings_tab != tab {
                    self.settings_tab = tab;
                    self.status.clear();
                }
            }
            Message::SetStartWithWindows(value) => {
                if self.start_with_windows != value {
                    match startup::set(value) {
                        Ok(()) => self.start_with_windows = value,
                        Err(error) => self.status = error,
                    }
                }
            }
            Message::SetBadges(on) => {
                if self.badges != on && !self.badges_busy {
                    self.badges = on;
                    self.badges_busy = true;
                    let window = window_state::window() as isize;
                    context.spawn_background(move |_| {
                        Message::BadgesSet(on, badges::install::ask(on, window))
                    });
                }
            }
            Message::BadgesSet(on, result) => {
                self.badges_busy = false;
                match result {
                    Ok(()) => {
                        self.badges_old = false;
                        self.badges_wait = on && badges::install::waits_for_explorer();
                        self.tell(&Command::Badges);
                    }
                    Err(error) => {
                        self.badges = !on;
                        self.status = error;
                    }
                }
            }
            Message::RestartExplorer => {
                self.badges_busy = true;
                context.spawn_background(|_| {
                    Message::ExplorerRestarted(badges::restart_explorer())
                });
            }
            Message::ExplorerRestarted(result) => {
                self.badges_busy = false;
                match result {
                    Ok(()) => self.badges_wait = false,
                    Err(error) => self.status = error,
                }
            }
            Message::SetStartMinimized(value) => {
                self.change(|settings| &mut settings.start_minimized, value);
            }
            Message::SetCloseToTray(value) => {
                self.change(|settings| &mut settings.close_to_tray, value);
            }
            Message::SetMinimizeToTray(value) => {
                self.change(|settings| &mut settings.minimize_to_tray, value);
            }
            Message::SetCheckUpdates(value) => {
                self.change(|settings| &mut settings.check_updates, value);
            }
            Message::SetAutoUpdate(value) => {
                self.change(|settings| &mut settings.auto_update, value);
            }
            Message::CheckUpdates => {
                // The answer appears next to the button.
                self.update_known = true;
                self.tell(&Command::CheckUpdate);
            }
            Message::InstallUpdate => self.tell(&Command::InstallUpdate),

            Message::SetTheme(theme) => {
                if AppSettings::is_valid_theme(theme) {
                    self.change(|settings| &mut settings.theme, theme.into());
                }
            }
            Message::SetFont(font) => {
                if self.settings.font != font {
                    match apply_font(font) {
                        Ok(()) => {
                            self.change(|settings| &mut settings.font, font.into());
                        }
                        Err(error) => self.status = error,
                    }
                }
            }
            Message::SetIconLibrary(library) => {
                if self.change(|settings| &mut settings.icon_pack, library.into()) {
                    icons::select(library, &self.settings.icon_type);
                }
            }
            Message::SetFoldersLayout(layout) => {
                self.change(|settings| &mut settings.folders_layout, layout.into());
            }
            Message::SetIconType(kind) => {
                if icons::has_both_types(&self.settings.icon_pack)
                    && self.change(|settings| &mut settings.icon_type, kind.into())
                {
                    icons::select(&self.settings.icon_pack, kind);
                }
            }
            Message::SetAccent(color) => {
                let value = crate::color::to_hex((color.r, color.g, color.b));
                if self.settings.accent_color != value {
                    self.settings.accent_color = value;
                    self.accent_changed = true;
                    self.show_accent();
                }
            }
            Message::OpenColorPicker => {
                self.color_pick =
                    Some(AppSettings::parse_accent(&self.settings.accent_color).unwrap_or(DEFAULT_ACCENT));
            }
            Message::ColorPicked(color) => {
                self.color_pick = None;
                if let Some(color) = color {
                    self.handle(Message::SetAccent(color), context);
                }
            }
            Message::AppearanceTick(high_contrast) => {
                // Should the background process ever be gone, start it again.
                if !settings::is_preview() && !window_state::is_leaving() {
                    let background = link::background();
                    if background.is_null() {
                        instance::start_background();
                    }
                    // Without one, `connect` is still trying.
                    if self.background != 0 && background as isize != self.background {
                        self.connect(context);
                    }
                }
                if std::mem::take(&mut self.accent_changed) {
                    self.save_settings();
                }
                if high_contrast != self.high_contrast_color {
                    self.high_contrast_color = high_contrast;
                    self.show_accent();
                }
                context.spawn_background(|_| {
                    std::thread::sleep(Duration::from_secs(3));
                    Message::AppearanceTick(crate::accent::high_contrast_color())
                });
            }

            Message::OpenDataFolder => {
                let opened = settings::config_path().and_then(|path| {
                    let folder = path.parent().ok_or("Cannot locate the app data folder")?;
                    std::fs::create_dir_all(folder).map_err(|_| "Cannot create the app data folder")?;
                    open::that(folder).map_err(|_| "Cannot open the app data folder".to_owned())
                });
                self.status = opened.err().unwrap_or_default();
            }
            Message::ResetPreferences => self.confirm_reset = true,
            Message::ResetDialogClosed(result) => {
                // Reported again after one of the buttons closed it.
                if !std::mem::take(&mut self.confirm_reset) || result != ContentDialogResult::Primary {
                    return;
                }
                // Keep here what is data rather than a preference.
                let jobs = std::mem::take(&mut self.settings.jobs);
                let drives = std::mem::take(&mut self.settings.drives);
                self.settings = AppSettings { jobs, drives, ..AppSettings::default() };
                self.settings_writable = true;
                self.status = "Settings restored to defaults".into();
                icons::select(&self.settings.icon_pack, &self.settings.icon_type);
                if let Err(error) = apply_font(&self.settings.font) {
                    self.status = error;
                }
                self.show_accent();
                self.save_settings();
                window_state::set_hiding(self.settings.closes_to_tray(), self.settings.minimizes_to_tray());
            }
        }
    }
}

impl Component for MainWindow {
    type Input = ();
    type Message = Message;

    fn create(_input: &(), context: &ComponentContext<Self>) -> Self {
        let loaded = settings::load();
        let settings_writable = loaded.is_ok();
        let settings_error = loaded.as_ref().err().cloned();
        let settings = loaded.unwrap_or_default();
        let font_error = apply_font(&settings.font).err();
        set_font_previews(fonts::previews());
        icons::select(&settings.icon_pack, &settings.icon_type);
        let high_contrast_color = crate::accent::high_contrast_color();
        let accent_error = crate::accent::set_accent(
            high_contrast_color.unwrap_or_else(|| configured_accent(&settings)),
        )
        .err();

        let preview = settings::is_preview();
        window_state::set_hiding(settings.closes_to_tray(), settings.minimizes_to_tray());
        if !preview {
            context.spawn_background(|_| Message::Connect);
        }
        context.spawn_background(|_| {
            std::thread::sleep(Duration::from_secs(3));
            Message::AppearanceTick(crate::accent::high_contrast_color())
        });

        // Debug previews can open on another page or tab, by its name in small
        // letters, or with a dialog.
        let wanted = std::env::var("LTF_START_PAGE")
            .ok()
            .filter(|_| preview)
            .unwrap_or_default();
        let tab = views::SETTINGS_TABS
            .into_iter()
            .map(|(name, ..)| name)
            .find(|name| name.to_lowercase() == wanted);
        let page = Page::ALL
            .into_iter()
            .find(|page| page.tag().to_lowercase() == wanted);
        // Previews have no background process: what it would say is in a file.
        let state: State = preview
            .then(|| {
                std::fs::read(settings::config_path().ok()?.with_file_name("preview.json")).ok()
            })
            .flatten()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let settings_drive = settings.drives.first().cloned();
        let job = settings.jobs.first();
        let draft = if matches!(wanted.as_str(), "edit" | "browse") {
            job.cloned()
        } else {
            None
        };
        let approving = if wanted == "approve" {
            settings
                .jobs
                .iter()
                .find(|job| {
                    state
                        .statuses
                        .get(&job.id)
                        .is_some_and(|status| status.count > 2)
                })
                .map(|job| job.id.clone())
        } else {
            None
        };
        let browsing = state
            .folders
            .as_ref()
            .filter(|_| wanted == "browse")
            .map(|(place, _)| (Some(false), place.clone()));
        let connected = (wanted == "connected")
            .then(|| state.accounts.first().map(|account| account.id.clone()))
            .flatten();
        Self {
            page: if tab.is_some() || matches!(wanted.as_str(), "picker" | "reset") {
                Page::Settings
            } else {
                page.unwrap_or(match wanted.as_str() {
                    "newaccount" | "addshare" | "addcloud" | "addmega" | "addonedrive"
                    | "addgoogle" | "connected" => Page::Accounts,
                    "editdrive" => Page::Drives,
                    _ => Page::Folders,
                })
            },
            pane_open: false,
            window_width: 960.0,
            is_dark: true,
            color_pick: (wanted == "picker").then_some(DEFAULT_ACCENT),
            confirm_reset: wanted == "reset",
            settings,
            settings_writable,
            status: settings_error
                .or(font_error)
                .or(accent_error)
                .unwrap_or_default(),
            expiring: String::new(),
            status_round: 0,
            start_with_windows: startup::is_enabled(),
            badges: badges::install::is_on(),
            badges_wait: badges::install::waits_for_explorer(),
            badges_old: badges::install::is_old(),
            badges_busy: false,
            state,
            background: 0,
            background_known: false,
            draft,
            draft_error: String::new(),
            deleting: false,
            approving,
            browsing,
            drive_draft: (wanted == "editdrive")
                .then(|| {
                    let drive = settings_drive.clone()?;
                    Some(drives::DriveDraft {
                        old: Some(drive.clone()),
                        new: drive,
                    })
                })
                .flatten(),
            drive_error: String::new(),
            disconnecting: false,
            sign_in: [
                ("addshare", accounts::Kind::Share),
                ("addcloud", accounts::Kind::Nextcloud),
                ("addmega", accounts::Kind::Mega),
                ("addonedrive", accounts::Kind::OneDrive),
                ("addgoogle", accounts::Kind::Google),
            ]
            .into_iter()
            .find(|(name, _)| *name == wanted)
            .map(|(_, kind)| SignIn {
                account: accounts::Account {
                    kind,
                    server: if kind == accounts::Kind::Share {
                        r"\\nas\Photos".into()
                    } else {
                        String::new()
                    },
                    user: if kind == accounts::Kind::Mega {
                        "alex@example.com".into()
                    } else {
                        String::new()
                    },
                    ..Default::default()
                },
                ..SignIn::default()
            }),
            choosing: wanted == "newaccount",
            connected,
            return_to: None,
            choice_round: 0,
            removing: None,
            activity: if preview {
                engine::read_activity()
            } else {
                Vec::new()
            },
            activity_tab: "All",
            update_known: false,
            settings_tab: tab.unwrap_or("General"),
            high_contrast_color,
            accent_changed: false,
        }
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        self.handle(message, context);
        self.expire_status(context);
    }

    fn view(&self, _input: &(), context: &mut ViewContext<Self>) -> View {
        context.window_title(WINDOW_TITLE);
        context.on_window_size(context.callback(Message::WindowResized));
        context.window_visuals(
            WindowVisuals::new()
                .client_size(960.0, 600.0)
                .constraints(WindowConstraints {
                    min_width: Some(760.0),
                    min_height: Some(480.0),
                    ..Default::default()
                })
                .theme(match self.settings.theme.as_str() {
                    "light" => WindowTheme::Light,
                    "system" => WindowTheme::System,
                    _ => WindowTheme::Dark,
                })
                .backdrop(WindowBackdrop::Mica),
        );
        context.on_color_scheme(
            context.callback(|scheme| Message::ColorScheme(scheme == ColorScheme::Dark)),
        );

        let items = Page::MENU.into_iter().map(|page| {
            KeyedView::new(
                page.tag(),
                NavigationViewItem::new()
                    .tag(page.tag())
                    .is_selected(self.page == page)
                    .slots([
                        SlotView::new(NavigationViewItemSlot::Content, page.tag()),
                        SlotView::new(NavigationViewItemSlot::Icon, page.icon().view()),
                    ]),
            )
        });

        let content = ScrollViewer::new()
            .automation_id(format!("scroll-{}", self.page.tag()))
            .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .content(
                // Transparent instead of empty, so clicks on free space register.
                Border::new()
                    .background(Color::transparent())
                    .padding(layout::CONTENT_PADDING)
                    .content(self.page_view(context)),
            );

        let settings_active = self.page == Page::Settings;
        let footer = Button::new()
            .style(ButtonStyle::Subtle)
            .automation_name(Page::Settings.tag())
            .width(if self.pane_open {
                layout::OPEN_NAVIGATION_WIDTH - 8.0
            } else {
                layout::CLOSED_NAVIGATION_WIDTH - 8.0
            })
            .height(36.0)
            .margin(Thickness::new(4.0, 2.0, 4.0, 4.0))
            .horizontal_alignment(HorizontalAlignment::Left)
            .horizontal_content_alignment(HorizontalAlignment::Left)
            .on_click(context.message(Message::Navigate(Page::Settings.tag())))
            .content(widgets::padded(
                0.0,
                StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .children((
                        Border::new()
                            .width(3.0)
                            .height(16.0)
                            .corner_radius(2.0)
                            .background(if settings_active {
                                Brush::Theme(ThemeBrush::Accent)
                            } else {
                                Brush::Solid(Color::transparent())
                            })
                            .content(View::empty()),
                        Border::new()
                            .margin(Thickness::new(
                                8.0,
                                0.0,
                                if self.pane_open { 16.0 } else { 0.0 },
                                0.0,
                            ))
                            .content(widgets::small_icon(Icon::Settings)),
                        widgets::middle(if self.pane_open { "Settings" } else { "" }),
                    )),
            ));

        let navigation = NavigationView::new()
            .pane_display_mode(NavigationViewPaneDisplayMode::Left)
            .open_pane_length(layout::OPEN_NAVIGATION_WIDTH)
            .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
            .is_settings_visible(false)
            .always_show_header(false)
            .is_pane_open(self.pane_open)
            .on_is_pane_open_changed(context.callback(Message::PaneChanged))
            .on_selected_tag_changed(context.callback(Message::NavSelection))
            .slots([
                SlotView::collection(NavigationViewSlot::MenuItems, items),
                SlotView::new(NavigationViewSlot::PaneFooter, footer),
                SlotView::new(NavigationViewSlot::Content, content),
            ]);
        let mut layers = vec![navigation];
        layers.extend(self.dialogs(context));
        Grid::new().keyed_children(
            layers
                .into_iter()
                .enumerate()
                // Keyed by font, which applies to new controls only.
                .map(|(index, layer)| {
                    KeyedView::new(format!("{index}-{}", self.settings.font), layer)
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_titles_of_other_apps_are_not_taken() {
        assert!(is_window_title(WINDOW_TITLE));
        assert!(!is_window_title(&format!("{APP_NAME} Pro")));
    }
}

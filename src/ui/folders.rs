//! The pages about syncs, accounts, and what happened.

use super::icons::Icon;
use super::widgets::*;
use super::*;
use crate::accounts::{Account, Kind};
use crate::engine::{Line, Phase, Status};
use crate::settings::{Place, SyncJob};
use crate::sync::plan::Mode;
use crate::sync::run::{Conflicts, What};

/// Id, icon, and text width of the modes.
const MODES: [(&str, Mode, Icon, f64); 3] = [
    ("Two-way", Mode::TwoWay, Icon::TwoWay, 56.0),
    ("Mirror", Mode::Mirror, Icon::Mirror, 40.0),
    ("Backup", Mode::Backup, Icon::Backup, 46.0),
];
const TIMES: [(&str, &str); 7] = [
    ("change", "On every change"),
    ("5", "Every 5 minutes"),
    ("15", "Every 15 minutes"),
    ("60", "Every hour"),
    ("360", "Every 6 hours"),
    ("1440", "Every day"),
    ("manual", "Only by hand"),
];
const CONFLICTS: [(&str, &str); 4] = [
    ("both", "Keep both"),
    ("newest", "Keep the newest"),
    ("left", "Keep the left one"),
    ("right", "Keep the right one"),
];
/// Lines of the activity on the page.
const SHOWN: usize = 100;

pub(super) fn mode_of(id: &str) -> Mode {
    MODES
        .iter()
        .find(|(name, ..)| *name == id)
        .map_or(Mode::TwoWay, |(_, mode, ..)| *mode)
}

pub(super) fn conflicts_of(id: &str) -> Conflicts {
    match id {
        "newest" => Conflicts::Newest,
        "left" => Conflicts::Left,
        "right" => Conflicts::Right,
        _ => Conflicts::KeepBoth,
    }
}

fn conflicts_id(conflicts: Conflicts) -> &'static str {
    match conflicts {
        Conflicts::KeepBoth => "both",
        Conflicts::Newest => "newest",
        Conflicts::Left => "left",
        Conflicts::Right => "right",
    }
}

pub(super) fn kind_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Share => Icon::Server,
        Kind::WebDav => Icon::Globe,
        Kind::Nextcloud | Kind::OneDrive => Icon::Cloud,
        Kind::Mega => Icon::Shield,
    }
}

fn plural(count: usize, one: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {one}s")
    }
}

pub(super) fn ago(time: i64) -> String {
    match crate::sync::now() - time {
        ..60 => "just now".into(),
        seconds @ 60..3600 => format!("{} ago", plural((seconds / 60) as usize, "minute")),
        seconds @ 3600..86_400 => format!("{} ago", plural((seconds / 3600) as usize, "hour")),
        seconds => format!("{} ago", plural((seconds / 86_400) as usize, "day")),
    }
}

/// List to choose one of several things that are not known before. A new
/// choice of things makes a new control.
fn choice_of(
    ctx: &Ctx,
    name: &str,
    options: Vec<String>,
    selected: Option<usize>,
    round: u64,
    message: impl Fn(usize) -> Message + 'static,
) -> View {
    let key = format!("{round}\n{}", options.join("\n"));
    let list = ComboBox::new()
        .automation_name(name)
        .horizontal_alignment(HorizontalAlignment::Stretch)
        .items_source(options)
        .selected_index(selected)
        .on_selection_changed(
            ctx.callback(move |index: Option<usize>| index.map_or(Message::Nothing, &message)),
        );
    Grid::new().keyed_children([KeyedView::new(key, list)])
}

/// Buttons in a grid as wide as the page, each at least `least` wide.
fn grid_of(width: f64, least: f64, items: Vec<View>) -> View {
    let count = ((width / least) as usize).max(1);
    let rows = items.len().div_ceil(count);
    let cells = items.into_iter().enumerate().map(|(index, item)| {
        KeyedView::new(
            index as u64,
            Border::new()
                .grid_column((index % count) as i32)
                .grid_row((index / count) as i32)
                .content(item),
        )
    });
    Grid::new()
        .columns(vec![GridLength::STAR; count])
        .rows(vec![GridLength::Auto; rows])
        .column_spacing(8.0)
        .row_spacing(8.0)
        .keyed_children(cells.collect::<Vec<_>>())
}

fn password_field(ctx: &Ctx, name: &str, value: &str, message: fn(String) -> Message) -> View {
    PasswordBox::new()
        .automation_name(name)
        .password(value)
        .on_password_changed(ctx.callback(message))
        .into()
}

/// Something with an icon, two lines or more, and its actions.
fn item(icon: Icon, lines: Vec<View>, actions: Vec<View>, below: Option<View>) -> View {
    let row = Grid::new()
        .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
        .column_spacing(16.0)
        .children((
            cell(0, sized_icon(icon, 20.0)),
            cell(1, stack_spaced(2.0, lines)),
            cell(2, horizontal(8.0, actions)),
        ));
    let mut parts = vec![row];
    parts.extend(below);
    card(stack_spaced(12.0, parts))
}

fn one_line(text: impl Into<String>) -> View {
    TextBlock::new()
        .text(text)
        .font_size(13.0)
        .opacity(0.72)
        .max_lines(1)
        .text_trimming(TextTrimming::CharacterEllipsis)
        .into()
}

fn strong(text: impl Into<String>) -> View {
    TextBlock::new()
        .text(text)
        .font_weight(FontWeight::SEMI_BOLD)
        .max_lines(1)
        .text_trimming(TextTrimming::CharacterEllipsis)
        .into()
}

fn status_text(status: &Status) -> String {
    let when = ago(status.ended);
    match status.phase {
        Phase::New => "Not synced yet".into(),
        Phase::Waiting => "Waiting for its turn".into(),
        Phase::Running if status.files == 0 => "Looking for changes".into(),
        Phase::Running => format!(
            "{} of {} · {}",
            status.files_done.min(status.files),
            status.files,
            status.current
        ),
        Phase::Stopping => "Stopping".into(),
        Phase::Done => format!("Up to date · {when}"),
        Phase::Partly => format!(
            "{} could not be synced · {when}",
            plural(status.count, "file")
        ),
        Phase::Failed => format!("{} · {when}", status.note),
        Phase::Stopped => "Stopped".into(),
        Phase::Asking => format!(
            "Waiting for you: this would delete {}",
            plural(status.count, "file")
        ),
    }
}

impl MainWindow {
    pub(super) fn account(&self, id: &str) -> Option<&Account> {
        self.state.accounts.iter().find(|account| account.id == id)
    }

    fn place_text(&self, place: &Place) -> String {
        if place.account.is_empty() {
            return place.path.clone();
        }
        let account = self
            .account(&place.account)
            .map_or("Removed account".to_owned(), Account::title);
        let path = place.path.trim_matches(['/', '\\']);
        let line = if account.starts_with('\\') { '\\' } else { '/' };
        if path.is_empty() {
            account
        } else {
            format!("{account}{line}{path}")
        }
    }

    // ----------------------------------------------------------- Folders

    pub(super) fn folders_page(&self, ctx: &Ctx) -> View {
        if let Some(draft) = &self.draft {
            return self.editor(ctx, draft);
        }
        let jobs = &self.settings.jobs;
        let mut parts = vec![page_header("Folders", &self.status)];
        let add = command(
            ctx,
            Icon::Add,
            "Add sync",
            accent_if(true),
            true,
            Message::EditSync(None),
        );
        parts.push(if jobs.is_empty() {
            horizontal(8.0, vec![add])
        } else {
            let (icon, text) = if self.state.paused {
                (Icon::Play, "Resume")
            } else {
                (Icon::Pause, "Pause")
            };
            split_row(
                horizontal(8.0, vec![add]),
                horizontal(
                    8.0,
                    vec![
                        button(ctx, Icon::Refresh, "Sync all", Message::SyncAll),
                        button(ctx, icon, text, Message::Pause(!self.state.paused)),
                    ],
                ),
            )
        });
        if jobs.is_empty() {
            parts.push(card(label(
                "Add a sync to choose two folders to keep the same.",
            )));
        }
        let cards = jobs
            .iter()
            .map(|job| KeyedView::new(job.id.clone(), self.job_card(ctx, job)));
        parts.push(
            StackPanel::new()
                .spacing(CARD_GAP)
                .keyed_children(cards.collect::<Vec<_>>()),
        );
        stack(parts)
    }

    fn job_card(&self, ctx: &Ctx, job: &SyncJob) -> View {
        let fresh = Status::default();
        let status = self.state.statuses.get(&job.id).unwrap_or(&fresh);
        let (_, _, icon, _) = MODES
            .into_iter()
            .find(|(_, mode, ..)| *mode == job.mode)
            .unwrap_or(MODES[0]);
        let arrow = if job.mode == Mode::TwoWay {
            "↔"
        } else {
            "→"
        };
        let id = || job.id.clone();
        let busy = matches!(
            status.phase,
            Phase::Waiting | Phase::Running | Phase::Stopping
        );
        let mut actions = Vec::new();
        if status.phase == Phase::Asking {
            actions.push(button(
                ctx,
                Icon::Warning,
                "Review",
                Message::AskApproval(Some(id())),
            ));
        }
        actions.push(if busy {
            command(
                ctx,
                Icon::Stop,
                "Stop",
                None,
                status.phase != Phase::Stopping,
                Message::StopSync(id()),
            )
        } else {
            button(ctx, Icon::Refresh, "Sync", Message::StartSync(id()))
        });
        actions.push(button(
            ctx,
            Icon::Edit,
            "Edit",
            Message::EditSync(Some(id())),
        ));
        let progress = (status.phase == Phase::Running).then(|| {
            ProgressBar::new()
                .automation_name("Progress")
                .minimum(0.0)
                .maximum(100.0)
                .value(f64::from(status.percent))
                .is_indeterminate(status.files == 0)
                .into()
        });
        let state = one_line(status_text(status));
        let state = if matches!(status.phase, Phase::Failed | Phase::Partly | Phase::Asking) {
            Grid::new()
                .columns([GridLength::Auto, GridLength::STAR])
                .column_spacing(6.0)
                .children((cell(0, sized_icon(Icon::Warning, 14.0)), cell(1, state)))
        } else {
            state
        };
        let route = format!(
            "{} {arrow} {}",
            self.place_text(&job.left),
            self.place_text(&job.right)
        );
        item(
            icon,
            vec![strong(job.name.clone()), one_line(route), state],
            actions,
            progress,
        )
    }

    fn editor(&self, ctx: &Ctx, draft: &SyncJob) -> View {
        let width = self.content_width();
        let known = self.settings.jobs.iter().any(|job| job.id == draft.id);
        let tabs = MODES.map(|(id, _, icon, text)| Tab {
            id,
            label: id.into(),
            name: id.into(),
            icon,
            text,
        });
        let mode = MODES
            .into_iter()
            .find(|(_, mode, ..)| *mode == draft.mode)
            .map_or("", |(id, ..)| id);
        let two_way = draft.mode == Mode::TwoWay;
        let (left, right) = if two_way {
            ("Left folder", "Right folder")
        } else {
            ("From", "To")
        };
        let about = match draft.mode {
            Mode::TwoWay => "Changes and deletions go both ways.",
            Mode::Mirror => {
                "The second folder becomes an exact copy of the first one. What is only there is deleted."
            }
            Mode::Backup => {
                "New and changed files are copied to the second folder. Nothing is deleted there."
            }
        };
        let mut rows = vec![setting(
            "Sync",
            choice(ctx, "Sync", &TIMES, &draft.when, true, Message::DraftWhen),
        )];
        if two_way {
            rows.push(setting(
                "Conflicts",
                choice(
                    ctx,
                    "Conflicts",
                    &CONFLICTS,
                    conflicts_id(draft.conflicts),
                    true,
                    Message::DraftConflicts,
                ),
            ));
        }
        // The other places have a rubbish bin of their own, or none at all.
        let keeps = |place: &Place| {
            place.account.is_empty()
                || self
                    .account(&place.account)
                    .is_some_and(|account| account.kind == Kind::Share)
        };
        if keeps(&draft.right) || (two_way && keeps(&draft.left)) {
            let name = "Keep deleted files for 30 days";
            rows.push(setting(
                name,
                switch(name, draft.keep_deleted, ctx.callback(Message::DraftKeep)),
            ));
        }
        let field = |name: &str, hint: &str, value: &str, message: fn(String) -> Message| {
            card(
                Grid::new()
                    .columns([
                        GridLength::Pixel(layout::text_width(90.0)),
                        GridLength::STAR,
                    ])
                    .column_spacing(16.0)
                    .children((
                        cell(0, middle(name)),
                        Border::new().grid_column(1).content(text_field(
                            name,
                            hint,
                            value,
                            ctx.callback(message),
                        )),
                    )),
            )
        };
        let mut end = vec![
            command(
                ctx,
                Icon::Save,
                "Save",
                accent_if(true),
                true,
                Message::SaveSync,
            ),
            button(ctx, Icon::Cancel, "Cancel", Message::CloseEditor),
        ];
        if !self.draft_error.is_empty() {
            end.push(middle(self.draft_error.clone()).into());
        }
        let delete = if known {
            button(ctx, Icon::Delete, "Delete", Message::AskDeleteSync)
        } else {
            View::empty()
        };
        stack(vec![
            page_header(if known { "Edit sync" } else { "New sync" }, &self.status),
            tab_bar(
                ctx,
                &tabs,
                mode,
                width,
                Message::DraftMode,
                self.is_dark,
                true,
            ),
            dim(about),
            columns(
                width,
                2,
                vec![
                    self.place_card(ctx, left, &draft.left, true),
                    self.place_card(ctx, right, &draft.right, false),
                ],
            ),
            columns(width, 2, rows),
            field("Name", "Name of this sync", &draft.name, Message::DraftName),
            field(
                "Leave out",
                "*.tmp; cache",
                &draft.exclude,
                Message::DraftExclude,
            ),
            split_row(horizontal(8.0, end), delete),
        ])
    }

    fn place_card(&self, ctx: &Ctx, title: &str, place: &Place, left: bool) -> View {
        let mut names = vec!["This PC and its drives".to_owned()];
        names.extend(self.state.accounts.iter().map(Account::title));
        names.push("Add an account…".to_owned());
        let selected = if place.account.is_empty() {
            Some(0)
        } else {
            self.state
                .accounts
                .iter()
                .position(|account| account.id == place.account)
                .map(|index| index + 1)
        };
        let hint = if place.account.is_empty() {
            r"D:\Folder"
        } else {
            "Folder"
        };
        card(stack_spaced(
            12.0,
            vec![
                strong(title),
                choice_of(
                    ctx,
                    &format!("{title}, place"),
                    names,
                    selected,
                    self.choice_round,
                    move |index| Message::DraftAccount(left, index),
                ),
                Grid::new()
                    .columns([GridLength::STAR, GridLength::Auto])
                    .column_spacing(8.0)
                    .children((
                        Border::new().grid_column(0).content(text_field(
                            title,
                            hint,
                            &place.path,
                            ctx.callback(move |path| Message::DraftPath(left, path)),
                        )),
                        Border::new().grid_column(1).content(button(
                            ctx,
                            Icon::Folder,
                            "Browse",
                            Message::Browse(left),
                        )),
                    )),
            ],
        ))
    }

    // ---------------------------------------------------------- Accounts

    pub(super) fn accounts_page(&self, ctx: &Ctx) -> View {
        if let Some(id) = &self.connected
            && let Some(account) = self.account(id)
        {
            return self.connected_view(ctx, account);
        }
        if let Some(form) = &self.sign_in {
            return self.sign_in_form(ctx, form);
        }
        if self.choosing {
            return self.kinds(ctx);
        }
        let mut parts = vec![
            page_header("Accounts", &self.status),
            horizontal(
                8.0,
                vec![command(
                    ctx,
                    Icon::Add,
                    "Add account",
                    accent_if(true),
                    true,
                    Message::AddAccount,
                )],
            ),
        ];
        if self.state.accounts.is_empty() {
            parts.push(card(stack_spaced(
                4.0,
                vec![
                    strong("No accounts yet"),
                    dim("Add one for a network share, Nextcloud, WebDAV, OneDrive, or MEGA. Folders on this PC and mapped network drives work without an account."),
                ],
            )));
        }
        let cards = self.state.accounts.iter().map(|account| {
            let id = || account.id.clone();
            let who = match account.kind {
                Kind::Share if account.user.is_empty() => "your Windows sign-in".to_owned(),
                Kind::OneDrive | Kind::Mega => account.user.clone(),
                _ if account.user.is_empty() => String::new(),
                _ => account.user.clone(),
            };
            let (title, what) = match account.kind {
                Kind::OneDrive | Kind::Mega => (account.kind.name().to_owned(), who),
                Kind::Share => (account.server.clone(), format!("Network share · {who}")),
                kind => {
                    let host = account
                        .server
                        .trim_start_matches("https://")
                        .trim_start_matches("http://")
                        .to_owned();
                    (
                        host,
                        if who.is_empty() {
                            kind.name().to_owned()
                        } else {
                            format!("{} · {who}", kind.name())
                        },
                    )
                }
            };
            let users: Vec<&str> = self
                .settings
                .jobs
                .iter()
                .filter(|job| job.left.account == account.id || job.right.account == account.id)
                .map(|job| job.name.as_str())
                .collect();
            let used = match users.as_slice() {
                [] => "Not used by a sync yet".to_owned(),
                [one] => format!("Used by {one}"),
                [one, two] => format!("Used by {one} and {two}"),
                [one, rest @ ..] => format!("Used by {one} and {} more", rest.len()),
            };
            KeyedView::new(
                account.id.clone(),
                item(
                    kind_icon(account.kind),
                    vec![strong(title), one_line(what), one_line(used)],
                    vec![
                        button(ctx, Icon::Add, "Add sync", Message::SyncWithAccount(id())),
                        button(
                            ctx,
                            Icon::Person,
                            "Sign in again",
                            Message::OpenSignIn(Some(id())),
                        ),
                        button(ctx, Icon::Delete, "Remove", Message::AskRemoveAccount(id())),
                    ],
                    None,
                ),
            )
        });
        parts.push(
            StackPanel::new()
                .spacing(CARD_GAP)
                .keyed_children(cards.collect::<Vec<_>>()),
        );
        stack(parts)
    }

    /// The kinds of places, to choose the one to add.
    fn kinds(&self, ctx: &Ctx) -> View {
        let tile = |id: &'static str, icon: Icon, title: &str, about: &str| {
            Button::new()
                .automation_name(title)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .vertical_alignment(VerticalAlignment::Stretch)
                .horizontal_content_alignment(HorizontalAlignment::Left)
                .vertical_content_alignment(VerticalAlignment::Top)
                .on_click(ctx.message(Message::ChooseKind(id)))
                .content(padded(
                    8.0,
                    stack_spaced(
                        10.0,
                        vec![
                            Border::new()
                                .horizontal_alignment(HorizontalAlignment::Left)
                                .content(sized_icon(icon, 26.0)),
                            stack_spaced(2.0, vec![strong(title), dim(about)]),
                        ],
                    ),
                ))
        };
        let tiles = vec![
            tile(
                "Nextcloud",
                kind_icon(Kind::Nextcloud),
                "Nextcloud",
                "Sign in in your browser. This app never sees your password.",
            ),
            tile(
                "OneDrive",
                kind_icon(Kind::OneDrive),
                "OneDrive",
                "OneDrive for work or school, with an app registration of your own.",
            ),
            tile(
                "MEGA",
                kind_icon(Kind::Mega),
                "MEGA",
                "Your MEGA cloud drive, encrypted and decrypted on this PC.",
            ),
            tile(
                "Network share",
                kind_icon(Kind::Share),
                "Network share",
                "A shared folder on a NAS or another PC in your network.",
            ),
            tile(
                "WebDAV",
                kind_icon(Kind::WebDav),
                "WebDAV",
                "Any server that offers WebDAV, with a user name and password.",
            ),
            tile(
                "local",
                Icon::System,
                "This PC",
                "Folders on this PC and mapped network drives need no account.",
            ),
        ];
        let back = if self.return_to.is_some() {
            "Back to the sync"
        } else {
            "Cancel"
        };
        stack(vec![
            page_header("Add an account", &self.status),
            dim("Choose where your files are."),
            columns(self.content_width(), 3, tiles),
            horizontal(
                8.0,
                vec![button(ctx, Icon::Back, back, Message::CloseSignIn)],
            ),
        ])
    }

    fn sign_in_form(&self, ctx: &Ctx, form: &crate::accounts::SignIn) -> View {
        let account = &form.account;
        let again = !account.id.is_empty();
        let width = self.content_width();
        let busy = self.state.signing_in;
        let error = if busy {
            ""
        } else {
            self.state.sign_in_error.as_str()
        };
        let text = |name: &str, hint: &str, value: &str, message: fn(String) -> Message| {
            named(name, text_field(name, hint, value, ctx.callback(message)))
        };
        let secret = |name: &str| {
            named(
                name,
                password_field(ctx, name, &form.password, Message::SignInPassword),
            )
        };
        // Only needed for servers with a certificate of their own.
        let certificate = || {
            (account.any_certificate || error.to_lowercase().contains("certificate")).then(|| {
                let name = "Accept any certificate";
                split_row(
                    stack_spaced(
                        2.0,
                        vec![
                            middle(name).into(),
                            dim("Only for a server of your own with a certificate it made itself"),
                        ],
                    ),
                    switch(
                        name,
                        account.any_certificate,
                        ctx.callback(Message::SignInCertificate),
                    ),
                )
            })
        };
        let user = |name: &str| text(name, "", &account.user, Message::SignInUser);
        let (about, ready, mut fields): (&str, bool, Vec<View>) = match account.kind {
            Kind::Share => {
                let mut fields = vec![
                    Grid::new()
                        .columns([GridLength::STAR, GridLength::Auto])
                        .column_spacing(8.0)
                        .children((
                            Border::new().grid_column(0).content(text(
                                "Share",
                                r"\\nas\Photos, or only nas to look for its shares",
                                &account.server,
                                Message::SignInServer,
                            )),
                            Border::new()
                                .grid_column(1)
                                .vertical_alignment(VerticalAlignment::Bottom)
                                .content(button(
                                    ctx,
                                    Icon::Search,
                                    "Find shares",
                                    Message::FindShares,
                                )),
                        )),
                ];
                match &self.state.shares {
                    Some((server, Ok(names))) if names.is_empty() => {
                        fields.push(dim(format!("{server} shares no folders")))
                    }
                    Some((_, Ok(names))) => {
                        let chosen = crate::accounts::share_address(&account.server).to_lowercase();
                        let chips = names.iter().map(|name| {
                            let active = chosen.ends_with(&format!("\\{}", name.to_lowercase()));
                            Button::new()
                                .style(accent_if(active))
                                .automation_name(name.as_str())
                                .horizontal_alignment(HorizontalAlignment::Stretch)
                                .horizontal_content_alignment(HorizontalAlignment::Left)
                                .on_click(ctx.message(Message::PickShare(name.clone())))
                                .content(horizontal(
                                    8.0,
                                    vec![small_icon(Icon::Folder), middle(name.clone()).into()],
                                ))
                        });
                        fields.push(stack_spaced(
                            6.0,
                            vec![
                                middle_dim("Shares").into(),
                                grid_of(width - 34.0, 170.0, chips.collect()),
                            ],
                        ));
                    }
                    Some((_, Err(problem))) => fields.push(dim(problem.clone())),
                    None => {}
                }
                fields.push(columns(
                    width - 34.0,
                    2,
                    vec![user("User name"), secret("Password")],
                ));
                (
                    "Leave the user name empty to use your Windows sign-in.",
                    crate::accounts::share_address(&account.server)
                        .matches('\\')
                        .count()
                        >= 3,
                    fields,
                )
            }
            Kind::Nextcloud => (
                "Your browser opens to approve the access. Nextcloud then gives this app a password of its own, which you can revoke in its security settings.",
                !account.server.trim().is_empty(),
                vec![text(
                    "Server address",
                    "cloud.example.com",
                    &account.server,
                    Message::SignInServer,
                )],
            ),
            Kind::WebDav => (
                "The address of the folder that the server offers over WebDAV.",
                !account.server.trim().is_empty(),
                vec![
                    text(
                        "Address",
                        "https://example.com/dav",
                        &account.server,
                        Message::SignInServer,
                    ),
                    columns(width - 34.0, 2, vec![user("User name"), secret("Password")]),
                ],
            ),
            Kind::OneDrive => (
                "Your browser opens to sign in with Microsoft.",
                !account.client_id.trim().is_empty(),
                vec![
                    columns(
                        width - 34.0,
                        2,
                        vec![
                            text(
                                "Client ID",
                                "00000000-0000-0000-0000-000000000000",
                                &account.client_id,
                                Message::SignInClient,
                            ),
                            text(
                                "Tenant",
                                "organizations",
                                &account.tenant,
                                Message::SignInTenant,
                            ),
                        ],
                    ),
                    split_row(
                        dim(
                            "Register an app in Microsoft Entra, for mobile and desktop, with the redirect address http://localhost",
                        ),
                        button(ctx, Icon::External, "Open Entra", Message::OpenEntra),
                    ),
                ],
            ),
            Kind::Mega => {
                let mut fields = vec![columns(
                    width - 34.0,
                    2,
                    vec![user("E-mail address"), secret("Password")],
                )];
                // Only once MEGA asks for it.
                if !form.code.is_empty() || error.contains("two-factor") {
                    fields.push(text(
                        "Two-factor code",
                        "123456",
                        &form.code,
                        Message::SignInCode,
                    ));
                }
                (
                    "The first sign-in can take a minute: MEGA asks this PC to solve a small puzzle first.",
                    !account.user.trim().is_empty() && !form.password.is_empty(),
                    fields,
                )
            }
        };
        fields.extend(certificate());
        if busy {
            fields.push(
                ProgressBar::new()
                    .automation_name("Signing in")
                    .is_indeterminate(true)
                    .into(),
            );
        }
        let title = match account.kind {
            _ if again => format!("Sign in to {}", account.title()),
            Kind::Share => "Add a network share".to_owned(),
            kind => format!("Add {}", kind.name()),
        };
        let mut end = vec![
            command(
                ctx,
                Icon::Person,
                "Sign in",
                accent_if(true),
                !busy && ready,
                Message::SignIn,
            ),
            if again {
                button(ctx, Icon::Cancel, "Cancel", Message::CloseSignIn)
            } else {
                button(ctx, Icon::Back, "Back", Message::BackToKinds)
            },
        ];
        let note = match account.kind {
            _ if !busy => "",
            Kind::Nextcloud | Kind::OneDrive => "Go on in your browser",
            Kind::Mega => "Signing in, which can take a minute",
            _ => "Signing in",
        };
        if !note.is_empty() {
            end.push(middle(note).into());
        }
        let mut parts = vec![
            page_header(&title, &self.status),
            // Built anew for each kind, so no field shows the text of another.
            StackPanel::new().keyed_children([KeyedView::new(
                account.kind.name(),
                card(stack_spaced(16.0, {
                    let mut all = vec![
                        Grid::new()
                            .columns([GridLength::Auto, GridLength::STAR])
                            .column_spacing(14.0)
                            .children((
                                cell(0, sized_icon(kind_icon(account.kind), 26.0)),
                                cell(1, dim(about)),
                            )),
                    ];
                    all.extend(fields);
                    all
                })),
            )]),
        ];
        if !error.is_empty() {
            let mut line = vec![
                Grid::new()
                    .columns([GridLength::Auto, GridLength::STAR])
                    .column_spacing(10.0)
                    .children((
                        cell(0, small_icon(Icon::Warning)),
                        cell(1, label(error.to_owned())),
                    )),
            ];
            if error == crate::accounts::NEXTCLOUD_FOUND {
                line = vec![split_row(
                    line.remove(0),
                    button(ctx, Icon::Cloud, "Use Nextcloud", Message::UseNextcloud),
                )];
            }
            parts.push(card(stack(line)));
        }
        parts.push(horizontal(8.0, end));
        stack(parts)
    }

    fn connected_view(&self, ctx: &Ctx, account: &Account) -> View {
        stack(vec![
            page_header("Account added", &self.status),
            card(stack_spaced(
                16.0,
                vec![
                    Grid::new()
                        .columns([GridLength::Auto, GridLength::STAR])
                        .column_spacing(16.0)
                        .children((
                            cell(0, sized_icon(Icon::Check, 32.0)),
                            cell(
                                1,
                                stack_spaced(2.0, vec![strong(format!("{} is ready", account.title())), dim("Add a sync to keep one of its folders the same as a folder on this PC.")]),
                            ),
                        )),
                    horizontal(
                        8.0,
                        vec![
                            command(ctx, Icon::Add, "Add a sync", accent_if(true), true, Message::SyncWithAccount(account.id.clone())),
                            button(ctx, Icon::Check, "Done", Message::ConnectedDone),
                        ],
                    ),
                ],
            )),
        ])
    }
    // ---------------------------------------------------------- Activity

    pub(super) fn activity_page(&self, ctx: &Ctx) -> View {
        let tabs = [("All", Icon::List, 18.0), ("Problems", Icon::Warning, 58.0)].map(
            |(id, icon, text)| Tab {
                id,
                label: id.into(),
                name: id.into(),
                icon,
                text,
            },
        );
        let problems = self.activity_tab == "Problems";
        let wanted =
            |line: &&Line| !problems || matches!(line.event.what, What::Failed | What::Conflict);
        let lines: Vec<&Line> = self.activity.iter().filter(wanted).take(SHOWN).collect();
        let mut parts = vec![
            page_header("Activity", &self.status),
            tab_bar(
                ctx,
                &tabs,
                self.activity_tab,
                self.content_width(),
                Message::ActivityTab,
                self.is_dark,
                true,
            ),
        ];
        parts.push(if lines.is_empty() {
            card(label(if problems {
                "No problems."
            } else {
                "Nothing was synced yet."
            }))
        } else {
            let rows = lines
                .iter()
                .enumerate()
                .map(|(index, line)| KeyedView::new(index as u64, activity_row(line)));
            card(
                StackPanel::new()
                    .spacing(12.0)
                    .keyed_children(rows.collect::<Vec<_>>()),
            )
        });
        stack(parts)
    }

    // ----------------------------------------------------------- Dialogs

    pub(super) fn sync_dialogs(&self, ctx: &Ctx) -> Vec<View> {
        let asked = self.approving.as_deref();
        let count = asked
            .and_then(|id| self.state.statuses.get(id))
            .map_or(0, |status| status.count);
        let removing = self
            .removing
            .as_deref()
            .and_then(|id| self.account(id))
            .map(Account::title)
            .unwrap_or_default();
        vec![
            dialog(Dialog {
                open: self.deleting,
                title: "Delete this sync?",
                width: 400.0,
                content: label("The files stay in both folders. They are no longer kept the same."),
                primary: Some((Icon::Delete, "Delete", true)),
                close: "Cancel",
                closed: ctx.callback(Message::DeleteSyncClosed),
            }),
            dialog(Dialog {
                open: asked.is_some(),
                title: "Delete these files?",
                width: 440.0,
                content: label(format!(
                    "This sync would delete {}. That is more than usual, so make sure that both folders are the right ones.",
                    plural(count, "file")
                )),
                primary: Some((Icon::Delete, "Delete and sync", true)),
                close: "Cancel",
                closed: ctx.callback(Message::ApprovalClosed),
            }),
            dialog(Dialog {
                open: self.removing.is_some(),
                title: "Remove this account?",
                width: 400.0,
                content: label(format!(
                    "{removing} is removed from this app. Its files stay where they are."
                )),
                primary: Some((Icon::Delete, "Remove", true)),
                close: "Cancel",
                closed: ctx.callback(Message::RemoveAccountClosed),
            }),
            self.browser(ctx),
        ]
    }

    /// Chooses a folder in an account.
    fn browser(&self, ctx: &Ctx) -> View {
        let place = self.browsing.as_ref().map(|(_, place)| place);
        let path = place.map_or("", |place| place.path.as_str());
        let found = self
            .state
            .folders
            .as_ref()
            .filter(|(of, _)| Some(of) == place)
            .map(|(_, found)| found);
        let row = |icon: Icon, name: &str, message: Message| {
            Button::new()
                .style(ButtonStyle::Subtle)
                .automation_name(name)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .horizontal_content_alignment(HorizontalAlignment::Left)
                .on_click(ctx.message(message))
                .content(horizontal(
                    10.0,
                    vec![small_icon(icon), middle(name).into()],
                ))
        };
        let mut rows = Vec::new();
        if !path.is_empty() {
            let up = crate::sync::parent(path).to_owned();
            rows.push(KeyedView::new(
                "up".to_owned(),
                row(Icon::Back, "Back", Message::BrowseTo(up)),
            ));
        }
        match found {
            None => rows.push(KeyedView::new("wait".to_owned(), dim("Loading"))),
            Some(Err(error)) => rows.push(KeyedView::new("error".to_owned(), label(error.clone()))),
            Some(Ok(names)) if names.is_empty() => {
                rows.push(KeyedView::new("none".to_owned(), dim("No folders in here")))
            }
            Some(Ok(names)) => rows.extend(names.iter().map(|name| {
                let inside = crate::sync::join(path, name);
                KeyedView::new(
                    format!("/{name}"),
                    row(Icon::Folder, name, Message::BrowseTo(inside)),
                )
            })),
        }
        let list = ScrollViewer::new()
            .height(300.0)
            .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .content(StackPanel::new().spacing(2.0).keyed_children(rows));
        dialog(Dialog {
            open: place.is_some(),
            title: "Choose a folder",
            width: 440.0,
            content: stack_spaced(12.0, vec![one_line(format!("/{path}")), list]),
            primary: Some((
                Icon::Folder,
                "Use this folder",
                matches!(found, Some(Ok(_))),
            )),
            close: "Cancel",
            closed: ctx.callback(Message::BrowseClosed),
        })
    }
}

fn activity_row(line: &Line) -> View {
    let event = &line.event;
    let (icon, what) = match event.what {
        What::Copied if event.right => (Icon::Mirror, "Copied to the right".to_owned()),
        What::Copied => (Icon::Back, "Copied to the left".to_owned()),
        What::Deleted if event.right => (Icon::Delete, "Deleted on the right".to_owned()),
        What::Deleted => (Icon::Delete, "Deleted on the left".to_owned()),
        What::Conflict => (
            Icon::Copy,
            format!("Changed on both sides, the older one is now {}", event.note),
        ),
        What::Failed => (Icon::Warning, event.note.clone()),
    };
    let title = if event.path.is_empty() {
        &line.job
    } else {
        &event.path
    };
    Grid::new()
        .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
        .column_spacing(16.0)
        .children((
            cell(0, small_icon(icon)),
            cell(
                1,
                stack_spaced(2.0, vec![middle(title.clone()).into(), one_line(what)]),
            ),
            cell(2, one_line(format!("{} · {}", line.job, ago(line.time)))),
        ))
}

/// Why a sync cannot be saved like this.
pub(super) fn problem(draft: &SyncJob) -> Option<&'static str> {
    for place in [&draft.left, &draft.right] {
        if !place.account.is_empty() {
            continue;
        }
        if place.path.trim().is_empty() {
            return Some("Choose both folders");
        }
        if !std::path::Path::new(place.path.trim()).is_absolute() {
            return Some(r"Write folders in full, like D:\Folder");
        }
    }
    let plain = |place: &Place| {
        let path = place.path.trim().replace('\\', "/").to_lowercase();
        format!("{}/", path.trim_end_matches('/'))
    };
    let (left, right) = (plain(&draft.left), plain(&draft.right));
    let inside = |one: &str, two: &str| one.starts_with(two) || two == "/";
    if draft.left.account == draft.right.account && (inside(&left, &right) || inside(&right, &left))
    {
        return Some("One folder cannot be inside the other");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(left: (&str, &str), right: (&str, &str)) -> SyncJob {
        let place = |(account, path): (&str, &str)| Place {
            account: account.into(),
            path: path.into(),
        };
        SyncJob {
            left: place(left),
            right: place(right),
            ..SyncJob::default()
        }
    }

    #[test]
    fn only_syncs_that_can_work_are_saved() {
        assert!(problem(&draft(("", r"C:\a"), ("", r"D:\a"))).is_none());
        assert!(problem(&draft(("", r"C:\a"), ("", r"C:\ab"))).is_none());
        assert!(problem(&draft(("", r"C:\a"), ("cloud", ""))).is_none());
        assert!(problem(&draft(("one", "a"), ("two", "a"))).is_none());
        assert!(problem(&draft(("", ""), ("", r"D:\a"))).is_some());
        assert!(problem(&draft(("", "a"), ("", r"D:\a"))).is_some());
        assert!(problem(&draft(("", r"C:\a"), ("", r"c:\A\b\"))).is_some());
        assert!(problem(&draft(("one", ""), ("one", "x"))).is_some());
    }

    #[test]
    fn times_are_told_in_words() {
        let now = crate::sync::now();
        assert_eq!(ago(now), "just now");
        assert_eq!(ago(now - 61), "1 minute ago");
        assert_eq!(ago(now - 7300), "2 hours ago");
        assert_eq!(ago(now - 90_000), "1 day ago");
    }
}

//! The page about accounts that are shown as drives.

use super::folders::{bytes, choice_of, logo, one_line, plural, short_title, square, strong};
use super::icons::Icon;
use super::widgets::*;
use super::*;
use crate::accounts::{Account, Kind};
use crate::drive::{self, Phase, Status};

/// A drive in the editor.
#[derive(Clone, Default)]
pub(super) struct DriveDraft {
    /// As it was before, for one that is there already.
    pub old: Option<CloudDrive>,
    pub new: CloudDrive,
}

/// A path in an account however it was written, or nothing for a wrong one.
fn clean(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let parts: Vec<&str> = path
        .split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let wrong = parts.iter().any(|part| matches!(*part, "." | ".."));
    (!wrong).then(|| parts.join("/"))
}

impl MainWindow {
    /// Accounts that can be drives. Windows itself does that with shares.
    fn clouds(&self) -> impl Iterator<Item = &Account> {
        let accounts = self.state.accounts.iter();
        accounts.filter(|account| account.kind != Kind::Share)
    }

    /// Letters for the drive in the editor.
    fn letters(&self, draft: &DriveDraft) -> Vec<String> {
        let own = draft.old.as_ref().map_or("", |old| &old.letter);
        let mut letters = drive::free_letters(own);
        letters.retain(|letter| {
            let mut drives = self.settings.drives.iter();
            letter == own || !drives.any(|drive| drive.letter == *letter)
        });
        letters
    }

    fn drive_status(&self, drive: &CloudDrive) -> Status {
        if !drive.enabled {
            return Status {
                waiting: drive::left_behind(&drive.key()),
                ..Status::default()
            };
        }
        let known = self.state.drives.get(&drive.key());
        known.cloned().unwrap_or_default()
    }

    /// For the editor: an existing drive by its letter, or a new one.
    pub(super) fn drive_draft(&self, letter: Option<&str>) -> DriveDraft {
        let mut drives = self.settings.drives.iter();
        if let Some(old) = drives.find(|drive| Some(drive.letter.as_str()) == letter) {
            return DriveDraft {
                old: Some(old.clone()),
                new: old.clone(),
            };
        }
        let mut draft = DriveDraft::default();
        // An account that is no drive yet comes first.
        let unused = self.clouds().find(|account| {
            let mut drives = self.settings.drives.iter();
            !drives.any(|drive| drive.account == account.id)
        });
        if let Some(account) = unused.or_else(|| self.clouds().next()) {
            draft.new.account.clone_from(&account.id);
        }
        draft.new.letter = self.letters(&draft).into_iter().next().unwrap_or_default();
        draft
    }

    pub(super) fn save_drive(&mut self) {
        let Some(mut draft) = self.drive_draft.clone() else {
            return;
        };
        let checked = clean(&draft.new.path).ok_or_else(|| "This is not a folder".to_owned());
        let checked = checked.and_then(|path| {
            draft.new.path = path;
            self.check_drive(&draft)
        });
        if let Err(problem) = checked {
            self.drive_error = problem;
            return;
        }
        if draft.old.as_ref() != Some(&draft.new) {
            let drives = &mut self.settings.drives;
            let place = drives
                .iter()
                .position(|drive| Some(drive) == draft.old.as_ref());
            match place {
                Some(place) => drives[place] = draft.new,
                None => drives.push(draft.new),
            }
            drives.sort_by(|one, two| one.letter.cmp(&two.letter));
            self.save_settings();
            if !drive::winfsp::installed() {
                self.status = "Install WinFsp first: its page is open in the browser".into();
                let _ = open::that("https://winfsp.dev/rel/");
            }
        }
        self.drive_draft = None;
    }

    fn check_drive(&self, draft: &DriveDraft) -> Result<(), String> {
        let DriveDraft { old, new } = draft;
        if self.account(&new.account).is_none() {
            return Err("Choose an account".into());
        }
        if new.letter.is_empty() {
            return Err("Choose a letter".into());
        }
        let mut others = self
            .settings
            .drives
            .iter()
            .filter(|drive| Some(*drive) != old.as_ref());
        if let Some(other) = others.find(|other| other.key() == new.key()) {
            return Err(format!("This folder is already drive {}", other.letter));
        }
        if let Some(old) = old
            && old.key() != new.key()
        {
            let waiting = self.drive_status(old).waiting;
            if waiting > 0 {
                let files = plural(waiting, "file");
                return Err(format!(
                    "Wait until {files} are uploaded, then change the folder"
                ));
            }
        }
        Ok(())
    }

    pub(super) fn disconnect_text(&self) -> String {
        let old = self
            .drive_draft
            .as_ref()
            .and_then(|draft| draft.old.as_ref());
        let waiting = old.map_or(0, |old| self.drive_status(old).waiting);
        let mut text = "The files stay in the account.".to_owned();
        if waiting > 0 {
            let files = plural(waiting, "file");
            text += &format!(
                " Not uploaded yet: {files}. They wait on this PC until the same folder is a drive again."
            );
        }
        text
    }

    pub(super) fn drives_page(&self, ctx: &Ctx) -> View {
        if let Some(draft) = &self.drive_draft {
            return self.drive_editor(ctx, draft);
        }
        let mut parts = vec![page_header("Drives", &self.status)];
        if self.clouds().next().is_none() && self.settings.drives.is_empty() {
            parts.push(horizontal(
                8.0,
                vec![command(
                    ctx,
                    Icon::Person,
                    "Add account",
                    accent_if(true),
                    true,
                    Message::AccountForDrive,
                )],
            ));
            parts.push(card(stack_spaced(
                4.0,
                vec![
                    strong("No account yet"),
                    dim(
                        "Add a Nextcloud, WebDAV, OneDrive, Google Drive, or MEGA account to show it as a drive.",
                    ),
                ],
            )));
            return stack(parts);
        }
        parts.push(horizontal(
            8.0,
            vec![command(
                ctx,
                Icon::Add,
                "Add drive",
                accent_if(true),
                true,
                Message::EditDrive(None),
            )],
        ));
        if self.settings.drives.is_empty() {
            parts.push(card(stack_spaced(
                4.0,
                vec![
                    strong("No drives yet"),
                    dim("Give an account, or a folder in it, a letter to use it in Explorer and in any program."),
                ],
            )));
        }
        let tiles = self.settings.drives.iter();
        let width = self.content_width();
        parts.push(columns(
            width,
            ((width / 320.0) as usize).clamp(1, 3),
            tiles.map(|drive| self.drive_tile(ctx, drive)).collect(),
        ));
        stack(parts)
    }

    fn drive_tile(&self, ctx: &Ctx, drive: &CloudDrive) -> View {
        let status = self.drive_status(drive);
        let account = self.account(&drive.account);
        let kind = account.map_or("Drive", |account| account.kind.name());
        let name = match crate::sync::name(&drive.path) {
            "" => kind,
            name => name,
        };
        let title = format!("{name} ({})", drive.letter);
        let user = account.map_or("The account was removed", |account| match &*account.user {
            "" => kind,
            user => user,
        });
        let from = match &*drive.path {
            "" => user.to_owned(),
            path => format!("/{path} · {user}"),
        };
        let action = |icon: Icon, label: &str, enabled: bool, message: Message| {
            let name = format!("{label} {}", drive.letter);
            square(ctx, icon, label, &name, enabled, message)
        };
        let letter = || drive.letter.clone();
        let symbol = account.map_or_else(
            || sized_icon(Icon::HardDrive, 24.0),
            |account| logo(account.kind, 24.0),
        );
        let full = status
            .space
            .filter(|space| space.total > 0)
            .map_or(0.0, |space| {
                100.0 - space.free as f64 * 100.0 / space.total as f64
            });
        let on = Border::new()
            .content(switch(
                &format!("{} on", drive.letter),
                drive.enabled,
                ctx.callback({
                    let letter = letter();
                    move |on| Message::ToggleDrive(letter.clone(), on)
                }),
            ))
            .tooltip(if drive.enabled {
                "On: shown in Explorer"
            } else {
                "Off: not shown in Explorer"
            });
        let shade = if drive.enabled { 1.0 } else { 0.5 };
        let shaded = |view: View| Border::new().opacity(shade).content(view);
        card(stack_spaced(
            12.0,
            vec![
                Grid::new()
                    .columns([
                        GridLength::Auto,
                        GridLength::Auto,
                        GridLength::STAR,
                        GridLength::Auto,
                    ])
                    .column_spacing(12.0)
                    .children((
                        cell(0, on),
                        cell(1, shaded(symbol)),
                        cell(
                            2,
                            shaded(stack_spaced(
                                2.0,
                                vec![strong(title), one_line(from.clone())],
                            )),
                        )
                        .tooltip(from),
                        cell(
                            3,
                            horizontal(
                                6.0,
                                vec![
                                    action(
                                        Icon::Folder,
                                        "Open",
                                        drive.enabled && status.phase == Phase::Ready,
                                        Message::OpenDrive(letter()),
                                    ),
                                    action(
                                        Icon::Edit,
                                        "Edit",
                                        true,
                                        Message::EditDrive(Some(letter())),
                                    ),
                                ],
                            ),
                        ),
                    )),
                ProgressBar::new()
                    .automation_name(format!("Used space of {}", drive.letter))
                    .minimum(0.0)
                    .maximum(100.0)
                    .value(full)
                    .into(),
                if drive.enabled {
                    self.drive_state(status)
                } else {
                    one_line(match status.waiting {
                        0 => "Off".to_owned(),
                        count => format!("Off · {} to upload", plural(count, "file")),
                    })
                },
            ],
        ))
    }

    /// How a drive is doing, in one line.
    fn drive_state(&self, status: Status) -> View {
        let files = plural(status.waiting, "file");
        let (text, bad) = match (status.phase, status.space) {
            (Phase::Connecting, _) => ("Connecting…".to_owned(), false),
            (Phase::Failed, _) => (status.note, true),
            (Phase::Ready, _) if !status.note.is_empty() => {
                (format!("{files} not uploaded: {}", status.note), true)
            }
            (Phase::Ready, _) if status.waiting > 0 => (format!("Uploading {files}…"), false),
            (Phase::Ready, Some(space)) => match space.limit {
                Some(limit) => (
                    format!(
                        "Full: {} used, {} allowed",
                        bytes(space.total),
                        bytes(limit)
                    ),
                    true,
                ),
                None => (
                    format!("{} free of {}", bytes(space.free), bytes(space.total)),
                    false,
                ),
            },
            (Phase::Ready, None) => ("Ready".to_owned(), false),
        };
        if !bad {
            return one_line(text);
        }
        let line = TextBlock::new()
            .text(text.clone())
            .font_size(13.0)
            .max_lines(1)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .foreground(self.alert_color());
        let key = u64::from(self.is_dark);
        Grid::new()
            .keyed_children([KeyedView::new(key, line)])
            .tooltip(text)
    }

    fn drive_editor(&self, ctx: &Ctx, draft: &DriveDraft) -> View {
        let width = self.content_width();
        let accounts: Vec<&Account> = self.clouds().collect();
        let ids: Vec<String> = accounts.iter().map(|account| account.id.clone()).collect();
        let letters = self.letters(draft);
        let chosen = letters
            .iter()
            .position(|letter| *letter == draft.new.letter);
        let names = letters.clone();
        let account = choice_of(
            ctx,
            "Account",
            accounts
                .iter()
                .map(|account| short_title(account))
                .collect(),
            ids.iter().position(|id| *id == draft.new.account),
            self.choice_round,
            move |index| Message::DriveAccount(ids.get(index).cloned().unwrap_or_default()),
        );
        let letter = choice_of(
            ctx,
            "Drive letter",
            names,
            chosen,
            self.choice_round,
            move |index| Message::DriveLetter(letters.get(index).cloned().unwrap_or_default()),
        );
        let folder = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(8.0)
            .children((
                Border::new().grid_column(0).content(text_field(
                    "Folder",
                    "Whole account",
                    &draft.new.path,
                    ctx.callback(Message::DrivePath),
                )),
                Border::new().grid_column(1).content(button(
                    ctx,
                    Icon::Folder,
                    "Browse",
                    Message::BrowseDrive,
                )),
            ));
        let part =
            |title: &str, control: View| card(stack_spaced(12.0, vec![strong(title), control]));
        let mut end = vec![
            command(
                ctx,
                Icon::Save,
                "Save",
                accent_if(true),
                true,
                Message::SaveDrive,
            ),
            button(ctx, Icon::Cancel, "Cancel", Message::CloseDrive),
        ];
        if !self.drive_error.is_empty() {
            end.push(middle(self.drive_error.clone()).into());
        }
        let (title, delete) = match &draft.old {
            Some(old) => (
                format!("Edit drive {}", old.letter),
                button(ctx, Icon::Delete, "Remove", Message::AskDeleteDrive),
            ),
            None => ("New drive".to_owned(), View::empty()),
        };
        stack(vec![
            page_header(&title, &self.status),
            columns(
                width,
                2,
                vec![part("Account", account), part("Drive letter", letter)],
            ),
            part("Folder in the account", folder),
            split_row(horizontal(8.0, end), delete),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn folders_are_understood_however_they_are_written() {
        for path in [
            "Work/Photos",
            "/Work/Photos/",
            r"\Work\\Photos ",
            "Work / Photos",
        ] {
            assert_eq!(clean(path).as_deref(), Some("Work/Photos"));
        }
        assert_eq!(clean(" / ").as_deref(), Some(""));
        assert_eq!(clean("Work/../Photos"), None);
    }
}

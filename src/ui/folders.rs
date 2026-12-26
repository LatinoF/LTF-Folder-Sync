//! The pages about syncs, accounts, and what happened.

use super::icons::Icon;
use super::widgets::*;
use super::*;
use crate::accounts::{Account, Kind};
use crate::drive;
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

/// Button with only a symbol. `name` is for screen readers.
fn square(ctx: &Ctx, icon: Icon, label: &str, name: &str, enabled: bool, message: Message) -> View {
    Button::new()
        .is_enabled(enabled)
        .automation_name(name)
        .min_width(0.0)
        .width(32.0)
        .height(32.0)
        .on_click(ctx.message(message))
        .content(padded(0.0, small_icon(icon)))
        .tooltip(label)
}

/// A size as Explorer writes it.
fn bytes(size: u64) -> String {
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < 5 {
        value /= 1024.0;
        unit += 1;
    }
    let digits = usize::from(value < 10.0 && unit > 0 && value.fract() >= 0.05);
    format!(
        "{value:.digits$} {}",
        ["bytes", "KB", "MB", "GB", "TB", "PB"][unit]
    )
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

/// Logos of the services, from Simple Icons (CC0), drawn in the color of the
/// other icons. The paths are rewritten with absolute M, L, C, and Z only by
/// assets/logo-paths.py, because the shorthand forms draw wrong in WinUI.
const NEXTCLOUD: &str = "M12.018 6.537C9.518 6.537 7.418 8.249 6.777 10.552C6.217 9.32 4.984 8.447 3.552 8.447C2.929 8.45 2.318 8.616 1.779 8.928C1.241 9.241 0.793 9.689 0.481 10.227C0.169 10.766 0.003 11.377 0 12C0.003 12.623 0.169 13.234 0.481 13.773C0.793 14.311 1.241 14.759 1.779 15.072C2.318 15.384 2.929 15.55 3.552 15.553C4.984 15.553 6.216 14.679 6.776 13.447C7.417 15.751 9.518 17.463 12.018 17.463C14.505 17.463 16.594 15.77 17.249 13.486C17.818 14.696 19.032 15.553 20.447 15.553C21.07 15.55 21.681 15.384 22.22 15.072C22.759 14.76 23.207 14.312 23.519 13.773C23.831 13.234 23.997 12.623 24 12C23.997 11.377 23.831 10.766 23.519 10.227C23.207 9.688 22.759 9.24 22.22 8.928C21.681 8.616 21.07 8.45 20.447 8.447C19.031 8.447 17.817 9.305 17.248 10.514C16.594 8.23 14.505 6.536 12.018 6.537M12.018 8.622C13.896 8.622 15.396 10.122 15.396 12C15.396 13.878 13.896 15.378 12.018 15.378C11.574 15.38 11.134 15.294 10.723 15.125C10.312 14.956 9.939 14.708 9.625 14.394C9.311 14.079 9.062 13.706 8.893 13.295C8.724 12.884 8.639 12.444 8.641 12C8.641 10.122 10.141 8.622 12.018 8.622M3.552 10.532C4.374 10.532 5.019 11.177 5.019 12C5.019 12.823 4.375 13.467 3.552 13.468C3.359 13.47 3.167 13.434 2.988 13.361C2.809 13.288 2.646 13.18 2.509 13.043C2.373 12.906 2.265 12.744 2.192 12.564C2.119 12.385 2.083 12.193 2.085 12C2.083 11.807 2.119 11.615 2.192 11.436C2.265 11.257 2.373 11.094 2.51 10.958C2.646 10.821 2.809 10.713 2.988 10.64C3.167 10.567 3.359 10.531 3.552 10.533ZM20.447 10.532C21.27 10.532 21.915 11.177 21.915 12C21.915 12.823 21.27 13.468 20.447 13.468C20.254 13.47 20.062 13.434 19.883 13.361C19.704 13.288 19.541 13.18 19.404 13.043C19.268 12.906 19.16 12.744 19.087 12.564C19.014 12.385 18.978 12.193 18.98 12C18.978 11.807 19.014 11.615 19.087 11.436C19.16 11.257 19.268 11.094 19.405 10.958C19.541 10.821 19.704 10.713 19.883 10.64C20.062 10.567 20.254 10.531 20.447 10.533Z";
const ONEDRIVE: &str = "M19.453 9.95C20.094 9.989 20.689 10.145 21.24 10.418C21.791 10.691 22.271 11.047 22.682 11.484C23.092 11.922 23.414 12.426 23.648 12.996C23.883 13.567 24 14.172 24 14.812C24 15.484 23.871 16.115 23.613 16.705C23.356 17.295 23.006 17.811 22.564 18.252C22.122 18.693 21.607 19.043 21.018 19.301C20.428 19.559 19.797 19.688 19.125 19.688L6 19.688C5.172 19.688 4.395 19.53 3.668 19.213C2.941 18.896 2.307 18.466 1.764 17.923C1.221 17.38 0.791 16.745 0.474 16.02C0.158 15.293 0 14.516 0 13.688C0 13.031 0.103 12.402 0.31 11.801C0.517 11.199 0.805 10.646 1.172 10.143C1.539 9.639 1.98 9.197 2.496 8.818C3.012 8.439 3.582 8.152 4.207 7.957C4.496 7.871 4.78 7.809 5.057 7.77C5.334 7.73 5.621 7.703 5.918 7.688L5.93 7.688C6.273 7.164 6.676 6.693 7.137 6.275C7.598 5.857 8.098 5.502 8.637 5.209C9.176 4.916 9.744 4.693 10.342 4.541C10.939 4.388 11.554 4.312 12.187 4.312C13.039 4.312 13.858 4.451 14.643 4.729C15.428 5.006 16.142 5.393 16.787 5.889C17.432 6.385 17.984 6.978 18.445 7.669C18.906 8.361 19.242 9.121 19.453 9.949ZM12.188 5.813C11.305 5.813 10.465 5.994 9.668 6.357C8.871 6.72 8.191 7.242 7.628 7.922C7.925 8 8.209 8.1 8.478 8.221C8.748 8.342 9.012 8.48 9.27 8.637L14.05 11.497L16.781 10.347C16.961 10.269 17.143 10.201 17.326 10.143C17.51 10.084 17.703 10.035 17.906 9.996C17.711 9.371 17.426 8.803 17.051 8.291C16.676 7.779 16.237 7.34 15.732 6.973C15.229 6.606 14.676 6.32 14.074 6.117C13.472 5.914 12.843 5.812 12.188 5.813M2.414 16.395L12.328 12.211L8.496 9.914C8.105 9.68 7.695 9.5 7.266 9.375C6.836 9.25 6.394 9.187 5.941 9.187C5.332 9.187 4.758 9.308 4.219 9.551C3.68 9.793 3.209 10.119 2.807 10.529C2.404 10.94 2.086 11.418 1.852 11.965C1.617 12.512 1.5 13.086 1.5 13.688C1.5 14.157 1.578 14.631 1.734 15.111C1.89 15.591 2.117 16.019 2.414 16.395M19.125 18.188C19.5 18.188 19.86 18.129 20.203 18.012C20.546 17.895 20.867 17.723 21.164 17.496L13.934 13.172L3.633 17.508C3.984 17.727 4.361 17.895 4.763 18.012C5.166 18.129 5.578 18.187 6 18.187ZM22.137 16.336C22.379 15.851 22.5 15.344 22.5 14.813C22.5 14.297 22.402 13.828 22.207 13.406C22.012 12.984 21.748 12.627 21.416 12.334C21.084 12.041 20.695 11.815 20.25 11.654C19.805 11.493 19.336 11.413 18.844 11.414C18.563 11.414 18.283 11.447 18.006 11.514C17.729 11.581 17.457 11.665 17.191 11.766C16.926 11.867 16.664 11.979 16.406 12.1C16.149 12.221 15.895 12.336 15.645 12.445Z";
const MEGA: &str = "M12 0C5.372 0 0 5.372 0 12C0 18.628 5.372 24 12 24C18.628 24 24 18.628 24 12C24 5.372 18.628 0 12 0M18.23 16.244C18.23 16.293 18.221 16.342 18.202 16.387C18.183 16.432 18.156 16.473 18.121 16.508C18.087 16.543 18.045 16.57 18 16.589C17.955 16.607 17.906 16.616 17.857 16.616L16.29 16.616C16.241 16.616 16.193 16.607 16.147 16.588C16.102 16.57 16.061 16.542 16.026 16.508C15.992 16.473 15.964 16.432 15.946 16.387C15.927 16.341 15.918 16.293 15.918 16.244L15.918 11.416C15.918 11.376 15.872 11.356 15.838 11.383L12.518 14.703C12.426 14.794 12.312 14.86 12.187 14.893C12.062 14.926 11.931 14.926 11.806 14.893C11.681 14.86 11.567 14.794 11.475 14.703L8.155 11.383C8.128 11.356 8.075 11.376 8.075 11.416L8.075 16.244C8.075 16.293 8.066 16.341 8.047 16.387C8.029 16.432 8.001 16.473 7.967 16.508C7.932 16.542 7.891 16.57 7.846 16.588C7.8 16.607 7.752 16.616 7.703 16.616L6.136 16.616C6.087 16.616 6.039 16.607 5.993 16.588C5.948 16.57 5.907 16.542 5.872 16.508C5.838 16.473 5.81 16.432 5.792 16.387C5.773 16.341 5.764 16.293 5.764 16.244L5.764 7.757C5.764 7.551 5.93 7.385 6.136 7.385L7.212 7.385C7.31 7.386 7.406 7.406 7.496 7.443C7.586 7.481 7.668 7.536 7.737 7.605L11.867 11.735C11.884 11.753 11.904 11.767 11.926 11.776C11.949 11.786 11.973 11.791 11.997 11.791C12.021 11.791 12.045 11.786 12.068 11.776C12.09 11.767 12.11 11.753 12.127 11.735L16.257 7.605C16.397 7.465 16.582 7.385 16.782 7.385L17.857 7.385C18.063 7.385 18.229 7.551 18.229 7.757Z";

/// The logo of the service, or a symbol for the others.
pub(super) fn logo(kind: Kind, size: f64) -> View {
    let path = match kind {
        Kind::Nextcloud => NEXTCLOUD,
        Kind::OneDrive => ONEDRIVE,
        Kind::Mega => MEGA,
        Kind::Share | Kind::WebDav => return sized_icon(kind_icon(kind), size),
    };
    // The empty figures keep the grid of 24 by 24, as for the other icons.
    let icon = PathIcon::new().data(format!("F1 M0 0L0 0Z M24 24L24 24Z {path}"));
    Viewbox::new()
        .width(size)
        .height(size)
        .vertical_alignment(VerticalAlignment::Center)
        .slots([SlotView::new(ViewboxSlot::Child, icon)])
}

/// What a sync does and when, in words.
struct SyncKind {
    icon: Icon,
    name: &'static str,
    when: &'static str,
    /// The same as `when`, for narrow places.
    short: &'static str,
}

fn kind_of(job: &SyncJob) -> SyncKind {
    let (name, _, icon, _) = MODES
        .into_iter()
        .find(|(_, mode, ..)| *mode == job.mode)
        .unwrap_or(MODES[0]);
    let (_, when) = TIMES
        .into_iter()
        .find(|(id, _)| *id == job.when)
        .unwrap_or(TIMES[0]);
    let short = match job.when.as_str() {
        "5" => "5 minutes",
        "15" => "15 minutes",
        "60" => "Hourly",
        "360" => "6 hours",
        "1440" => "Daily",
        "manual" => "By hand",
        _ => "On change",
    };
    SyncKind {
        icon,
        name,
        when,
        short,
    }
}

/// How a sync is doing, see `sync_state`.
struct SyncState {
    icon: Icon,
    title: String,
    more: String,
    /// Everything about it, for the tooltip.
    all: String,
    /// For what needs a look.
    color: Option<Color>,
}

impl SyncState {
    fn line(&self, text: String) -> View {
        let block = TextBlock::new()
            .text(text)
            .max_lines(1)
            .text_trimming(TextTrimming::CharacterEllipsis);
        let block = match self.color {
            Some(color) => block.foreground(color),
            None => block,
        };
        // A new symbol for each color: an existing one would keep its color.
        let key = self.color.map_or(0, |color| {
            u64::from_be_bytes([0, 0, 0, 0, 1, color.r, color.g, color.b])
        });
        let icon = StackPanel::new()
            .keyed_children([KeyedView::new(key, self.icon.tinted(self.color, 16.0))]);
        with_icon(icon, block.into()).tooltip(self.all.clone())
    }
}

/// Text in one line, cut where the room ends.
fn plain(text: impl Into<String>) -> View {
    TextBlock::new()
        .text(text)
        .max_lines(1)
        .text_trimming(TextTrimming::CharacterEllipsis)
        .into()
}

fn with_icon(icon: View, text: View) -> View {
    Grid::new()
        .columns([GridLength::Pixel(16.0), GridLength::STAR])
        .column_spacing(8.0)
        .children((cell(0, icon), cell(1, text)))
}

/// A sync that is off stands back.
fn faded(job: &SyncJob, view: View) -> View {
    Border::new()
        .opacity(if job.enabled { 1.0 } else { 0.5 })
        .content(view)
}

/// A card whose content reaches its edges.
fn frame(content: View) -> View {
    surface(Thickness::uniform(0.0), content)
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

    /// A place of a sync: its logo, its service, and where on it.
    fn place_parts(&self, place: &Place) -> (View, String, String) {
        let path = place.path.trim_matches(['/', '\\']);
        match self.account(&place.account) {
            _ if place.account.is_empty() => (
                sized_icon(Icon::Folder, 16.0),
                "This PC".to_owned(),
                place.path.clone(),
            ),
            None => (
                sized_icon(Icon::Warning, 16.0),
                "Removed account".to_owned(),
                format!("/{path}"),
            ),
            Some(account) => {
                let server = account
                    .server
                    .trim_start_matches("https://")
                    .trim_start_matches("http://");
                let (service, line) = match account.kind {
                    Kind::Share => (
                        "Network share".to_owned(),
                        if path.is_empty() {
                            server.to_owned()
                        } else {
                            format!("{server}\\{path}")
                        },
                    ),
                    Kind::Nextcloud | Kind::WebDav => (
                        format!("{} · {server}", account.kind.name()),
                        format!("/{path}"),
                    ),
                    Kind::OneDrive | Kind::Mega => (
                        format!("{} · {}", account.kind.name(), account.user),
                        format!("/{path}"),
                    ),
                };
                (logo(account.kind, 16.0), service, line)
            }
        }
    }

    // ----------------------------------------------------------- Folders

    pub(super) fn folders_page(&self, ctx: &Ctx) -> View {
        if let Some(draft) = &self.draft {
            return self.editor(ctx, draft);
        }
        let jobs = &self.settings.jobs;
        let mut parts = vec![page_header("Folders", &self.status)];
        let add = tool(
            ctx,
            Icon::Add,
            "Add sync",
            accent_if(true),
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
                        self.layout_bar(ctx),
                        tool(ctx, Icon::Refresh, "Sync all", None, Message::SyncAll),
                        tool(ctx, icon, text, None, Message::Pause(!self.state.paused)),
                    ],
                ),
            )
        });
        if jobs.is_empty() {
            parts.push(card(label(
                "Add a sync to choose two folders to keep the same.",
            )));
        }
        parts.push(match self.settings.folders_layout.as_str() {
            _ if jobs.is_empty() => stack(Vec::new()),
            "table" => self.sync_table(ctx),
            "tiles" => {
                // At least this wide, and never more than three in a row.
                let count = (self.content_width() + CARD_GAP) / (320.0 + CARD_GAP);
                columns(
                    self.content_width(),
                    (count as usize).clamp(1, 3),
                    jobs.iter().map(|job| self.sync_tile(ctx, job)).collect(),
                )
            }
            _ => StackPanel::new().spacing(CARD_GAP).keyed_children(
                jobs.iter()
                    .map(|job| KeyedView::new(job.id.clone(), self.sync_row(ctx, job)))
                    .collect::<Vec<_>>(),
            ),
        });
        stack(parts)
    }

    /// A place in one line, with the name of the service where the path alone
    /// does not tell.
    fn place_line(&self, place: &Place) -> View {
        let (icon, service, line) = self.place_parts(place);
        let about = format!("{service}\n{line}");
        let text = match self.account(&place.account) {
            Some(account) if account.kind != Kind::Share => {
                format!("{}{line}", account.kind.name())
            }
            _ => line,
        };
        with_icon(icon, plain(text)).tooltip(about)
    }

    /// Chooses how the syncs are shown.
    fn layout_bar(&self, ctx: &Ctx) -> View {
        const WIDTH: f64 = tool_bar_width(3);
        let tabs = [
            ("table", "Table", Icon::Table),
            ("tiles", "Tiles", Icon::Tiles),
            ("rows", "Rows", Icon::Rows),
        ]
        .map(|(id, label, icon)| Tab {
            id,
            label: label.into(),
            name: format!("Show as {}", label.to_lowercase()),
            icon,
            // Symbols only.
            text: WIDTH,
        });
        let selected = match self.settings.folders_layout.as_str() {
            id @ ("table" | "tiles") => id,
            _ => "rows",
        };
        Border::new().width(WIDTH).content(tab_bar_sized(
            ctx,
            &tabs,
            selected,
            WIDTH,
            Message::SetFoldersLayout,
            self.is_dark,
            true,
            TOOL_TAB,
        ))
    }

    fn status_of(&self, job: &SyncJob) -> Status {
        self.state
            .statuses
            .get(&job.id)
            .cloned()
            .unwrap_or_default()
    }

    fn sync_switch(&self, ctx: &Ctx, job: &SyncJob) -> View {
        let id = job.id.clone();
        Border::new()
            .content(switch(
                &format!("{} on", job.name),
                job.enabled,
                ctx.callback(move |on| Message::ToggleSync(id.clone(), on)),
            ))
            .tooltip(if job.enabled {
                "On: syncs by itself"
            } else {
                "Off: syncs only when you click Sync"
            })
    }

    /// The two buttons of a sync, equally wide on every sync.
    fn sync_buttons(&self, ctx: &Ctx, job: &SyncJob) -> View {
        let phase = self.status_of(job).phase;
        let id = || job.id.clone();
        let (icon, label, message) = match phase {
            Phase::Asking => (Icon::Warning, "Review", Message::AskApproval(Some(id()))),
            Phase::Waiting | Phase::Running | Phase::Stopping => {
                (Icon::Stop, "Stop", Message::StopSync(id()))
            }
            _ => (Icon::Refresh, "Sync", Message::StartSync(id())),
        };
        let square = |icon: Icon, label: &str, enabled: bool, message: Message| -> View {
            let name = format!("{label} {}", job.name);
            square(ctx, icon, label, &name, enabled, message)
        };
        horizontal(
            6.0,
            vec![
                square(icon, label, phase != Phase::Stopping, message),
                square(Icon::Edit, "Edit", true, Message::EditSync(Some(id()))),
            ],
        )
    }

    /// How the last or current run went: symbol, short text, and more about it.
    fn sync_state(&self, job: &SyncJob) -> SyncState {
        let status = self.status_of(job);
        let when = || {
            if status.ended > 0 {
                ago(status.ended)
            } else {
                "Never synced".to_owned()
            }
        };
        let (icon, title, more) = match status.phase {
            Phase::Waiting => (
                Icon::Waiting,
                "Waiting".to_owned(),
                "For its turn".to_owned(),
            ),
            Phase::Running if status.files == 0 => (
                Icon::Refresh,
                "Checking".into(),
                "Looking for changes".into(),
            ),
            Phase::Running => (
                Icon::Refresh,
                format!(
                    "{} of {}",
                    status.files_done.min(status.files),
                    status.files
                ),
                status.current.clone(),
            ),
            Phase::Stopping => (Icon::Stop, "Stopping".into(), "Ends after this file".into()),
            Phase::Asking => (
                Icon::Warning,
                "Needs approval".into(),
                format!("Would delete {}", plural(status.count, "file")),
            ),
            _ if !job.enabled => (Icon::Minus, "Off".into(), when()),
            Phase::New => (
                Icon::Waiting,
                "Not synced yet".into(),
                "Never synced".into(),
            ),
            Phase::Done => (Icon::Check, "Up to date".into(), when()),
            Phase::Partly => (
                Icon::Warning,
                format!("{} failed", plural(status.count, "file")),
                when(),
            ),
            Phase::Failed => (Icon::Warning, "Failed".into(), status.note.clone()),
            Phase::Stopped => (Icon::Stop, "Stopped".into(), when()),
        };
        let warning = self.alert_color();
        SyncState {
            icon,
            title,
            more,
            all: status_text(&status),
            color: match status.phase {
                Phase::Asking => Some(warning),
                Phase::Partly | Phase::Failed if job.enabled => Some(warning),
                _ => None,
            },
        }
    }

    /// A line along the bottom edge while the sync runs, over the content so
    /// that nothing moves.
    fn with_progress(&self, job: &SyncJob, content: View) -> View {
        let status = self.status_of(job);
        let mut layers = vec![KeyedView::new("content", content)];
        if status.phase == Phase::Running {
            layers.push(KeyedView::new(
                "progress",
                ProgressBar::new()
                    .automation_name("Progress")
                    .vertical_alignment(VerticalAlignment::Bottom)
                    .minimum(0.0)
                    .maximum(100.0)
                    .value(f64::from(status.percent))
                    .is_indeterminate(status.files == 0),
            ));
        }
        Grid::new().keyed_children(layers)
    }

    /// One line with columns shared by all syncs, under their headings.
    fn sync_table(&self, ctx: &Ctx) -> View {
        // Without room for all columns, the times go: they are in the tooltip
        // of the kind.
        let times = self.content_width() >= 820.0;
        let grid =
            |cells: Vec<View>, height: f64| -> View {
                let mut widths = vec![
                    GridLength::Pixel(40.0),
                    GridLength::Pixel(18.0),
                    GridLength::Star(if times { 1.0 } else { 0.9 }),
                    GridLength::Star(if times { 1.25 } else { 1.0 }),
                    GridLength::Star(if times { 1.35 } else { 1.0 }),
                ];
                if times {
                    widths.push(GridLength::Pixel(layout::text_width(96.0)));
                }
                widths.extend([GridLength::Star(1.3), GridLength::Pixel(70.0)]);
                Grid::new()
                    .height(height)
                    .margin(Thickness::new(16.0, 0.0, 16.0, 0.0))
                    .columns(widths)
                    .column_spacing(14.0)
                    .keyed_children(cells.into_iter().enumerate().map(|(index, view)| {
                        KeyedView::new(index as u64, cell(index as i32, view))
                    }))
            };
        let mut heads = vec!["On", "", "Name", "From", "To"];
        if times {
            heads.push("Runs");
        }
        heads.extend(["Status", ""]);
        let mut rows = vec![KeyedView::new(
            "headings",
            grid(heads.into_iter().map(one_line).collect(), 36.0),
        )];
        for job in &self.settings.jobs {
            let kind = kind_of(job);
            let state = self.sync_state(job);
            let short = match self.status_of(job).phase {
                Phase::Done if job.enabled => state.more.clone(),
                _ => state.title.clone(),
            };
            let place = |place: &Place| {
                let (icon, service, line) = self.place_parts(place);
                let about = format!("{service}\n{line}");
                with_icon(icon, plain(line)).tooltip(about)
            };
            let mut cells = vec![
                self.sync_switch(ctx, job),
                faded(
                    job,
                    Border::new()
                        .content(small_icon(kind.icon))
                        .tooltip(format!("{} · {}", kind.name, kind.when)),
                ),
                faded(job, strong(job.name.clone()).tooltip(job.name.clone())),
                faded(job, place(&job.left)),
                faded(job, place(&job.right)),
            ];
            if times {
                cells.push(faded(job, one_line(kind.short)));
            }
            cells.extend([faded(job, state.line(short)), self.sync_buttons(ctx, job)]);
            rows.push(KeyedView::new(
                job.id.clone(),
                Border::new()
                    .border_brush(ThemeBrush::CardStroke)
                    .border_thickness(Thickness::new(0.0, 1.0, 0.0, 0.0))
                    .content(self.with_progress(job, grid(cells, 50.0))),
            ));
        }
        frame(StackPanel::new().keyed_children(rows))
    }

    /// A card as wide as the others, several in a row.
    fn sync_tile(&self, ctx: &Ctx, job: &SyncJob) -> View {
        let kind = kind_of(job);
        let state = self.sync_state(job);
        let text = format!("{} · {}", state.title, state.more);
        let head = Grid::new()
            .columns([GridLength::Pixel(40.0), GridLength::STAR, GridLength::Auto])
            .column_spacing(12.0)
            .children((
                cell(0, self.sync_switch(ctx, job)),
                cell(
                    1,
                    faded(
                        job,
                        stack_spaced(
                            2.0,
                            vec![
                                strong(job.name.clone()),
                                one_line(format!("{} · {}", kind.name, kind.when)),
                            ],
                        ),
                    ),
                ),
                cell(2, faded(job, sized_icon(kind.icon, 20.0))),
            ));
        let foot = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(12.0)
            .children((
                cell(0, faded(job, state.line(text))),
                cell(1, self.sync_buttons(ctx, job)),
            ));
        frame(
            self.with_progress(
                job,
                Border::new()
                    .padding(Thickness::uniform(16.0))
                    .content(stack_spaced(
                        12.0,
                        vec![
                            head,
                            faded(
                                job,
                                stack_spaced(
                                    8.0,
                                    vec![self.place_line(&job.left), self.place_line(&job.right)],
                                ),
                            ),
                            foot,
                        ],
                    )),
            ),
        )
    }

    /// A low card over the whole width, with the same columns on every sync.
    fn sync_row(&self, ctx: &Ctx, job: &SyncJob) -> View {
        let kind = kind_of(job);
        let state = self.sync_state(job);
        let two = |first: View, second: View| faded(job, stack_spaced(3.0, vec![first, second]));
        let place = |place: &Place| {
            let (icon, service, line) = self.place_parts(place);
            let about = format!("{service}\n{line}");
            two(one_line(service), with_icon(icon, plain(line))).tooltip(about)
        };
        let name = two(
            strong(job.name.clone()),
            with_icon(
                small_icon(kind.icon),
                one_line(format!("{} · {}", kind.name, kind.short)),
            ),
        )
        .tooltip(format!("{}\n{} · {}", job.name, kind.name, kind.when));
        // Without a tooltip around it: its first line has one, and the framework
        // does not take one inside another.
        let status = two(
            state.line(state.title.clone()),
            one_line(state.more.clone()),
        );
        let mut cells = vec![(GridLength::Pixel(40.0), self.sync_switch(ctx, job))];
        cells.push((GridLength::Star(1.2), name));
        if self.content_width() >= 820.0 {
            let arrow = TextBlock::new()
                .text(if job.mode == Mode::TwoWay {
                    "↔"
                } else {
                    "→"
                })
                .font_size(18.0)
                .horizontal_alignment(HorizontalAlignment::Center);
            cells.push((GridLength::Star(1.25), place(&job.left)));
            cells.push((GridLength::Pixel(22.0), faded(job, arrow.into())));
            cells.push((GridLength::Star(1.35), place(&job.right)));
        } else {
            // One under the other.
            cells.push((
                GridLength::Star(1.3),
                two(self.place_line(&job.left), self.place_line(&job.right)),
            ));
        }
        cells.push((GridLength::Star(1.1), status));
        cells.push((GridLength::Pixel(70.0), self.sync_buttons(ctx, job)));
        let (widths, views): (Vec<_>, Vec<_>) = cells.into_iter().unzip();
        frame(
            self.with_progress(
                job,
                Grid::new()
                    .min_height(66.0)
                    .margin(Thickness::new(16.0, 0.0, 16.0, 0.0))
                    .columns(widths)
                    .column_spacing(16.0)
                    .keyed_children(views.into_iter().enumerate().map(|(index, view)| {
                        KeyedView::new(index as u64, cell(index as i32, view))
                    })),
            ),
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
        let tiles = self.state.accounts.iter();
        parts.push(columns(
            self.content_width(),
            4,
            tiles
                .map(|account| self.account_tile(ctx, account))
                .collect(),
        ));
        stack(parts)
    }

    /// What kind of account it is, whose, and the drive it is shown as.
    fn account_tile(&self, ctx: &Ctx, account: &Account) -> View {
        let id = || account.id.clone();
        let title = match (account.user.as_str(), account.kind) {
            ("", Kind::Share) => format!("{} ({})", account.kind.name(), account.server),
            ("", _) => account.kind.name().to_owned(),
            (user, _) => format!("{} ({user})", account.kind.name()),
        };
        let about = if account.server.is_empty() {
            title.clone()
        } else {
            format!("{title}\n{}", account.server)
        };
        let action = |icon: Icon, label: &str, message: Message| {
            square(
                ctx,
                icon,
                label,
                &format!("{label}, {title}"),
                true,
                message,
            )
        };
        let shown = self
            .settings
            .drives
            .iter()
            .find(|drive| drive.account == account.id);
        let choice = if account.kind == Kind::Share {
            // Windows itself can show a share as a drive.
            one_line(account.server.clone())
        } else {
            let own = shown.map_or("", |drive| &drive.letter);
            let mut letters = drive::free_letters(own);
            letters.retain(|letter| {
                let mut drives = self.settings.drives.iter();
                letter == own || !drives.any(|drive| drive.letter == *letter)
            });
            let selected = letters.iter().position(|letter| letter == own);
            let names = std::iter::once("No drive".to_owned())
                .chain(letters.iter().map(|letter| format!("Drive {letter}")))
                .collect();
            let account = id();
            choice_of(
                ctx,
                &format!("Drive for {title}"),
                names,
                Some(selected.map_or(0, |index| index + 1)),
                self.choice_round,
                move |index| {
                    let letter = index.checked_sub(1).and_then(|index| letters.get(index));
                    Message::SetDrive(account.clone(), letter.cloned().unwrap_or_default())
                },
            )
        };
        let mut lines = vec![
            Grid::new()
                .columns([GridLength::Auto, GridLength::STAR])
                .column_spacing(12.0)
                .children((
                    cell(0, logo(account.kind, 20.0)),
                    cell(1, strong(title.clone())),
                ))
                .tooltip(about),
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(12.0)
                .children((
                    cell(0, choice),
                    cell(
                        1,
                        horizontal(
                            6.0,
                            vec![
                                action(Icon::Add, "Add sync", Message::SyncWithAccount(id())),
                                action(
                                    Icon::Person,
                                    "Sign in again",
                                    Message::OpenSignIn(Some(id())),
                                ),
                                action(Icon::Delete, "Remove", Message::AskRemoveAccount(id())),
                            ],
                        ),
                    ),
                )),
        ];
        if shown.is_some() {
            lines.push(self.drive_state(&account.id));
        } else if !self.settings.drives.is_empty() {
            // As high as the ones with a drive.
            lines.push(one_line(" "));
        }
        card(stack_spaced(12.0, lines))
    }

    /// For what needs a look.
    fn alert_color(&self) -> Color {
        if self.is_dark {
            Color::rgb(0xff, 0xd4, 0x79)
        } else {
            Color::rgb(0x9d, 0x5d, 0x00)
        }
    }

    /// How the drive of an account is doing, in one line.
    fn drive_state(&self, account: &str) -> View {
        let status = self.state.drives.get(account).cloned().unwrap_or_default();
        let files = plural(status.waiting, "file");
        let (text, bad) = match status.phase {
            drive::Phase::Connecting => ("Connecting…".to_owned(), false),
            drive::Phase::Failed => (status.note, true),
            drive::Phase::Ready if !status.note.is_empty() => {
                (format!("{files} not uploaded: {}", status.note), true)
            }
            drive::Phase::Ready if status.waiting > 0 => (format!("Uploading {files}…"), false),
            drive::Phase::Ready => match status.space {
                Some((total, free)) => (format!("{} free of {}", bytes(free), bytes(total)), false),
                None => ("Ready".to_owned(), false),
            },
        };
        if !bad {
            return one_line(text);
        }
        let line = TextBlock::new()
            .text(text.clone())
            .max_lines(1)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .foreground(self.alert_color());
        let key = u64::from(self.is_dark);
        Grid::new()
            .keyed_children([KeyedView::new(key, line)])
            .tooltip(text)
    }

    /// The kinds of places, to choose the one to add.
    fn kinds(&self, ctx: &Ctx) -> View {
        let tile = |id: &'static str, icon: View, title: &str, about: &str| {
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
                                .content(icon),
                            stack_spaced(2.0, vec![strong(title), dim(about)]),
                        ],
                    ),
                ))
        };
        let tiles = vec![
            tile(
                "Nextcloud",
                logo(Kind::Nextcloud, 26.0),
                "Nextcloud",
                "Sign in in your browser. This app never sees your password.",
            ),
            tile(
                "OneDrive",
                logo(Kind::OneDrive, 26.0),
                "OneDrive",
                "Personal, work, or school OneDrive. Sign in with Microsoft.",
            ),
            tile(
                "MEGA",
                logo(Kind::Mega, 26.0),
                "MEGA",
                "Your MEGA cloud drive, encrypted and decrypted on this PC.",
            ),
            tile(
                "Network share",
                logo(Kind::Share, 26.0),
                "Network share",
                "A shared folder on a NAS or another PC in your network.",
            ),
            tile(
                "WebDAV",
                logo(Kind::WebDav, 26.0),
                "WebDAV",
                "Any server that offers WebDAV, with a user name and password.",
            ),
            tile(
                "local",
                sized_icon(Icon::System, 26.0),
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
            Kind::OneDrive => {
                let mut fields = vec![split_row(
                    stack_spaced(
                        2.0,
                        vec![
                            one_line("Use my own app registration".to_owned()),
                            dim("Advanced: an app you registered in Microsoft Entra"),
                        ],
                    ),
                    switch(
                        "Use my own app registration",
                        form.own_app,
                        ctx.callback(Message::OwnApp),
                    ),
                )];
                if form.own_app {
                    fields.push(columns(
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
                    ));
                    fields.push(split_row(
                        dim(
                            "Register an app in Microsoft Entra, for mobile and desktop, with the redirect address http://localhost",
                        ),
                        button(ctx, Icon::External, "Open Entra", Message::OpenEntra),
                    ));
                }
                (
                    "Your browser opens to sign in with Microsoft: a work, school, or personal account.",
                    !form.own_app || !account.client_id.trim().is_empty(),
                    fields,
                )
            }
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
                if account.kind == Kind::OneDrive {
                    "Sign in with Microsoft"
                } else {
                    "Sign in"
                },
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
                            .children((cell(0, logo(account.kind, 26.0)), cell(1, dim(about)))),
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
                                stack_spaced(2.0, vec![strong(format!("{} is ready", account.title())), dim(if account.kind == Kind::Share {
 "Add a sync to keep one of its folders the same as a folder on this PC."
 } else {
 "Add a sync to keep one of its folders the same as a folder on this PC, or choose a drive letter for it on the Accounts page."
 })]),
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

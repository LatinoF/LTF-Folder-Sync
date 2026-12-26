//! Page layouts. State changes live in the parent module.

use super::icons::{self, Icon};
use super::picker::{ColorPicker, PickerInput};
use super::widgets::*;
use super::*;

/// Name, symbol, and text width of the tabs in Settings.
pub(super) const SETTINGS_TABS: [(&str, Icon, f64); 4] = [
    ("General", Icon::Tune, 48.0),
    ("Sync", Icon::TwoWay, 30.0),
    ("Customization", Icon::Palette, 89.0),
    ("Data", Icon::Database, 29.0),
];
/// Height of the accent buttons.
const SWATCH: f64 = 40.0;

impl MainWindow {
    pub(super) fn content_width(&self) -> f64 {
        layout::content_width(self.window_width, self.pane_open)
    }

    pub(super) fn page_view(&self, ctx: &Ctx) -> View {
        match self.page {
            Page::Folders => self.folders_page(ctx),
            Page::Drives => self.drives_page(ctx),
            Page::Accounts => self.accounts_page(ctx),
            Page::Activity => self.activity_page(ctx),
            Page::Settings => self.settings_page(ctx),
        }
    }

    // ---------------------------------------------------------- Settings

    fn settings_page(&self, ctx: &Ctx) -> View {
        let tabs = SETTINGS_TABS.map(|(id, icon, text)| Tab {
            id,
            label: id.into(),
            name: format!("{id} settings"),
            icon,
            text,
        });
        let tabs = tab_bar(
            ctx,
            &tabs,
            self.settings_tab,
            self.content_width(),
            Message::SettingsTabSelected,
            self.is_dark,
            true,
        );
        let body = match self.settings_tab {
            "Sync" => self.sync_settings(ctx),
            "Customization" => self.customization_settings(ctx),
            "Data" => self.data_settings(ctx),
            _ => self.general_settings(ctx),
        };
        stack(vec![
            page_header("Settings", &self.status),
            tabs,
            // Built anew for each tab, so a field never shows the value of
            // another tab's field.
            StackPanel::new().keyed_children([KeyedView::new(self.settings_tab, body)]),
        ])
    }

    fn general_settings(&self, ctx: &Ctx) -> View {
        let settings = &self.settings;
        let row = |name: &str, value: bool, message: fn(bool) -> Message| {
            setting(name, switch(name, value, ctx.callback(message)))
        };
        let mut cards = Vec::new();
        if settings::TRAY {
            cards.extend([
                row(
                    "Start with Windows",
                    self.start_with_windows,
                    Message::SetStartWithWindows,
                ),
                row(
                    "Start minimized",
                    settings.start_minimized,
                    Message::SetStartMinimized,
                ),
                row(
                    "Close to tray",
                    settings.close_to_tray,
                    Message::SetCloseToTray,
                ),
                row(
                    "Minimize to tray",
                    settings.minimize_to_tray,
                    Message::SetMinimizeToTray,
                ),
            ]);
        }
        let name = "Notifications";
        cards.extend([
            setting_with_note(
                name,
                "When a sync fails or waits for you",
                switch(name, settings.notify, ctx.callback(Message::SetNotify)),
            ),
            self.update_setting(ctx),
            row(
                "Check for updates",
                settings.check_updates,
                Message::SetCheckUpdates,
            ),
            row(
                "Install updates automatically",
                settings.auto_update,
                Message::SetAutoUpdate,
            ),
        ]);
        columns(self.content_width(), 2, cards)
    }

    fn badges_setting(&self, ctx: &Ctx) -> View {
        let name = "Sync status in Explorer";
        let wait = self.badges && self.badges_wait;
        let note = if wait {
            "Explorer has to restart, which closes its windows"
        } else if self.badges && self.badges_old {
            "Switch it off and on to get the new badges"
        } else {
            "Badges on synced folders and files"
        };
        let mut controls = Vec::new();
        if wait {
            controls.push(command(
                ctx,
                Icon::Refresh,
                "Restart Explorer",
                None,
                !self.badges_busy,
                Message::RestartExplorer,
            ));
        }
        controls.push(switch(name, self.badges, ctx.callback(Message::SetBadges)));
        setting_with_note(name, note, horizontal(12.0, controls))
    }

    fn sync_settings(&self, ctx: &Ctx) -> View {
        const TRANSFERS: [(&str, &str); 5] =
            [("1", "1"), ("2", "2"), ("4", "4"), ("8", "8"), ("16", "16")];
        const SYNCS: [(&str, &str); 5] =
            [("1", "1"), ("2", "2"), ("3", "3"), ("4", "4"), ("6", "6")];
        const SETTLE: [(&str, &str); 5] = [
            ("2", "2 seconds"),
            ("5", "5 seconds"),
            ("10", "10 seconds"),
            ("30", "30 seconds"),
            ("60", "1 minute"),
        ];
        const SERVERS: [(&str, &str); 4] = [
            ("5", "Every 5 minutes"),
            ("10", "Every 10 minutes"),
            ("30", "Every 30 minutes"),
            ("60", "Every hour"),
        ];
        let settings = &self.settings;
        let pick = |name: &str,
                    note: &str,
                    options: &[(&'static str, &'static str)],
                    value: u32,
                    message: fn(&'static str) -> Message| {
            setting_with_note(
                name,
                note,
                choice(ctx, name, options, &value.to_string(), true, message),
            )
        };
        // Two columns only where the longest name fits next to its list.
        let needed = (layout::text_width(200.0) + CONTROL_WIDTH + 80.0) * 2.0 + CARD_GAP;
        let most = if self.content_width() < needed { 1 } else { 2 };
        let numbers = columns(
            self.content_width(),
            most,
            vec![
                pick(
                    "Files at once",
                    "Copied at once by each sync",
                    &TRANSFERS,
                    settings.transfers,
                    Message::SetTransfers,
                ),
                pick(
                    "Syncs at once",
                    "The others wait their turn",
                    &SYNCS,
                    settings.syncs_at_once,
                    Message::SetSyncsAtOnce,
                ),
                pick(
                    "Wait after a change",
                    "Before syncs on every change",
                    &SETTLE,
                    settings.settle_seconds,
                    Message::SetSettle,
                ),
                pick(
                    "Look for changes on servers",
                    "Servers do not report changes",
                    &SERVERS,
                    settings.server_minutes,
                    Message::SetServerCheck,
                ),
            ],
        );
        stack(vec![numbers, self.badges_setting(ctx)])
    }

    fn update_setting(&self, ctx: &Ctx) -> View {
        let current = env!("CARGO_PKG_VERSION");
        let note = if self.state.update_note.is_empty() {
            format!("Version {current}")
        } else {
            format!("Version {current} · {}", self.state.update_note)
        };
        let action = match &self.state.update {
            Some(version) => command(
                ctx,
                Icon::Download,
                &format!("Install {version}"),
                Some(ButtonStyle::Accent),
                !self.state.update_busy,
                Message::InstallUpdate,
            ),
            None => command(
                ctx,
                Icon::Refresh,
                "Check now",
                None,
                !self.state.update_busy,
                Message::CheckUpdates,
            ),
        };
        // The license of WinFsp asks for its notice somewhere in the app.
        let about = format!(
            "LTF Folder Sync {current}\nDrives use WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos\nhttps://github.com/winfsp/winfsp"
        );
        let note = Border::new()
            .horizontal_alignment(HorizontalAlignment::Left)
            .content(dim(note))
            .tooltip(about);
        setting_row(
            stack_spaced(2.0, vec![middle("Updates").into(), note]),
            action,
        )
    }

    fn customization_settings(&self, ctx: &Ctx) -> View {
        let modes = [
            ("light", "Light", Icon::Light, 30.0),
            ("system", "System", Icon::System, 46.0),
            ("dark", "Dark", Icon::Dark, 29.0),
        ]
        .map(|(id, label, icon, text)| Tab {
            id,
            label: label.into(),
            name: format!("{label} mode"),
            icon,
            text,
        });
        // As wide as its names need in the chosen font.
        let bar = 104.0 + layout::text_width(105.0) + 32.0;
        let appearance = Border::new().width(bar).content(tab_bar(
            ctx,
            &modes,
            &self.settings.theme,
            bar,
            Message::SetTheme,
            self.is_dark,
            false,
        ));
        let fonts = &crate::fonts::FONTS;
        let selected = fonts
            .iter()
            .position(|font| font.id == self.settings.font)
            .unwrap_or_default();
        // Filled by the framework, so every name is shown in its own font. The
        // box hides its own text, see windows-reactor; the app's font is the
        // chosen one.
        let font = Grid::new().width(CONTROL_WIDTH).children((
            ComboBox::new()
                .automation_id(format!("fonts-{selected}"))
                .automation_name("Font")
                .width(CONTROL_WIDTH)
                .on_selection_changed(ctx.callback(move |index: Option<usize>| {
                    index
                        .and_then(|index| fonts.get(index))
                        .map_or(Message::Nothing, |font| Message::SetFont(font.id))
                })),
            Border::new()
                .automation_id("overlay")
                .margin(Thickness::new(12.0, 0.0, 36.0, 0.0))
                .horizontal_alignment(HorizontalAlignment::Left)
                .vertical_alignment(VerticalAlignment::Center)
                .content(middle(fonts.get(selected).map_or("", |font| font.name))),
        ));
        let library = self.settings.icon_pack.as_str();
        let both = icons::has_both_types(library);
        // One column before the longest name would be cut: the bar, the name, and
        // the padding of a card and its columns, twice.
        let needed = (bar + layout::text_width(76.0) + 48.0) * 2.0 + CARD_GAP;
        let most = if self.content_width() < needed { 1 } else { 2 };
        stack(vec![
            columns(
                self.content_width(),
                most,
                vec![
                    setting("Appearance", appearance),
                    setting("Font", font),
                    setting(
                        "Icon library",
                        choice(
                            ctx,
                            "Icon library",
                            &icons::LIBRARIES,
                            library,
                            true,
                            Message::SetIconLibrary,
                        ),
                    ),
                    setting(
                        "Icon type",
                        choice(
                            ctx,
                            "Icon type",
                            &icons::TYPES,
                            if both {
                                &self.settings.icon_type
                            } else {
                                "outline"
                            },
                            both,
                            Message::SetIconType,
                        ),
                    ),
                ],
            ),
            self.accent_colors(ctx),
        ])
    }

    /// Card with a name and one button per choice, spread over the width;
    /// `most` is the number of them in a row that has the room.
    fn swatches(&self, ctx: &Ctx, title: &str, most: usize, choices: Vec<Swatch>) -> View {
        const NARROWEST: f64 = 44.0;
        let name_width = layout::text_width(66.0);
        let width = self.content_width() - 42.0 - name_width - 24.0;
        let per_row = if width >= NARROWEST * most as f64 {
            most
        } else {
            most.div_ceil(2)
        };
        card(
            Grid::new()
                .columns([GridLength::Pixel(name_width), GridLength::STAR])
                .column_spacing(24.0)
                .children((
                    cell(0, middle(title)),
                    Border::new()
                        .grid_column(1)
                        .content(swatch_grid(ctx, per_row, true, choices)),
                )),
        )
    }

    /// All accent colors and the custom one.
    fn accent_colors(&self, ctx: &Ctx) -> View {
        let current = configured_accent(&self.settings);
        let mut custom = true;
        let mut choices = Vec::new();
        for (name, value) in settings::ACCENT_PRESETS {
            let (r, g, b) = AppSettings::parse_accent(value).unwrap_or_default();
            let color = Color::rgb(r, g, b);
            let active = color == current;
            custom &= !active;
            choices.push(Swatch {
                name: name.to_owned(),
                active,
                message: Message::SetAccent(color),
                look: color_look(color, self.is_dark),
            });
        }
        choices.push(Swatch {
            name: "Custom color".into(),
            active: custom,
            message: Message::OpenColorPicker,
            look: rainbow_look(),
        });
        self.swatches(ctx, "Accent", choices.len(), choices)
    }

    fn data_settings(&self, ctx: &Ctx) -> View {
        stack(vec![
            setting(
                "App data folder",
                button(ctx, Icon::Folder, "Open folder", Message::OpenDataFolder),
            ),
            setting(
                "Reset settings",
                button(ctx, Icon::Refresh, "Reset", Message::ResetPreferences),
            ),
        ])
    }

    // ----------------------------------------------------------- Dialogs

    pub(super) fn dialogs(&self, ctx: &Ctx) -> Vec<View> {
        let mut all = self.sync_dialogs(ctx);
        all.extend([
            dialog(Dialog {
                open: self.confirm_reset,
                title: "Reset settings?",
                width: 400.0,
                content: label("All preferences will be restored to their defaults. Your syncs and accounts stay. This cannot be undone."),
                primary: Some((Icon::Refresh, "Reset", true)),
                close: "Cancel",
                closed: ctx.callback(Message::ResetDialogClosed),
            }),
            View::component::<ColorPicker>(PickerInput {
                color: self.color_pick,
                closed: ctx.callback(Message::ColorPicked),
            }),
        ]);
        all
    }
}

/// One of several looks to choose from.
struct Swatch {
    name: String,
    active: bool,
    message: Message,
    look: View,
}
fn color_look(color: Color, dark: bool) -> View {
    let look = Border::new().corner_radius(6.0).background(color);
    if crate::color::blends_in((color.r, color.g, color.b), dark) {
        look.border_brush(Color::rgb(128, 128, 128))
            .border_thickness(1.0)
            .content(View::empty())
    } else {
        look.content(View::empty())
    }
}

/// Every color at once, for the custom one.
fn rainbow_look() -> View {
    Border::new().corner_radius(6.0).content(
        Image::new()
            .source_data(EncodedImage::from_static(include_bytes!(
                "../../assets/images/rainbow.png"
            )))
            .height(SWATCH)
            .stretch(Stretch::Fill),
    )
}

/// `tips` shows the names under the pointer; not in a dialog, where the
/// framework fails on them.
fn swatch_grid(ctx: &Ctx, per_row: usize, tips: bool, choices: Vec<Swatch>) -> View {
    let rows = choices.len().div_ceil(per_row);
    let swatches = choices
        .into_iter()
        .enumerate()
        .map(
            |(
                index,
                Swatch {
                    name,
                    active,
                    message,
                    look,
                },
            )| {
                // The ring lies on top, so the picture keeps its size.
                let ring = Border::new()
                    .automation_id("overlay")
                    .corner_radius(6.0)
                    .border_brush(ThemeBrush::PrimaryText)
                    .border_thickness(if active { 2.0 } else { 0.0 })
                    .content(
                        // Keeps the ring apart from a color like its own.
                        Border::new()
                            .automation_id("overlay")
                            .corner_radius(4.0)
                            .border_brush(ThemeBrush::SolidBackground)
                            .border_thickness(if active { 2.0 } else { 0.0 })
                            .content(View::empty()),
                    );
                let button = Button::new()
                    .style(ButtonStyle::Subtle)
                    .automation_name(if active {
                        format!("{name}, selected")
                    } else {
                        name.clone()
                    })
                    .min_width(0.0)
                    .height(SWATCH)
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .horizontal_content_alignment(HorizontalAlignment::Stretch)
                    .on_click(ctx.message(message))
                    .content(
                        Border::new()
                            // Covers the padding and border of the button.
                            .margin(Thickness::new(-12.0, -6.0, -12.0, -7.0))
                            .height(SWATCH)
                            .content(Grid::new().children((look, ring))),
                    );
                let button = if tips { button.tooltip(name) } else { button };
                KeyedView::new(
                    index as u64,
                    Border::new()
                        .grid_column((index % per_row) as i32)
                        .grid_row((index / per_row) as i32)
                        .content(button),
                )
            },
        )
        .collect::<Vec<_>>();
    Grid::new()
        .columns(vec![GridLength::STAR; per_row])
        .rows(vec![GridLength::Auto; rows])
        .column_spacing(8.0)
        .row_spacing(8.0)
        .keyed_children(swatches)
}

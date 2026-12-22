//! Small building blocks shared by every page, ported from LTF MediaBox's
//! `ui::widgets` so both apps look and behave the same.

use super::{MainWindow, Message, icons::Icon};
use crate::layout;
use windows_reactor::*;

pub type Ctx = ViewContext<MainWindow>;

/// Opacity of secondary text, matching the Fluent secondary text ramp.
const DIM: f64 = 0.72;

/// WinUI's built-in button padding, which cannot be overridden per control.
const BUTTON_PADDING: [f64; 4] = [11.0, 5.0, 11.0, 6.0];

/// Place button content with an exact, even padding by offsetting the
/// built-in one.
pub fn padded(padding: f64, content: impl Into<View>) -> View {
    padded_xy(padding, padding, content)
}

pub fn padded_xy(horizontal: f64, vertical: f64, content: impl Into<View>) -> View {
    let [left, top, right, bottom] = BUTTON_PADDING;
    Border::new()
        .margin(Thickness::new(
            horizontal - left,
            vertical - top,
            horizontal - right,
            vertical - bottom,
        ))
        .content(content)
}

/// Accent style for the active choice, otherwise the standard button look.
pub fn accent_if(active: bool) -> Option<ButtonStyle> {
    active.then_some(ButtonStyle::Accent)
}

pub fn button(ctx: &Ctx, icon: Icon, label: &str, msg: Message) -> View {
    command(ctx, icon, label, None, true, msg)
}

/// Button with an icon and a label.
pub fn command(
    ctx: &Ctx,
    icon: Icon,
    label: &str,
    style: Option<ButtonStyle>,
    enabled: bool,
    msg: Message,
) -> View {
    command_sized(ctx, icon, label, style, enabled, None, msg)
}

/// Height of the buttons at the top of a page, the same in every font.
pub const TOOL_HEIGHT: f64 = 32.0;

/// Button at the top of a page, as high as a bar of `TOOL_TAB` tabs.
pub fn tool(ctx: &Ctx, icon: Icon, label: &str, style: Option<ButtonStyle>, msg: Message) -> View {
    command_sized(ctx, icon, label, style, true, Some(TOOL_HEIGHT), msg)
}

fn command_sized(
    ctx: &Ctx,
    icon: Icon,
    label: &str,
    style: Option<ButtonStyle>,
    enabled: bool,
    height: Option<f64>,
    msg: Message,
) -> View {
    Button::new()
        .height(height)
        .style(style)
        .is_enabled(enabled)
        .automation_name(label)
        .on_click(ctx.message(msg))
        .content(
            StackPanel::new()
                .orientation(Orientation::Horizontal)
                .spacing(8.0)
                .children((small_icon(icon), middle(label))),
        )
}

fn bar_frame(inset: f64, content: impl Into<View>) -> View {
    Border::new()
        .background(ThemeBrush::CardBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(1.0)
        .corner_radius(7.0)
        .padding(inset)
        .content(content)
}

impl Icon {
    /// The icon in a color of its own, or in that of the text.
    pub fn tinted(self, color: Option<Color>, size: f64) -> View {
        icon_box(size, self.build(color))
    }
}

pub fn small_icon(icon: Icon) -> View {
    sized_icon(icon, 16.0)
}

pub fn sized_icon(icon: Icon, size: f64) -> View {
    icon_box(size, icon.view())
}

fn icon_box(size: f64, icon: View) -> View {
    Viewbox::new()
        .width(size)
        .height(size)
        .vertical_alignment(VerticalAlignment::Center)
        .slots([SlotView::new(ViewboxSlot::Child, icon)])
}

pub fn label(text: impl Into<String>) -> View {
    TextBlock::new()
        .text(text)
        .text_wrapping(TextWrapping::Wrap)
        .into()
}

pub fn dim(text: impl Into<String>) -> View {
    TextBlock::new()
        .text(text)
        .font_size(13.0)
        .opacity(DIM)
        .text_wrapping(TextWrapping::Wrap)
        .into()
}

/// Single line of text, vertically centred in its row.
pub fn middle(text: impl Into<String>) -> TextBlock {
    TextBlock::new()
        .text(text)
        .max_lines(1)
        .text_trimming(TextTrimming::CharacterEllipsis)
        .vertical_alignment(VerticalAlignment::Center)
}

pub fn middle_dim(text: impl Into<String>) -> TextBlock {
    middle(text).font_size(13.0).opacity(DIM)
}

/// Page title with what is going on, on the same line.
pub fn page_header(title: &str, status: &str) -> View {
    Grid::new()
        .columns([GridLength::Auto, GridLength::STAR])
        .column_spacing(20.0)
        .children((
            TextBlock::new()
                .grid_column(0)
                .text(title)
                .font_size(28.0)
                .font_weight(FontWeight::SEMI_BOLD),
            TextBlock::new()
                .grid_column(1)
                .text(status)
                .font_size(13.0)
                .opacity(DIM)
                .text_wrapping(TextWrapping::Wrap)
                .max_lines(2)
                .text_trimming(TextTrimming::CharacterEllipsis)
                .horizontal_alignment(HorizontalAlignment::Right)
                .vertical_alignment(VerticalAlignment::Center),
        ))
}

pub fn cell(column: i32, content: impl Into<View>) -> View {
    Border::new()
        .grid_column(column)
        .vertical_alignment(VerticalAlignment::Center)
        .content(content)
}

pub fn surface(padding: Thickness, content: View) -> View {
    Border::new()
        .background(ThemeBrush::CardBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(1.0)
        .corner_radius(8.0)
        .padding(padding)
        .content(content)
}

pub fn card(content: View) -> View {
    surface(Thickness::uniform(16.0), content)
}

/// One choice of a `tab_bar`.
pub struct Tab {
    pub id: &'static str,
    pub label: String,
    /// Name read by screen readers.
    pub name: String,
    pub icon: Icon,
    /// Width of the label in the standard font size.
    pub text: f64,
}

/// Space between the frame of a `tab_bar` and its tabs.
const BAR_INSET: f64 = 3.0;
/// Height of the tabs.
const BAR_CONTENT: f64 = 32.0;
/// Height of a `tab_bar` with its frame.
pub const BAR_HEIGHT: f64 = BAR_CONTENT + (BAR_INSET + 1.0) * 2.0;

/// Joined bar with one tab per choice, as wide as the page. The tabs share the
/// width by the length of their names. Without enough room for symbol and name
/// only the name is shown, then only the symbol.
pub fn tab_bar(
    ctx: &Ctx,
    tabs: &[Tab],
    selected: &str,
    width: f64,
    message: fn(&'static str) -> Message,
    dark: bool,
    // Equally wide tabs instead of ones that follow the length of their names.
    equal: bool,
) -> View {
    tab_bar_sized(
        ctx,
        tabs,
        selected,
        width,
        message,
        dark,
        equal,
        BAR_CONTENT,
    )
}

/// Height, and width, of the square tabs of a bar beside `tool` buttons.
pub const TOOL_TAB: f64 = TOOL_HEIGHT - (BAR_INSET + 1.0) * 2.0;

/// Width of such a bar.
pub const fn tool_bar_width(tabs: usize) -> f64 {
    TOOL_TAB * tabs as f64 + (BAR_INSET + 1.0) * 2.0
}

/// A `tab_bar` with tabs of the given height.
#[allow(clippy::too_many_arguments)]
pub fn tab_bar_sized(
    ctx: &Ctx,
    tabs: &[Tab],
    selected: &str,
    width: f64,
    message: fn(&'static str) -> Message,
    dark: bool,
    // Equally wide tabs instead of ones that follow the length of their names.
    equal: bool,
    height: f64,
) -> View {
    const SYMBOL: f64 = 16.0;
    const GAP: f64 = 7.0;
    // Least free space at each side of a tab's content, with the button border.
    const SIDE: f64 = 8.0;
    let text = |tab: &Tab| layout::text_width(tab.text);
    let count = tabs.len() as f64;
    let names = if equal {
        tabs.iter().map(text).fold(0.0, f64::max) * count
    } else {
        tabs.iter().map(text).sum::<f64>()
    };
    let room = width - (BAR_INSET + 1.0) * 2.0 - count * SIDE * 2.0;
    let with_names = room >= names;
    let with_symbols = !with_names || room >= names + count * (SYMBOL + GAP);
    let columns = tabs.iter().map(|tab| {
        GridLength::Star(if with_names && !equal {
            text(tab) + SYMBOL + GAP + SIDE * 2.0
        } else {
            1.0
        })
    });
    let cells = tabs.iter().enumerate().map(|(index, tab)| {
        let id = tab.id;
        let active = id == selected;
        let mut parts = Vec::new();
        if with_symbols {
            // A new symbol for each state: an existing one keeps its color when
            // style and theme change together.
            parts.push(
                StackPanel::new()
                    .vertical_alignment(VerticalAlignment::Center)
                    .keyed_children([KeyedView::new(
                        u64::from(active) * 2 + u64::from(dark),
                        small_icon(tab.icon),
                    )]),
            );
        }
        if with_names {
            parts.push(middle(tab.label.clone()).into());
        }
        let button = Button::new()
            .style(if active {
                ButtonStyle::Accent
            } else {
                ButtonStyle::Subtle
            })
            .automation_name(format!(
                "{}{}",
                tab.name,
                if active { ", selected" } else { "" }
            ))
            .min_width(0.0)
            .min_height(0.0)
            .height(height)
            .vertical_alignment(VerticalAlignment::Stretch)
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .horizontal_content_alignment(HorizontalAlignment::Stretch)
            .on_click(ctx.message(message(id)))
            .content(padded(
                0.0,
                Border::new()
                    .horizontal_alignment(HorizontalAlignment::Center)
                    .content(horizontal(GAP, parts)),
            ));
        let cell = Border::new().grid_column(index as i32).corner_radius(4.0);
        KeyedView::new(
            id,
            if with_names {
                cell.content(button)
            } else {
                cell.content(button.tooltip(tab.label.clone()))
            },
        )
    });
    let tabs = Grid::new().columns(columns).keyed_children(cells);
    if height != TOOL_TAB {
        return bar_frame(BAR_INSET, tabs);
    }
    // Drawn like the buttons it stands next to.
    Border::new()
        .background(ThemeBrush::ControlFill)
        .border_brush(ThemeBrush::ControlStroke)
        .border_thickness(1.0)
        .corner_radius(4.0)
        .padding(BAR_INSET)
        .content(tabs)
}

pub fn stack_spaced(spacing: f64, items: Vec<View>) -> View {
    StackPanel::new().spacing(spacing).keyed_children(
        items
            .into_iter()
            .enumerate()
            .map(|(index, item)| KeyedView::new(index as u64, item)),
    )
}

/// Space between cards, the same across and down, on every page.
pub const CARD_GAP: f64 = 10.0;

pub fn stack(items: Vec<View>) -> View {
    stack_spaced(CARD_GAP, items)
}

pub fn horizontal(spacing: f64, items: Vec<View>) -> View {
    StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(spacing)
        .keyed_children(
            items
                .into_iter()
                .enumerate()
                .map(|(index, item)| KeyedView::new(index as u64, item)),
        )
}

/// Leading content that fills the row and actions kept at its right edge.
pub fn split_row(left: View, right: View) -> View {
    Grid::new()
        .columns([GridLength::STAR, GridLength::Auto])
        .column_spacing(12.0)
        .children((cell(0, left), cell(1, right)))
}

/// Cards side by side in up to `most` columns, as many as there is room for.
pub fn columns(width: f64, most: usize, items: Vec<View>) -> View {
    const NARROWEST: f64 = 290.0;
    let count = ((width / NARROWEST) as usize).clamp(1, most);
    if count == 1 {
        return stack(items);
    }
    let mut rows = Vec::new();
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        let cells = items.by_ref().take(count).enumerate().map(|(index, item)| {
            KeyedView::new(
                index as u64,
                Border::new().grid_column(index as i32).content(item),
            )
        });
        rows.push(
            Grid::new()
                .columns(vec![GridLength::STAR; count])
                .column_spacing(CARD_GAP)
                .keyed_children(cells.collect::<Vec<_>>()),
        );
    }
    stack(rows)
}

/// Common width of the controls at the right side of settings cards.
pub const CONTROL_WIDTH: f64 = 190.0;

/// List to choose one of several named values.
pub fn choice(
    ctx: &Ctx,
    name: &str,
    options: &[(&'static str, &'static str)],
    selected: &str,
    enabled: bool,
    message: fn(&'static str) -> Message,
) -> View {
    let ids = options.iter().map(|(id, _)| *id).collect::<Vec<_>>();
    ComboBox::new()
        .automation_name(name)
        .width(CONTROL_WIDTH)
        .is_enabled(enabled)
        .items_source(options.iter().map(|(_, name)| *name).collect::<Vec<_>>())
        .selected_index(ids.iter().position(|id| *id == selected))
        .on_selection_changed(ctx.callback(move |index: Option<usize>| {
            index
                .and_then(|index| ids.get(index).copied())
                .map_or(Message::Nothing, message)
        }))
        .into()
}

/// Card with a name and a control. All have the height of the tallest control.
pub fn setting_row(name: View, control: View) -> View {
    card(
        Border::new()
            .min_height(BAR_HEIGHT)
            .content(split_row(name, control)),
    )
}

/// Windows settings style row: name on the left, control on the right.
pub fn setting(title: &str, control: impl Into<View>) -> View {
    setting_row(middle(title).into(), control.into())
}

/// The same with a line under the name, for what changes meanwhile.
pub fn setting_with_note(title: &str, note: &str, control: impl Into<View>) -> View {
    setting_row(
        stack_spaced(2.0, vec![middle(title).into(), dim(note)]),
        control.into(),
    )
}

/// A switch without the On and Off words: its position already says it.
pub fn switch(name: &str, value: bool, callback: Callback<bool>) -> View {
    ToggleSwitch::new()
        .automation_name(name)
        .min_width(0.0)
        .is_on(value)
        .on_toggled(callback)
        // The space the template keeps after the knob for the words.
        .margin(Thickness::new(0.0, 0.0, -12.0, 0.0))
        .slots([
            SlotView::new(ToggleSwitchSlot::OnContent, Border::new()),
            SlotView::new(ToggleSwitchSlot::OffContent, Border::new()),
        ])
}

/// Input with its name above it.
pub fn named(name: &str, control: impl Into<View>) -> View {
    stack_spaced(4.0, vec![middle_dim(name).into(), control.into()])
}

/// Text field, full width inside its parent.
pub fn text_field(name: &str, placeholder: &str, value: &str, changed: Callback<String>) -> View {
    TextBox::new()
        .automation_name(name)
        .placeholder_text(placeholder)
        .text(value)
        .on_text_changed(changed)
        .into()
}

/// Dialog whose buttons carry icons, which the built-in ones cannot. The
/// framework also closes it by a click outside of it. `closed`
/// must accept a second call, as the dialog reports every way it was closed.
pub struct Dialog {
    pub open: bool,
    pub title: &'static str,
    pub width: f64,
    pub content: View,
    /// Icon, label, and whether it can be used.
    pub primary: Option<(Icon, &'static str, bool)>,
    pub close: &'static str,
    pub closed: Callback<ContentDialogResult>,
}

pub fn dialog(dialog: Dialog) -> View {
    let closed = dialog.closed;
    let action = |column: i32, icon: Icon, label: &str, primary: bool, enabled: bool| {
        Border::new().grid_column(column).content(
            Button::new()
                .style(accent_if(primary))
                .is_enabled(enabled)
                .automation_name(label)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .on_click({
                    let closed = closed.clone();
                    Callback::new(move |()| {
                        let _ = closed.call(if primary {
                            ContentDialogResult::Primary
                        } else {
                            ContentDialogResult::None
                        });
                    })
                })
                .content(horizontal(
                    8.0,
                    vec![small_icon(icon), middle(label).into()],
                )),
        )
    };
    let primary = dialog
        .primary
        .map_or_else(View::empty, |(icon, label, enabled)| {
            action(0, icon, label, true, enabled)
        });
    let buttons = Grid::new()
        .columns([GridLength::STAR, GridLength::STAR])
        .column_spacing(8.0)
        .children((primary, action(1, Icon::Cancel, dialog.close, false, true)));
    ContentDialog::new()
        .is_open(dialog.open)
        .title(dialog.title)
        .on_closed(closed.clone())
        .content(
            Border::new()
                .width(dialog.width)
                .content(stack_spaced(24.0, vec![dialog.content, buttons])),
        )
}

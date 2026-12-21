//! Dialog to choose any accent color.
//!
//! It is a component of its own, so only the dialog is built again while the
//! pointer is dragged. The framework reports the pointer once per frame, see
//! vendor/windows-reactor.

use super::icons::Icon;
use super::widgets::{Dialog, dialog};
use crate::color;
use windows_reactor::*;

const WIDTH: f64 = 360.0;
const CANVAS_HEIGHT: f64 = 220.0;
const HUE_HEIGHT: f64 = 24.0;

type Rgb = (u8, u8, u8);

#[derive(Clone, PartialEq)]
pub struct PickerInput {
    /// Color to start with; the dialog is open as long as there is one.
    pub color: Option<Rgb>,
    /// Gets the chosen color, or nothing when the dialog was cancelled.
    pub closed: Callback<Option<Color>>,
}

pub enum PickerMessage {
    /// Area and position of the pointer in it.
    Picked((String, f64, f64)),
    Text(String),
    Closed(ContentDialogResult),
}

const CANVAS: &str = "canvas";
const HUE: &str = "hue";

pub struct ColorPicker {
    open: bool,
    hue: f64,
    saturation: f64,
    value: f64,
    /// Color code as typed.
    text: String,
    closed: Callback<Option<Color>>,
}

fn solid((r, g, b): Rgb) -> Color {
    Color::rgb(r, g, b)
}

fn layer(bytes: &'static [u8], height: f64) -> View {
    Image::new()
        .source_data(EncodedImage::from_static(bytes))
        .width(WIDTH)
        .height(height)
        .stretch(Stretch::Fill)
        .into()
}

/// Mark at the chosen position, kept inside its area.
fn knob(
    (x, y): (f64, f64),
    (width, height): (f64, f64),
    area: f64,
    radius: f64,
    fill: Rgb,
) -> View {
    let (left, top) = (width / 2.0, height / 2.0);
    Border::new()
        .automation_id("overlay")
        .width(width)
        .height(height)
        .horizontal_alignment(HorizontalAlignment::Left)
        .vertical_alignment(VerticalAlignment::Top)
        .margin(Thickness::new(
            (x * WIDTH).clamp(left, WIDTH - left) - left,
            (y * area).clamp(top, area - top) - top,
            0.0,
            0.0,
        ))
        .corner_radius(radius)
        .border_brush(Color::rgb(255, 255, 255))
        .border_thickness(3.0)
        .background(solid(fill))
        .content(View::empty())
}

fn area(key: &str, height: f64, content: View) -> View {
    Border::new()
        .automation_id(format!("follow-{key}"))
        .width(WIDTH)
        .height(height)
        .background(Color::transparent())
        .content(content)
}

impl ColorPicker {
    fn start_with(&mut self, color: Rgb) {
        (self.hue, self.saturation, self.value) = color::to_hsv(color);
        self.text = color::to_hex(color);
    }

    fn color(&self) -> Rgb {
        color::from_hsv(self.hue, self.saturation, self.value)
    }

    fn pick(&mut self, part: &str, x: f64, y: f64) {
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        if part == CANVAS {
            self.saturation = x;
            self.value = 1.0 - y;
        } else {
            // 360 degrees would be red again and move the knob back.
            self.hue = (x * 360.0).min(359.9);
        }
        self.text = color::to_hex(self.color());
    }
}

impl Component for ColorPicker {
    type Input = PickerInput;
    type Message = PickerMessage;

    fn create(input: &PickerInput, _: &ComponentContext<Self>) -> Self {
        let mut picker = Self {
            open: input.color.is_some(),
            hue: 0.0,
            saturation: 0.0,
            value: 0.0,
            text: String::new(),
            closed: input.closed.clone(),
        };
        picker.start_with(input.color.unwrap_or_default());
        picker
    }

    fn input_changed(&mut self, input: &PickerInput, _: &ComponentContext<Self>) {
        self.closed = input.closed.clone();
        // The color stays while the dialog fades out.
        if let Some(color) = input.color
            && !self.open
        {
            self.start_with(color);
        }
        self.open = input.color.is_some();
    }

    fn update(&mut self, message: PickerMessage, _: &ComponentContext<Self>) {
        match message {
            PickerMessage::Picked((part, x, y)) => self.pick(&part, x, y),
            PickerMessage::Text(text) => {
                if self.text != text {
                    if let Some(color) = color::parse_hex(&text) {
                        self.start_with(color);
                    }
                    self.text = text;
                }
            }
            PickerMessage::Closed(result) => {
                // Also reported after one of the buttons closed the dialog.
                if std::mem::take(&mut self.open) {
                    let color = (result == ContentDialogResult::Primary)
                        .then(|| color::parse_hex(&self.text).map(solid))
                        .flatten();
                    let _ = self.closed.call(color);
                }
            }
        }
    }

    fn view(&self, _: &PickerInput, ctx: &mut ViewContext<Self>) -> View {
        on_followed(ctx.callback(PickerMessage::Picked));
        let color = self.color();
        let pure = color::from_hsv(self.hue, 1.0, 1.0);
        let canvas = area(
            CANVAS,
            CANVAS_HEIGHT,
            Grid::new().children((
                Border::new()
                    .corner_radius(6.0)
                    .background(solid(pure))
                    .content(Grid::new().children((
                        layer(
                            include_bytes!("../../assets/images/white.png"),
                            CANVAS_HEIGHT,
                        ),
                        layer(
                            include_bytes!("../../assets/images/black.png"),
                            CANVAS_HEIGHT,
                        ),
                    ))),
                knob(
                    (self.saturation, 1.0 - self.value),
                    (20.0, 20.0),
                    CANVAS_HEIGHT,
                    10.0,
                    color,
                ),
            )),
        );
        let hue = area(
            HUE,
            HUE_HEIGHT,
            Grid::new().children((
                Border::new().corner_radius(6.0).content(layer(
                    include_bytes!("../../assets/images/hue.png"),
                    HUE_HEIGHT,
                )),
                knob(
                    (self.hue / 360.0, 0.5),
                    (12.0, HUE_HEIGHT),
                    HUE_HEIGHT,
                    4.0,
                    pure,
                ),
            )),
        );
        let preview = Border::new()
            .height(44.0)
            .corner_radius(6.0)
            .background(solid(color))
            .content(
                Border::new()
                    .vertical_alignment(VerticalAlignment::Center)
                    .content(
                        TextBox::new()
                            .automation_id(if color::is_light(color) {
                                "plain-light"
                            } else {
                                "plain-dark"
                            })
                            .min_height(0.0)
                            // Wrapping fields have no button to clear them.
                            .text_wrapping(TextWrapping::Wrap)
                            .background(Color::transparent())
                            .border_thickness(0.0)
                            .automation_name("Color code")
                            .text(&self.text)
                            .on_text_changed(ctx.callback(PickerMessage::Text)),
                    ),
            );
        // A dialog cannot be the outermost element of a component.
        Grid::new().children((dialog(Dialog {
            open: self.open,
            title: "Custom color",
            width: WIDTH,
            content: StackPanel::new()
                .spacing(16.0)
                .children((canvas, hue, preview)),
            primary: Some((Icon::Ready, "Apply", color::parse_hex(&self.text).is_some())),
            close: "Cancel",
            closed: ctx.callback(PickerMessage::Closed),
        }),))
    }
}

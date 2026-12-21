//! Conversions for the color picker.

/// Hue in degrees, saturation and value from 0 to 1.
pub fn to_hsv((r, g, b): (u8, u8, u8)) -> (f64, f64, f64) {
    let [r, g, b] = [r, g, b].map(|part| f64::from(part) / 255.0);
    let high = r.max(g).max(b);
    let range = high - r.min(g).min(b);
    let hue = if range == 0.0 {
        0.0
    } else if high == r {
        60.0 * ((g - b) / range).rem_euclid(6.0)
    } else if high == g {
        60.0 * ((b - r) / range + 2.0)
    } else {
        60.0 * ((r - g) / range + 4.0)
    };
    (hue, if high == 0.0 { 0.0 } else { range / high }, high)
}

pub fn from_hsv(hue: f64, saturation: f64, value: f64) -> (u8, u8, u8) {
    let part = |offset: f64| {
        let position = (offset + hue / 60.0).rem_euclid(6.0);
        let distance = position.min(4.0 - position).clamp(0.0, 1.0);
        ((value - value * saturation * distance) * 255.0).round() as u8
    };
    (part(5.0), part(3.0), part(1.0))
}

pub fn to_hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Read "#RRGGBB", with or without the number sign.
pub fn parse_hex(text: &str) -> Option<(u8, u8, u8)> {
    let text = text.trim();
    crate::settings::AppSettings::parse_accent(&format!("#{}", text.trim_start_matches('#')))
}

fn luminance((r, g, b): (u8, u8, u8)) -> f64 {
    let linear = |value: u8| (f64::from(value) / 255.0).powf(2.2);
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

/// Whether dark text is easier to read on this color than white.
pub fn is_light(color: (u8, u8, u8)) -> bool {
    luminance(color) > 0.4
}

/// Whether a picture in this color can hardly be seen in the window.
pub fn blends_in(color: (u8, u8, u8), dark: bool) -> bool {
    let window = luminance(if dark { (45, 45, 45) } else { (253, 253, 253) }) + 0.05;
    let color = luminance(color) + 0.05;
    color.max(window) / color.min(window) < 1.6
}

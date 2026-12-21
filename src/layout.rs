//! Widths shared by the page layouts, as in LTF MediaBox.

pub const OPEN_NAVIGATION_WIDTH: f64 = 240.0;
pub const CLOSED_NAVIGATION_WIDTH: f64 = 48.0;
pub const CONTENT_PADDING: f64 = 32.0;

/// Width of text in the chosen font compared with Segoe UI, in thousandths.
static TEXT_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1000);

pub fn set_text_scale(scale: f64) {
    TEXT_SCALE.store(
        (scale * 1000.0) as u32,
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Adapt a text width measured in Segoe UI to the chosen font.
pub fn text_width(width: f64) -> f64 {
    let scale = TEXT_SCALE.load(std::sync::atomic::Ordering::Relaxed);
    (width * f64::from(scale) / 1000.0).ceil()
}

pub fn content_width(window_width: f64, pane_open: bool) -> f64 {
    let pane = if pane_open {
        OPEN_NAVIGATION_WIDTH
    } else {
        CLOSED_NAVIGATION_WIDTH
    };
    (window_width - pane - CONTENT_PADDING * 2.0).max(112.0)
}

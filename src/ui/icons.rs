//! Icon libraries. Every icon exists in all of them, so views only name its
//! meaning. Licenses are in assets/licenses.

pub use super::icon_data::Icon;
use super::icon_data::{SETS, Set};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_reactor::{AutomationExt, Color, PathIcon, View};

/// Saved value and display name of each library, in alphabetical order.
pub const LIBRARIES: [(&str, &str); 5] = [
    ("fa7", "Font Awesome 7"),
    ("lucide", "Lucide"),
    ("material", "Material"),
    ("tabler", "Tabler"),
    ("fluent", "Windows Fluent"),
];
/// Saved value and display name of each type.
pub const TYPES: [(&str, &str); 2] = [("filled", "Filled"), ("outline", "Outline")];

static CURRENT: AtomicUsize = AtomicUsize::new(0);

fn find(library: &str, filled: bool) -> Option<usize> {
    SETS.iter()
        .position(|set| set.library == library && set.filled == filled)
}

/// Whether the library has filled and outline icons.
pub fn has_both_types(library: &str) -> bool {
    find(library, true).is_some() && find(library, false).is_some()
}

/// Choose the icons used from the next render on. A library with only one
/// type shows that one.
pub fn select(library: &str, kind: &str) {
    let filled = kind != "outline";
    let index = find(library, filled)
        .or_else(|| find(library, !filled))
        .or_else(|| find("tabler", filled))
        .unwrap_or(0);
    CURRENT.store(index, Ordering::Relaxed);
}

fn current() -> &'static Set {
    &SETS[CURRENT.load(Ordering::Relaxed)]
}

impl Icon {
    pub fn view(self) -> View {
        self.build(None)
    }

    /// Path data of the icon in the chosen library, in a 24 by 24 grid.
    pub fn path_data(self) -> String {
        let path = current().paths[self as usize];
        let (rule, path) = match path.strip_prefix('E') {
            Some(path) => ("F0", path),
            None => ("F1", path),
        };
        // The two empty figures keep the icon's margins inside its grid, so
        // all icons are scaled and centred alike.
        format!("{rule} M0 0L0 0Z M24 24L24 24Z {path}")
    }

    pub(super) fn build(self, color: Option<Color>) -> View {
        let icon = PathIcon::new().data(self.path_data());
        match color {
            // Read by the patched framework, see vendor/windows-reactor.
            Some(color) => icon
                .automation_id(format!(
                    "tint-{:02x}{:02x}{:02x}",
                    color.r, color.g, color.b
                ))
                .into(),
            None => icon.into(),
        }
    }
}

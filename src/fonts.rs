//! Fonts that can be chosen for the whole app. All but Segoe UI come with it
//! and are licensed under the SIL Open Font License, see assets/licenses.

pub struct Font {
    /// Saved value.
    pub id: &'static str,
    /// Display name, which is also the family name inside the file.
    pub name: &'static str,
    /// Width of text compared with Segoe UI.
    pub width: f64,
    data: Option<&'static [u8]>,
}

const fn font(id: &'static str, name: &'static str, width: f64, data: &'static [u8]) -> Font {
    Font {
        id,
        name,
        width,
        data: Some(data),
    }
}

/// In alphabetical order.
pub static FONTS: [Font; 11] = [
    font(
        "dm-sans",
        "DM Sans",
        1.12,
        include_bytes!("../assets/fonts/DMSans.ttf"),
    ),
    font(
        "figtree",
        "Figtree",
        1.08,
        include_bytes!("../assets/fonts/Figtree.ttf"),
    ),
    font(
        "inter",
        "Inter",
        1.14,
        include_bytes!("../assets/fonts/Inter.ttf"),
    ),
    font(
        "lexend",
        "Lexend",
        1.17,
        include_bytes!("../assets/fonts/Lexend.ttf"),
    ),
    font(
        "manrope",
        "Manrope",
        1.12,
        include_bytes!("../assets/fonts/Manrope.ttf"),
    ),
    font(
        "montserrat",
        "Montserrat",
        1.19,
        include_bytes!("../assets/fonts/Montserrat.ttf"),
    ),
    font(
        "nunito",
        "Nunito",
        1.10,
        include_bytes!("../assets/fonts/Nunito.ttf"),
    ),
    font(
        "outfit",
        "Outfit",
        1.11,
        include_bytes!("../assets/fonts/Outfit.ttf"),
    ),
    font(
        "plus-jakarta-sans",
        "Plus Jakarta Sans",
        1.16,
        include_bytes!("../assets/fonts/PlusJakartaSans.ttf"),
    ),
    Font {
        id: "segoe",
        name: "Segoe UI",
        width: 1.0,
        data: None,
    },
    font(
        "work-sans",
        "Work Sans",
        1.15,
        include_bytes!("../assets/fonts/WorkSans.ttf"),
    ),
];

pub const DEFAULT: &str = "nunito";

pub fn find(id: &str) -> &'static Font {
    FONTS
        .iter()
        .find(|font| font.id == id)
        .or_else(|| FONTS.iter().find(|font| font.id == DEFAULT))
        .unwrap_or(&FONTS[0])
}

/// Display name and source of every font. The source is missing for the Windows
/// font and for files that could not be written.
pub fn previews() -> Vec<(String, Option<String>)> {
    FONTS
        .iter()
        .map(|font| (font.name.to_owned(), font.source().ok().flatten()))
        .collect()
}

impl Font {
    /// Source for the interface. WinUI only loads fonts from the folder of the
    /// program, so the file is placed there first. `None` selects the Windows
    /// font.
    pub fn source(&self) -> Result<Option<String>, String> {
        let Some(data) = self.data else {
            return Ok(None);
        };
        // Windows reads a font folder only once, so every font has its own.
        let folder = std::env::current_exe()
            .ok()
            .and_then(|path| {
                path.parent()
                    .map(|folder| folder.join("fonts").join(self.id))
            })
            .ok_or("Cannot locate the program folder")?;
        let path = folder.join("font.ttf");
        let current = std::fs::metadata(&path).is_ok_and(|file| file.len() == data.len() as u64);
        if !current {
            std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&path, data))
                .map_err(|_| "Cannot write the font to the program folder")?;
        }
        Ok(Some(format!(
            "ms-appx:///fonts/{}/font.ttf#{}",
            self.id, self.name
        )))
    }
}

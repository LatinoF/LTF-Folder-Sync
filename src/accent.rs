//! WinUI application-level accent resources.
//!
//! The minimal ABI declarations match the WinUI bindings used by
//! windows-reactor 0.100. Calls are made only on the app's UI thread.

use windows_core::{IInspectable, Interface, RuntimeName};
use windows_reactor::Color;

struct AppName;
impl RuntimeName for AppName {
    const NAME: &'static str = "Microsoft.UI.Xaml.Application";
}

struct BrushName;
impl RuntimeName for BrushName {
    const NAME: &'static str = "Microsoft.UI.Xaml.Media.SolidColorBrush";
}

windows_core::imp::define_interface!(
    IAppStatics,
    IAppStaticsVtable,
    0x4e0d09f5_4358_512c_a987_503b52848e95
);
#[repr(C)]
pub struct IAppStaticsVtable {
    base: windows_core::IInspectable_Vtbl,
    current: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
    start: usize,
}

windows_core::imp::define_interface!(IApp, IAppVtable, 0x06a8f4e7_1146_55af_820d_ebd55643b021);
#[repr(C)]
pub struct IAppVtable {
    base: windows_core::IInspectable_Vtbl,
    resources: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
}

windows_core::imp::define_interface!(IBrush, IBrushVtable, 0xb3865c31_37c8_55c1_8a72_d41c67642e2a);
#[repr(C)]
pub struct IBrushVtable {
    base: windows_core::IInspectable_Vtbl,
    color: usize,
    set_color: unsafe extern "system" fn(*mut core::ffi::c_void, Color) -> windows_core::HRESULT,
}

#[repr(transparent)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Dictionary(windows_core::IUnknown);
impl RuntimeName for Dictionary {
    const NAME: &'static str = "Microsoft.UI.Xaml.ResourceDictionary";
}
impl windows_core::RuntimeType for IDictionary {
    const SIGNATURE: windows_core::imp::ConstBuffer =
        windows_core::imp::ConstBuffer::for_interface::<Self>();
}
impl windows_core::RuntimeType for Dictionary {
    const SIGNATURE: windows_core::imp::ConstBuffer =
        windows_core::imp::ConstBuffer::for_class::<Self, IDictionary>();
}
unsafe impl Interface for Dictionary {
    type Vtable = <IDictionary as Interface>::Vtable;
    const IID: windows_core::GUID = <IDictionary as Interface>::IID;
}

windows_core::imp::define_interface!(
    IDictionary,
    IDictionaryVtable,
    0x1b690975_a710_5783_a6e1_15836f6186c2
);
#[repr(C)]
pub struct IDictionaryVtable {
    base: windows_core::IInspectable_Vtbl,
    source: usize,
    set_source: usize,
    merged_dictionaries: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
    theme_dictionaries: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
}

windows_core::imp::define_interface!(
    IDictionaryFactory,
    IDictionaryFactoryVtable,
    0xea22a48f_ab71_56f6_a392_d82310c8aa7b
);
#[repr(C)]
pub struct IDictionaryFactoryVtable {
    base: windows_core::IInspectable_Vtbl,
    create_instance: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
}

type ResourceMap = windows_collections::IMap<IInspectable, IInspectable>;

/// Text and symbols drawn on top of the accent color.
const ON_ACCENT_BRUSHES: [&str; 5] = [
    "TextOnAccentFillColorPrimaryBrush",
    "TextOnAccentFillColorSecondaryBrush",
    "AccentButtonForeground",
    "AccentButtonForegroundPointerOver",
    "AccentButtonForegroundPressed",
];

const ACCENT_BRUSHES: [&str; 7] = [
    "NavigationViewSelectionIndicatorForeground",
    "AccentFillColorDefaultBrush",
    "AccentFillColorSecondaryBrush",
    "AccentFillColorTertiaryBrush",
    "AccentTextFillColorPrimaryBrush",
    "SystemControlHighlightAccentBrush",
    "TextControlBorderBrushFocused",
];

/// White is easier to read on every preset; only near-white colors need black.
fn text_on(color: Color) -> Color {
    let linear = |value: u8| (f64::from(value) / 255.0).powf(2.2);
    let luminance = 0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b);
    if luminance > 0.6 {
        Color::rgb(0, 0, 0)
    } else {
        Color::rgb(255, 255, 255)
    }
}

/// Every brush key, and whether it is drawn on top of the accent color.
fn brush_keys() -> impl Iterator<Item = (&'static str, bool)> {
    ACCENT_BRUSHES
        .into_iter()
        .map(|key| (key, false))
        .chain(ON_ACCENT_BRUSHES.into_iter().map(|key| (key, true)))
}

thread_local! {
    /// Brushes that carry the accent color. They are recolored in place, so
    /// controls that are already on screen change with them.
    static BRUSHES: std::cell::RefCell<Vec<(IBrush, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Put one new brush per accent key into a dictionary, shadowing WinUI's own.
fn add_brushes(
    resources: &ResourceMap,
    brushes: &mut Vec<(IBrush, bool)>,
) -> windows_core::Result<()> {
    for (key, on_accent) in brush_keys() {
        let key = windows_reference::IReference::from(key);
        let brush = windows_core::factory::<BrushName, windows_core::imp::IGenericFactory>()?
            .ActivateInstance::<IBrush>()?;
        resources.Insert(&key, &brush.cast::<IInspectable>()?)?;
        brushes.push((brush, on_accent));
    }
    Ok(())
}

fn create_brushes(resources: &IInspectable) -> windows_core::Result<Vec<(IBrush, bool)>> {
    let mut brushes = control_brushes(resources)?;
    // Top-level entries only apply while the app theme equals the Windows
    // theme; the theme dictionaries cover a theme chosen in Settings.
    add_brushes(&resources.cast::<ResourceMap>()?, &mut brushes)?;
    for theme in ["Light", "Dark"] {
        add_brushes(&theme_resources(resources, theme)?, &mut brushes)?;
    }
    Ok(brushes)
}

fn theme_dictionaries(resources: &IInspectable) -> windows_core::Result<ResourceMap> {
    let dictionary = resources.cast::<IDictionary>()?;
    let mut raw = std::ptr::null_mut();
    unsafe {
        (Interface::vtable(&dictionary).theme_dictionaries)(
            Interface::as_raw(&dictionary),
            &mut raw,
        )
        .ok()?;
        if raw.is_null() {
            return Err(windows_core::Error::empty());
        }
        IInspectable::from_raw(raw).cast()
    }
}

/// WinUI's own accent brushes for every theme. Control styles such as accent
/// buttons and switches refer to these objects directly.
fn control_brushes(resources: &IInspectable) -> windows_core::Result<Vec<(IBrush, bool)>> {
    let dictionary = resources.cast::<IDictionary>()?;
    let mut raw = std::ptr::null_mut();
    let merged = unsafe {
        (Interface::vtable(&dictionary).merged_dictionaries)(
            Interface::as_raw(&dictionary),
            &mut raw,
        )
        .ok()?;
        if raw.is_null() {
            return Err(windows_core::Error::empty());
        }
        IInspectable::from_raw(raw).cast::<windows_collections::IVector<Dictionary>>()?
    };
    let mut brushes = Vec::new();
    for index in 0..merged.Size()? {
        let themes = theme_dictionaries(&merged.GetAt(index)?.cast()?)?;
        for theme in ["Light", "Dark", "Default"] {
            let theme = windows_reference::IReference::from(theme);
            if !themes.HasKey(&theme)? {
                continue;
            }
            let theme = themes.Lookup(&theme)?.cast::<ResourceMap>()?;
            for (key, on_accent) in brush_keys() {
                let key = windows_reference::IReference::from(key);
                // Some entries are gradients, which have no single color.
                if theme.HasKey(&key)?
                    && let Ok(brush) = theme.Lookup(&key)?.cast::<IBrush>()
                {
                    brushes.push((brush, on_accent));
                }
            }
        }
    }
    Ok(brushes)
}

/// The dictionary WinUI consults for controls shown in `theme`.
fn theme_resources(resources: &IInspectable, theme: &str) -> windows_core::Result<ResourceMap> {
    let themes = theme_dictionaries(resources)?;
    let key = windows_reference::IReference::from(theme);
    if themes.HasKey(&key)? {
        return themes.Lookup(&key)?.cast();
    }
    let factory = windows_core::factory::<Dictionary, IDictionaryFactory>()?;
    let created = unsafe {
        let mut inner = std::ptr::null_mut();
        let mut created = std::ptr::null_mut();
        (Interface::vtable(&factory).create_instance)(
            Interface::as_raw(&factory),
            std::ptr::null_mut(),
            &mut inner,
            &mut created,
        )
        .ok()?;
        if !inner.is_null() {
            drop(IInspectable::from_raw(inner));
        }
        if created.is_null() {
            return Err(windows_core::Error::empty());
        }
        IInspectable::from_raw(created)
    };
    themes.Insert(&key, &created)?;
    created.cast()
}

/// Returns the Windows highlight color while high-contrast mode is active.
pub fn high_contrast_color() -> Option<Color> {
    use windows_sys::Win32::Graphics::Gdi::{COLOR_HIGHLIGHT, GetSysColor};
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};
    let mut value = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        dwFlags: 0,
        lpszDefaultScheme: std::ptr::null_mut(),
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            value.cbSize,
            (&mut value as *mut HIGHCONTRASTW).cast(),
            0,
        )
    };
    if ok == 0 || value.dwFlags & HCF_HIGHCONTRASTON == 0 {
        return None;
    }
    let color = unsafe { GetSysColor(COLOR_HIGHLIGHT) };
    Some(Color::rgb(
        color as u8,
        (color >> 8) as u8,
        (color >> 16) as u8,
    ))
}

fn application_resources() -> windows_core::Result<IInspectable> {
    unsafe {
        let statics = windows_core::factory::<AppName, IAppStatics>()?;
        let mut raw = std::ptr::null_mut();
        (Interface::vtable(&statics).current)(Interface::as_raw(&statics), &mut raw).ok()?;
        if raw.is_null() {
            return Err(windows_core::Error::empty());
        }
        let app = IInspectable::from_raw(raw).cast::<IApp>()?;
        let mut raw = std::ptr::null_mut();
        (Interface::vtable(&app).resources)(Interface::as_raw(&app), &mut raw).ok()?;
        if raw.is_null() {
            return Err(windows_core::Error::empty());
        }
        Ok(IInspectable::from_raw(raw))
    }
}

/// Apply the accent color to this application without changing Windows'
/// system colors.
pub fn set_accent(color: Color) -> Result<(), String> {
    BRUSHES
        .with_borrow_mut(|brushes| {
            if brushes.is_empty() {
                *brushes = create_brushes(&application_resources()?)?;
            }
            let text = text_on(color);
            for (brush, on_accent) in brushes.iter() {
                let color = if *on_accent { text } else { color };
                unsafe {
                    (Interface::vtable(brush).set_color)(Interface::as_raw(brush), color).ok()?;
                }
            }
            windows_core::Result::Ok(())
        })
        .map_err(|_| "Cannot apply accent color".into())
}

/// Use this font everywhere, or the Windows font when there is no source.
pub fn set_font(source: Option<&str>) -> Result<(), String> {
    (|| {
        let font = windows_reactor::set_font(source)?;
        let resources = application_resources()?.cast::<ResourceMap>()?;
        // Read by control templates, menus, and tooltips.
        let key = windows_reference::IReference::from("ContentControlThemeFontFamily");
        match font {
            Some(font) => {
                resources.Insert(&key, &font)?;
            }
            None => {
                if resources.HasKey(&key)? {
                    resources.Remove(&key)?;
                }
            }
        }
        windows_core::Result::Ok(())
    })()
    .map_err(|_| "Cannot apply the font".into())
}

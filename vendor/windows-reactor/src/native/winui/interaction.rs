//! LTF Boxarr addition: pointer cursor and focus behavior that the public
//! Reactor API does not expose. See BOXARR-CHANGES.md.

use super::bindings::{
    Brush, Color, ElementTheme, EventHandler, EventHandlerBox, FocusState, FrameworkElement, IButtonBase,
    IControl, IFrameworkElement, IIconElement, ITextBlock, ITextBox, IUIElement, SolidColorBrush,
    Thickness,
    TypedEventHandler, TypedEventHandlerBox, UIElement, BitmapImage, CompositionTarget, ContentDialog, PointerRoutedEventArgs, IContentControl, IImage, IItemsControl, ISelector, Image, ImageSource, Uri,
};
use crate::MountedKind;
use std::cell::{Cell, RefCell};
use windows_core::{IInspectable, Interface};

type Raw = *mut core::ffi::c_void;

windows_core::imp::define_interface!(
    IElementProtected,
    IElementProtectedVtable,
    0x8f69b9e9_1f00_5834_9bf1_a9257bed39f0
);
#[repr(C)]
pub struct IElementProtectedVtable {
    base: windows_core::IInspectable_Vtbl,
    cursor: usize,
    set_cursor: unsafe extern "system" fn(Raw, Raw) -> windows_core::HRESULT,
}

windows_core::imp::define_interface!(
    ISystemCursorStatics,
    ISystemCursorStaticsVtable,
    0xd3860bb6_698a_5814_aedd_c2fa8bba5a02
);
#[repr(C)]
pub struct ISystemCursorStaticsVtable {
    base: windows_core::IInspectable_Vtbl,
    create: unsafe extern "system" fn(Raw, i32, *mut Raw) -> windows_core::HRESULT,
}
struct SystemCursor;
impl windows_core::RuntimeName for SystemCursor {
    const NAME: &'static str = "Microsoft.UI.Input.InputSystemCursor";
}

windows_core::imp::define_interface!(
    IInputCursor,
    IInputCursorVtable,
    0x359b15f9_19c2_5714_8432_75176826406b
);
#[repr(C)]
pub struct IInputCursorVtable {
    base: windows_core::IInspectable_Vtbl,
}

windows_core::imp::define_interface!(
    ITreeStatics,
    ITreeStaticsVtable,
    0x5aece43c_7651_5bb5_855c_2198496e455e
);
#[repr(C)]
pub struct ITreeStaticsVtable {
    base: windows_core::IInspectable_Vtbl,
    find: [usize; 4],
    child: unsafe extern "system" fn(Raw, Raw, i32, *mut Raw) -> windows_core::HRESULT,
    count: unsafe extern "system" fn(Raw, Raw, *mut i32) -> windows_core::HRESULT,
    between: [usize; 3],
    popups: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> windows_core::HRESULT,
}
struct Tree;
impl windows_core::RuntimeName for Tree {
    const NAME: &'static str = "Microsoft.UI.Xaml.Media.VisualTreeHelper";
}

const HAND: i32 = 3;

windows_core::imp::define_interface!(
    IDragStarting,
    IDragStartingVtable,
    0xad17bace_9613_5666_a31b_79a73fba77cf
);
#[repr(C)]
pub struct IDragStartingVtable {
    base: windows_core::IInspectable_Vtbl,
    cancel: [usize; 2],
    data: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
    drag_ui: usize,
    allowed_operations: usize,
    set_allowed_operations: unsafe extern "system" fn(Raw, u32) -> windows_core::HRESULT,
}

windows_core::imp::define_interface!(
    IDataPackage,
    IDataPackageVtable,
    0x61ebf5c7_efea_4346_9554_981d7e198ffe
);
#[repr(C)]
pub struct IDataPackageVtable {
    base: windows_core::IInspectable_Vtbl,
    before: [usize; 3],
    set_requested_operation: unsafe extern "system" fn(Raw, u32) -> windows_core::HRESULT,
    between: [usize; 6],
    set_text: unsafe extern "system" fn(Raw, Raw) -> windows_core::HRESULT,
}

// The whole interface; the generated one ends after the scroll bar properties.
windows_core::imp::define_interface!(
    IScrollPosition,
    IScrollPositionVtable,
    0x1dc28c2e_996c_5394_89c3_4dc656b4ad46
);
#[repr(C)]
pub struct IScrollPositionVtable {
    base: windows_core::IInspectable_Vtbl,
    before: [usize; 39],
    vertical_offset: unsafe extern "system" fn(Raw, *mut f64) -> windows_core::HRESULT,
    viewport_height: usize,
    scrollable_height: unsafe extern "system" fn(Raw, *mut f64) -> windows_core::HRESULT,
    between: [usize; 26],
    add_view_changed: unsafe extern "system" fn(Raw, Raw, *mut i64) -> windows_core::HRESULT,
    after: [usize; 9],
    change_view:
        unsafe extern "system" fn(Raw, Raw, Raw, Raw, bool, *mut bool) -> windows_core::HRESULT,
}

windows_core::imp::define_interface!(
    IViewChanged,
    IViewChangedVtable,
    0xbf7bb85b_1d46_5004_a370_ecb626630588
);
#[repr(C)]
pub struct IViewChangedVtable {
    base: windows_core::IInspectable_Vtbl,
}

windows_core::imp::define_interface!(
    IViewport,
    IViewportVtable,
    0x636e8159_2d82_538a_8483_cd576e41d0df
);
#[repr(C)]
pub struct IViewportVtable {
    base: windows_core::IInspectable_Vtbl,
    before: [usize; 3],
    distance_y: unsafe extern "system" fn(Raw, *mut f64) -> windows_core::HRESULT,
}

/// Event argument classes, needed to derive the ids of their event handlers.
macro_rules! event_args {
    ($name:ident, $interface:ident, $class:literal) => {
        #[repr(transparent)]
        #[derive(Clone)]
        pub struct $name(windows_core::IUnknown);
        impl windows_core::RuntimeType for $interface {
            const SIGNATURE: windows_core::imp::ConstBuffer =
                windows_core::imp::ConstBuffer::for_interface::<Self>();
        }
        impl windows_core::RuntimeType for $name {
            const SIGNATURE: windows_core::imp::ConstBuffer =
                windows_core::imp::ConstBuffer::for_class::<Self, $interface>();
        }
        unsafe impl Interface for $name {
            type Vtable = <$interface as Interface>::Vtable;
            const IID: windows_core::GUID = <$interface as Interface>::IID;
        }
        impl windows_core::RuntimeName for $name {
            const NAME: &'static str = $class;
        }
    };
}
event_args!(
    DragStartingArgs,
    IDragStarting,
    "Microsoft.UI.Xaml.DragStartingEventArgs"
);
event_args!(
    ViewChangedArgs,
    IViewChanged,
    "Microsoft.UI.Xaml.Controls.ScrollViewerViewChangedEventArgs"
);

windows_core::imp::define_interface!(
    IDialog,
    IDialogVtable,
    0xac2145a3_4a32_5305_a81d_47509515bfce
);
#[repr(C)]
pub struct IDialogVtable {
    base: windows_core::IInspectable_Vtbl,
    before: [usize; 40],
    add_opened: unsafe extern "system" fn(Raw, Raw, *mut i64) -> windows_core::HRESULT,
    between: [usize; 7],
    hide: unsafe extern "system" fn(Raw) -> windows_core::HRESULT,
}

windows_core::imp::define_interface!(
    IDialogOpened,
    IDialogOpenedVtable,
    0xd1355ed8_64ed_5bbc_9411_5f4dbca7d93f
);
#[repr(C)]
pub struct IDialogOpenedVtable {
    base: windows_core::IInspectable_Vtbl,
}

windows_core::imp::define_interface!(
    IPopup,
    IPopupVtable,
    0x4e3ab19d_2f95_579c_9535_906c58629437
);
#[repr(C)]
pub struct IPopupVtable {
    base: windows_core::IInspectable_Vtbl,
    child: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
    between: [usize; 5],
    vertical_offset: unsafe extern "system" fn(Raw, *mut f64) -> windows_core::HRESULT,
    set_vertical_offset: unsafe extern "system" fn(Raw, f64) -> windows_core::HRESULT,
    child_transitions: usize,
    set_child_transitions: unsafe extern "system" fn(Raw, Raw) -> windows_core::HRESULT,
}

// The part of IFrameworkElement up to LayoutUpdated, which the generated one
// leaves out.
windows_core::imp::define_interface!(
    ILayoutEvents,
    ILayoutEventsVtable,
    0xfe08f13d_dc6a_5495_ad44_c2d8d21863b0
);
#[repr(C)]
pub struct ILayoutEventsVtable {
    base: windows_core::IInspectable_Vtbl,
    before: [usize; 8],
    actual_height: unsafe extern "system" fn(Raw, *mut f64) -> windows_core::HRESULT,
    between: [usize; 54],
    add_layout_updated: unsafe extern "system" fn(Raw, Raw, *mut i64) -> windows_core::HRESULT,
}

windows_core::imp::define_interface!(
    IDropDown,
    IDropDownVtable,
    0xc77da58b_4fd7_51e0_a431_f84658a83e9e
);
#[repr(C)]
pub struct IDropDownVtable {
    base: windows_core::IInspectable_Vtbl,
    is_drop_down_open: unsafe extern "system" fn(Raw, *mut bool) -> windows_core::HRESULT,
    set_is_drop_down_open: unsafe extern "system" fn(Raw, bool) -> windows_core::HRESULT,
    between: [usize; 28],
    add_drop_down_closed: unsafe extern "system" fn(Raw, Raw, *mut i64) -> windows_core::HRESULT,
    remove_drop_down_closed: usize,
    add_drop_down_opened: unsafe extern "system" fn(Raw, Raw, *mut i64) -> windows_core::HRESULT,
}

windows_core::imp::define_interface!(
    IXamlReaderStatics,
    IXamlReaderStaticsVtable,
    0x82a4cd9e_435e_5aeb_8c4f_300cece45cae
);
#[repr(C)]
pub struct IXamlReaderStaticsVtable {
    base: windows_core::IInspectable_Vtbl,
    load: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> windows_core::HRESULT,
}
struct XamlReader;
impl windows_core::RuntimeName for XamlReader {
    const NAME: &'static str = "Microsoft.UI.Xaml.Markup.XamlReader";
}

/// An object written in XAML.
fn load_xaml(xaml: &str) -> windows_core::Result<IInspectable> {
    let reader = windows_core::factory::<XamlReader, IXamlReaderStatics>()?;
    unsafe {
        let xaml = windows_core::HSTRING::from(xaml);
        let mut raw = std::ptr::null_mut();
        (Interface::vtable(&reader).load)(
            Interface::as_raw(&reader),
            core::mem::transmute_copy(&xaml),
            &mut raw,
        )
        .ok()?;
        if raw.is_null() {
            return Err(windows_core::Error::empty());
        }
        Ok(IInspectable::from_raw(raw))
    }
}

windows_core::imp::define_interface!(
    IPresenter,
    IPresenterVtable,
    0x075e6ca8_da46_5ec6_8c64_03b3ddeaf74f
);
#[repr(C)]
pub struct IPresenterVtable {
    base: windows_core::IInspectable_Vtbl,
    content: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
    set_content: unsafe extern "system" fn(Raw, Raw) -> windows_core::HRESULT,
}

// IContentControl with the reading of its content.
windows_core::imp::define_interface!(
    IItemContent,
    IItemContentVtable,
    0x07e81761_11b2_52ae_8f8b_4d53d2b5900a
);
#[repr(C)]
pub struct IItemContentVtable {
    base: windows_core::IInspectable_Vtbl,
    content: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
}

/// While the list of a combo box is open, the box shows an empty text block
/// instead of its chosen entry, which the list covered before. A copy of the
/// entry is shown instead; an
/// entry that is a control has no copy, and its box is handled by the app, see
/// `hide_own_text`.
fn keep_choice_shown(combo: &IInspectable, presenter: &IPresenter) -> windows_core::Result<()> {
    let read = |get: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
                this: Raw|
     -> windows_core::Result<Option<IInspectable>> {
        let mut raw = std::ptr::null_mut();
        unsafe {
            get(this, &mut raw).ok()?;
            Ok((!raw.is_null()).then(|| IInspectable::from_raw(raw)))
        }
    };
    // The box holds an empty text block while the list is open, and the copy
    // after it was put there.
    if read(Interface::vtable(presenter).content, Interface::as_raw(presenter))?
        .is_some_and(|content| content.cast::<IUIElement>().is_err())
    {
        return Ok(());
    }
    // Nothing chosen reads as an error.
    let Ok(mut chosen) = combo.cast::<ISelector>()?.SelectedItem() else {
        return Ok(());
    };
    // An entry made as a list item: its text, if it has one.
    if let Ok(item) = chosen.cast::<IItemContent>() {
        match read(Interface::vtable(&item).content, Interface::as_raw(&item))? {
            Some(content) => chosen = content,
            None => return Ok(()),
        }
    }
    if chosen.cast::<IUIElement>().is_ok() {
        return Ok(());
    }
    unsafe {
        (Interface::vtable(presenter).set_content)(
            Interface::as_raw(presenter),
            Interface::as_raw(&chosen),
        )
        .ok()
    }
}

// WinRT takes an object as its default interface; these give the right one.
windows_core::imp::define_interface!(
    IStoryboard,
    IStoryboardVtable,
    0x04d41bb3_8721_519e_8e53_fb8b34920305
);
#[repr(C)]
pub struct IStoryboardVtable {
    base: windows_core::IInspectable_Vtbl,
    children: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
}
windows_core::imp::define_interface!(
    ITimeline,
    ITimelineVtable,
    0xd0f9b330_cc2a_5b05_9786_2da4c6584581
);
#[repr(C)]
pub struct ITimelineVtable {
    base: windows_core::IInspectable_Vtbl,
}
windows_core::imp::define_interface!(
    ITransition,
    ITransitionVtable,
    0xe5b71956_8e44_5a38_b41e_274d706102bf
);
#[repr(C)]
pub struct ITransitionVtable {
    base: windows_core::IInspectable_Vtbl,
}

windows_core::imp::define_interface!(
    IStateManagerStatics,
    IStateManagerStaticsVtable,
    0xa4d5147d_88c3_57ed_ad83_245df5f6b50d
);
#[repr(C)]
pub struct IStateManagerStaticsVtable {
    base: windows_core::IInspectable_Vtbl,
    groups: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> windows_core::HRESULT,
}
struct StateManager;
impl windows_core::RuntimeName for StateManager {
    const NAME: &'static str = "Microsoft.UI.Xaml.VisualStateManager";
}

windows_core::imp::define_interface!(
    IStateGroup,
    IStateGroupVtable,
    0x8dfd691b_710c_5d6d_b71a_7a7f5ed54ac7
);
#[repr(C)]
pub struct IStateGroupVtable {
    base: windows_core::IInspectable_Vtbl,
    name: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
    transitions: usize,
    states: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
}

windows_core::imp::define_interface!(
    IState,
    IStateVtable,
    0x4bb32ae8_0e28_5521_a7f5_66b661372994
);
#[repr(C)]
pub struct IStateVtable {
    base: windows_core::IInspectable_Vtbl,
    name: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
    storyboard: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
}

thread_local! {
    /// Entries of the lists with icons, each a label and the path data of its
    /// icon, by name.
    static ICON_LISTS: RefCell<std::collections::HashMap<String, Vec<(String, String)>>> =
        RefCell::default();
}

/// Entries for the combo boxes with the automation id `icons-NAME-INDEX`: a
/// label and the path data of a 24 by 24 icon each.
pub fn set_icon_list(name: &str, entries: Vec<(String, String)>) {
    ICON_LISTS.with_borrow_mut(|lists| lists.insert(name.to_owned(), entries));
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Fill a combo box with the entries of a list, each with its icon, and select
/// one; -1 selects none.
fn list_with_icons(element: &FrameworkElement, name: &str, selected: i32) -> windows_core::Result<()> {
    let entries = ICON_LISTS.with_borrow(|lists| lists.get(name).cloned().unwrap_or_default());
    let items = element
        .cast::<IItemsControl>()?
        .Items()?
        .cast::<windows_collections::IVector<IInspectable>>()?;
    items.Clear()?;
    let factory = windows_core::factory::<ComboBoxItem, IComboBoxItemFactory>()?;
    let font = FONT.with_borrow(|font| font.clone());
    for (label, path) in entries {
        let xaml = format!(
            r#"<StackPanel xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" Orientation="Horizontal" Spacing="8"><Viewbox Width="16" Height="16" VerticalAlignment="Center"><PathIcon Data="{}"/></Viewbox><TextBlock Text="{}" VerticalAlignment="Center"/></StackPanel>"#,
            escape_xml(&path),
            escape_xml(&label)
        );
        let item = unsafe {
            let mut inner = std::ptr::null_mut();
            let mut item = std::ptr::null_mut();
            (Interface::vtable(&factory).create)(
                Interface::as_raw(&factory),
                std::ptr::null_mut(),
                &mut inner,
                &mut item,
            )
            .ok()?;
            if !inner.is_null() {
                drop(IInspectable::from_raw(inner));
            }
            if item.is_null() {
                return Err(windows_core::Error::empty());
            }
            IInspectable::from_raw(item)
        };
        let content = load_xaml(&xaml)?;
        let control = item.cast::<IContentControl>()?;
        unsafe {
            (Interface::vtable(&control).SetContent)(
                Interface::as_raw(&control),
                Interface::as_raw(&content),
            )
            .ok()?;
            if let Some(font) = &font {
                let control = item.cast::<IControl>()?;
                let font = font.cast::<IFontFamily>()?;
                (Interface::vtable(&control).SetFontFamily)(
                    Interface::as_raw(&control),
                    Interface::as_raw(&font),
                )
                .ok()?;
            }
        }
        super::bindings::AutomationProperties::SetName(
            &item.cast::<super::bindings::DependencyObject>()?,
            &label,
        )?;
        items.Append(&item)?;
    }
    element.cast::<ISelector>()?.SetSelectedIndex(selected)
}

event_args!(
    DialogOpenedArgs,
    IDialogOpened,
    "Microsoft.UI.Xaml.Controls.ContentDialogOpenedEventArgs"
);
event_args!(
    Popup,
    IPopup,
    "Microsoft.UI.Xaml.Controls.Primitives.Popup"
);
event_args!(StateGroup, IStateGroup, "Microsoft.UI.Xaml.VisualStateGroup");
event_args!(
    Timeline,
    ITimeline,
    "Microsoft.UI.Xaml.Media.Animation.Timeline"
);
event_args!(
    Transition,
    ITransition,
    "Microsoft.UI.Xaml.Media.Animation.Transition"
);
event_args!(State, IState, "Microsoft.UI.Xaml.VisualState");
event_args!(
    ViewportArgs,
    IViewport,
    "Microsoft.UI.Xaml.EffectiveViewportChangedEventArgs"
);

const MOVE: u32 = 2;
/// Distance the pointer has to travel before a press becomes a drag.
const DRAG_DISTANCE: f32 = 8.0;

fn put_drag_data(args: &DragStartingArgs, text: &str) -> windows_core::Result<()> {
    unsafe {
        (Interface::vtable(args).set_allowed_operations)(Interface::as_raw(args), MOVE).ok()?;
        let mut raw = std::ptr::null_mut();
        (Interface::vtable(args).data)(Interface::as_raw(args), &mut raw).ok()?;
        if raw.is_null() {
            return Ok(());
        }
        let data = IInspectable::from_raw(raw).cast::<IDataPackage>()?;
        let vtable = Interface::vtable(&data);
        (vtable.set_requested_operation)(Interface::as_raw(&data), MOVE).ok()?;
        let text = windows_core::HSTRING::from(text);
        (vtable.set_text)(Interface::as_raw(&data), core::mem::transmute_copy(&text)).ok()
    }
}

/// Let a button be dragged, carrying `text`. `CanDrag` has no effect on
/// buttons, which keep the pointer press for themselves, so the drag starts
/// once the pointer has moved far enough with the button held down.
fn drag_source(element: &UIElement, text: String) -> windows_core::Result<()> {
    type Handler = TypedEventHandler<UIElement, DragStartingArgs>;
    fn boxed<F>(handler: F) -> Handler
    where
        F: Fn(windows_core::Ref<UIElement>, windows_core::Ref<DragStartingArgs>) + 'static,
    {
        let com = windows_core::imp::DelegateBox::<Handler, F>::new(
            &TypedEventHandlerBox::<UIElement, DragStartingArgs, F>::VTABLE,
            handler,
        );
        unsafe { core::mem::transmute(windows_core::imp::box_new(com)) }
    }
    let starting = boxed(move |_, args| {
        if let Some(args) = args.as_ref() {
            let _ = put_drag_data(args, &text);
        }
    });
    let events = element.cast::<IUIElement>()?;
    let mut token = 0;
    unsafe {
        (Interface::vtable(&events).DragStarting)(
            Interface::as_raw(&events),
            Interface::as_raw(&starting),
            &mut token,
        )
        .ok()?;
    }
    let start = Cell::new(None::<(f32, f32)>);
    let revoker = element.PointerMoved(move |sender, args| {
        let (Some(sender), Some(args)) = (sender.as_ref(), args.as_ref()) else {
            return;
        };
        let _ = (|| -> windows_core::Result<()> {
            let element = sender.cast::<UIElement>()?;
            let point = args.GetCurrentPoint(&element)?;
            let mut device = 0;
            unsafe {
                (Interface::vtable(&point).PointerDeviceType)(
                    Interface::as_raw(&point),
                    &mut device,
                )
                .ok()?;
            }
            // A finger scrolls the page instead.
            if device == 0 || !point.Properties()?.IsLeftButtonPressed()? {
                start.set(None);
                return Ok(());
            }
            let position = point.Position()?;
            let Some((x, y)) = start.get() else {
                start.set(Some((position.x, position.y)));
                return Ok(());
            };
            if (position.x - x).hypot(position.y - y) < DRAG_DISTANCE {
                return Ok(());
            }
            start.set(None);
            let element = element.cast::<IUIElement>()?;
            unsafe {
                let vtable = Interface::vtable(&element);
                // Without the capture the button does not report a click.
                (vtable.ReleasePointerCaptures)(Interface::as_raw(&element)).ok()?;
                let mut operation = std::ptr::null_mut();
                (vtable.StartDragAsync)(
                    Interface::as_raw(&element),
                    Interface::as_raw(&point),
                    &mut operation,
                )
                .ok()?;
                if !operation.is_null() {
                    drop(IInspectable::from_raw(operation));
                }
            }
            Ok(())
        })();
    })?;
    let _ = revoker.into_token();
    Ok(())
}

/// Distance from the end of the content at which more of it is asked for.
const NEAR_END: f64 = 1500.0;
/// Distance between two reports of the scroll position.
const SCROLL_STEP: f64 = 300.0;

thread_local! {
    static SCROLLED: RefCell<Option<crate::Callback<(String, f64)>>> = const { RefCell::new(None) };
    static SCROLL_END: RefCell<Option<crate::Callback<String>>> = const { RefCell::new(None) };
    static BACK: RefCell<Option<crate::Callback<()>>> = const { RefCell::new(None) };
    static FONT: RefCell<Option<IInspectable>> = const { RefCell::new(None) };
    static PREVIEWS: RefCell<Vec<(String, Option<String>)>> = const { RefCell::new(Vec::new()) };
}

/// Call this with the scroll key when a page is scrolled close to its end.
pub fn on_scroll_end(callback: crate::Callback<String>) {
    SCROLL_END.with_borrow_mut(|current| *current = Some(callback));
}

/// Call this with the scroll key and the position whenever a page has moved by
/// `SCROLL_STEP` since the last call.
pub fn on_scrolled(callback: crate::Callback<(String, f64)>) {
    SCROLLED.with_borrow_mut(|current| *current = Some(callback));
}

/// Call this when the back button of the mouse is pressed.
pub fn on_mouse_back(callback: crate::Callback<()>) {
    BACK.with_borrow_mut(|current| *current = Some(callback));
}

windows_core::imp::define_interface!(
    IFontFamilyFactory,
    IFontFamilyFactoryVtable,
    0x61b88a77_d0f9_5e9e_8c28_eda01fede22e
);
#[repr(C)]
pub struct IFontFamilyFactoryVtable {
    base: windows_core::IInspectable_Vtbl,
    create: unsafe extern "system" fn(Raw, Raw, Raw, *mut Raw, *mut Raw) -> windows_core::HRESULT,
}
struct FontFamily;
impl windows_core::RuntimeName for FontFamily {
    const NAME: &'static str = "Microsoft.UI.Xaml.Media.FontFamily";
}

fn font_family(source: &str) -> windows_core::Result<IInspectable> {
    unsafe {
        let factory = windows_core::factory::<FontFamily, IFontFamilyFactory>()?;
        let source = windows_core::HSTRING::from(source);
        let mut inner = std::ptr::null_mut();
        let mut font = std::ptr::null_mut();
        (Interface::vtable(&factory).create)(
            Interface::as_raw(&factory),
            core::mem::transmute_copy(&source),
            std::ptr::null_mut(),
            &mut inner,
            &mut font,
        )
        .ok()?;
        if !inner.is_null() {
            drop(IInspectable::from_raw(inner));
        }
        if font.is_null() {
            return Err(windows_core::Error::empty());
        }
        Ok(IInspectable::from_raw(font))
    }
}

/// Font for controls and texts created from now on; `None` for the default.
/// Returns the font object, to be used as a resource as well.
pub fn set_font(source: Option<&str>) -> windows_core::Result<Option<IInspectable>> {
    let font = source.map(font_family).transpose()?;
    FONT.with_borrow_mut(|current| current.clone_from(&font));
    Ok(font)
}

/// Names and sources of the fonts listed by combo boxes with the hint
/// `fonts-INDEX`.
pub fn set_font_previews(fonts: Vec<(String, Option<String>)>) {
    PREVIEWS.with_borrow_mut(|current| *current = fonts);
}

windows_core::imp::define_interface!(
    IComboBoxItemFactory,
    IComboBoxItemFactoryVtable,
    0x8540b906_c96b_592d_88d7_0c23a3386d93
);
#[repr(C)]
pub struct IComboBoxItemFactoryVtable {
    base: windows_core::IInspectable_Vtbl,
    create: unsafe extern "system" fn(Raw, Raw, *mut Raw, *mut Raw) -> windows_core::HRESULT,
}
struct ComboBoxItem;
impl windows_core::RuntimeName for ComboBoxItem {
    const NAME: &'static str = "Microsoft.UI.Xaml.Controls.ComboBoxItem";
}

/// Fill a combo box with all fonts, each entry written in its own font.
fn list_fonts(element: &FrameworkElement, selected: i32) -> windows_core::Result<()> {
    let items = element
        .cast::<IItemsControl>()?
        .Items()?
        .cast::<windows_collections::IVector<IInspectable>>()?;
    let fonts = PREVIEWS.with_borrow(|fonts| fonts.clone());
    let factory = windows_core::factory::<ComboBoxItem, IComboBoxItemFactory>()?;
    for (name, source) in fonts {
        let item = unsafe {
            let mut inner = std::ptr::null_mut();
            let mut item = std::ptr::null_mut();
            (Interface::vtable(&factory).create)(
                Interface::as_raw(&factory),
                std::ptr::null_mut(),
                &mut inner,
                &mut item,
            )
            .ok()?;
            if !inner.is_null() {
                drop(IInspectable::from_raw(inner));
            }
            if item.is_null() {
                return Err(windows_core::Error::empty());
            }
            IInspectable::from_raw(item)
        };
        // The second name is the default font of WinUI.
        let font = font_family(source.as_deref().unwrap_or("XamlAutoFontFamily"))?
            .cast::<IFontFamily>()?;
        let text = windows_reference::IReference::from(name.as_str()).cast::<IInspectable>()?;
        let content = item.cast::<IContentControl>()?;
        let control = item.cast::<IControl>()?;
        unsafe {
            (Interface::vtable(&content).SetContent)(
                Interface::as_raw(&content),
                Interface::as_raw(&text),
            )
            .ok()?;
            (Interface::vtable(&control).SetFontFamily)(
                Interface::as_raw(&control),
                Interface::as_raw(&font),
            )
            .ok()?;
        }
        items.Append(&item)?;
    }
    element.cast::<ISelector>()?.SetSelectedIndex(selected)
}

windows_core::imp::define_interface!(
    IFontFamily,
    IFontFamilyVtable,
    0x18fa5bc1_7294_527c_bb02_b213e0b3a2a3
);
#[repr(C)]
pub struct IFontFamilyVtable {
    base: windows_core::IInspectable_Vtbl,
}

fn apply_font(element: &UIElement) -> windows_core::Result<()> {
    let Some(font) = FONT.with_borrow(|font| font.clone()) else {
        return Ok(());
    };
    let font = font.cast::<IFontFamily>()?;
    unsafe {
        if let Ok(text) = element.cast::<ITextBlock>() {
            (Interface::vtable(&text).SetFontFamily)(
                Interface::as_raw(&text),
                Interface::as_raw(&font),
            )
            .ok()?;
        } else if let Ok(control) = element.cast::<IControl>() {
            (Interface::vtable(&control).SetFontFamily)(
                Interface::as_raw(&control),
                Interface::as_raw(&font),
            )
            .ok()?;
        }
    }
    Ok(())
}

/// Report the back button of the mouse, which no control handles itself.
fn watch_back_button(element: &UIElement) -> windows_core::Result<()> {
    let revoker = element.PointerPressed(|sender, args| {
        let pressed = (|| -> windows_core::Result<bool> {
            let (Some(sender), Some(args)) = (sender.as_ref(), args.as_ref()) else {
                return Ok(false);
            };
            let properties = args
                .GetCurrentPoint(&sender.cast::<UIElement>()?)?
                .Properties()?;
            let mut pressed = false;
            unsafe {
                (Interface::vtable(&properties).IsXButton1Pressed)(
                    Interface::as_raw(&properties),
                    &mut pressed,
                )
                .ok()?;
            }
            Ok(pressed)
        })();
        if pressed.unwrap_or(false) {
            let callback = BACK.with_borrow(|callback| callback.clone());
            if let Some(callback) = callback {
                let _ = callback.call(());
            }
        }
    })?;
    let _ = revoker.into_token();
    Ok(())
}

/// Text box that shows only its text, for use inside another box. `theme` is
/// the theme its text is meant for, or empty for the one of the app.
fn plain_field(element: &FrameworkElement, theme: &str) -> windows_core::Result<()> {
    type Map = windows_collections::IMap<IInspectable, IInspectable>;
    unsafe {
        let field = element.cast::<ITextBox>()?;
        const CENTER: i32 = 0;
        (Interface::vtable(&field).SetTextAlignment)(Interface::as_raw(&field), CENTER).ok()?;
        // Even, so the field is exactly as high as its text and can be centred.
        let control = element.cast::<IControl>()?;
        let padding = Thickness {
            left: 6.0,
            top: 2.0,
            right: 6.0,
            bottom: 2.0,
        };
        (Interface::vtable(&control).SetPadding)(Interface::as_raw(&control), padding).ok()?;
    }
    let resources = element
        .cast::<IFrameworkElement>()?
        .Resources()?
        .cast::<Map>()?;
    let solid = |color: Color| -> windows_core::Result<SolidColorBrush> {
        let brush = SolidColorBrush::new()?;
        brush.SetColor(color)?;
        Ok(brush)
    };
    // Looking up a key here would return the brush shared by all controls, so
    // new ones are always put in.
    let set = |key: &str, brush: &SolidColorBrush| -> windows_core::Result<()> {
        let states = ["", "PointerOver", "Focused"];
        for state in states {
            let key = format!("{key}{state}");
            resources.Insert(
                &windows_reference::IReference::from(key.as_str()),
                &brush.cast::<IInspectable>()?,
            )?;
        }
        Ok(())
    };
    let clear = solid(Color {
        a: 0,
        r: 0,
        g: 0,
        b: 0,
    })?;
    set("TextControlBackground", &clear)?;
    set("TextControlBorderBrush", &clear)?;
    // Switches the text between black and white in every state of the field.
    let theme = match theme {
        "light" => ElementTheme::Light,
        "dark" => ElementTheme::Dark,
        _ => return Ok(()),
    };
    let element = element.cast::<IFrameworkElement>()?;
    unsafe {
        (Interface::vtable(&element).SetRequestedTheme)(Interface::as_raw(&element), theme).ok()
    }
}

thread_local! {
    static SCROLL: RefCell<std::collections::HashMap<String, f64>> = RefCell::default();
}

/// Open a ScrollViewer where the last one with the same key was left.
fn keep_scroll_position(element: &FrameworkElement, key: &str) -> windows_core::Result<()> {
    type Handler = EventHandler<ViewChangedArgs>;
    fn boxed<F>(handler: F) -> Handler
    where
        F: Fn(windows_core::Ref<IInspectable>, windows_core::Ref<ViewChangedArgs>) + 'static,
    {
        let com = windows_core::imp::DelegateBox::<Handler, F>::new(
            &EventHandlerBox::<ViewChangedArgs, F>::VTABLE,
            handler,
        );
        unsafe { core::mem::transmute(windows_core::imp::box_new(com)) }
    }
    let viewer = element.cast::<IScrollPosition>()?;
    let target = SCROLL.with_borrow(|positions| positions.get(key).copied().unwrap_or(0.0));
    if target > 0.0 {
        let revoker = element.cast::<IFrameworkElement>()?.Loaded(move |sender, _| {
            if let Some(sender) = sender.as_ref()
                && let Ok(viewer) = sender.cast::<IScrollPosition>()
            {
                let offset = windows_reference::IReference::<f64>::from(target);
                let mut changed = false;
                unsafe {
                    let _ = (Interface::vtable(&viewer).change_view)(
                        Interface::as_raw(&viewer),
                        std::ptr::null_mut(),
                        Interface::as_raw(&offset),
                        std::ptr::null_mut(),
                        true,
                        &mut changed,
                    );
                }
            }
        })?;
        let _ = revoker.into_token();
    }
    let key = key.to_owned();
    let reported = Cell::new(target);
    let changed = boxed(move |sender, _| {
        if let Some(sender) = sender.as_ref()
            && let Ok(viewer) = sender.cast::<IScrollPosition>()
        {
            let mut offset = 0.0;
            let mut end = 0.0;
            let read = unsafe {
                let vtable = Interface::vtable(&viewer);
                (vtable.vertical_offset)(Interface::as_raw(&viewer), &mut offset)
                    .and_then(|| (vtable.scrollable_height)(Interface::as_raw(&viewer), &mut end).ok())
            };
            if read.is_ok() {
                SCROLL.with_borrow_mut(|positions| positions.insert(key.clone(), offset));
                if (offset - reported.get()).abs() >= SCROLL_STEP {
                    reported.set(offset);
                    let callback = SCROLLED.with_borrow(|callback| callback.clone());
                    if let Some(callback) = callback {
                        let _ = callback.call((key.clone(), offset));
                    }
                }
                if end - offset < NEAR_END {
                    let callback = SCROLL_END.with_borrow(|callback| callback.clone());
                    if let Some(callback) = callback {
                        let _ = callback.call(key.clone());
                    }
                }
            }
        }
    });
    let mut token = 0;
    unsafe {
        (Interface::vtable(&viewer).add_view_changed)(
            Interface::as_raw(&viewer),
            Interface::as_raw(&changed),
            &mut token,
        )
        .ok()
    }
}

/// Pointer drag inside one element.
struct Follow {
    key: String,
    element: windows_core::Weak<UIElement>,
    /// Newest position, as a part of the width and height, not reported yet.
    position: Cell<Option<(f64, f64)>>,
    /// Present while the button is held down.
    frames: RefCell<Option<windows_core::EventRevoker>>,
}

impl Follow {
    fn store(&self, args: &PointerRoutedEventArgs) -> windows_core::Result<()> {
        let Some(element) = self.element.upgrade() else {
            return Ok(());
        };
        let point = args.GetCurrentPoint(&element)?.Position()?;
        let element = element.cast::<IFrameworkElement>()?;
        let (mut width, mut height) = (0.0, 0.0);
        unsafe {
            let vtable = Interface::vtable(&element);
            (vtable.ActualWidth)(Interface::as_raw(&element), &mut width).ok()?;
            (vtable.ActualHeight)(Interface::as_raw(&element), &mut height).ok()?;
        }
        if width > 0.0 && height > 0.0 {
            self.position
                .set(Some((f64::from(point.x) / width, f64::from(point.y) / height)));
        }
        Ok(())
    }

    fn report(&self) {
        if let Some((x, y)) = self.position.take() {
            let callback = FOLLOWED.with_borrow(|callback| callback.clone());
            if let Some(callback) = callback {
                let _ = callback.call((self.key.clone(), x, y));
            }
        }
    }

    fn end(&self) {
        self.report();
        drop(self.frames.take());
    }
}

thread_local! {
    static FOLLOWED: RefCell<Option<crate::Callback<(String, f64, f64)>>> =
        const { RefCell::new(None) };
}

/// Call this with the key and the position, from 0 to 1 while inside, when an
/// element with the hint `follow-KEY` is pressed or dragged. A mouse can report
/// thousands of movements per second, and working on each of them leaves no
/// time to draw. They are therefore only stored, and the newest one is reported
/// once per frame.
pub fn on_followed(callback: crate::Callback<(String, f64, f64)>) {
    FOLLOWED.with_borrow_mut(|current| *current = Some(callback));
}

fn follow_pointer(element: &FrameworkElement, key: &str) -> windows_core::Result<()> {
    let element = element.cast::<UIElement>()?;
    let follow = std::rc::Rc::new(Follow {
        key: key.to_owned(),
        element: element.downgrade()?,
        position: Cell::new(None),
        frames: RefCell::new(None),
    });
    let state = follow.clone();
    let pressed = element.PointerPressed(move |sender, args| {
        let _ = (|| -> windows_core::Result<()> {
            let (Some(sender), Some(args)) = (sender.as_ref(), args.as_ref()) else {
                return Ok(());
            };
            let element = sender.cast::<UIElement>()?;
            if !args
                .GetCurrentPoint(&element)?
                .Properties()?
                .IsLeftButtonPressed()?
            {
                return Ok(());
            }
            element.CapturePointer(&args.Pointer()?)?;
            state.store(args)?;
            state.report();
            let frame = std::rc::Rc::downgrade(&state);
            let frames = CompositionTarget::Rendering(move |_, _| {
                if let Some(state) = frame.upgrade() {
                    state.report();
                }
            })?;
            *state.frames.borrow_mut() = Some(frames);
            Ok(())
        })();
    })?;
    let state = follow.clone();
    let moved = element.PointerMoved(move |_, args| {
        if state.frames.borrow().is_some()
            && let Some(args) = args.as_ref()
        {
            let _ = state.store(args);
        }
    })?;
    let state = follow.clone();
    let released = element.PointerReleased(move |_, _| state.end())?;
    let lost = element.PointerCaptureLost(move |_, _| follow.end())?;
    for revoker in [pressed, moved, released, lost] {
        let _ = revoker.into_token();
    }
    Ok(())
}

thread_local! {
    static START_MINIMIZED: Cell<bool> = const { Cell::new(false) };
}

/// Open the first window minimized, without taking the focus.
pub fn start_minimized() {
    START_MINIMIZED.set(true);
}

thread_local! {
    /// Where the window was last time: left, top, right, bottom, maximized.
    static PLACEMENT: Cell<Option<(i32, i32, i32, i32, bool)>> = const { Cell::new(None) };
}

/// Open the window where it was: its normal rectangle in screen pixels, and
/// whether it was maximized. A rectangle on no screen is ignored.
pub fn set_window_placement(left: i32, top: i32, right: i32, bottom: i32, maximized: bool) {
    PLACEMENT.set(Some((left, top, right, bottom, maximized)));
}

#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default)]
struct WindowPlacement {
    length: u32,
    flags: u32,
    show: u32,
    min_position: [i32; 2],
    max_position: [i32; 2],
    normal: Rect,
}

/// Returns false when the window has to be opened normally.
pub(super) fn show_minimized(window: &super::bindings::Window) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ShowWindow(window: Raw, command: i32) -> i32;
        fn SetWindowPlacement(window: Raw, placement: *const WindowPlacement) -> i32;
        fn MonitorFromRect(rect: *const Rect, flags: u32) -> Raw;
    }
    const HIDE: u32 = 0;
    const MAXIMIZED: u32 = 3;
    const MINIMIZED_WITHOUT_FOCUS: i32 = 7;
    const RESTORE_TO_MAXIMIZED: u32 = 2;
    const NO_MONITOR: u32 = 0;
    let minimized = START_MINIMIZED.take();
    let mut handle = std::ptr::null_mut();
    let found = unsafe {
        window
            .cast::<super::bindings::IWindowNative>()
            .is_ok_and(|window| window.WindowHandle(&mut handle).is_ok())
    };
    if !found {
        return false;
    }
    if let Some((left, top, right, bottom, maximized)) = PLACEMENT.take() {
        let normal = Rect {
            left,
            top,
            right,
            bottom,
        };
        let visible = right - left >= 200
            && bottom - top >= 150
            && unsafe { !MonitorFromRect(&normal, NO_MONITOR).is_null() };
        if visible {
            let placement = WindowPlacement {
                length: size_of::<WindowPlacement>() as u32,
                // Restoring a minimized start brings back a maximized window.
                flags: if maximized && minimized {
                    RESTORE_TO_MAXIMIZED
                } else {
                    0
                },
                // Otherwise hidden still unless maximized; it is shown next.
                show: if minimized {
                    MINIMIZED_WITHOUT_FOCUS as u32
                } else if maximized {
                    MAXIMIZED
                } else {
                    HIDE
                },
                normal,
                ..Default::default()
            };
            unsafe { SetWindowPlacement(handle.cast(), &placement) };
            return minimized;
        }
    }
    if minimized {
        unsafe { ShowWindow(handle.cast(), MINIMIZED_WITHOUT_FOCUS) };
    }
    minimized
}

/// Distances from the visible part of the page at which a cover is loaded and
/// given up again.
const COVER_LOAD: f64 = 900.0;
const COVER_RELEASE: f64 = 1800.0;

/// Cover that only holds its picture while it is close to the visible part of
/// the page. A decoded picture takes about a megabyte, and a page can have
/// hundreds.
struct Cover {
    image: windows_core::Weak<Image>,
    url: String,
    near: Cell<bool>,
    /// Width the picture was decoded for; 0 without one.
    width: Cell<f64>,
}

impl Cover {
    fn sync(&self) -> windows_core::Result<()> {
        let Some(image) = self.image.upgrade() else {
            return Ok(());
        };
        let control = image.cast::<IImage>()?;
        if !self.near.get() || !COVERS_ACTIVE.get() {
            if self.width.replace(0.0) > 0.0 {
                control.SetSource(None::<&ImageSource>)?;
            }
            return Ok(());
        }
        let element = image.cast::<IFrameworkElement>()?;
        let mut width = 0.0;
        unsafe {
            (Interface::vtable(&element).ActualWidth)(Interface::as_raw(&element), &mut width)
                .ok()?;
        }
        // Loaded again only when the page grew enough to make it blurry.
        if width <= self.width.get() * 1.15 {
            return Ok(());
        }
        const LOGICAL: i32 = 1;
        let decoded = width.ceil() as i32;
        // A page opened again shows the pictures it had at once.
        let kept = BITMAPS.with_borrow(|bitmaps| {
            bitmaps
                .iter()
                .find(|(url, size, _)| *url == self.url && *size >= decoded)
                .map(|(_, _, bitmap)| bitmap.clone())
        });
        let bitmap = match kept {
            Some(bitmap) => bitmap,
            None => {
                let bitmap = BitmapImage::new()?;
                unsafe {
                    let vtable = Interface::vtable(&bitmap);
                    (vtable.SetDecodePixelType)(Interface::as_raw(&bitmap), LOGICAL).ok()?;
                    (vtable.SetDecodePixelWidth)(Interface::as_raw(&bitmap), decoded).ok()?;
                }
                bitmap.SetUriSource(&Uri::CreateUri(&self.url)?)?;
                BITMAPS.with_borrow_mut(|bitmaps| {
                    bitmaps.retain(|(url, _, _)| *url != self.url);
                    if bitmaps.len() >= KEPT_BITMAPS {
                        bitmaps.pop_front();
                    }
                    bitmaps.push_back((self.url.clone(), decoded, bitmap.clone()));
                });
                bitmap
            }
        };
        control.SetSource(&bitmap.cast::<ImageSource>()?)?;
        self.width.set(width);
        Ok(())
    }
}

/// Decoded pictures kept for pages opened again, the most recent ones; about
/// 200 KB each at the size of a cover.
const KEPT_BITMAPS: usize = 200;

thread_local! {
    static BITMAPS: RefCell<std::collections::VecDeque<(String, i32, BitmapImage)>> =
        RefCell::new(std::collections::VecDeque::new());
    static COVERS: RefCell<Vec<std::rc::Rc<Cover>>> = const { RefCell::new(Vec::new()) };
    static COVERS_ACTIVE: Cell<bool> = const { Cell::new(true) };
    static WATCHING_WINDOW: Cell<bool> = const { Cell::new(false) };
}

/// Give up all covers while the window is minimized or hidden.
fn watch_window(element: &FrameworkElement) -> windows_core::Result<()> {
    if WATCHING_WINDOW.get() {
        return Ok(());
    }
    let root = element.cast::<IUIElement>()?.XamlRoot()?;
    let revoker = root.Changed(|root, _| {
        let Some(root) = root.as_ref() else {
            return;
        };
        let mut visible = true;
        let read = unsafe {
            (Interface::vtable(root).IsHostVisible)(Interface::as_raw(root), &mut visible)
        };
        if read.is_ok() && COVERS_ACTIVE.replace(visible) != visible {
            if !visible {
                BITMAPS.with_borrow_mut(std::collections::VecDeque::clear);
            }
            for cover in COVERS.with_borrow(|covers| covers.clone()) {
                let _ = cover.sync();
            }
        }
    })?;
    let _ = revoker.into_token();
    WATCHING_WINDOW.set(true);
    Ok(())
}

fn load_cover(element: &FrameworkElement, url: &str) -> windows_core::Result<()> {
    type Handler = TypedEventHandler<FrameworkElement, ViewportArgs>;
    fn boxed<F>(handler: F) -> Handler
    where
        F: Fn(windows_core::Ref<FrameworkElement>, windows_core::Ref<ViewportArgs>) + 'static,
    {
        let com = windows_core::imp::DelegateBox::<Handler, F>::new(
            &TypedEventHandlerBox::<FrameworkElement, ViewportArgs, F>::VTABLE,
            handler,
        );
        unsafe { core::mem::transmute(windows_core::imp::box_new(com)) }
    }
    let cover = std::rc::Rc::new(Cover {
        image: element.cast::<Image>()?.downgrade()?,
        url: url.to_owned(),
        near: Cell::new(false),
        width: Cell::new(0.0),
    });
    COVERS.with_borrow_mut(|covers| {
        // Covers of pages that were left.
        if covers.len() == covers.capacity() {
            covers.retain(|cover| cover.image.upgrade().is_some());
        }
        covers.push(cover.clone());
    });
    let changed = boxed(move |sender, args| {
        let (Some(sender), Some(args)) = (sender.as_ref(), args.as_ref()) else {
            return;
        };
        let _ = watch_window(sender);
        let mut distance = 0.0;
        let read = unsafe {
            (Interface::vtable(args).distance_y)(Interface::as_raw(args), &mut distance)
        };
        if read.is_err() {
            return;
        }
        let limit = if cover.near.get() {
            COVER_RELEASE
        } else {
            COVER_LOAD
        };
        cover.near.set(distance.abs() < limit);
        let _ = cover.sync();
    });
    let element = element.cast::<IFrameworkElement>()?;
    let mut token = 0;
    unsafe {
        (Interface::vtable(&element).EffectiveViewportChanged)(
            Interface::as_raw(&element),
            Interface::as_raw(&changed),
            &mut token,
        )
        .ok()
    }
}

thread_local! {
    static CURSOR: std::cell::OnceCell<Option<IInputCursor>> = const { std::cell::OnceCell::new() };
}

fn hand() -> Option<IInputCursor> {
    CURSOR.with(|cursor| {
        cursor
            .get_or_init(|| unsafe {
                let statics =
                    windows_core::factory::<SystemCursor, ISystemCursorStatics>().ok()?;
                let mut raw = std::ptr::null_mut();
                (Interface::vtable(&statics).create)(Interface::as_raw(&statics), HAND, &mut raw)
                    .ok()
                    .ok()?;
                (!raw.is_null())
                    .then(|| IInspectable::from_raw(raw))?
                    .cast()
                    .ok()
            })
            .clone()
    })
}

fn set_hand(element: &impl Interface) {
    if let Some(cursor) = hand()
        && let Ok(element) = element.cast::<IElementProtected>()
    {
        unsafe {
            let _ = (Interface::vtable(&element).set_cursor)(
                Interface::as_raw(&element),
                Interface::as_raw(&cursor),
            );
        }
    }
}

/// Give buttons that come from a control template the hand cursor.
fn visit_buttons(tree: &ITreeStatics, node: &IInspectable) -> windows_core::Result<()> {
    if node.cast::<IButtonBase>().is_ok() {
        set_hand(node);
        return Ok(());
    }
    // The native call expects a DependencyObject, the default interface of none
    // of these controls, so ask for it explicitly.
    let parent = node.cast::<super::bindings::IDependencyObject>()?;
    let mut count = 0;
    unsafe {
        (Interface::vtable(tree).count)(
            Interface::as_raw(tree),
            Interface::as_raw(&parent),
            &mut count,
        )
        .ok()?;
        for index in 0..count {
            let mut raw = std::ptr::null_mut();
            (Interface::vtable(tree).child)(
                Interface::as_raw(tree),
                Interface::as_raw(&parent),
                index,
                &mut raw,
            )
            .ok()?;
            if !raw.is_null() {
                visit_buttons(tree, &IInspectable::from_raw(raw))?;
            }
        }
    }
    Ok(())
}

/// Find a part of a control template by its name.
fn find_part(
    tree: &ITreeStatics,
    node: &IInspectable,
    name: &str,
) -> windows_core::Result<Option<UIElement>> {
    if let Ok(element) = node.cast::<IFrameworkElement>() {
        let mut text = windows_core::HSTRING::new();
        unsafe {
            (Interface::vtable(&element).Name)(
                Interface::as_raw(&element),
                (&raw mut text).cast(),
            )
            .ok()?;
        }
        if text == name {
            return node.cast().map(Some);
        }
    }
    let parent = node.cast::<super::bindings::IDependencyObject>()?;
    let mut count = 0;
    unsafe {
        (Interface::vtable(tree).count)(
            Interface::as_raw(tree),
            Interface::as_raw(&parent),
            &mut count,
        )
        .ok()?;
        for index in 0..count {
            let mut raw = std::ptr::null_mut();
            (Interface::vtable(tree).child)(
                Interface::as_raw(tree),
                Interface::as_raw(&parent),
                index,
                &mut raw,
            )
            .ok()?;
            if !raw.is_null()
                && let Some(part) = find_part(tree, &IInspectable::from_raw(raw), name)?
            {
                return Ok(Some(part));
            }
        }
    }
    Ok(None)
}

/// The list of a combo box opens as a menu does: it slides down from the box
/// and fades in. Its own animation grows the list around the chosen entry and
/// fades the box's text out, which suited the list that covered the box; it is
/// replaced by none here, and `menu_entrance` gives the list the entrance of
/// Fluent menus once the list exists.
fn remove_split_animation(combo: &IInspectable) -> windows_core::Result<bool> {
    let tree = windows_core::factory::<Tree, ITreeStatics>()?;
    let root = {
        let parent = combo.cast::<super::bindings::IDependencyObject>()?;
        let mut raw = std::ptr::null_mut();
        unsafe {
            (Interface::vtable(&tree).child)(
                Interface::as_raw(&tree),
                Interface::as_raw(&parent),
                0,
                &mut raw,
            )
            .ok()?;
            if raw.is_null() {
                return Ok(false);
            }
            IInspectable::from_raw(raw)
        }
    };
    let root = root.cast::<FrameworkElement>()?;
    let manager = windows_core::factory::<StateManager, IStateManagerStatics>()?;
    let groups = unsafe {
        let mut raw = std::ptr::null_mut();
        (Interface::vtable(&manager).groups)(
            Interface::as_raw(&manager),
            Interface::as_raw(&root),
            &mut raw,
        )
        .ok()?;
        if raw.is_null() {
            return Ok(false);
        }
        IInspectable::from_raw(raw).cast::<windows_collections::IVector<StateGroup>>()?
    };
    let name_of = |get: unsafe extern "system" fn(Raw, *mut Raw) -> windows_core::HRESULT,
                   this: Raw|
     -> windows_core::Result<windows_core::HSTRING> {
        let mut name = windows_core::HSTRING::new();
        unsafe { get(this, (&raw mut name).cast()).ok()? };
        Ok(name)
    };
    for index in 0..groups.Size()? {
        let group = groups.GetAt(index)?;
        let vtable = Interface::vtable(&group);
        if name_of(vtable.name, Interface::as_raw(&group))? != "DropDownStates" {
            continue;
        }
        let states = unsafe {
            let mut raw = std::ptr::null_mut();
            (vtable.states)(Interface::as_raw(&group), &mut raw).ok()?;
            if raw.is_null() {
                return Ok(false);
            }
            IInspectable::from_raw(raw).cast::<windows_collections::IVector<State>>()?
        };
        for index in 0..states.Size()? {
            let state = states.GetAt(index)?;
            let vtable = Interface::vtable(&state);
            let name = name_of(vtable.name, Interface::as_raw(&state))?;
            if name != "Opened" && name != "Closed" {
                continue;
            }
            // Emptied, not replaced: the combo box keeps the closing storyboard
            // it found and finishes closing when that one completes.
            let storyboard = unsafe {
                let mut raw = std::ptr::null_mut();
                (vtable.storyboard)(Interface::as_raw(&state), &mut raw).ok()?;
                if raw.is_null() {
                    continue;
                }
                IInspectable::from_raw(raw).cast::<IStoryboard>()?
            };
            let children = unsafe {
                let mut raw = std::ptr::null_mut();
                (Interface::vtable(&storyboard).children)(Interface::as_raw(&storyboard), &mut raw)
                    .ok()?;
                if raw.is_null() {
                    continue;
                }
                IInspectable::from_raw(raw).cast::<windows_collections::IVector<Timeline>>()?
            };
            children.Clear()?;
        }
        return Ok(true);
    }
    Ok(false)
}

/// The entrance of Fluent menus: the list slides down from the box.
fn menu_entrance(popup: &IPopup) -> windows_core::Result<()> {
    let transitions = load_xaml(
        r#"<TransitionCollection xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"><PopupThemeTransition FromHorizontalOffset="0" FromVerticalOffset="-24"/></TransitionCollection>"#,
    )?
    .cast::<windows_collections::IVector<Transition>>()?;
    unsafe {
        (Interface::vtable(popup).set_child_transitions)(
            Interface::as_raw(popup),
            Interface::as_raw(&transitions),
        )
        .ok()
    }
}

/// The box of a combo box whose entries are controls (`icons-`, `fonts-`)
/// shows nothing of its own: while the list is open it would be empty, as the
/// chosen entry moves into the list. The app shows the entry in an `overlay`
/// instead.
fn hide_own_text(element: &FrameworkElement) -> windows_core::Result<()> {
    element.cast::<IDropDown>()?;
    let revoker = element.cast::<IFrameworkElement>()?.Loaded(|sender, _| {
        let _ = (|| -> windows_core::Result<()> {
            let Some(sender) = sender.as_ref() else {
                return Ok(());
            };
            let tree = windows_core::factory::<Tree, ITreeStatics>()?;
            if let Some(text) = find_part(&tree, sender, "ContentPresenter")? {
                let text = text.cast::<IUIElement>()?;
                unsafe {
                    (Interface::vtable(&text).SetOpacity)(Interface::as_raw(&text), 0.0).ok()?;
                }
            }
            Ok(())
        })();
    })?;
    let _ = revoker.into_token();
    Ok(())
}

/// Space between a combo box and the list below it.
const LIST_GAP: f64 = 4.0;

/// Open the list of a combo box below the box, like a menu, instead of around
/// the chosen entry. The combo box places its list again at every layout pass,
/// so the list is moved back after each pass while it is open. Every combo box
/// gets this, with `menu_animation`.
fn open_below(element: &FrameworkElement) -> windows_core::Result<()> {
    type Handler = EventHandler<IInspectable>;
    fn boxed<F>(handler: F) -> Handler
    where
        F: Fn(windows_core::Ref<IInspectable>, windows_core::Ref<IInspectable>) + 'static,
    {
        let com = windows_core::imp::DelegateBox::<Handler, F>::new(
            &EventHandlerBox::<IInspectable, F>::VTABLE,
            handler,
        );
        unsafe { core::mem::transmute(windows_core::imp::box_new(com)) }
    }
    element.cast::<IDropDown>()?;
    // The handler belongs to the element, so it must not keep it alive.
    let weak = element.downgrade()?;
    // The list used to cover the box. Now that the box stays free, a press on
    // it would close the list and the release would open it again. While the
    // list is open the box therefore lets the pointer through: a press beside
    // the list, the box included, only closes it.
    let combo = element.cast::<IDropDown>()?;
    // Only the parts of the box: the list belongs to the same control.
    let pointer_through = |sender: windows_core::Ref<IInspectable>, through: bool| {
        let _ = (|| -> windows_core::Result<()> {
            let Some(sender) = sender.as_ref() else {
                return Ok(());
            };
            let tree = windows_core::factory::<Tree, ITreeStatics>()?;
            let child = |parent: &IInspectable, index: i32| -> windows_core::Result<Option<IInspectable>> {
                let parent = parent.cast::<super::bindings::IDependencyObject>()?;
                let mut raw = std::ptr::null_mut();
                unsafe {
                    (Interface::vtable(&tree).child)(
                        Interface::as_raw(&tree),
                        Interface::as_raw(&parent),
                        index,
                        &mut raw,
                    )
                    .ok()?;
                    Ok((!raw.is_null()).then(|| IInspectable::from_raw(raw)))
                }
            };
            let Some(root) = child(sender, 0)? else {
                return Ok(());
            };
            let parent = root.cast::<super::bindings::IDependencyObject>()?;
            let mut count = 0;
            unsafe {
                (Interface::vtable(&tree).count)(
                    Interface::as_raw(&tree),
                    Interface::as_raw(&parent),
                    &mut count,
                )
                .ok()?;
            }
            for index in 0..count {
                let Some(part) = child(&root, index)? else {
                    continue;
                };
                if part.cast::<IPopup>().is_ok() {
                    continue;
                }
                let part = part.cast::<IUIElement>()?;
                unsafe {
                    (Interface::vtable(&part).SetIsHitTestVisible)(Interface::as_raw(&part), !through)
                        .ok()?;
                }
            }
            Ok(())
        })();
    };
    let on_opened = boxed(move |sender, _| pointer_through(sender, true));
    let on_closed = boxed(move |sender, _| pointer_through(sender, false));
    unsafe {
        let mut token = 0;
        let vtable = Interface::vtable(&combo);
        (vtable.add_drop_down_closed)(Interface::as_raw(&combo), Interface::as_raw(&on_closed), &mut token)
            .ok()?;
        (vtable.add_drop_down_opened)(Interface::as_raw(&combo), Interface::as_raw(&on_opened), &mut token)
            .ok()?;
    }
    let popup = RefCell::new(None::<IPopup>);
    let presenter = RefCell::new(None::<IPresenter>);
    let animated = Cell::new(false);
    let handler = boxed(move |_, _| {
        let _ = (|| -> windows_core::Result<()> {
            let Some(element) = weak.upgrade() else {
                return Ok(());
            };
            // Each step on its own: one that fails must not keep the list
            // from moving below the box.
            if !animated.get() {
                animated.set(remove_split_animation(&element.cast()?).unwrap_or(true));
            }
            let combo = element.cast::<IDropDown>()?;
            let mut open = false;
            unsafe {
                (Interface::vtable(&combo).is_drop_down_open)(Interface::as_raw(&combo), &mut open)
                    .ok()?;
            }
            if !open {
                return Ok(());
            }
            let _ = (|| -> windows_core::Result<()> {
                if presenter.borrow().is_none() {
                    let tree = windows_core::factory::<Tree, ITreeStatics>()?;
                    let part = find_part(&tree, &element.cast()?, "ContentPresenter")?;
                    *presenter.borrow_mut() = part.map(|part| part.cast()).transpose()?;
                }
                if let Some(presenter) = presenter.borrow().as_ref() {
                    keep_choice_shown(&element.cast()?, presenter)?;
                }
                Ok(())
            })();
            if popup.borrow().is_none() {
                let tree = windows_core::factory::<Tree, ITreeStatics>()?;
                let part = find_part(&tree, &element.cast()?, "Popup")?;
                *popup.borrow_mut() = part.map(|part| part.cast()).transpose()?;
                // The list exists from its first opening on.
                if let Some(popup) = popup.borrow().as_ref() {
                    let _ = menu_entrance(popup);
                }
            }
            let Some(popup) = popup.borrow().clone() else {
                return Ok(());
            };
            let layout = element.cast::<ILayoutEvents>()?;
            let mut height = 0.0;
            let mut current = 0.0;
            unsafe {
                (Interface::vtable(&layout).actual_height)(Interface::as_raw(&layout), &mut height)
                    .ok()?;
                let vtable = Interface::vtable(&popup);
                (vtable.vertical_offset)(Interface::as_raw(&popup), &mut current).ok()?;
                let wanted = height + LIST_GAP;
                if (current - wanted).abs() > 0.5 {
                    (vtable.set_vertical_offset)(Interface::as_raw(&popup), wanted).ok()?;
                }
            }
            Ok(())
        })();
    });
    let events = element.cast::<ILayoutEvents>()?;
    let mut token = 0;
    unsafe {
        (Interface::vtable(&events).add_layout_updated)(
            Interface::as_raw(&events),
            Interface::as_raw(&handler),
            &mut token,
        )
        .ok()
    }
}

thread_local! {
    /// Handlers of the dialog on screen.
    static OUTSIDE: RefCell<Vec<windows_core::EventRevoker>> = const { RefCell::new(Vec::new()) };
}

/// Close an open dialog when the space around it is pressed. The dialog and the
/// shade behind it are separate popups, so both are watched.
fn watch_outside(dialog: &IDialog) -> windows_core::Result<()> {
    OUTSIDE.with_borrow_mut(Vec::clear);
    let tree = windows_core::factory::<Tree, ITreeStatics>()?;
    let root = dialog.cast::<IUIElement>()?.XamlRoot()?;
    let popups = unsafe {
        let mut raw = std::ptr::null_mut();
        (Interface::vtable(&tree).popups)(
            Interface::as_raw(&tree),
            Interface::as_raw(&root),
            &mut raw,
        )
        .ok()?;
        if raw.is_null() {
            return Ok(());
        }
        IInspectable::from_raw(raw).cast::<windows_collections::IVectorView<Popup>>()?
    };
    for index in 0..popups.Size()? {
        let popup = popups.GetAt(index)?;
        let mut raw = std::ptr::null_mut();
        let child = unsafe {
            (Interface::vtable(&popup).child)(Interface::as_raw(&popup), &mut raw).ok()?;
            if raw.is_null() {
                continue;
            }
            IInspectable::from_raw(raw).cast::<UIElement>()?
        };
        let dialog = dialog.downgrade()?;
        let revoker = child.PointerPressed(move |_, args| {
            if let Some(args) = args.as_ref()
                && let Some(dialog) = dialog.upgrade()
                && is_outside(&dialog, |panel| args.GetCurrentPoint(panel)?.Position())
                    .unwrap_or(false)
            {
                unsafe {
                    let _ = (Interface::vtable(&dialog).hide)(Interface::as_raw(&dialog));
                }
            }
        })?;
        OUTSIDE.with_borrow_mut(|revokers| revokers.push(revoker));
    }
    Ok(())
}

/// Whether a point, given relative to the visible panel of a dialog, is not on
/// that panel.
fn is_outside(
    dialog: &IDialog,
    point: impl FnOnce(&UIElement) -> windows_core::Result<super::bindings::Point>,
) -> windows_core::Result<bool> {
    let tree = windows_core::factory::<Tree, ITreeStatics>()?;
    let Some(panel) = find_part(&tree, &dialog.cast()?, "BackgroundElement")? else {
        return Ok(false);
    };
    let point = point(&panel)?;
    let element = panel.cast::<IFrameworkElement>()?;
    let (mut width, mut height) = (0.0, 0.0);
    unsafe {
        let vtable = Interface::vtable(&element);
        (vtable.ActualWidth)(Interface::as_raw(&element), &mut width).ok()?;
        (vtable.ActualHeight)(Interface::as_raw(&element), &mut height).ok()?;
    }
    Ok(!(0.0..=width).contains(&f64::from(point.x))
        || !(0.0..=height).contains(&f64::from(point.y)))
}

fn close_on_outside_press(element: &UIElement) -> windows_core::Result<()> {
    type Handler = TypedEventHandler<ContentDialog, DialogOpenedArgs>;
    fn boxed<F>(handler: F) -> Handler
    where
        F: Fn(windows_core::Ref<ContentDialog>, windows_core::Ref<DialogOpenedArgs>) + 'static,
    {
        let com = windows_core::imp::DelegateBox::<Handler, F>::new(
            &TypedEventHandlerBox::<ContentDialog, DialogOpenedArgs, F>::VTABLE,
            handler,
        );
        unsafe { core::mem::transmute(windows_core::imp::box_new(com)) }
    }
    let opened = boxed(|sender, _| {
        if let Some(sender) = sender.as_ref()
            && let Ok(dialog) = sender.cast::<IDialog>()
        {
            let _ = watch_outside(&dialog);
        }
    });
    let dialog = element.cast::<IDialog>()?;
    let mut token = 0;
    unsafe {
        (Interface::vtable(&dialog).add_opened)(
            Interface::as_raw(&dialog),
            Interface::as_raw(&opened),
            &mut token,
        )
        .ok()
    }
}

fn template_buttons_on_load(element: &UIElement) -> windows_core::Result<()> {
    let owner = element.cast::<FrameworkElement>()?;
    let revoker = owner.cast::<IFrameworkElement>()?.Loaded(|sender, _| {
        if let Some(sender) = sender.as_ref()
            && let Ok(tree) = windows_core::factory::<Tree, ITreeStatics>()
        {
            let _ = visit_buttons(&tree, sender);
        }
    })?;
    // The handler lives exactly as long as the element it is attached to.
    let _ = revoker.into_token();
    Ok(())
}

/// A click on empty space inside a ScrollViewer would give the focus to its
/// first focusable child, usually a text box. As a tab stop it can hold the
/// focus itself, so such a click leaves the text box. Text boxes and buttons
/// handle their own clicks, which therefore never arrive here.
fn take_focus_on_click(element: &UIElement) -> windows_core::Result<()> {
    unsafe {
        let element = element.cast::<IUIElement>()?;
        (Interface::vtable(&element).SetIsTabStop)(Interface::as_raw(&element), true).ok()?;
    }
    let revoker = element.PointerPressed(|sender, args| {
        if let Some(sender) = sender.as_ref()
            && let Ok(viewer) = sender.cast::<UIElement>()
            && let Some(args) = args.as_ref()
            // Other buttons open context menus, such as Paste in a text box.
            && args
                .GetCurrentPoint(&viewer)
                .and_then(|point| point.Properties())
                .and_then(|properties| properties.IsLeftButtonPressed())
                .unwrap_or(false)
        {
            let _ = viewer.Focus(FocusState::Pointer);
        }
    })?;
    let _ = revoker.into_token();
    Ok(())
}

fn tint_icon(element: &FrameworkElement, color: &str) -> windows_core::Result<()> {
    let Ok(value) = u32::from_str_radix(color, 16) else {
        return Ok(());
    };
    let icon = element.cast::<IIconElement>()?;
    let brush = SolidColorBrush::new()?;
    brush.SetColor(Color {
        a: 255,
        r: (value >> 16) as u8,
        g: (value >> 8) as u8,
        b: value as u8,
    })?;
    let brush = brush.cast::<Brush>()?;
    unsafe {
        (Interface::vtable(&icon).SetForeground)(
            Interface::as_raw(&icon),
            Interface::as_raw(&brush),
        )
        .ok()
    }
}

/// Some automation ids also select a layout detail without a public property:
/// `icon-field` leaves room for an icon at the start of a text box, and
/// `overlay` lets clicks pass through to the control below. `tint-RRGGBB`
/// colors an icon, `drag-` makes a button draggable with the text that follows,
/// `scroll-` names a scroll position that is kept, and `cover-` gives an image
/// the address of its picture, see `Cover`. `follow-` reports a pointer drag, see
/// `on_followed`. These four must not change during
/// the life of an element. `plain-` with an
/// optional theme removes the box of a text box. `fonts-INDEX` fills a combo box,
/// see `list_fonts`.
pub(super) fn apply_hint(element: &FrameworkElement, id: &str) {
    if let Some(color) = id.strip_prefix("tint-") {
        let _ = tint_icon(element, color);
        return;
    }
    if let Some(url) = id.strip_prefix("cover-") {
        let _ = load_cover(element, url);
        return;
    }
    if let Some(key) = id.strip_prefix("follow-") {
        let _ = follow_pointer(element, key);
        return;
    }
    if let Some(text) = id.strip_prefix("drag-") {
        if let Ok(element) = element.cast::<UIElement>() {
            let _ = drag_source(&element, text.to_owned());
        }
        return;
    }
    if let Some(list) = id.strip_prefix("icons-") {
        // Also an `icon-field`.
        let (name, index) = match list.strip_suffix("--1") {
            Some(name) => (name, -1),
            None => list
                .rsplit_once('-')
                .map_or((list, -1), |(name, index)| (name, index.parse().unwrap_or(-1))),
        };
        let _ = list_with_icons(element, name, index);
        apply_hint(element, "icon-field");
        return;
    }
    if let Some(index) = id.strip_prefix("fonts-") {
        let _ = list_fonts(element, index.parse().unwrap_or(-1));
        let _ = hide_own_text(element);
        return;
    }
    if let Some(theme) = id.strip_prefix("plain-") {
        let _ = plain_field(element, theme);
        return;
    }
    if let Some(key) = id.strip_prefix("scroll-") {
        let _ = keep_scroll_position(element, key);
        return;
    }
    match id {
        "icon-field" => {
            let _ = hide_own_text(element);
            if let Ok(control) = element.cast::<IControl>() {
                let padding = Thickness {
                    left: 36.0,
                    top: 5.0,
                    right: 6.0,
                    bottom: 6.0,
                };
                unsafe {
                    let _ = (Interface::vtable(&control).SetPadding)(
                        Interface::as_raw(&control),
                        padding,
                    );
                }
            }
        }
        "overlay" => {
            if let Ok(element) = element.cast::<IUIElement>() {
                unsafe {
                    let _ = (Interface::vtable(&element).SetIsHitTestVisible)(
                        Interface::as_raw(&element),
                        false,
                    );
                }
            }
        }
        _ => {}
    }
}

/// Cosmetic only: a failure leaves the default behavior in place.
pub(super) fn prepare(kind: MountedKind, element: &UIElement) {
    let _ = apply_font(element);
    if kind == MountedKind::ContentDialog {
        let _ = close_on_outside_press(element);
    }
    if kind == MountedKind::NavigationView {
        let _ = watch_back_button(element);
    }
    match kind {
        MountedKind::Button
        | MountedKind::HyperlinkButton
        | MountedKind::RepeatButton
        | MountedKind::ToggleButton
        | MountedKind::ToggleSwitch
        | MountedKind::CheckBox
        | MountedKind::RadioButton
        | MountedKind::ComboBox
        | MountedKind::NavigationViewItem
        | MountedKind::SelectorBarItem => set_hand(element),
        _ => {}
    }
    if kind == MountedKind::ComboBox
        && let Ok(element) = element.cast::<FrameworkElement>()
    {
        let _ = open_below(&element);
    }
    match kind {
        MountedKind::NavigationView
        | MountedKind::ContentDialog
        | MountedKind::TextBox
        | MountedKind::PasswordBox => {
            let _ = template_buttons_on_load(element);
        }
        MountedKind::ScrollViewer => {
            let _ = take_focus_on_click(element);
        }
        _ => {}
    }
}

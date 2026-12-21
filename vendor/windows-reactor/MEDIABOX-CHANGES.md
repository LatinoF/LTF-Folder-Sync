# Changes to windows-reactor 0.100.0

This is the published crate (MIT OR Apache-2.0) with one addition for LTF Boxarr.

- `src/native/winui/interaction.rs` (new): hand cursor on clickable controls, including the buttons inside WinUI templates, and scroll viewers that can take the focus, so a click on empty space leaves a text box. A click outside of a dialog closes it.
- `src/native/winui/mod.rs`: declares the module and calls it when a control is created.
- `src/native/winui/grid.rs`: the automation ids `icon-field`, `overlay`, `tint-RRGGBB`, `drag-TEXT`, `scroll-KEY`, `cover-URL`, `follow-KEY`, `fonts-INDEX`, and `plain-THEME` also select a detail without a public property, see `apply_hint`.
- `src/native/winui/bindings.rs`: the `SetIsTabStop`, `SetIsHitTestVisible`, `SetPadding`, icon `SetForeground`, `DragStarting`, `StartDragAsync`, `PointerDeviceType`, `IsXButton1Pressed`, `SetFontFamily`, `SetRequestedTheme`, `SetTextAlignment`, `SetDecodePixelWidth`, `SetDecodePixelType`, `EffectiveViewportChanged`, `IsHostVisible`, and `Name` entries are callable, and the two generic event handler boxes are visible to `interaction.rs`.
- `src/element.rs` and `src/native/winui/mod.rs`: keyboard accelerators accept the A key.
- `src/lib.rs` and `src/native/winui/mod.rs`: export `set_font`, `set_font_previews`, `start_minimized`, `on_followed`, `on_mouse_back`, `on_scroll_end`, and `on_scrolled` from `interaction.rs`.

To update, copy the new crate version here and repeat these changes.
- `src/native/winui/interaction.rs`: a combo box with the automation id `icon-field` opens its list below the box instead of around the chosen entry, and hides its own text, which the app draws in an `overlay`; see `open_below`.
- `src/native/winui/interaction.rs`: the automation id `icons-NAME-INDEX` fills a combo box with entries that each have an icon, set with `set_icon_list`, and works as `icon-field`. While its list is open, the parts of the box let the pointer through, so a press on the box only closes the list; see `open_below`.
- `src/native/winui/interaction.rs`: every combo box opens its list below the box with the entrance of Fluent menus instead of its split animation, whose storyboards are emptied rather than replaced, and keeps showing its chosen entry while the list is open (`open_below`, `remove_split_animation`, `menu_entrance`, `keep_choice_shown`). Combo boxes filled by `fonts-` or `icons-` hide their own text for an `overlay` of the app (`hide_own_text`).
- `src/native/winui/interaction.rs`: `set_window_placement` opens the window where it was last, maximized or not, before it is shown. Decoded covers are kept for pages opened again (`BITMAPS`, the last 200) and given up while the window is hidden.
- `src/native/winui/content_dialog.rs` and `src/native/winui/mod.rs`: a dialog has the theme of the window, not the one of Windows (`apply_theme`).

use crate::{pane::Pane, pane_input::PaneInput, shell::Input};
use gpui_kit::*;
use gsp_terminal::KeyPress;
use std::ops::Range;

pub(crate) fn command(mods: Modifiers) -> bool {
    command_for(mods, cfg!(target_os = "macos"))
}

pub(crate) fn shortcut_modifiers(key: &Keystroke, macos: bool) -> bool {
    // macOS reserves Command+Tab for switching apps.
    let use_command = macos && !key.key.eq_ignore_ascii_case("tab");
    command_for(key.modifiers, use_command) && !key.modifiers.alt
}

fn command_for(mods: Modifiers, use_command: bool) -> bool {
    if use_command {
        mods.platform && !mods.control
    } else {
        mods.control && !mods.platform
    }
}

fn native_text(key: &Keystroke, mac_layout: Option<&str>) -> bool {
    if key.modifiers.control {
        return false;
    }
    if key.modifiers.alt {
        // US layouts conventionally use Option as Alt (e.g. Alt+B, not ∫).
        // Other layouts need native Option translations, including dead keys.
        return !matches!(
            mac_layout,
            None | Some(
                "com.apple.keylayout.US"
                    | "com.apple.keylayout.USInternational"
                    | "com.apple.keylayout.ABC"
            )
        ) && key.key_char.as_deref().is_some_and(|text| {
            text != key.key && !text.is_empty() && !text.contains(char::is_control)
        });
    }
    key.key_char.is_some() || key.key == "space" || key.key.chars().count() == 1
}

pub fn init(cx: &mut App) {
    cx.bind_keys(bindings(cfg!(target_os = "macos")));
}

fn bindings(macos: bool) -> Vec<KeyBinding> {
    let block = |key| KeyBinding::new(key, NoAction {}, Some("Terminal"));
    let mut bindings = Vec::from(["tab", "shift-tab", "ctrl-c", "ctrl-v"].map(block));
    if macos {
        bindings.extend(crate::mac_menu::bindings());
    } else {
        bindings.extend(["cmd-c", "cmd-v"].map(block));
    }
    bindings
}

fn clipboard(cx: &App) -> Option<ClipboardItem> {
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if std::env::var_os("GSP_SMOKE").is_some() {
        return cx
            .try_global::<crate::smoke::Clipboard>()
            .map(|item| item.0.clone());
    }
    cx.read_from_clipboard()
}

#[derive(Default)]
pub struct Composition {
    text: String,
    selection: Range<usize>,
}

impl Pane {
    pub fn blur_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composition.text.is_empty() {
            return;
        }
        self.unmark_text(window, cx);
        // GPUI leaves the OS composition alive when focus moves to another text field.
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            use windows_sys::Win32::UI::Input::{Ime::*, KeyboardAndMouse::GetFocus};
            let Ok(handle) = window.window_handle() else {
                return;
            };
            let RawWindowHandle::Win32(raw) = handle.as_raw() else {
                return;
            };
            let hwnd = raw.hwnd.get() as _;
            // SAFETY: on the window thread, cancel only this focused HWND's context.
            unsafe {
                if GetFocus() == hwnd {
                    let context = ImmGetContext(hwnd);
                    if !context.is_null() {
                        ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
                        ImmReleaseContext(hwnd, context);
                    }
                }
            }
        }
    }

    pub fn edit_actions(el: Div, cx: &mut Context<Self>) -> Div {
        use base::input::{Copy, Paste, SelectAll};

        // Terminal output is read-only: leave Cut to editable fields.
        el.on_action(cx.listener(|this, _: &Copy, _, _| this.copy_or_interrupt()))
            .on_action(cx.listener(|this, _: &SelectAll, _, _| this.select_all()))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.live && this.composition.text.is_empty() {
                    this.paste_clipboard(window, cx);
                }
            }))
    }

    fn paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = clipboard(cx) {
            self.paste(item, window, cx);
        }
    }

    pub fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window)
            || event.prefer_character_input
            || !self.composition.text.is_empty()
        {
            return;
        }
        if self.reading_key(event, cx) {
            cx.stop_propagation();
            return;
        }
        if !self.live {
            return;
        }
        let key = &event.keystroke;
        let name = key.key.as_str();
        let mods = key.modifiers;
        if shortcut_modifiers(key, cfg!(target_os = "macos")) {
            match name {
                "v" if !mods.shift => {
                    self.paste_clipboard(window, cx);
                    cx.stop_propagation();
                    return;
                }
                "tab" | "+" | "-" | "=" => return,
                "n" | "p" | "f" | "b" if mods.shift => return,
                _ => (),
            }
        }
        // Printable text has one owner: native text input, including dead keys and AltGr.
        let layout = cfg!(target_os = "macos").then(|| cx.keyboard_layout().id());
        if mods.platform || native_text(key, layout) {
            return;
        }
        // Track edits without retaining terminal input. Empty returns and
        // selection keys should not move a session in the activity list.
        let submit = name == "enter" && mods == Modifiers::default();
        let submitted = submit && std::mem::take(&mut self.pending_chars) > 0;
        match name {
            "escape" => self.pending_chars = 0,
            "c" | "u" if mods.control => self.pending_chars = 0,
            "backspace" | "delete" => self.pending_chars = self.pending_chars.saturating_sub(1),
            _ => {}
        }
        let sent = self.tx.send(Input::Key(KeyPress {
            key: name.into(),
            shift: mods.shift,
            control: mods.control,
            alt: mods.alt,
        }));
        if submitted && sent.is_ok() {
            cx.emit(crate::pane::Submitted);
        }
        cx.stop_propagation();
    }

    fn input_offset(&self) -> Point<Pixels> {
        let (x, y) = self.frame.input_position.unwrap_or_default();
        point(
            px(x as f32 * self.metrics.width),
            px(y as f32 * self.metrics.height),
        )
    }

    pub fn input_layer(&self, cx: &Context<Self>) -> impl IntoElement {
        let pane = cx.entity();
        let focus = self.focus.clone();
        let offset = self.input_offset();
        let mut layer = div().absolute().size_full().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    window.handle_input(&focus, PaneInput::new(bounds, pane, cx), cx);
                },
            )
            .size_full(),
        );
        if !self.composition.text.is_empty() {
            layer = layer.child(
                div()
                    .absolute()
                    .left(offset.x)
                    .top(offset.y)
                    .bg(rgb(self.frame.background))
                    .underline()
                    .line_height(px(self.metrics.height))
                    .font_family(self.family.clone())
                    .text_color(component::Theme::global(cx).foreground)
                    .text_size(px(self.metrics.font))
                    .child(self.composition.text.clone()),
            );
        }
        layer
    }
}

impl EntityInputHandler for Pane {
    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        if self.reading.query.is_some() {
            if let Some(text) = item.text() {
                self.find_text(&text, cx);
            }
            return;
        }
        // Spreadsheets can include a bitmap alongside the copied cells.
        if let Some(text) = item.text().filter(|text| !text.is_empty()) {
            self.pending_chars += text.trim().chars().count();
            let _ = self.tx.send(Input::Paste(text));
        } else if self.running_agent
            && item
                .entries()
                .iter()
                .any(|e| matches!(e, ClipboardEntry::Image(_)))
        {
            self.pending_chars += 1;
            let _ = self.tx.send(Input::Bytes(vec![0x16]));
        }
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unmark_text(window, cx);
        if self.focus.is_focused(window) && !text.is_empty() && !self.find_text(text, cx) {
            self.pending_chars += text.trim().chars().count();
            let _ = self.tx.send(Input::Bytes(text.as_bytes().to_vec()));
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window) {
            return;
        }
        let end = text.encode_utf16().count();
        self.composition = Composition {
            text: text.into(),
            selection: selection.unwrap_or(end..end),
        };
        cx.notify();
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if range.start <= range.end && range.end <= self.composition.text.encode_utf16().count() {
            self.composition.selection = range;
        }
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.composition.selection.clone(),
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.composition.text.is_empty()).then(|| 0..self.composition.text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if !self.composition.text.is_empty() {
            self.composition = Composition::default();
            cx.notify();
        }
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text: Vec<_> = self.composition.text.encode_utf16().collect();
        String::from_utf16(text.get(range)?).ok()
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(
            bounds.origin + self.input_offset(),
            size(px(self.metrics.width), px(self.metrics.height)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Keystroke, Modifiers, native_text, shortcut_modifiers};

    #[test]
    fn mac_window_shortcuts_work_with_terminal_focus() {
        let keymap = gpui_kit::Keymap::new(super::bindings(true));
        let terminal = gpui_kit::KeyContext::parse("Terminal").unwrap();
        let menus = crate::mac_menu::menus();
        for (key, title) in [
            ("cmd-w", "Close Window"),
            ("cmd-q", "Quit Graspace"),
            ("cmd-m", "Minimize"),
            ("cmd-h", "Hide Graspace"),
            ("cmd-c", "Copy"),
            ("cmd-v", "Paste"),
            ("cmd-a", "Select All"),
        ] {
            let (matches, _) = keymap.bindings_for_input(
                &[Keystroke::parse(key).unwrap()],
                std::slice::from_ref(&terminal),
            );
            let binding = matches
                .first()
                .unwrap_or_else(|| panic!("{key} is unbound"));
            assert!(
                menus.iter().flat_map(|menu| &menu.items).any(|item| {
                    matches!(item, gpui_kit::MenuItem::Action { name, action, .. }
                    if name.as_ref() == title && action.partial_eq(binding.action()))
                }),
                "{key} should invoke {title}"
            );
        }
    }

    #[test]
    fn session_switching_uses_control_even_on_macos() {
        let shortcut = |keys, macos| shortcut_modifiers(&Keystroke::parse(keys).unwrap(), macos);
        for macos in [true, false] {
            assert!(shortcut("ctrl-tab", macos));
            assert!(shortcut("ctrl-shift-tab", macos));
            for keys in [
                "tab",
                "shift-tab",
                "cmd-tab",
                "cmd-shift-tab",
                "ctrl-alt-tab",
                "ctrl-cmd-tab",
            ] {
                assert!(!shortcut(keys, macos), "{keys}");
            }
            assert_eq!(shortcut("cmd-shift-n", macos), macos);
            assert_eq!(shortcut("ctrl-shift-n", macos), !macos);
        }
    }

    #[test]
    fn option_types_layout_characters_without_losing_alt_shortcuts() {
        let mut key = Keystroke {
            modifiers: Modifiers::alt(),
            ..Default::default()
        };
        // GPUI folds Shift+7 into "/" on German keyboards.
        for (name, text) in [
            ("l", "@"),
            ("5", "["),
            ("8", "{"),
            ("7", "|"),
            ("/", "\\"),
            ("e", "€"),
        ] {
            key.key = name.into();
            key.key_char = Some(text.into());
            assert!(native_text(&key, Some("com.apple.keylayout.German")));
            assert!(!native_text(&key, None));
        }
        key.key = "b".into();
        key.key_char = Some("∫".into());
        assert!(!native_text(&key, Some("com.apple.keylayout.US")));
        assert!(!native_text(&key, Some("com.apple.keylayout.ABC")));
        key.key = "left".into();
        key.key_char = None;
        assert!(!native_text(&key, Some("com.apple.keylayout.German")));
    }
}

use crate::{pane::Pane, shell::Input};
use gpui_kit::*;
use gsp_terminal::KeyPress;
use std::ops::Range;

pub(crate) fn command(mods: Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        mods.platform && !mods.control
    } else {
        mods.control && !mods.platform
    }
}

pub fn init(cx: &mut App) {
    cx.bind_keys(
        ["tab", "shift-tab", "ctrl-c", "ctrl-v", "cmd-c", "cmd-v"]
            .map(|key| KeyBinding::new(key, NoAction {}, Some("Terminal"))),
    );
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
        if command(mods) && !mods.alt {
            match name {
                "v" if !mods.shift => {
                    if let Some(item) = clipboard(cx) {
                        self.paste(item, window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                "tab" | "+" | "-" | "=" => return,
                "n" | "p" | "f" | "b" if mods.shift => return,
                _ => (),
            }
        }
        // Printable text has one owner: native text input, including dead keys and AltGr.
        if mods.platform
            || (!mods.control
                && !mods.alt
                && (key.key_char.is_some() || name == "space" || name.chars().count() == 1))
        {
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
                    window.handle_input(&focus, ElementInputHandler::new(bounds, pane), cx);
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
                    .text_color(rgb(if self.frame.background == 0xffffff {
                        0x1b1c1f
                    } else {
                        0xededef
                    }))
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
        // pi reads the image itself, even when the clipboard also advertises text.
        if item
            .entries()
            .iter()
            .any(|e| matches!(e, ClipboardEntry::Image(_)))
        {
            self.pending_chars += 1;
            let _ = self.tx.send(Input::Bytes(vec![0x16]));
        } else if let Some(text) = item.text() {
            self.pending_chars += text.trim().chars().count();
            let _ = self.tx.send(Input::Paste(text));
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

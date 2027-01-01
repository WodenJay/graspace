use crate::{
    keys::{self, Act, Pasted},
    pane::Pane,
    pane_input::PaneInput,
    shell::Input,
};
use gpui_kit::*;
use std::ops::Range;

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
                this.paste_clipboard(window, cx);
            }))
    }

    fn paste_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = clipboard(cx) {
            self.paste(item, window, cx);
        }
    }

    fn state(&self) -> keys::State {
        keys::State {
            live: self.live,
            finding: self.reading.query.is_some(),
            composing: !self.composition.text.is_empty(),
            running_agent: self.running_agent.is_some(),
        }
    }

    pub fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            return;
        }
        let layout = keys::layout(cx);
        match keys::key(event, self.state(), keys::Platform::current(&layout)) {
            Act::Pass => return,
            Act::Ignore => (),
            Act::Copy => self.copy_or_interrupt(),
            Act::Paste => self.paste_clipboard(window, cx),
            Act::Zoom(delta) => self.zoom(delta, cx),
            Act::OpenFind => self.set_query(Some(String::new()), cx),
            Act::CloseFind => self.set_query(None, cx),
            Act::EraseFind => {
                let mut query = self.reading.query.clone();
                query.as_mut().map(String::pop);
                self.set_query(query, cx);
            }
            Act::StepFind { back } => self.find(back, cx),
            Act::Send(key) => {
                let submitted = self.draft.key(&key);
                if self.tx.send(Input::Key(key)).is_ok() && submitted {
                    cx.emit(crate::pane::Submitted);
                }
            }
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
        match keys::paste(&item, self.state()) {
            Pasted::Find(text) => {
                self.find_text(&text, cx);
            }
            Pasted::Text(text) => {
                self.draft.text(&text);
                let _ = self.tx.send(Input::Paste(text));
            }
            Pasted::Image => {
                if let Some(keys) = self
                    .running_agent
                    .and_then(|kind| gsp_agents::adapter(kind).ok())
                    .and_then(|a| a.paste_image())
                {
                    self.draft.image();
                    let _ = self.tx.send(Input::Bytes(keys.to_vec()));
                }
            }
            Pasted::Nothing => (),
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
            self.draft.text(text);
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
    use super::Keystroke;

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
}

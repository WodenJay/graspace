use crate::{attachment::Input, keys::command, pane::Pane};
use gpui_kit::{
    App, Context, Div, InteractiveElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, SharedString, Styled, div, point, px,
};
use gsp_terminal::{MouseAction as Action, MouseButton as Button, MouseMods};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, PartialEq)]
pub struct Metrics {
    pub width: f32,
    pub height: f32,
    pub font: f32,
}
impl Metrics {
    pub fn new(family: &SharedString, font: f32, cx: &App) -> Self {
        let system = cx.text_system();
        let id = system.resolve_font(&gpui_kit::font(family.clone()));
        let width = system
            .ch_advance(id, px(font))
            .unwrap_or_else(|_| system.layout_width(id, px(font), '0'));
        Self {
            width: f32::from(width).round().max(1.),
            height: (font * 1.6).round(),
            font,
        }
    }
}

#[derive(Default)]
pub struct Reading {
    pub origin: Rc<Cell<Point<Pixels>>>,
    pub query: Option<String>,
    pub matches: Option<(usize, usize)>,
    wheel: Point<f32>,
    local: bool,
    captured: Option<MouseButton>,
    drag: Option<(u16, u16)>,
    pub hover: Option<(u16, u16)>,
    pub linked: bool,
    pub lookup: Option<gpui_kit::Task<()>>,
}
impl Pane {
    pub fn select_all(&mut self) {
        self.reading.drag = None;
        self.terminal.send(Input::SelectAll);
    }

    pub fn copy_or_interrupt(&self) {
        self.terminal.send(Input::CopyOrInterrupt);
    }

    pub fn find_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let Some(query) = &mut self.reading.query else {
            return false;
        };
        query.push_str(text);
        self.find(false, cx);
        true
    }

    pub fn set_query(&mut self, query: Option<String>, cx: &mut Context<Self>) {
        self.reading.query = query;
        self.find(false, cx);
    }

    /// Shows the next match, or the previous one. Without a query, clears them.
    pub fn find(&mut self, back: bool, cx: &mut Context<Self>) {
        let query = self.reading.query.clone().unwrap_or_default();
        self.reading.drag = None;
        self.terminal.send(Input::Find { query, back });
        cx.notify();
    }

    pub fn zoom(&mut self, delta: f32, cx: &mut Context<Self>) {
        let size = (self.metrics.font + delta).clamp(8., 32.);
        self.metrics = Metrics::new(&self.family, size, cx);
        cx.notify();
    }

    fn relative(&self, pos: Point<Pixels>) -> (f32, f32) {
        let pos = pos - self.reading.origin.get();
        (f32::from(pos.x).max(0.), f32::from(pos.y).max(0.))
    }
    fn cell_at(&self, pos: Point<Pixels>) -> (u16, u16) {
        let (x, y) = self.relative(pos);
        (
            (x / self.metrics.width) as u16,
            (y / self.metrics.height) as u16,
        )
    }
    pub(super) fn hover_link(&mut self, hover: Option<(u16, u16)>, cx: &mut Context<Self>) {
        if self.reading.hover == hover {
            return;
        }
        self.reading.hover = hover;
        self.reading.linked = false;
        self.reading.lookup = None;
        if let Some((x, y)) = hover {
            self.terminal.send(Input::Link(x, y, false));
        }
        cx.notify();
    }

    fn report(&self, action: Action, button: Option<Button>, pos: Point<Pixels>, m: Modifiers) {
        let (x, y) = self.relative(pos);
        let mut mods = MouseMods::empty();
        mods.set(MouseMods::CTRL, m.control);
        mods.set(MouseMods::ALT, m.alt);
        mods.set(MouseMods::SUPER, m.platform);
        self.terminal.send(Input::Mouse(action, button, mods, x, y));
    }
    fn release(&mut self, event: &MouseUpEvent) {
        if event.button == MouseButton::Left
            && self.reading.drag.take().is_some()
            && self.copy_on_select
        {
            self.terminal.send(Input::CopySelection);
        }
        if self.reading.captured == Some(event.button) {
            self.reading.captured = None;
            self.report(
                Action::Release,
                button(event.button),
                event.position,
                event.modifiers,
            );
        }
        self.reading.local = self.reading.drag.is_some();
    }
    pub fn surface(&self, cx: &mut Context<Self>) -> Div {
        let mut div = div()
            .flex_1()
            .w_full()
            .flex()
            .overflow_hidden()
            .on_any_mouse_down(cx.listener(|pane, e: &MouseDownEvent, _, _| {
                let (x, y) = pane.cell_at(e.position);
                if e.button == MouseButton::Left {
                    pane.reading.drag = None;
                }
                let link = command(e.modifiers) && e.button == MouseButton::Left;
                pane.reading.local = link || e.modifiers.shift || !pane.frame.mouse_tracking;
                if link {
                    pane.terminal.send(Input::Link(x, y, true));
                } else if !pane.reading.local {
                    pane.reading.captured = Some(e.button);
                    pane.report(Action::Press, button(e.button), e.position, e.modifiers);
                } else if e.button == MouseButton::Left {
                    pane.reading.drag = Some((x, y));
                    pane.terminal.send(Input::Press(x, y, e.click_count));
                }
            }))
            .on_modifiers_changed(cx.listener(
                |pane, e: &gpui_kit::ModifiersChangedEvent, w, cx| {
                    let hover = command(e.modifiers).then(|| pane.cell_at(w.mouse_position()));
                    pane.hover_link(hover, cx);
                },
            ))
            .on_mouse_move(cx.listener(|pane, e: &MouseMoveEvent, _, cx| {
                let hover =
                    (command(e.modifiers) && !e.dragging()).then(|| pane.cell_at(e.position));
                pane.hover_link(hover, cx);
                if let Some(last) = pane.reading.drag
                    && e.dragging()
                {
                    let cell = pane.cell_at(e.position);
                    if cell != last {
                        pane.terminal.send(Input::Drag(cell.0, cell.1));
                        pane.reading.drag = Some(cell);
                    }
                } else if pane.frame.mouse_tracking && !pane.reading.local && !e.modifiers.shift {
                    pane.report(
                        Action::Motion,
                        e.pressed_button.and_then(button),
                        e.position,
                        e.modifiers,
                    );
                }
            }))
            .on_scroll(cx.listener(|pane, e: &ScrollEvent, _, _| {
                pane.reading.wheel += match e.delta {
                    ScrollDelta::Pixels(p) => point(
                        f32::from(p.x) / pane.metrics.width,
                        f32::from(p.y) / pane.metrics.height,
                    ),
                    ScrollDelta::Lines(p) => p,
                };
                let dx = pane.reading.wheel.x.trunc() as isize;
                let dy = pane.reading.wheel.y.trunc() as isize;
                pane.reading.wheel -= point(dx as f32, dy as f32);
                if pane.frame.mouse_tracking && !e.modifiers.shift {
                    for (n, positive, negative) in [
                        (dy, Button::Four, Button::Five),
                        (dx, Button::Six, Button::Seven),
                    ] {
                        let button = if n > 0 { positive } else { negative };
                        for _ in 0..n.unsigned_abs() {
                            pane.report(Action::Press, Some(button), e.position, e.modifiers);
                        }
                    }
                } else if dy != 0 {
                    pane.terminal.send(Input::Scroll(-dy));
                }
            }));
        for b in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
            div = div
                .on_mouse_up(b, cx.listener(|pane, e, _, _| pane.release(e)))
                .on_mouse_up_out(
                    b,
                    cx.listener(|pane, e, _, _| {
                        if pane.reading.captured.is_some() || pane.reading.local {
                            pane.release(e)
                        }
                    }),
                );
        }
        if self.reading.linked {
            div.cursor_pointer()
        } else {
            div
        }
    }
}

fn button(button: MouseButton) -> Option<Button> {
    match button {
        MouseButton::Left => Some(Button::Left),
        MouseButton::Middle => Some(Button::Middle),
        MouseButton::Right => Some(Button::Right),
        _ => None,
    }
}

use crate::{input::command, pane::Pane, shell::Input};
use gpui_kit::{
    App, Context, Div, InteractiveElement, KeyDownEvent, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent, SharedString, Styled,
    div, point, px,
};
use gsp_terminal::{MouseAction as Action, MouseButton as Button, MouseMods, Screen, ScrollTarget};
use std::{cell::Cell, rc::Rc, sync::mpsc::Sender};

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

pub enum Request {
    CopyOrInterrupt,
    SelectAll,
    Find(String, bool),
    Link(u16, u16),
    Press(u16, u16, usize),
    Drag(u16, u16),
    Scroll(isize),
    ScrollTo(ScrollTarget),
    Mouse(Action, Option<Button>, MouseMods, f32, f32),
}
pub enum Response {
    Copy(String),
    Open(String),
    Matches(Option<(usize, usize)>),
}
impl Request {
    pub fn handle(
        self,
        screen: &mut Screen,
        tx: &Sender<Response>,
    ) -> Result<Option<Vec<u8>>, Box<dyn std::error::Error + Send + Sync>> {
        match self {
            Self::SelectAll => screen.select_all()?,
            Self::CopyOrInterrupt => match screen.copy()? {
                Some(text) => {
                    let _ = tx.send(Response::Copy(text));
                    if !cfg!(target_os = "macos") {
                        screen.clear_selection()?;
                    }
                }
                None if cfg!(target_os = "macos") => {}
                None => {
                    screen.follow_input()?;
                    return Ok(Some(screen.key(gsp_terminal::KeyPress {
                        key: "c".into(),
                        control: true,
                        ..Default::default()
                    })?));
                }
            },
            Self::Find(query, reverse) => {
                let _ = tx.send(Response::Matches(screen.find(&query, reverse)?));
            }
            Self::Link(x, y) => {
                if let Some(url) = screen.link(x, y)? {
                    let _ = tx.send(Response::Open(url));
                }
            }
            Self::Press(x, y, n) => screen.press(x, y, n)?,
            Self::Drag(x, y) => screen.drag(x, y)?,
            Self::Scroll(n) => return screen.wheel(n),
            Self::ScrollTo(row) => screen.scroll_to(row)?,
            Self::Mouse(action, button, mods, x, y) => {
                return screen.mouse(action, button, mods, x, y);
            }
        }
        Ok(None)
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
}
impl Pane {
    fn request(&self, request: Request) {
        let _ = self.tx.send(Input::Read(request));
    }

    pub fn select_all(&self) {
        self.request(Request::SelectAll);
    }

    pub fn copy_or_interrupt(&self) {
        self.request(Request::CopyOrInterrupt);
    }

    pub fn find_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let Some(query) = &mut self.reading.query else {
            return false;
        };
        query.push_str(text);
        let query = query.clone();
        self.request(Request::Find(query, false));
        cx.notify();
        true
    }

    pub fn reading_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &event.keystroke;
        let key = k.key.as_str();
        let m = k.modifiers;
        if command(m) && !m.alt {
            match key {
                "c" if !m.shift => {
                    self.copy_or_interrupt();
                    return true;
                }
                "f" | "F" if m.shift => {
                    self.reading.query = Some(String::new());
                    self.request(Request::Find(String::new(), false));
                    cx.notify();
                    return true;
                }
                "=" | "+" | "-" => {
                    let delta = if key == "-" { -1. } else { 1. };
                    self.metrics =
                        Metrics::new(&self.family, (self.metrics.font + delta).clamp(8., 32.), cx);
                    cx.notify();
                    return true;
                }
                _ => (),
            }
        }
        let Some(query) = &mut self.reading.query else {
            return false;
        };
        match key {
            "escape" => self.reading.query = None,
            "enter" => (),
            "backspace" => {
                query.pop();
            }
            "v" if command(m) => return false,
            _ if !m.control
                && !m.platform
                && (k.key_char.is_some() || key == "space" || key.chars().count() == 1) =>
            {
                return false;
            }
            _ => return true,
        }
        self.request(Request::Find(
            self.reading.query.clone().unwrap_or_default(),
            key == "enter" && m.shift,
        ));
        cx.notify();
        true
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
    fn report(&self, action: Action, button: Option<Button>, pos: Point<Pixels>, m: Modifiers) {
        let (x, y) = self.relative(pos);
        let mut mods = MouseMods::empty();
        mods.set(MouseMods::CTRL, m.control);
        mods.set(MouseMods::ALT, m.alt);
        mods.set(MouseMods::SUPER, m.platform);
        self.request(Request::Mouse(action, button, mods, x, y));
    }
    fn release(&mut self, event: &MouseUpEvent) {
        self.reading.drag = None;
        if self.reading.captured == Some(event.button) {
            self.reading.captured = None;
            self.report(
                Action::Release,
                button(event.button),
                event.position,
                event.modifiers,
            );
        }
        self.reading.local = false;
    }
    pub fn surface(&self, cx: &mut Context<Self>) -> Div {
        let mut div = div()
            .flex_1()
            .w_full()
            .flex()
            .overflow_hidden()
            .on_any_mouse_down(cx.listener(|pane, e: &MouseDownEvent, _, _| {
                let (x, y) = pane.cell_at(e.position);
                let link = command(e.modifiers) && e.button == MouseButton::Left;
                pane.reading.local = link || e.modifiers.shift || !pane.frame.mouse_tracking;
                if link {
                    pane.request(Request::Link(x, y));
                } else if !pane.reading.local {
                    pane.reading.captured = Some(e.button);
                    pane.report(Action::Press, button(e.button), e.position, e.modifiers);
                } else if e.button == MouseButton::Left {
                    pane.reading.drag = Some((x, y));
                    pane.request(Request::Press(x, y, e.click_count));
                }
            }))
            .on_mouse_move(cx.listener(|pane, e: &MouseMoveEvent, _, _| {
                if let Some(last) = pane.reading.drag
                    && e.dragging()
                {
                    let cell = pane.cell_at(e.position);
                    if cell != last {
                        pane.request(Request::Drag(cell.0, cell.1));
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
                    pane.request(Request::Scroll(-dy));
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
        div
    }
}

#[test]
fn alternate_scroll_sends_arrow_keys() {
    let mut screen = Screen::new(20, 2).unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    let scroll = |screen: &mut Screen, lines| Request::Scroll(lines).handle(screen, &tx).unwrap();
    assert_eq!(scroll(&mut screen, -1), None);
    screen.write(b"a\r\nb\r\nc");
    assert_eq!(screen.frame().unwrap().unwrap().scrollbar.max, 1);
    screen.write(b"\x1b[?1049h");
    assert_eq!(screen.frame().unwrap().unwrap().scrollbar.max, 0);
    assert_eq!(
        Request::ScrollTo(ScrollTarget::Row(0))
            .handle(&mut screen, &tx)
            .unwrap(),
        None
    );
    assert_eq!(scroll(&mut screen, -2), Some(b"\x1b[A\x1b[A".to_vec()));
    screen.write(b"\x1b[?1h");
    assert_eq!(scroll(&mut screen, 1), Some(b"\x1bOB".to_vec()));
    screen.write(b"\x1b[?1007l");
    assert_eq!(scroll(&mut screen, 1), None);
    screen.write(b"\x1b[?1007h\x1b[?1000h");
    assert_eq!(scroll(&mut screen, 1), None);
    screen.write(b"\x1b[?1000l");
    assert_eq!(scroll(&mut screen, -1), Some(b"\x1bOA".to_vec()));
}

#[test]
fn select_all_includes_scrollback_without_sending_input() {
    let mut screen = Screen::new(20, 2).unwrap();
    screen.write(b"first\r\nsecond\r\nthird");
    let (tx, _) = std::sync::mpsc::channel();
    assert_eq!(Request::SelectAll.handle(&mut screen, &tx).unwrap(), None);
    assert_eq!(
        screen.copy().unwrap().as_deref(),
        Some("first\nsecond\nthird")
    );
}

#[test]
fn copy_takes_precedence_over_interrupt() {
    let mut screen = Screen::new(20, 2).unwrap();
    screen.write(b"selected");
    let (tx, rx) = std::sync::mpsc::channel();
    screen.press(1, 0, 2).unwrap();
    assert!(
        Request::CopyOrInterrupt
            .handle(&mut screen, &tx)
            .unwrap()
            .is_none()
    );
    assert!(matches!(rx.try_recv(), Ok(Response::Copy(s)) if s == "selected"));
    if cfg!(target_os = "macos") {
        assert_eq!(screen.copy().unwrap().as_deref(), Some("selected"));
        screen.press(1, 0, 1).unwrap();
    }
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let cmd = Modifiers {
        platform: true,
        ..Default::default()
    };
    assert_eq!(command(ctrl), !cfg!(target_os = "macos"));
    assert_eq!(command(cmd), cfg!(target_os = "macos"));
    assert!(!command(Modifiers {
        platform: true,
        ..ctrl
    }));
    let bytes = Request::CopyOrInterrupt.handle(&mut screen, &tx).unwrap();
    if cfg!(target_os = "macos") {
        assert_eq!(
            bytes, None,
            "Cmd+C without a selection must not send SIGINT"
        );
    } else {
        assert_eq!(bytes, Some(vec![3]));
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

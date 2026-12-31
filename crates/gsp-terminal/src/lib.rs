//! Terminal emulation for the desktop client.
mod images;
mod reading;
pub use images::Image;
mod input;
pub use input::KeyPress;
use libghostty_vt::{
    color::Rgb,
    render::{CellIterator, RenderState, RowIterator},
    screen::CellWide,
    style::{StyleColor, Underline},
    terminal::{CursorStyle, ScrollViewport, Terminal},
};
use libghostty_vt::{effect::OnRenderHold, mode::Mode};
pub use libghostty_vt::{
    key::Mods as MouseMods,
    mouse::{Action as MouseAction, Button as MouseButton},
};
use std::{
    cell::RefCell,
    io,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

pub fn vt_version() -> &'static std::ffi::CStr {
    images::init();
    libghostty_vt::build_info::version_string()
}

#[test]
fn links_vendored_vt() {
    assert!(vt_version().to_bytes().starts_with(b"1."));
}

#[derive(Clone, Default)]
pub struct Frame {
    pub rows: Vec<Arc<Vec<Cell>>>,
    pub images: Vec<Image>,
    pub cursor: Option<Cursor>,
    pub mouse_tracking: bool,
    pub input_position: Option<(u16, u16)>,
    pub background: u32,
}
#[derive(Clone, Copy)]
pub enum Shape {
    Block,
    Bar,
    Underline,
    Hollow,
}
#[derive(Clone, Copy)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub color: u32,
    pub shape: Shape,
    pub blink: bool,
}
#[derive(Clone, Copy)]
pub enum Line {
    Single,
    Double,
    Dotted,
    Dashed,
    Curly,
}
#[derive(Clone)]
pub struct Cell {
    pub text: String,
    pub selected: bool,
    pub width: u8,
    pub foreground: u32,
    pub background: u32,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub blink: bool,
    pub strike: bool,
    pub overline: bool,
    pub underline: Option<(Line, u32)>,
}
fn rgb(c: Rgb) -> u32 {
    u32::from_be_bytes([0, c.r, c.g, c.b])
}

pub struct Screen {
    mouse: libghostty_vt::mouse::Encoder<'static>,
    search: Option<libghostty_vt::search::Search<'static>>,
    anchor: Option<libghostty_vt::grid_ref::TrackedGridRef<'static>>,
    terminal: Terminal<'static>,
    renderer: Rc<RefCell<Renderer>>,
    dirty: bool,
}
struct Hold(Rc<RefCell<Renderer>>);
// A single write can end one synchronized frame and start another. Capture
// at the hold boundary, before the parser consumes any of the next frame.
impl OnRenderHold for Hold {
    fn on_render_hold(&mut self, terminal: &Terminal<'_>, held: bool) {
        if let Ok(mut r) = self.0.try_borrow_mut() {
            r.since = held.then(Instant::now);
            r.pending = held.then(|| r.capture(terminal));
        }
    }
}
struct Renderer {
    since: Option<Instant>,
    pending: Option<Result<Frame>>,
    state: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    images: images::Images,
    cached: Frame,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
impl Screen {
    pub fn new(cols: u16, rows: u16) -> Result<Self> {
        if cols == 0 || rows == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
        }
        images::init();
        Self::with_terminal(Terminal::new(cols, rows)?, 20 << 20)
    }

    pub fn from_snapshot(bytes: &[u8]) -> Result<Self> {
        images::init();
        let terminal = libghostty_vt::snapshot::Decoder::new_buf(bytes)?.decode()?;
        // Reflow can need far more space than the original terminal's history.
        Self::with_terminal(terminal, usize::MAX)
    }

    fn with_terminal(mut terminal: Terminal<'static>, limit: usize) -> Result<Self> {
        terminal.set_kitty_image_storage_limit(Some(64 * 1024 * 1024))?;
        terminal.set_scrollback_max_bytes(Some(limit))?;
        terminal.set_default_fg_color(Some(Rgb::parse("#ededef")?))?;
        terminal.set_default_bg_color(Some(Rgb::parse("#111214")?))?;
        terminal.enable_resize_pull_scrollback(!cfg!(windows))?;
        let renderer = Rc::new(RefCell::new(Renderer {
            since: None,
            pending: None,
            state: RenderState::new()?,
            rows: RowIterator::new()?,
            cells: CellIterator::new()?,
            cached: Frame::default(),
            images: images::Images::new()?,
        }));
        terminal
            .register_effects(Hold(renderer.clone()))?
            .with_on_render_hold()?;
        Ok(Self {
            terminal,
            anchor: None,
            search: None,
            mouse: libghostty_vt::mouse::Encoder::new()?,
            renderer,
            dirty: true,
        })
    }
    /// Leave a whole clean viewport for the new PTY, which may home its cursor.
    pub fn begin_shell(&mut self) -> Result<()> {
        self.terminal.scroll_viewport(ScrollViewport::Bottom)?;
        self.write(b"\x18\x1b[?1049l\x1b[!p\x1b[r\x1b[0m");
        let frame = self.renderer.borrow_mut().capture(&self.terminal)?;
        if let Some(last) = frame
            .rows
            .iter()
            .rposition(|row| row.iter().any(|cell| !cell.text.trim().is_empty()))
        {
            self.write(format!("\x1b[{};1H", last + 1).as_bytes());
            self.write(&vec![b'\n'; frame.rows.len()]);
        }
        self.write(b"\x1b[H");
        Ok(())
    }

    pub fn set_light(&mut self, light: bool) -> Result<()> {
        let (fg, bg) = if light {
            ("#1b1c1f", "#ffffff")
        } else {
            ("#ededef", "#111214")
        };
        self.terminal.set_default_fg_color(Some(Rgb::parse(fg)?))?;
        self.terminal.set_default_bg_color(Some(Rgb::parse(bg)?))?;
        let palette = if light {
            let mut palette = self.terminal.default_color_palette()?;
            for (i, color) in [
                "#1b1c1f", "#b42318", "#167141", "#906000", "#1f66d6", "#8330a8", "#006e79",
                "#676b73", "#50535b", "#cf372b", "#1f7a46", "#986600", "#2357ac", "#9847b3",
                "#157886", "#70747a",
            ]
            .into_iter()
            .enumerate()
            {
                palette.set(
                    libghostty_vt::color::PaletteIndex(i as u8),
                    Rgb::parse(color)?,
                );
            }
            Some(palette)
        } else {
            None
        };
        self.terminal.set_default_color_palette(palette)?;
        self.renderer.borrow_mut().state = RenderState::new()?;
        self.dirty = true;
        Ok(())
    }
    pub fn scroll(&mut self, lines: isize) -> Result<()> {
        self.terminal
            .scroll_viewport(ScrollViewport::Delta(lines))?;
        self.dirty = true;
        Ok(())
    }
    pub fn follow_input(&mut self) -> Result<()> {
        if self.terminal.selection()?.is_some() {
            self.terminal.set_selection(None)?;
            self.dirty = true;
        }
        if !self.terminal.viewport_active()? {
            self.terminal.scroll_viewport(ScrollViewport::Bottom)?;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn write(&mut self, bytes: &[u8]) {
        self.terminal.vt_write(bytes);
        self.dirty = true;
    }
    pub fn resize(&mut self, cols: u16, rows: u16, width: u32, height: u32) -> Result<()> {
        self.terminal.resize(cols, rows, width, height)?;
        self.dirty = true;
        Ok(())
    }
    pub fn frame(&mut self) -> Result<Option<Frame>> {
        let mut renderer = self.renderer.borrow_mut();
        if let Some(since) = renderer.since {
            if since.elapsed() < Duration::from_secs(1) {
                return renderer.pending.take().transpose();
            }
            self.terminal.set_mode(Mode::SYNC_OUTPUT, false)?;
            renderer.since = None;
            renderer.pending = None;
        }
        if !self.dirty {
            return Ok(None);
        }
        self.dirty = false;
        renderer.capture(&self.terminal).map(Some)
    }
}
impl Renderer {
    fn capture(&mut self, terminal: &Terminal<'_>) -> Result<Frame> {
        let snap = self.state.update(terminal)?;
        self.images
            .update(terminal, &snap, &mut self.cached.images)?;
        let colors = snap.colors()?;
        let cursor = snap.cursor()?;
        self.cached.mouse_tracking = terminal.is_mouse_tracking()?;
        self.cached.background = rgb(colors.background);
        // Full-screen programs may hide the cursor while still accepting text.
        self.cached.input_position = cursor
            .viewport
            .map(|p| (p.x.saturating_sub(u16::from(p.at_wide_tail)), p.y));
        self.cached.cursor = self
            .cached
            .input_position
            .filter(|_| cursor.visible)
            .map(|(x, y)| Cursor {
                x,
                y,
                blink: cursor.blinking,
                color: rgb(colors.cursor.unwrap_or(colors.foreground)),
                shape: match cursor.visual_style {
                    CursorStyle::Bar => Shape::Bar,
                    CursorStyle::Underline => Shape::Underline,
                    CursorStyle::BlockHollow => Shape::Hollow,
                    _ => Shape::Block,
                },
            });
        self.cached
            .rows
            .resize_with(snap.rows()? as usize, Default::default);
        let mut rows = self.rows.update(&snap)?;
        while let Some((y, row)) = rows.next_dirty() {
            let selection = row.selection()?;
            let mut cells = self.cells.update(row)?;
            let mut output = Vec::with_capacity(snap.cols()? as usize);
            while let Some(cell) = cells.next() {
                let style = cell.style()?;
                let mut foreground = rgb(cell.fg_color()?.unwrap_or(colors.foreground));
                let mut background = rgb(cell.bg_color()?.unwrap_or(colors.background));
                // Lighten ANSI black only as text on our dark canvas. Changing the
                // palette would also wash out program-defined backgrounds.
                if self.cached.background == 0x111214
                    && style.bg_color == StyleColor::None
                    && let StyleColor::Palette(index) = style.fg_color
                {
                    foreground = match (index.0, foreground) {
                        (0, 0x1d1f21) => 0x80838a,
                        (8, 0x666666) => 0x979aa2,
                        _ => foreground,
                    };
                }
                if style.inverse {
                    std::mem::swap(&mut foreground, &mut background);
                }
                let width = match cell.raw_cell()?.wide()? {
                    CellWide::Narrow => 1,
                    CellWide::Wide => 2,
                    _ => 0,
                };
                let mut text = String::new();
                if width != 0 && !style.invisible {
                    cell.graphemes_utf8(&mut text)?;
                }
                let line = match style.underline {
                    Underline::None => None,
                    Underline::Double => Some(Line::Double),
                    Underline::Curly => Some(Line::Curly),
                    Underline::Dotted => Some(Line::Dotted),
                    Underline::Dashed => Some(Line::Dashed),
                    _ => Some(Line::Single),
                };
                let underline = line.map(|line| {
                    (
                        line,
                        match style.underline_color {
                            StyleColor::Rgb(c) => rgb(c),
                            StyleColor::Palette(i) => rgb(colors.palette[usize::from(i.0)]),
                            _ => foreground,
                        },
                    )
                });
                let x = output.len() as u16;
                output.push(Cell {
                    selected: selection.is_some_and(|s| (s.start_x..=s.end_x).contains(&x)),
                    text,
                    width,
                    foreground,
                    background,
                    bold: style.bold,
                    italic: style.italic,
                    faint: style.faint,
                    blink: style.blink,
                    strike: style.strikethrough,
                    overline: style.overline,
                    underline,
                });
            }
            self.cached.rows[y as usize] = Arc::new(output);
        }
        snap.clean()?;
        Ok(self.cached.clone())
    }
}

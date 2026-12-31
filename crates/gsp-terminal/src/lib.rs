//! Terminal emulation for the desktop client.
mod input;
pub use input::KeyPress;
use libghostty_vt::{
    color::Rgb,
    render::{CellIterator, RenderState, RowIterator},
    screen::CellWide,
    style::{StyleColor, Underline},
    terminal::{CursorStyle, Terminal},
};
use libghostty_vt::{effect::OnRenderHold, mode::Mode};
use std::{
    cell::RefCell,
    io,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

pub fn vt_version() -> &'static std::ffi::CStr {
    libghostty_vt::build_info::version_string()
}

#[test]
fn links_vendored_vt() {
    assert!(vt_version().to_bytes().starts_with(b"1."));
}

#[derive(Clone, Default)]
pub struct Frame {
    pub rows: Vec<Arc<Vec<Cell>>>,
    pub cursor: Option<Cursor>,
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
    cached: Frame,
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
impl Screen {
    pub fn new(cols: u16, rows: u16) -> Result<Self> {
        if cols == 0 || rows == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
        }
        let mut terminal = Terminal::new(cols, rows)?;
        terminal.set_scrollback_max_bytes(Some(16 * 1024 * 1024))?;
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
        }));
        terminal
            .register_effects(Hold(renderer.clone()))?
            .with_on_render_hold()?;
        Ok(Self {
            terminal,
            renderer,
            dirty: true,
        })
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
        let colors = snap.colors()?;
        let cursor = snap.cursor()?;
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
            let mut cells = self.cells.update(row)?;
            let mut output = Vec::with_capacity(snap.cols()? as usize);
            while let Some(cell) = cells.next() {
                let style = cell.style()?;
                let mut foreground = rgb(cell.fg_color()?.unwrap_or(colors.foreground));
                let mut background = rgb(cell.bg_color()?.unwrap_or(colors.background));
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
                output.push(Cell {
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

//! Terminal emulation for the desktop client.
mod file_path;
mod images;
mod reading;
mod web_address;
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

const TRAILING_PUNCTUATION: [char; 6] = ['.', ',', ';', ':', '!', '?'];

pub fn vt_version() -> &'static std::ffi::CStr {
    images::init();
    libghostty_vt::build_info::version_string()
}

#[test]
fn links_vendored_vt() {
    assert!(vt_version().to_bytes().starts_with(b"1."));
}

pub enum ScrollTarget {
    Row(usize),
    Bottom,
}

#[derive(Clone, Copy, Default)]
pub struct Scrollbar {
    pub offset: usize,
    pub max: usize,
}

#[derive(Clone, Default)]
pub struct Frame {
    pub scrollbar: Scrollbar,
    pub rows: Vec<Arc<Vec<Cell>>>,
    pub images: Vec<Image>,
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
    redraw_deadline: Option<Instant>,
}
#[derive(PartialEq)]
enum Viewport {
    Native,
    FollowShell,
    ReadingShell,
}

struct Hold(Rc<RefCell<Renderer>>);
// A single write can end one synchronized frame and start another. Capture
// at the hold boundary, before the parser consumes any of the next frame.
impl OnRenderHold for Hold {
    fn on_render_hold(&mut self, terminal: &Terminal<'_>, held: bool) {
        if let Ok(mut r) = self.0.try_borrow_mut() {
            if !held {
                r.redraws = true;
                r.redrawn = true;
            }
            r.since = held.then(Instant::now);
            r.pending = held.then(|| {
                let max = r.bottom(terminal)?;
                r.capture(terminal, max)
            });
        }
    }
}
struct Renderer {
    viewport: Viewport,
    palette: gsp_core::Palette,
    /// The program draws whole synchronized updates, so it redraws after a resize.
    redraws: bool,
    /// An update has completed since the last resize.
    redrawn: bool,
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
        Self::join_shells(bytes, [])
    }

    /// Count decoded pages at their saved widths, newest first. Reflow can
    /// require more space, so never impose the join budget on the resized PTY.
    pub fn join_shells(newest: &[u8], earlier: impl IntoIterator<Item = Vec<u8>>) -> Result<Self> {
        use libghostty_vt::snapshot::Decoder;
        images::init();
        let newest = Decoder::new_buf(newest)?.decode()?;
        let mut used = newest.memory_usage()?.primary.virtual_bytes;
        let mut shells = vec![newest];
        for bytes in earlier {
            let Ok(shell) = Decoder::new_buf(&bytes).and_then(Decoder::decode) else {
                continue;
            };
            used += shell.memory_usage()?.primary.virtual_bytes;
            if used > 40 << 20 {
                break;
            }
            shells.push(shell);
        }
        let mut screen = Self::with_terminal(shells.pop().unwrap(), usize::MAX)?;
        while let Some(next) = shells.pop() {
            screen.append_shell(&next)?;
        }
        Ok(screen)
    }

    fn with_terminal(mut terminal: Terminal<'static>, limit: usize) -> Result<Self> {
        terminal.set_kitty_image_storage_limit(Some(64 * 1024 * 1024))?;
        terminal.set_scrollback_max_bytes(Some(limit))?;
        terminal.enable_resize_pull_scrollback(!cfg!(windows))?;
        let renderer = Rc::new(RefCell::new(Renderer {
            viewport: Viewport::Native,
            palette: gsp_core::Theme::Dark.palette(),
            redraws: false,
            redrawn: false,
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
        let mut screen = Self {
            terminal,
            anchor: None,
            search: None,
            mouse: libghostty_vt::mouse::Encoder::new()?,
            renderer,
            dirty: true,
            redraw_deadline: None,
        };
        screen.set_theme(gsp_core::Theme::Dark)?;
        Ok(screen)
    }
    /// Each new shell has its own PTY, so its final snapshot starts at row zero.
    fn append_shell(&mut self, next: &Terminal<'_>) -> Result<()> {
        use libghostty_vt::fmt::{Extras, Format, Formatter};
        let mut formatter = Formatter::new(next)?;
        let vt = formatter
            .set_format(Format::Vt)?
            .set_unwrap(true)?
            .set_trim(true)?
            .set_extras(Extras::NONE)?
            .format_alloc(None)?;
        self.after_output(1)?;
        self.write(&vt);
        Ok(())
    }

    /// Leave a whole clean viewport for the new PTY, which may home its cursor.
    pub fn begin_shell(&mut self) -> Result<()> {
        self.after_output(self.terminal.rows()? as usize)?;
        self.write(b"\x1b[H");
        // Growing the PTY must not pull earlier shells into its addressable rows.
        self.terminal.enable_resize_pull_scrollback(false)?;
        self.renderer.borrow_mut().viewport = Viewport::FollowShell;
        Ok(())
    }

    fn after_output(&mut self, lines: usize) -> Result<()> {
        self.terminal.scroll_viewport(ScrollViewport::Bottom)?;
        self.write(b"\x18\x1b[?1049l\x1b[!p\x1b[r\x1b[0m");
        let frame = self
            .renderer
            .borrow_mut()
            .capture(&self.terminal, self.terminal.scrollback_rows()?)?;
        if let Some(last) = frame
            .rows
            .iter()
            .rposition(|row| row.iter().any(|cell| !cell.text.trim().is_empty()))
        {
            self.write(format!("\x1b[{};1H", last + 1).as_bytes());
            self.write(&vec![b'\n'; lines]);
        }
        Ok(())
    }

    pub fn set_theme(&mut self, theme: gsp_core::Theme) -> Result<()> {
        let colors = theme.palette();
        let color = |value: u32| {
            let [_, r, g, b] = value.to_be_bytes();
            Rgb { r, g, b }
        };
        self.terminal
            .set_default_fg_color(Some(color(colors.ink)))?;
        self.terminal
            .set_default_bg_color(Some(color(colors.pane)))?;
        let mut palette = self.terminal.default_color_palette()?;
        for (i, value) in colors.ansi.into_iter().enumerate() {
            palette.set(libghostty_vt::color::PaletteIndex(i as u8), color(value));
        }
        self.terminal.set_default_color_palette(Some(palette))?;
        let mut renderer = self.renderer.borrow_mut();
        renderer.palette = colors;
        renderer.state = RenderState::new()?;
        self.dirty = true;
        Ok(())
    }
    pub fn scroll(&mut self, lines: isize) -> Result<()> {
        self.move_viewport(ScrollViewport::Delta(lines))
    }

    pub fn scroll_to(&mut self, target: ScrollTarget) -> Result<()> {
        if self.terminal.active_screen()? == libghostty_vt::screen::Screen::Alternate {
            return Ok(());
        }
        self.move_viewport(match target {
            ScrollTarget::Row(row) => ScrollViewport::Row(row),
            ScrollTarget::Bottom => ScrollViewport::Bottom,
        })
    }

    fn move_viewport(&mut self, target: ScrollViewport) -> Result<()> {
        self.terminal.scroll_viewport(target)?;
        let mut renderer = self.renderer.borrow_mut();
        if renderer.viewport != Viewport::Native {
            renderer.viewport =
                if self.terminal.scrollbar()?.offset >= renderer.bottom(&self.terminal)? as u64 {
                    Viewport::FollowShell
                } else {
                    Viewport::ReadingShell
                };
        }
        self.dirty = true;
        Ok(())
    }
    pub fn clear_selection(&mut self) -> Result<()> {
        if self.terminal.selection()?.is_some() {
            self.terminal.set_selection(None)?;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn follow_input(&mut self) -> Result<()> {
        self.clear_selection()?;
        let mut renderer = self.renderer.borrow_mut();
        if renderer.viewport == Viewport::ReadingShell {
            renderer.viewport = Viewport::FollowShell;
            self.dirty = true;
        } else if renderer.viewport == Viewport::Native && !self.terminal.viewport_active()? {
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
        let changed = (self.terminal.cols()?, self.terminal.rows()?) != (cols, rows);
        self.terminal.resize(cols, rows, width, height)?;
        self.dirty = true;
        if changed && self.renderer.borrow().redraws {
            self.await_redraw();
        }
        Ok(())
    }
    /// An idle program may not have drawn since the pane opened, so say so up front.
    pub fn expect_redraws(&mut self) {
        self.renderer.borrow_mut().redraws = true;
    }
    /// Publish nothing until the program redraws for its new size. Reflowing what
    /// it drew for the old size tears its rules and boxes apart.
    pub fn await_redraw(&mut self) {
        self.renderer.borrow_mut().redrawn = false;
        self.redraw_deadline = Some(Instant::now() + Duration::from_secs(1));
    }
    pub fn awaiting_redraw(&self) -> bool {
        self.redraw_deadline.is_some()
    }
    pub fn frame(&mut self) -> Result<Option<Frame>> {
        let mut renderer = self.renderer.borrow_mut();
        if let Some(deadline) = self.redraw_deadline {
            if !renderer.redrawn {
                if Instant::now() < deadline {
                    return Ok(None);
                }
                // It may have exited to a shell, which never redraws.
                renderer.redraws = false;
            }
            self.redraw_deadline = None;
        }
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
        let max = renderer.bottom(&self.terminal)?;
        if renderer.viewport == Viewport::FollowShell {
            // Keep PTY coordinates intact: show history in place of unused rows
            // below the prompt, even when the new shell homes its cursor.
            self.terminal.scroll_viewport(ScrollViewport::Row(max))?;
        }
        self.dirty = false;
        renderer.capture(&self.terminal, max).map(Some)
    }
}
impl Renderer {
    fn bottom(&self, terminal: &Terminal<'_>) -> Result<usize> {
        use libghostty_vt::point::{Coordinate, Point};
        let history = terminal.scrollback_rows()?;
        if self.viewport == Viewport::Native || history == 0 || terminal.is_mouse_tracking()? {
            return Ok(history);
        }
        let cols = terminal.cols()?;
        let mut top = history;
        // A line editor may move the cursor above text it has already drawn.
        // Only replace blank rows below it, and only while history remains.
        for y in (terminal.cursor_y()? + 1..terminal.rows()?)
            .rev()
            .take(history)
        {
            for x in 0..cols {
                let point = Point::Active(Coordinate { x, y: y.into() });
                let ch = terminal.grid_ref(point)?.cell()?.codepoint()?;
                if ch != '\0' && !ch.is_whitespace() {
                    return Ok(top);
                }
            }
            top -= 1;
        }
        Ok(top)
    }

    fn capture(&mut self, terminal: &Terminal<'_>, max: usize) -> Result<Frame> {
        let snap = self.state.update(terminal)?;
        self.images
            .update(terminal, &snap, &mut self.cached.images)?;
        let colors = snap.colors()?;
        let cursor = snap.cursor()?;
        self.cached.scrollbar = Scrollbar {
            // The read-only hold callback can run before frame() moves the viewport.
            offset: if self.viewport == Viewport::FollowShell {
                max
            } else {
                (terminal.scrollbar()?.offset as usize).min(max)
            },
            max,
        };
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
                if style.bg_color == StyleColor::None
                    && let StyleColor::Palette(index) = style.fg_color
                {
                    foreground = self.palette.ansi_text(index.0, foreground);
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

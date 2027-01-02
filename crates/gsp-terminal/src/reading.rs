use super::{
    CellWide, KeyPress, Mode, MouseAction, MouseButton, MouseMods, Result, Screen, Viewport,
    file_path, web_address,
};
use libghostty_vt::{
    fmt::{Format, Formatter},
    mouse,
    point::{Coordinate, Point},
};

impl Screen {
    pub fn wheel(&mut self, lines: isize) -> Result<Option<Vec<u8>>> {
        if self.terminal.active_screen()? == libghostty_vt::screen::Screen::Alternate
            && self.terminal.mode(Mode::ALT_SCROLL)?
            && !self.terminal.is_mouse_tracking()?
        {
            let arrow = self.key(KeyPress {
                key: if lines < 0 { "up" } else { "down" }.into(),
                ..Default::default()
            })?;
            return Ok(Some(arrow.repeat(lines.unsigned_abs())));
        }
        self.scroll(lines)?;
        Ok(None)
    }

    pub fn tracks_mouse(&self) -> Result<bool> {
        Ok(self.terminal.is_mouse_tracking()?)
    }

    /// None means local handling; captured events can produce zero bytes.
    pub fn mouse(
        &mut self,
        action: MouseAction,
        button: Option<MouseButton>,
        mods: MouseMods,
        x: f32,
        y: f32,
    ) -> Result<Option<Vec<u8>>> {
        if !self.terminal.is_mouse_tracking()? || mods.contains(MouseMods::SHIFT) {
            return Ok(None);
        }
        let screen_width = self.terminal.width_px()?;
        let screen_height = self.terminal.height_px()?;
        self.mouse
            .set_options_from_terminal(&self.terminal)
            .set_track_last_cell(true)
            .set_any_button_pressed(button.is_some())
            .set_size(mouse::EncoderSize {
                screen_width,
                screen_height,
                cell_width: screen_width / u32::from(self.terminal.cols()?),
                cell_height: screen_height / u32::from(self.terminal.rows()?),
                ..Default::default()
            })?;
        let mut event = mouse::Event::new()?;
        event
            .set_action(action)
            .set_button(button)
            .set_mods(mods)
            .set_position(mouse::Position { x, y });
        let mut bytes = Vec::new();
        self.mouse.encode_to_vec(&event, &mut bytes)?;
        Ok(Some(bytes))
    }
    fn hit(&self, x: u16, y: u16) -> Result<Point> {
        let mut pos = Coordinate {
            x: x.min(self.terminal.cols()? - 1),
            y: y.min(self.terminal.rows()? - 1).into(),
        };
        if self
            .terminal
            .grid_ref(Point::Viewport(pos))?
            .cell()?
            .wide()?
            == CellWide::SpacerTail
        {
            pos.x = pos.x.saturating_sub(1);
        }
        Ok(Point::Viewport(pos))
    }

    pub fn press(&mut self, x: u16, y: u16, clicks: usize) -> Result<()> {
        let point = self.hit(x, y)?;
        let cell = self.terminal.grid_ref(point)?;
        self.anchor = Some(self.terminal.track_grid_ref(point)?);
        self.terminal.set_selection(match clicks {
            1 => None,
            2 => self.terminal.select_word(cell).finish()?,
            _ => self.terminal.select_line(cell).finish()?,
        })?;
        self.dirty = true;
        Ok(())
    }

    pub fn drag(&mut self, x: u16, y: u16) -> Result<()> {
        if let Some(anchor) = &self.anchor
            && let Some(start) = anchor.snapshot(&self.terminal)?
        {
            let end = self.terminal.grid_ref(self.hit(x, y)?)?;
            self.terminal
                .set_selection(Some(self.terminal.select(start, end, false)))?;
            self.dirty = true;
        }
        Ok(())
    }

    pub fn find(&mut self, query: &str, reverse: bool) -> Result<Option<(usize, usize)>> {
        self.dirty = true;
        self.terminal.set_selection(None)?;
        if query.is_empty() {
            self.search = None;
            return Ok(None);
        }
        if self.search.is_none() {
            self.search = Some(libghostty_vt::search::Search::new(&self.terminal)?);
        }
        let search = self.search.as_mut().unwrap();
        search.set_needle(&mut self.terminal, query.as_bytes())?;
        let found = if reverse {
            search.select_prev(&self.terminal)?
        } else {
            search.select_next(&self.terminal)?
        };
        let Some(found) = found else { return Ok(None) };
        self.terminal.set_selection(Some(found.selection()?))?;
        let mut renderer = self.renderer.borrow_mut();
        if renderer.viewport == Viewport::FollowShell {
            renderer.viewport = Viewport::ReadingShell;
        }
        Ok(Some((found.index()? + 1, search.total_matches()?)))
    }

    /// Texts at this cell that may name a file, in the order to look them up.
    pub fn file_paths(&self, x: u16, y: u16) -> Result<Vec<String>> {
        let point = self.hit(x, y)?;
        let cell = self.terminal.grid_ref(point)?;
        if !matches!(cell.hyperlink_uri(&mut [0; 8192]), Ok(0)) {
            return Ok(vec![]);
        }
        Ok(self
            .line(point)?
            .map(|(line, hit)| file_path::candidates(&line, hit))
            .unwrap_or_default())
    }

    /// Read the logical line, not viewport rows: either end may be off screen.
    /// Also returns the byte where the cell starts.
    fn line(&self, point: Point) -> Result<Option<(String, usize)>> {
        let cell = self.terminal.grid_ref(point)?;
        let Some(line) = self.terminal.select_line(cell).finish()? else {
            return Ok(None);
        };
        if !line.contains(point)? {
            return Ok(None);
        }
        let text = self.text(line)?;
        let after = self.text(self.terminal.select(cell, line.end(), false))?;
        // Measured from the end: text up to the cell would lose trailing spaces.
        let hit = text.len().saturating_sub(after.len());
        Ok(Some((text, hit)))
    }

    pub fn link(&self, x: u16, y: u16) -> Result<Option<String>> {
        let point = self.hit(x, y)?;
        let cell = self.terminal.grid_ref(point)?;
        let mut buf = [0; 8192];
        let url = match cell.hyperlink_uri(&mut buf) {
            Ok(0) => {
                return Ok(self
                    .line(point)?
                    .and_then(|(line, hit)| web_address::at(&line, hit).map(str::to_owned)));
            }
            Ok(len) => String::from_utf8_lossy(&buf[..len]).into_owned(),
            Err(_) => return Ok(None),
        };
        Ok(((url.starts_with("https://") || url.starts_with("http://"))
            && !url.chars().any(|c| c.is_whitespace() || c.is_control()))
        .then_some(url))
    }

    pub fn select_all(&mut self) -> Result<()> {
        self.terminal.set_selection(self.terminal.select_all()?)?;
        self.dirty = true;
        Ok(())
    }

    pub fn copy(&self) -> Result<Option<String>> {
        let Some(selection) = self.terminal.selection()? else {
            return Ok(None);
        };
        self.text(selection).map(Some)
    }

    fn text(&self, selection: libghostty_vt::selection::Selection<'_>) -> Result<String> {
        let mut formatter = Formatter::new(&self.terminal)?;
        formatter
            .set_format(Format::Plain)?
            .set_trim(true)?
            .set_unwrap(true)?
            .set_selection(Some(selection))?;
        let bytes = formatter.format_alloc(None)?;
        Ok(String::from_utf8(bytes.to_vec())?)
    }
}

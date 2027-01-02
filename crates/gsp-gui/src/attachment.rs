//! Owns the terminal behind a pane: its saved output, its program and what the
//! user does to it. A pane sends inputs and takes events.
use crate::{
    pointer::{Gestures, Outcome, Pointer},
    reading::Metrics,
    shell,
};
use gsp_core::{Session, Theme};
use gsp_herdr_client::{Connection, Output};
use gsp_terminal::{Frame, KeyPress, Screen, ScrollTarget};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub type Grid = (u16, u16);

pub struct Source {
    pub session: Session,
    pub socket: PathBuf,
    pub live: bool,
}

pub enum Input {
    Theme(Theme),
    Resize(Grid, Metrics),
    Key(KeyPress),
    Text(String),
    Paste(String),
    /// The keys that make the agent read an image from the clipboard.
    Image(Vec<u8>),
    /// Without a selection, Ctrl+C reaches the program. Cmd+C never does.
    CopyOrInterrupt,
    SelectAll,
    Find {
        query: String,
        back: bool,
    },
    Link(u16, u16, bool),
    Pointer(Pointer),
    ScrollTo(ScrollTarget),
}

pub enum Event {
    Frame(Arc<Frame>),
    /// Nothing more will come from this terminal.
    Failed(String),
    Copied(String),
    Link(String),
    File(crate::pane::FileLink),
    Matches(Option<(usize, usize)>),
    /// A line with text went to the program.
    Submitted,
}

/// Dropping every clone detaches from the program without stopping it.
#[derive(Clone)]
pub struct Terminal(Sender<Input>);

impl Terminal {
    /// Does nothing once the terminal has failed or its program has gone.
    pub fn send(&self, input: Input) {
        let _ = self.0.send(input);
    }

    #[cfg(test)]
    pub fn scripted() -> (Self, Receiver<Input>) {
        let (tx, rx) = mpsc::channel();
        (Self(tx), rx)
    }
}

pub struct Events {
    latest: Latest,
    queue: Receiver<Event>,
}

impl Events {
    /// Returns everything since the last call, without waiting. Only the newest
    /// frame is kept.
    pub fn take(&self) -> Vec<Event> {
        let frame = self.latest.lock().unwrap().take();
        self.queue
            .try_iter()
            .chain(frame.map(Event::Frame))
            .collect()
    }
}

type Latest = Arc<Mutex<Option<Arc<Frame>>>>;

pub fn attach(source: Source, grid: Grid, metrics: Metrics, theme: Theme) -> (Terminal, Events) {
    let (tx, inputs) = mpsc::channel();
    let (events, queue) = mpsc::channel();
    let latest = Latest::default();
    let slot = latest.clone();
    thread::spawn(move || {
        let failures = events.clone();
        if let Err(error) = source.run(grid, metrics, theme, inputs, slot, events) {
            let _ = failures.send(Event::Failed(error.to_string()));
        }
    });
    (Terminal(tx), Events { latest, queue })
}

impl Source {
    fn run(
        self,
        grid: Grid,
        metrics: Metrics,
        theme: Theme,
        inputs: Receiver<Input>,
        latest: Latest,
        events: Sender<Event>,
    ) -> Result<()> {
        let home = shell::home()?;
        let mut screen = if !self.live {
            self.saved(&home)?
        } else if self.session.agent.is_none()
            && let Ok(mut previous) = self.saved(&home)
        {
            previous.begin_shell()?;
            previous
        } else {
            Screen::new(grid.0, grid.1)?
        };
        screen.resize(grid.0, grid.1, metrics.width as u32, metrics.height as u32)?;
        if !self.live {
            return Decoder::new(screen, theme, latest, events)?.show_saved(inputs);
        }
        // herdr-core applies this once the pane closes. Without it, the program
        // redraws for a default size and then again when the pane reopens.
        let _ = gsp_daemon::set_detached_size(&home, grid);
        let mut connection = Connection::connect(&self.socket)?;
        if self.session.agent.is_some() {
            screen.expect_redraws();
            if connection
                .live_terminals()?
                .get(&self.session.terminal)
                .is_some_and(|terminal| terminal.size != grid)
            {
                screen.await_redraw();
            }
        }
        let viewer = connection.attach(&self.session.terminal, grid.0, grid.1)?;
        Decoder::new(screen, theme, latest, events)?.follow(inputs, Herdr { viewer, home })
    }

    /// Joins the output of the shells this session has had.
    fn saved(&self, home: &Path) -> Result<Screen> {
        let id = self.session.id;
        let mut previous: Option<Screen> = None;
        if self.session.agent.is_none() {
            for bytes in gsp_daemon::previous_shells(home, id).flatten() {
                if let Some(screen) = &mut previous {
                    let _ = screen.append_snapshot(&bytes);
                } else {
                    previous = Screen::from_snapshot(&bytes).ok();
                }
            }
        }
        if self.live
            && let Some(screen) = previous
        {
            return Ok(screen);
        }
        let bytes = gsp_daemon::saved_output(home, id)?;
        if let Some(mut screen) = previous {
            screen.append_snapshot(&bytes)?;
            Ok(screen)
        } else {
            Screen::from_snapshot(&bytes)
        }
    }
}

/// The running program's end of the attachment.
trait Viewer {
    fn poll(&mut self) -> io::Result<Option<Output>>;
    fn input(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn resize(&mut self, grid: Grid) -> io::Result<()>;
    fn detach(&mut self) -> io::Result<()>;
}

struct Herdr {
    viewer: gsp_herdr_client::Viewer,
    home: PathBuf,
}

impl Viewer for Herdr {
    fn poll(&mut self) -> io::Result<Option<Output>> {
        self.viewer.poll()
    }

    fn input(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.viewer.input(bytes)
    }

    fn resize(&mut self, grid: Grid) -> io::Result<()> {
        let _ = gsp_daemon::set_detached_size(&self.home, grid);
        self.viewer.resize(grid.0, grid.1)
    }

    fn detach(&mut self) -> io::Result<()> {
        self.viewer.detach()
    }
}

/// Applies inputs in the order the user made them. Only the screen knows whether
/// Ctrl+C copies or interrupts, so the unsent line is counted here too.
struct Decoder {
    screen: Screen,
    gestures: Gestures,
    draft: Draft,
    latest: Latest,
    events: Sender<Event>,
}

impl Decoder {
    fn new(
        mut screen: Screen,
        theme: Theme,
        latest: Latest,
        events: Sender<Event>,
    ) -> Result<Self> {
        screen.set_theme(theme)?;
        Ok(Self {
            screen,
            gestures: Gestures::default(),
            draft: Draft::default(),
            latest,
            events,
        })
    }

    fn publish(&self, frame: Frame) {
        *self.latest.lock().unwrap() = Some(Arc::new(frame));
    }

    fn report(&self, event: Event) {
        let _ = self.events.send(event);
    }

    fn show_saved(mut self, inputs: Receiver<Input>) -> Result<()> {
        self.gestures.ended = true;
        loop {
            if let Some(mut frame) = self.screen.frame()? {
                frame.cursor = None;
                frame.input_position = None;
                self.publish(frame);
            }
            let Ok(input) = inputs.recv() else {
                return Ok(());
            };
            match input {
                // No program is left to receive these, so stay where the user reads.
                Input::Key(_) | Input::Text(_) | Input::Paste(_) | Input::Image(_) => (),
                input => {
                    self.handle(input)?;
                }
            }
        }
    }

    fn follow(mut self, inputs: Receiver<Input>, mut viewer: impl Viewer) -> Result<()> {
        let mut resize: Option<(Grid, Metrics)> = None;
        let mut next = Instant::now();
        loop {
            // Drain output independently of the UI. Only complete frames can be skipped.
            let mut idle = false;
            for _ in 0..64 {
                match viewer.poll()? {
                    Some(Output::Bytes(bytes)) => self.screen.write(&bytes),
                    Some(Output::Closed) => return Ok(()),
                    None => {
                        idle = true;
                        break;
                    }
                }
            }
            if Instant::now() >= next {
                if let Some(frame) = self.screen.frame()? {
                    self.publish(frame);
                }
                next = Instant::now() + Duration::from_millis(16);
            }
            // One size at a time: output for an older size would tear in a newer grid.
            if !self.screen.awaiting_redraw()
                && let Some((grid, metrics)) = resize.take()
            {
                viewer.resize(grid)?;
                self.handle(Input::Resize(grid, metrics))?;
            }
            let timeout = if idle {
                Duration::from_millis(5)
            } else {
                Duration::ZERO
            };
            match inputs.recv_timeout(timeout) {
                Ok(Input::Resize(grid, metrics)) => resize = Some((grid, metrics)),
                Ok(input) => {
                    let bytes = self.handle(input)?;
                    if !bytes.is_empty() {
                        viewer.input(&bytes)?;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(viewer.detach()?),
                Err(RecvTimeoutError::Timeout) => (),
            }
        }
    }

    /// Returns what the program should receive.
    fn handle(&mut self, input: Input) -> Result<Vec<u8>> {
        let screen = &mut self.screen;
        match input {
            Input::Key(key) => {
                let submitted = self.draft.key(&key);
                let bytes = screen.key(key)?;
                if submitted {
                    self.report(Event::Submitted);
                }
                return self.typed(bytes);
            }
            Input::Text(text) => {
                self.draft.text(&text);
                return self.typed(text.into_bytes());
            }
            Input::Paste(text) => {
                self.draft.text(&text);
                let bytes = screen.paste(text)?;
                return self.typed(bytes);
            }
            Input::Image(keys) => {
                self.draft.image();
                return self.typed(keys);
            }
            Input::Pointer(pointer) => match self.gestures.handle(screen, pointer)? {
                Outcome::Send(bytes) => return Ok(bytes),
                Outcome::CopySelection => {
                    if let Some(text) = screen.copy()?.filter(|text| !text.is_empty()) {
                        self.report(Event::Copied(text));
                    }
                }
            },
            Input::CopyOrInterrupt => {
                if let Some(text) = screen.copy()? {
                    if !cfg!(target_os = "macos") {
                        screen.clear_selection()?;
                    }
                    self.report(Event::Copied(text));
                } else if !cfg!(target_os = "macos") {
                    return self.handle(Input::Key(KeyPress {
                        key: "c".into(),
                        control: true,
                        ..Default::default()
                    }));
                }
            }
            Input::Theme(theme) => screen.set_theme(theme)?,
            Input::Resize((cols, rows), metrics) => {
                screen.resize(cols, rows, metrics.width as u32, metrics.height as u32)?
            }
            Input::SelectAll => {
                self.gestures.stop_selecting();
                screen.select_all()?
            }
            Input::Find { query, back } => {
                self.gestures.stop_selecting();
                let matches = screen.find(&query, back)?;
                self.report(Event::Matches(matches));
            }
            Input::Link(x, y, open) => {
                if open {
                    self.gestures.open_link();
                }
                if let Some(url) = screen.link(x, y)? {
                    if open {
                        self.report(Event::Link(url));
                    }
                } else {
                    let paths = screen.file_paths(x, y)?;
                    if !paths.is_empty() {
                        self.report(Event::File(crate::pane::FileLink {
                            paths,
                            hover: (!open).then_some((x, y)),
                        }));
                    }
                }
            }
            Input::ScrollTo(target) => screen.scroll_to(target)?,
        }
        Ok(vec![])
    }

    /// Typing returns to the newest output, unlike the mouse.
    fn typed(&mut self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        if !bytes.is_empty() {
            self.screen.follow_input()?;
        }
        Ok(bytes)
    }
}

/// Counts unsent characters without retaining them. Empty returns and selection
/// keys should not move a session in the activity list.
#[derive(Default)]
struct Draft(usize);

impl Draft {
    fn text(&mut self, text: &str) {
        self.0 += text.trim().chars().count();
    }

    fn image(&mut self) {
        self.0 += 1;
    }

    /// True if the key submits a line.
    fn key(&mut self, key: &KeyPress) -> bool {
        match key.key.as_str() {
            "enter" if !key.shift && !key.control && !key.alt => {
                return std::mem::take(&mut self.0) > 0;
            }
            "escape" => self.0 = 0,
            "c" | "u" if key.control => self.0 = 0,
            "backspace" | "delete" => self.0 = self.0.saturating_sub(1),
            _ => (),
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        keys::{self, Act, Platform, State},
        pointer,
    };
    use gpui_kit::{KeyDownEvent, Keystroke};
    use gsp_terminal::{MouseButton, MouseMods};
    use std::collections::VecDeque;

    const MACOS: bool = cfg!(target_os = "macos");
    const COPY: &str = if MACOS { "cmd-c" } else { "ctrl-c" };
    const METRICS: Metrics = Metrics {
        width: 8.,
        height: 20.,
        font: 13.,
    };

    fn decoder(output: &str) -> (Decoder, Events) {
        let (tx, queue) = mpsc::channel();
        let latest = Latest::default();
        let mut screen = Screen::new(20, 2).unwrap();
        screen.write(output.as_bytes());
        let decoder = Decoder::new(screen, Theme::ALL[0], latest.clone(), tx).unwrap();
        (decoder, Events { latest, queue })
    }

    /// Takes the same route as a key pressed in a live pane.
    fn press(keys: &'static str) -> Input {
        let event = KeyDownEvent {
            keystroke: Keystroke::parse(keys).unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        let state = State {
            live: true,
            ..Default::default()
        };
        let platform = Platform::current("com.apple.keylayout.US");
        match keys::key(&event, state, platform) {
            Act::Copy => Input::CopyOrInterrupt,
            Act::Send(key) => Input::Key(key),
            act => panic!("{keys}: {act:?}"),
        }
    }

    fn pointer(mods: MouseMods, cell: (u16, u16), act: pointer::Act) -> Input {
        Input::Pointer(Pointer {
            cell,
            position: (
                f32::from(cell.0) * METRICS.width,
                f32::from(cell.1) * METRICS.height,
            ),
            mods,
            act,
        })
    }

    fn down(button: MouseButton) -> pointer::Act {
        pointer::Act::Down { button, clicks: 1 }
    }

    fn up(button: MouseButton) -> pointer::Act {
        pointer::Act::Up { button, copy: true }
    }

    fn drag(button: MouseButton) -> pointer::Act {
        pointer::Act::Move {
            pressed: Some(button),
        }
    }

    /// Returns what a program that tracks the mouse received.
    fn gesture(decoder: &mut Decoder, inputs: Vec<Input>) -> String {
        let bytes = inputs.into_iter().map(|i| decoder.handle(i).unwrap());
        String::from_utf8(bytes.flatten().collect()).unwrap()
    }

    fn text(text: &str) -> Input {
        Input::Text(text.into())
    }

    fn submitted(events: &Events) -> usize {
        let submitted = |event: &Event| matches!(event, Event::Submitted);
        events.take().iter().filter(|e| submitted(e)).count()
    }

    type Received = (String, Vec<Grid>);

    /// Plays a program.
    struct Script {
        output: VecDeque<&'static str>,
        /// Written once the program hears about a new size.
        redraw: &'static str,
        leaves: fn(&Received) -> bool,
        received: Arc<Mutex<Received>>,
        started: Instant,
    }

    impl Viewer for Script {
        fn poll(&mut self) -> io::Result<Option<Output>> {
            if let Some(output) = self.output.pop_front() {
                return Ok(Some(Output::Bytes(output.into())));
            }
            assert!(self.started.elapsed() < Duration::from_secs(10));
            let left = (self.leaves)(&self.received.lock().unwrap());
            Ok(left.then_some(Output::Closed))
        }

        fn input(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.received.lock().unwrap().0 += std::str::from_utf8(bytes).unwrap();
            Ok(())
        }

        fn resize(&mut self, grid: Grid) -> io::Result<()> {
            self.output.push_back(self.redraw);
            self.received.lock().unwrap().1.push(grid);
            Ok(())
        }

        fn detach(&mut self) -> io::Result<()> {
            panic!("the program should leave first")
        }
    }

    /// Returns what the program received.
    fn play(
        decoder: Decoder,
        output: &'static str,
        redraw: &'static str,
        inputs: Vec<Input>,
        leaves: fn(&Received) -> bool,
    ) -> Received {
        let (terminal, queue) = Terminal::scripted();
        let script = Script {
            output: [output].into(),
            redraw,
            leaves,
            received: Default::default(),
            started: Instant::now(),
        };
        inputs.into_iter().for_each(|input| terminal.send(input));
        let received = script.received.clone();
        decoder.follow(queue, script).unwrap();
        std::mem::take(&mut *received.lock().unwrap())
    }

    #[test]
    fn an_interrupted_line_is_not_submitted() {
        let (decoder, events) = decoder("");
        let mut inputs = vec![text("ls"), press("ctrl-c"), press("enter")];
        inputs.extend([text("dir"), press("enter")]);
        let (received, _) = play(decoder, "PS > ", "", inputs, |(typed, _)| {
            typed.ends_with("dir\r")
        });
        assert_eq!(received, "ls\x03\rdir\r");
        let events = events.take();
        let [Event::Submitted, Event::Frame(frame)] = &events[..] else {
            panic!("{} events", events.len());
        };
        assert_eq!(frame.rows[0][0].text, "P");
        assert_eq!(frame.background, Theme::ALL[0].palette().pane);
    }

    #[test]
    fn a_redrawing_program_gets_only_the_latest_size_after_each_redraw() {
        let (mut decoder, _events) = decoder("");
        decoder.screen.expect_redraws();
        let inputs = [30, 40, 50].map(|cols| Input::Resize((cols, 2), METRICS));
        let redraw = "\x1b[?2026h\x1b[?2026l";
        let (_, sizes) = play(decoder, "", redraw, inputs.into(), |(_, sizes)| {
            sizes.last() == Some(&(50, 2))
        });
        assert_eq!(sizes, [(30, 2), (50, 2)]);
    }

    #[test]
    fn typing_after_the_program_ended_keeps_the_selection() {
        let mut screen = Screen::new(20, 2).unwrap();
        screen.write(b"ended");
        let latest = Latest::default();
        let (events, queue) = mpsc::channel();
        let (input, inputs) = mpsc::channel();
        for sent in [Input::SelectAll, text("x"), Input::CopyOrInterrupt] {
            input.send(sent).unwrap();
        }
        drop(input);
        let decoder = Decoder::new(screen, Theme::OneDark, latest, events).unwrap();
        decoder.show_saved(inputs).unwrap();
        assert!(matches!(queue.recv(), Ok(Event::Copied(text)) if text.contains("ended")));
    }

    #[test]
    fn copying_sends_nothing_and_keeps_the_unsent_line() {
        let (mut decoder, events) = decoder("selected");
        decoder.handle(text("ls")).unwrap();
        let double = pointer::Act::Down {
            button: MouseButton::Left,
            clicks: 2,
        };
        decoder
            .handle(pointer(MouseMods::empty(), (1, 0), double))
            .unwrap();
        assert!(decoder.handle(press(COPY)).unwrap().is_empty());
        assert!(matches!(&events.take()[..], [Event::Copied(text)] if text == "selected"));
        assert_eq!(decoder.screen.copy().unwrap().is_some(), MACOS);
        decoder.screen.clear_selection().unwrap();
        if MACOS {
            let sent = decoder.handle(press(COPY)).unwrap();
            assert!(sent.is_empty(), "Cmd+C never interrupts");
        }
        decoder.handle(press("enter")).unwrap();
        assert_eq!(submitted(&events), 1);
    }

    #[test]
    fn only_a_line_with_text_counts_as_submitted() {
        let (mut decoder, events) = decoder("");
        let mut enter = |inputs: Vec<Input>| {
            for input in inputs.into_iter().chain([press("enter")]) {
                decoder.handle(input).unwrap();
            }
            submitted(&events) > 0
        };
        assert!(!enter(vec![]));
        assert!(!enter(vec![text("  \n")]));
        assert!(enter(vec![text("ls"), press("shift-enter")]));
        assert!(!enter(vec![]), "already sent");
        for keys in ["escape", "ctrl-c", "ctrl-u", "backspace"] {
            assert!(!enter(vec![text("x"), press(keys)]), "{keys}");
        }
        assert!(enter(vec![Input::Paste("ls".into())]));
        assert!(enter(vec![Input::Image(vec![22])]));
    }

    #[test]
    fn a_program_hears_each_button_it_was_given_come_up() {
        use MouseButton::{Left, Right};
        let (mut decoder, _events) = decoder("\x1b[?1002h\x1b[?1006h");
        decoder.handle(Input::Resize((20, 2), METRICS)).unwrap();
        let at = |act| pointer(MouseMods::empty(), (1, 0), act);
        let received = gesture(
            &mut decoder,
            vec![at(down(Left)), at(down(Right)), at(up(Right)), at(up(Left))],
        );
        assert_eq!(received, "\x1b[<0;2;1M\x1b[<2;2;1M\x1b[<2;2;1m\x1b[<0;2;1m");
    }

    #[test]
    fn a_selection_stays_the_users_when_the_program_starts_tracking() {
        use MouseButton::Left;
        let (mut decoder, events) = decoder("selected");
        let at = |x, act| pointer(MouseMods::empty(), (x, 0), act);
        let mut received = gesture(&mut decoder, vec![at(0, down(Left))]);
        decoder.screen.write(b"\x1b[?1003h\x1b[?1006h");
        received += &gesture(&mut decoder, vec![at(5, drag(Left)), at(5, up(Left))]);
        assert_eq!(received, "");
        assert!(matches!(&events.take()[..], [Event::Copied(text)] if text == "select"));
    }

    #[test]
    fn a_link_click_never_reaches_the_program() {
        use MouseButton::Left;
        let (mut decoder, _events) = decoder("\x1b[?1003h\x1b[?1006hhttps://a.test");
        let at = |x, act| pointer(MouseMods::CTRL, (x, 0), act);
        let click = vec![Input::Link(1, 0, true), at(4, drag(Left)), at(4, up(Left))];
        assert_eq!(gesture(&mut decoder, click), "");
    }

    #[test]
    fn select_all_includes_scrollback_without_sending_input() {
        let (mut decoder, _events) = decoder("first\r\nsecond\r\nthird");
        assert!(decoder.handle(Input::SelectAll).unwrap().is_empty());
        assert_eq!(
            decoder.screen.copy().unwrap().as_deref(),
            Some("first\nsecond\nthird")
        );
    }

    #[test]
    fn alternate_scroll_sends_arrow_keys() {
        let (mut decoder, _events) = decoder("");
        let scroll = |decoder: &mut Decoder, lines: isize| {
            let wheel = pointer::Act::Wheel(0, -lines);
            gesture(decoder, vec![pointer(MouseMods::SHIFT, (0, 0), wheel)])
        };
        let max = |decoder: &mut Decoder| decoder.screen.frame().unwrap().unwrap().scrollbar.max;
        assert_eq!(scroll(&mut decoder, -1), "");
        decoder.screen.write(b"a\r\nb\r\nc");
        assert_eq!(max(&mut decoder), 1);
        decoder.screen.write(b"\x1b[?1049h");
        assert_eq!(max(&mut decoder), 0);
        let top = Input::ScrollTo(ScrollTarget::Row(0));
        assert!(decoder.handle(top).unwrap().is_empty());
        assert_eq!(scroll(&mut decoder, -2), "\x1b[A\x1b[A");
        decoder.screen.write(b"\x1b[?1h");
        assert_eq!(scroll(&mut decoder, 1), "\x1bOB");
        decoder.screen.write(b"\x1b[?1007l");
        assert_eq!(scroll(&mut decoder, 1), "");
        decoder.screen.write(b"\x1b[?1007h\x1b[?1000h");
        assert_eq!(scroll(&mut decoder, 1), "");
        decoder.screen.write(b"\x1b[?1000l");
        assert_eq!(scroll(&mut decoder, -1), "\x1bOA");
    }
}

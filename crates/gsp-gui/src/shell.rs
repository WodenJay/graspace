use crate::{
    keys::Draft,
    reading::{Metrics, Request, Response},
};
use anyhow::{Context, Result, bail};
use gsp_core::{Session, Sidebar};
use gsp_daemon::Client;
use gsp_herdr_client::{Connection, Output};
use gsp_terminal::{Frame, KeyPress, Screen};
use std::{
    env,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub struct Shell {
    pub session: Session,
    pub socket: PathBuf,
    pub live: bool,
}
impl Shell {
    fn home() -> Result<PathBuf> {
        Ok(env::var_os("GSP_DATA_DIR").map(PathBuf::from).unwrap_or(
            env::home_dir()
                .context("missing home directory")?
                .join(".graspace"),
        ))
    }
    pub fn open() -> Result<(Client, Sidebar, PathBuf)> {
        let home = Self::home()?;
        let connect = || {
            let client = Client::connect(&home).ok()?;
            let sessions = client.sidebar().ok()?;
            Some((client, sessions))
        };
        let (client, sessions) = if let Some(pair) = connect() {
            pair
        } else {
            let mut child = gsp_daemon::background_command(
                &env::current_exe()?
                    .with_file_name(format!("gsp-daemon{}", env::consts::EXE_SUFFIX)),
            );
            // The daemon's stdio is detached even when we started in a terminal.
            #[cfg(unix)]
            child.env("GSP_LOGIN_READY", "1");
            let mut child = child.spawn()?;
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(pair) = connect() {
                    thread::spawn(move || {
                        let _ = child.wait();
                    });
                    break pair;
                }
                if child.try_wait()?.is_some_and(|code| !code.success())
                    || Instant::now() >= deadline
                {
                    bail!("Could not start Graspace daemon");
                }
                thread::sleep(Duration::from_millis(25));
            }
        };
        #[cfg(all(debug_assertions, feature = "ui-smoke"))]
        if env::var_os("GSP_SMOKE").is_some()
            && sessions.rows.is_empty()
            && sessions.archived.is_empty()
            && !home.join("empty").exists()
        {
            let workspace = client.add_workspace(&env::current_dir()?)?;
            let session = client.create(workspace.id)?;
            client.organize(gsp_core::Organize::Select(session.id))?;
            return Ok((client.clone(), client.sidebar()?, home));
        }
        Ok((client, sessions, home))
    }
    pub fn start(
        self,
        grid: Grid,
        metrics: Metrics,
    ) -> (Sender<Input>, Latest, Receiver<Response>) {
        let (responses, events) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let latest = Latest::default();
        let slot = latest.clone();
        thread::spawn(move || {
            if let Err(error) = self.stream(grid, metrics, rx, &slot, responses) {
                *slot.lock().unwrap() = Some(Err(error));
            }
        });
        (tx, latest, events)
    }
    fn stream(
        self,
        grid: Grid,
        metrics: Metrics,
        rx: Receiver<Input>,
        slot: &Latest,
        responses: Sender<Response>,
    ) -> Result<()> {
        let saved = || -> Result<Screen> {
            let home = Self::home()?;
            let id = self.session.id;
            let mut previous: Option<Screen> = None;
            if self.session.agent.is_none() {
                for bytes in gsp_daemon::previous_shells(&home, id).flatten() {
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
            let bytes = gsp_daemon::saved_output(&home, id)?;
            if let Some(mut screen) = previous {
                screen
                    .append_snapshot(&bytes)
                    .map_err(anyhow::Error::from_boxed)?;
                Ok(screen)
            } else {
                Screen::from_snapshot(&bytes).map_err(anyhow::Error::from_boxed)
            }
        };
        let mut screen = if !self.live {
            saved()?
        } else if self.session.agent.is_none()
            && let Ok(mut previous) = saved()
        {
            previous.begin_shell().map_err(anyhow::Error::from_boxed)?;
            previous
        } else {
            Screen::new(grid.0, grid.1).map_err(anyhow::Error::from_boxed)?
        };
        screen
            .resize(grid.0, grid.1, metrics.width as u32, metrics.height as u32)
            .map_err(anyhow::Error::from_boxed)?;
        if !self.live {
            return read_saved(Decoder::new(screen, responses), rx, slot);
        }
        let home = Self::home()?;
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
        let mut viewer = connection.attach(&self.session.terminal, grid.0, grid.1)?;
        let mut decoder = Decoder::new(screen, responses);
        let mut resize: Option<(Grid, Metrics)> = None;
        let mut next = Instant::now();
        loop {
            // Drain output independently of the UI. Only complete frames can be skipped.
            let mut idle = false;
            for _ in 0..64 {
                match viewer.poll()? {
                    Some(Output::Bytes(bytes)) => decoder.screen.write(&bytes),
                    Some(Output::Closed) => return Ok(()),
                    None => {
                        idle = true;
                        break;
                    }
                }
            }
            if Instant::now() >= next {
                if let Some(frame) = decoder.screen.frame().map_err(anyhow::Error::from_boxed)? {
                    *slot.lock().unwrap() = Some(Ok(Arc::new(frame)));
                }
                next = Instant::now() + Duration::from_millis(16);
            }
            // One size at a time: output for an older size would tear in a newer grid.
            if !decoder.screen.awaiting_redraw()
                && let Some(((cols, rows), metrics)) = resize.take()
            {
                let _ = gsp_daemon::set_detached_size(&home, (cols, rows));
                viewer.resize(cols, rows)?;
                decoder
                    .handle(Input::Resize((cols, rows), metrics))
                    .map_err(anyhow::Error::from_boxed)?;
            }
            let timeout = if idle {
                Duration::from_millis(5)
            } else {
                Duration::ZERO
            };
            match rx.recv_timeout(timeout) {
                Ok(Input::Resize(grid, metrics)) => resize = Some((grid, metrics)),
                Ok(input) => {
                    let bytes = decoder.handle(input).map_err(anyhow::Error::from_boxed)?;
                    if !bytes.is_empty() {
                        viewer.input(&bytes)?;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(viewer.detach()?),
                Err(RecvTimeoutError::Timeout) => (),
            }
        }
    }
}
fn read_saved(mut decoder: Decoder, rx: Receiver<Input>, slot: &Latest) -> Result<()> {
    loop {
        if let Some(mut frame) = decoder.screen.frame().map_err(anyhow::Error::from_boxed)? {
            frame.cursor = None;
            frame.input_position = None;
            frame.mouse_tracking = false;
            *slot.lock().unwrap() = Some(Ok(Arc::new(frame)));
        }
        match rx.recv() {
            // No program is left to receive anything.
            Ok(input) => drop(decoder.handle(input).map_err(anyhow::Error::from_boxed)?),
            Err(_) => return Ok(()),
        }
    }
}

/// Applies input in the order the user made it. Only the screen knows whether
/// Ctrl+C copies or interrupts, so the unsent line is counted here too.
struct Decoder {
    screen: Screen,
    draft: Draft,
    responses: Sender<Response>,
}

impl Decoder {
    fn new(screen: Screen, responses: Sender<Response>) -> Self {
        Self {
            screen,
            draft: Draft::default(),
            responses,
        }
    }

    /// Returns what the program should receive.
    fn handle(
        &mut self,
        input: Input,
    ) -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
        let bytes = match input {
            Input::Theme(theme) => {
                self.screen.set_theme(theme)?;
                return Ok(vec![]);
            }
            Input::Resize((cols, rows), metrics) => {
                self.screen
                    .resize(cols, rows, metrics.width as u32, metrics.height as u32)?;
                return Ok(vec![]);
            }
            Input::Read(request) => {
                let bytes = request.handle(&mut self.screen, &self.responses)?;
                return Ok(bytes.unwrap_or_default());
            }
            Input::CopyOrInterrupt => {
                if let Some(text) = self.screen.copy()? {
                    let _ = self.responses.send(Response::Copy(text));
                    if !cfg!(target_os = "macos") {
                        self.screen.clear_selection()?;
                    }
                    return Ok(vec![]);
                }
                if cfg!(target_os = "macos") {
                    return Ok(vec![]);
                }
                return self.handle(Input::Key(KeyPress {
                    key: "c".into(),
                    control: true,
                    ..Default::default()
                }));
            }
            Input::Key(key) => {
                if self.draft.key(&key) {
                    let _ = self.responses.send(Response::Submitted);
                }
                self.screen.key(key)?
            }
            Input::Text(text) => {
                self.draft.text(&text);
                text.into_bytes()
            }
            Input::Paste(text) => {
                self.draft.text(&text);
                self.screen.paste(text)?
            }
            Input::Image(keys) => {
                self.draft.image();
                keys
            }
        };
        if !bytes.is_empty() {
            self.screen.follow_input()?;
        }
        Ok(bytes)
    }
}

pub type Grid = (u16, u16);
pub type Latest = Arc<Mutex<Option<Result<Arc<Frame>>>>>;
pub enum Input {
    Theme(gsp_core::Theme),
    Text(String),
    /// The keys that make the agent read an image from the clipboard.
    Image(Vec<u8>),
    Resize(Grid, Metrics),
    Read(Request),
    CopyOrInterrupt,
    Key(KeyPress),
    Paste(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{self, Act, Platform, State};
    use gpui_kit::{KeyDownEvent, Keystroke};

    const MACOS: bool = cfg!(target_os = "macos");
    const COPY: &str = if MACOS { "cmd-c" } else { "ctrl-c" };

    fn decoder() -> (Decoder, Receiver<Response>) {
        let (tx, rx) = mpsc::channel();
        (Decoder::new(Screen::new(20, 2).unwrap(), tx), rx)
    }

    /// Takes the same route as a key pressed in a live pane.
    fn press(decoder: &mut Decoder, keys: &'static str) -> Vec<u8> {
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
        let input = match keys::key(&event, state, platform) {
            Act::Copy => Input::CopyOrInterrupt,
            Act::Send(key) => Input::Key(key),
            act => panic!("{keys}: {act:?}"),
        };
        decoder.handle(input).unwrap()
    }

    #[test]
    fn an_interrupted_line_is_not_submitted() {
        let (mut decoder, responses) = decoder();
        decoder.handle(Input::Text("ls".into())).unwrap();
        assert_eq!(press(&mut decoder, "ctrl-c"), [3]);
        assert_eq!(press(&mut decoder, "enter"), b"\r");
        assert!(responses.try_recv().is_err());
    }

    #[test]
    fn copying_sends_nothing_and_keeps_the_unsent_line() {
        let (mut decoder, responses) = decoder();
        decoder.screen.write(b"selected");
        decoder.handle(Input::Text("ls".into())).unwrap();
        decoder.screen.press(1, 0, 2).unwrap();
        assert!(press(&mut decoder, COPY).is_empty());
        assert!(matches!(responses.try_recv(), Ok(Response::Copy(s)) if s == "selected"));
        assert_eq!(decoder.screen.copy().unwrap().is_some(), MACOS);
        decoder.screen.clear_selection().unwrap();
        if MACOS {
            assert!(
                press(&mut decoder, COPY).is_empty(),
                "Cmd+C never interrupts"
            );
        }
        press(&mut decoder, "enter");
        assert!(matches!(responses.try_recv(), Ok(Response::Submitted)));
    }
}

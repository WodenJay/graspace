use crate::reading::{Metrics, Request, Response};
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
            return read_saved(screen, rx, slot, responses);
        }
        let home = Self::home()?;
        // herdr-core applies this once the pane closes. Without it, the program
        // redraws for a default size and then again when the pane reopens.
        let _ = gsp_daemon::set_detached_size(&home, grid);
        let mut connection = Connection::connect(&self.socket)?;
        if self.session.running_agent().is_some() {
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
        let mut resize: Option<(Grid, Metrics)> = None;
        let mut next = Instant::now();
        loop {
            // Drain output independently of the UI. Only complete frames can be skipped.
            let mut idle = false;
            for _ in 0..64 {
                match viewer.poll()? {
                    Some(Output::Bytes(bytes)) => screen.write(&bytes),
                    Some(Output::Closed) => return Ok(()),
                    None => {
                        idle = true;
                        break;
                    }
                }
            }
            if Instant::now() >= next {
                if let Some(frame) = screen.frame().map_err(anyhow::Error::from_boxed)? {
                    *slot.lock().unwrap() = Some(Ok(Arc::new(frame)));
                }
                next = Instant::now() + Duration::from_millis(16);
            }
            // One size at a time: output for an older size would tear in a newer grid.
            if !screen.awaiting_redraw()
                && let Some(((cols, rows), metrics)) = resize.take()
            {
                let _ = gsp_daemon::set_detached_size(&home, (cols, rows));
                viewer.resize(cols, rows)?;
                screen
                    .resize(cols, rows, metrics.width as u32, metrics.height as u32)
                    .map_err(anyhow::Error::from_boxed)?;
            }
            let timeout = if idle {
                Duration::from_millis(5)
            } else {
                Duration::ZERO
            };
            match rx.recv_timeout(timeout) {
                Ok(Input::Theme(theme)) => {
                    screen.set_theme(theme).map_err(anyhow::Error::from_boxed)?
                }
                Ok(Input::Bytes(bytes)) => {
                    screen.follow_input().map_err(anyhow::Error::from_boxed)?;
                    viewer.input(&bytes)?;
                }
                Ok(Input::Read(request)) => {
                    if let Some(bytes) = request
                        .handle(&mut screen, &responses)
                        .map_err(anyhow::Error::from_boxed)?
                        && !bytes.is_empty()
                    {
                        viewer.input(&bytes)?;
                    }
                }

                Ok(Input::Key(key)) => {
                    let bytes = screen.key(key).map_err(anyhow::Error::from_boxed)?;
                    if !bytes.is_empty() {
                        screen.follow_input().map_err(anyhow::Error::from_boxed)?;
                        viewer.input(&bytes)?;
                    }
                }
                Ok(Input::Paste(text)) => {
                    screen.follow_input().map_err(anyhow::Error::from_boxed)?;
                    viewer.input(&screen.paste(text).map_err(anyhow::Error::from_boxed)?)?
                }
                Ok(Input::Resize(grid, metrics)) => resize = Some((grid, metrics)),
                Err(RecvTimeoutError::Disconnected) => return Ok(viewer.detach()?),
                Err(RecvTimeoutError::Timeout) => (),
            }
        }
    }
}
fn read_saved(
    mut screen: Screen,
    rx: Receiver<Input>,
    slot: &Latest,
    responses: Sender<Response>,
) -> Result<()> {
    loop {
        if let Some(mut frame) = screen.frame().map_err(anyhow::Error::from_boxed)? {
            frame.cursor = None;
            frame.input_position = None;
            frame.mouse_tracking = false;
            *slot.lock().unwrap() = Some(Ok(Arc::new(frame)));
        }
        match rx.recv() {
            Ok(Input::Theme(theme)) => {
                screen.set_theme(theme).map_err(anyhow::Error::from_boxed)?
            }
            Ok(Input::Resize((cols, rows), metrics)) => screen
                .resize(cols, rows, metrics.width as u32, metrics.height as u32)
                .map_err(anyhow::Error::from_boxed)?,
            Ok(Input::Read(request)) => {
                request
                    .handle(&mut screen, &responses)
                    .map_err(anyhow::Error::from_boxed)?;
            }
            Ok(_) => (),
            Err(_) => return Ok(()),
        }
    }
}

pub type Grid = (u16, u16);
pub type Latest = Arc<Mutex<Option<Result<Arc<Frame>>>>>;
pub enum Input {
    Theme(gsp_core::Theme),
    Bytes(Vec<u8>),
    Resize(Grid, Metrics),
    Read(Request),
    Key(KeyPress),
    Paste(String),
}

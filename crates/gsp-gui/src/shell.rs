use crate::render::{HEIGHT, WIDTH};
use anyhow::{Context, Result, bail};
use gsp_core::Session;
use gsp_daemon::Client;
use gsp_herdr_client::{Connection, Output};
use gsp_terminal::{Frame, KeyPress, Screen};
use std::{
    env,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub struct Shell {
    pub session: Session,
    socket: PathBuf,
}
impl Shell {
    pub fn open() -> Result<(Self, gsp_daemon::upgrade::WindowLease)> {
        let home = env::var_os("GSP_DATA_DIR").map(PathBuf::from).unwrap_or(
            env::home_dir()
                .context("missing home directory")?
                .join(".graspace"),
        );
        let connect = || {
            let client = Client::connect(&home).ok()?;
            let sessions = client.sessions().ok()?;
            Some((client, sessions))
        };
        let (client, sessions) = if let Some(pair) = connect() {
            pair
        } else {
            let mut command = Command::new(
                env::current_exe()?
                    .with_file_name(format!("gsp-daemon{}", env::consts::EXE_SUFFIX)),
            );
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
            let mut child = command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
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
        let live = Connection::connect(&client.socket)?.live_terminals()?;
        let session = match sessions
            .into_iter()
            .rev()
            .find(|s| live.contains(&s.terminal))
        {
            Some(session) => session,
            None => client.create(&env::current_dir()?)?,
        };
        Ok((
            Self {
                session,
                socket: client.socket,
            },
            gsp_daemon::upgrade::WindowLease::acquire(&home)?,
        ))
    }
    pub fn start(self, grid: Grid) -> (Sender<Input>, Latest) {
        let (tx, rx) = mpsc::channel();
        let latest = Latest::default();
        let slot = latest.clone();
        thread::spawn(move || {
            if let Err(error) = self.stream(grid, rx, &slot) {
                *slot.lock().unwrap() = Some(Err(error));
            }
        });
        (tx, latest)
    }
    fn stream(self, grid: Grid, rx: Receiver<Input>, slot: &Latest) -> Result<()> {
        let mut viewer =
            Connection::connect(&self.socket)?.attach(&self.session.terminal, grid.0, grid.1)?;
        let mut screen = Screen::new(grid.0, grid.1).map_err(anyhow::Error::from_boxed)?;
        let mut next = Instant::now();
        loop {
            // Drain output independently of the UI. Only complete frames can be skipped.
            let mut idle = false;
            for _ in 0..64 {
                match viewer.poll()? {
                    Some(Output::Bytes(bytes)) => screen.write(&bytes),
                    Some(Output::Closed) => bail!("Shell exited"),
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
            let timeout = if idle {
                Duration::from_millis(5)
            } else {
                Duration::ZERO
            };
            match rx.recv_timeout(timeout) {
                Ok(Input::Bytes(bytes)) => viewer.input(&bytes)?,
                Ok(Input::Key(key)) => {
                    let bytes = screen.key(key).map_err(anyhow::Error::from_boxed)?;
                    if !bytes.is_empty() {
                        viewer.input(&bytes)?;
                    }
                }
                Ok(Input::Paste(text)) => {
                    viewer.input(&screen.paste(text).map_err(anyhow::Error::from_boxed)?)?
                }
                Ok(Input::Resize((cols, rows))) => {
                    viewer.resize(cols, rows)?;
                    screen
                        .resize(cols, rows, WIDTH as u32, HEIGHT as u32)
                        .map_err(anyhow::Error::from_boxed)?;
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(viewer.detach()?),
                Err(RecvTimeoutError::Timeout) => (),
            }
        }
    }
}
pub type Grid = (u16, u16);
pub type Latest = Arc<Mutex<Option<Result<Arc<Frame>>>>>;
pub enum Input {
    Bytes(Vec<u8>),
    Key(KeyPress),
    Paste(String),
    Resize(Grid),
}

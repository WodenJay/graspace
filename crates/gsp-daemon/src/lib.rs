mod backend;
mod cleanup;
mod conversations;
mod settings;
mod updates;
pub use updates::install_update;
pub mod upgrade;
use backend::Backend;
use gsp_core::{Organization, Organize, Reply, Request, Response, Session, SessionRow, Sidebar};
use gsp_herdr_client::Connection;
use interprocess::local_socket::{GenericFilePath, ListenerOptions, Stream, prelude::*};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

fn receive(stream: &mut Stream) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > 16 * 1024 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn send(stream: &mut Stream, bytes: Vec<u8>) -> io::Result<()> {
    stream.write_all(&(bytes.len() as u32).to_le_bytes())?;
    stream.write_all(&bytes)
}

#[must_use]
pub struct Viewing {
    _stream: Stream,
}

#[derive(Clone)]
pub struct Client {
    address: PathBuf,
    pub socket: PathBuf,
}
impl Client {
    pub fn connect(home: &Path) -> io::Result<Self> {
        let (address, socket) =
            postcard::from_bytes(&fs::read(home.join("daemon.addr"))?).map_err(io::Error::other)?;
        Ok(Self { address, socket })
    }
    fn request(&self, request: Request) -> io::Result<Reply> {
        Ok(self.exchange(request)?.0)
    }
    fn exchange(&self, request: Request) -> io::Result<(Reply, Stream)> {
        let mut stream = Stream::connect(self.address.as_path().to_fs_name::<GenericFilePath>()?)?;
        send(
            &mut stream,
            postcard::to_stdvec(&request).map_err(io::Error::other)?,
        )?;
        let response: Response =
            postcard::from_bytes(&receive(&mut stream)?).map_err(io::Error::other)?;
        Ok((response.map_err(io::Error::other)?, stream))
    }
    /// Keep this connection open only while a focused window shows the pane.
    pub fn viewing(&self, id: u64) -> io::Result<Viewing> {
        let (_, stream) = self.exchange(Request::Viewing(id))?;
        Ok(Viewing { _stream: stream })
    }
    pub fn sessions(&self) -> io::Result<Vec<Session>> {
        match self.request(Request::Sessions)? {
            Reply::Sessions(rows) => Ok(rows),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn create(&self, workspace: &Path) -> io::Result<Session> {
        match self.request(Request::Create(workspace.to_owned()))? {
            Reply::Created(row) => Ok(row),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn create_agent(&self, workspace: &Path) -> io::Result<Session> {
        match self.request(Request::CreateAgent(workspace.to_owned()))? {
            Reply::Created(row) => Ok(row),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn sidebar(&self) -> io::Result<Sidebar> {
        match self.request(Request::Sidebar)? {
            Reply::Sidebar(rows) => Ok(rows),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn reopen(&self, id: u64) -> io::Result<Session> {
        self.reopen_with_defaults(id, false)?
            .ok_or_else(|| io::ErrorKind::PermissionDenied.into())
    }
    pub fn reopen_with_defaults(&self, id: u64, confirmed: bool) -> io::Result<Option<Session>> {
        match self.request(Request::Reopen { id, confirmed })? {
            Reply::Created(row) => Ok(Some(row)),
            Reply::ConfirmDefaults => Ok(None),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn activity(&self, id: u64) -> io::Result<()> {
        match self.request(Request::Activity(id))? {
            Reply::Updated => Ok(()),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn organize(&self, change: Organize) -> io::Result<()> {
        match self.request(Request::Organize(change))? {
            Reply::Updated => Ok(()),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn take_notification(&self) -> io::Result<Option<gsp_core::Notification>> {
        match self.request(Request::TakeNotification)? {
            Reply::Notification(value) => Ok(value),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    /// False asks the caller to confirm stopping ongoing work.
    pub fn archive(&self, id: u64, confirmed: bool) -> io::Result<bool> {
        match self.request(Request::Archive { id, confirmed })? {
            Reply::Updated => Ok(true),
            Reply::ConfirmArchive => Ok(false),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn activate(&self, target: gsp_core::Activation) -> io::Result<()> {
        self.request(Request::Activate(target))?;
        Ok(())
    }
    pub fn take_activation(&self) -> io::Result<Option<gsp_core::Activation>> {
        match self.request(Request::TakeActivation)? {
            Reply::Activation(value) => Ok(value),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    /// Zero means the daemon stopped. Otherwise confirm before calling quit_all.
    pub fn request_quit(&self) -> io::Result<usize> {
        match self.request(Request::RequestQuit)? {
            Reply::ConfirmQuit(n) => Ok(n),
            Reply::Stopped => Ok(0),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn quit_all(&self) -> io::Result<()> {
        match self.request(Request::QuitAll)? {
            Reply::Stopped => Ok(()),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

fn save(path: &Path, bytes: Vec<u8>) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

#[cfg(windows)]
fn socket(home: &Path) -> io::Result<PathBuf> {
    let name = tempfile::Builder::new()
        .prefix("graspace-")
        .rand_bytes(24)
        .tempfile_in(home)?;
    Ok(Path::new(r"\\.\pipe").join(name.path().file_name().unwrap()))
}
#[cfg(unix)]
fn socket(home: &Path) -> io::Result<PathBuf> {
    Ok(home.join("daemon.sock"))
}

mod tray;

pub fn run(home: &Path) -> io::Result<()> {
    if std::env::var_os("GSP_DATA_DIR").is_some() || std::env::var_os("GSP_SMOKE").is_some() {
        return serve(home, || {});
    }
    tray::run(home)
}

fn serve(home: &Path, ready: impl FnOnce()) -> io::Result<()> {
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
    dir.recursive(true).create(home)?;
    let lock = fs::File::create(home.join("daemon.lock"))?;
    match lock.try_lock() {
        Ok(()) => (),
        Err(fs::TryLockError::WouldBlock) => return Ok(()),
        Err(fs::TryLockError::Error(e)) => return Err(e),
    }
    let address = socket(home)?;
    #[cfg(unix)]
    let _ = fs::remove_file(&address);
    let listener = ListenerOptions::new()
        .name(address.as_path().to_fs_name::<GenericFilePath>()?)
        .create_sync()?;
    let records = home.join("sessions");
    let mut organization = Organization::default();
    let mut sessions: Vec<Session> = match fs::read(&records) {
        Ok(mut bytes) if matches!(bytes.get(..4), Some(b"GSP2" | b"GSP3" | b"GSP4" | b"GSP5")) => {
            if bytes.starts_with(b"GSP2") {
                // GSP2 had neither the archive set nor activity timestamps.
                bytes.extend([0, 0]);
            }
            if matches!(&bytes[..4], b"GSP2" | b"GSP3") {
                bytes.push(0); // No remembered selection.
            }
            if !bytes.starts_with(b"GSP5") {
                bytes.push(0); // No acknowledged turns.
            }
            let (rows, labels) = postcard::from_bytes(&bytes[4..]).map_err(io::Error::other)?;
            organization = labels;
            rows
        }
        Ok(bytes) => match bytes.strip_prefix(b"GSP1") {
            Some(data) => postcard::from_bytes(data).map_err(io::Error::other)?,
            None => postcard::from_bytes::<Vec<(u64, PathBuf, String)>>(&bytes)
                .map_err(io::Error::other)?
                .into_iter()
                .map(|(id, workspace, terminal)| Session {
                    id,
                    workspace,
                    terminal,
                    agent: None,
                })
                .collect(),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let persist = |rows: &[Session], labels: &Organization| {
        let bytes = postcard::to_stdvec(&(rows, labels)).map_err(io::Error::other)?;
        save(&records, [b"GSP5".as_slice(), &bytes].concat())
    };
    let mut settings = settings::load(home)?;
    let mut updates = updates::Checker::new(home);
    let mut backend = Backend::start(home, || {
        if sessions.iter().any(|s| !s.terminal.is_empty()) {
            organization.completed.clear();
            for session in &mut sessions {
                session.terminal.clear();
                if let Some(agent) = &mut session.agent {
                    agent.reporter = None;
                    agent.duplicate = None;
                }
            }
            persist(&sessions, &organization)?;
        }
        Ok(())
    })?;
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if std::env::var_os("GSP_SMOKE").is_some()
        && sessions.is_empty()
        && home.join("session-list").is_file()
    {
        // Missing terminal IDs model ended sessions; empty IDs would launch shells on selection.
        sessions.extend((1..=500).map(|id| Session {
            id,
            workspace: home.join(format!("Session {id}")),
            terminal: format!("ended-{id}"),
            agent: None,
        }));
    }
    save(
        &home.join("daemon.addr"),
        postcard::to_stdvec(&(&address, &backend.socket)).map_err(io::Error::other)?,
    )?;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let tx = tx.clone();
            thread::spawn(move || {
                if let Ok(bytes) = receive(&mut stream)
                    && let Ok(request) = postcard::from_bytes::<Request>(&bytes)
                {
                    let _ = tx.send((stream, request));
                }
            });
        }
    });
    ready();
    let mut activation = None;
    let mut observers = conversations::Observers::default();
    if sessions.iter().any(|s| !s.terminal.is_empty()) {
        let live = Connection::connect(&backend.socket)?.live_terminals()?;
        for session in &sessions {
            if live.contains_key(&session.terminal) {
                observers.attach(&backend.socket, &session.terminal)?;
            }
        }
    }

    cleanup::start();
    loop {
        updates.tick();
        observers.drain(&backend, &mut sessions, &mut organization, &persist)?;
        if !settings.notifications {
            observers.notifications.clear();
        }
        let (mut stream, request) = match rx.recv_timeout(std::time::Duration::from_millis(20)) {
            Ok(item) => item,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let mut viewing = None;
        let record_launch = |backend: &Backend,
                             observers: &mut conversations::Observers,
                             session: &Session,
                             next: &[Session],
                             labels: &gsp_core::Organization| {
            if let Err(error) = observers
                .attach(&backend.socket, &session.terminal)
                .and_then(|()| persist(next, labels))
            {
                backend.stop_session(session, true)?;
                return Err(error);
            }
            Ok(Reply::Created(session.clone()))
        };
        let result: io::Result<Reply> = (|| match request {
            Request::Sessions => Ok(Reply::Sessions(sessions.iter().rev().cloned().collect())),
            Request::Organize(change) => {
                let mut next = organization.clone();
                next.apply(change, &sessions).map_err(io::Error::other)?;
                persist(&sessions, &next)?;
                organization = next;
                Ok(Reply::Updated)
            }
            Request::TakeNotification => {
                Ok(Reply::Notification(observers.notifications.pop_front()))
            }
            Request::Activate(target) => {
                activation = Some(target);
                Ok(Reply::Updated)
            }
            Request::TakeActivation => Ok(Reply::Activation(activation.take())),
            Request::Shells => Ok(Reply::Shells(settings::shells())),
            Request::Settings => Ok(Reply::Settings(settings.clone())),
            Request::Updates => Ok(Reply::Updates(updates.state.clone())),
            Request::InstallUpdate(version) => {
                updates.install(&version)?;
                Ok(Reply::Updates(updates.state.clone()))
            }
            Request::CheckForUpdates => {
                updates.check();
                Ok(Reply::Updates(updates.state.clone()))
            }
            Request::SetAutomaticUpdates(enabled) => {
                updates.set_automatic(home, enabled)?;
                Ok(Reply::Updates(updates.state.clone()))
            }
            Request::SetSettings(next) => {
                settings::store(home, &next)?;
                settings = next;
                Ok(Reply::Updated)
            }
            Request::Sidebar => {
                let mut live = Connection::connect(&backend.socket)?.live_terminals()?;
                let rows = sessions
                    .iter()
                    .rev()
                    .map(|session| {
                        let command = live.remove(&session.terminal);
                        SessionRow {
                            session: session.clone(),
                            live: command.is_some(),
                            updated: organization.updated(session.id),
                            status: if command.is_some() {
                                observers.status(session)
                            } else {
                                gsp_core::Status::None
                            },
                            label: organization.label(session.id),
                            command: command.and_then(|t| t.command),
                        }
                    })
                    .collect();
                Ok(Reply::Sidebar(organization.sidebar(rows)))
            }
            Request::Archive { id, confirmed } => {
                let mut next = sessions.clone();
                let session = next
                    .iter_mut()
                    .find(|s| s.id == id)
                    .ok_or(io::ErrorKind::NotFound)?;
                if !backend.stop_session(session, confirmed)? {
                    return Ok(Reply::ConfirmArchive);
                }
                session.terminal.clear();
                let mut labels = organization.clone();
                labels.set_archived(id, true);
                persist(&next, &labels)?;
                sessions = next;
                organization = labels;
                Ok(Reply::Updated)
            }
            Request::Reopen { id, confirmed } => {
                let mut next = sessions.clone();
                let session = next
                    .iter_mut()
                    .find(|s| s.id == id)
                    .ok_or(io::ErrorKind::NotFound)?;
                if Connection::connect(&backend.socket)?
                    .live_terminals()?
                    .contains_key(&session.terminal)
                {
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
                // Dropping launch restrictions can grant additional tools.
                if let Some(agent) = &mut session.agent
                    && agent.restricted
                {
                    if !confirmed {
                        return Ok(Reply::ConfirmDefaults);
                    }
                    agent.restricted = false;
                }
                // Keep the restored row available for retry even if its workspace is missing.
                let mut labels = organization.clone();
                if labels.set_archived(id, false) {
                    persist(&sessions, &labels)?;
                    organization = labels;
                }
                session.terminal = backend.create(
                    &session.workspace,
                    session.agent.as_ref(),
                    settings.shell.as_deref(),
                )?;
                if let Some(agent) = &mut session.agent {
                    agent.launch = gsp_core::Launch::Direct;
                    agent.reporter = None;
                    agent.duplicate = None;
                }
                let session = session.clone();
                let mut labels = organization.clone();
                labels.completed.remove(&id);
                let reply = record_launch(&backend, &mut observers, &session, &next, &labels)?;
                organization = labels;
                sessions = next;
                Ok(reply)
            }
            Request::Viewing(id) => {
                let session = sessions
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or(io::ErrorKind::NotFound)?;
                if let Some(done) = organization.completed.get(&id)
                    && done.unread
                {
                    let mut labels = organization.clone();
                    labels.completed.get_mut(&id).unwrap().unread = false;
                    persist(&sessions, &labels)?;
                    organization = labels;
                }
                viewing = Some(observers.viewing(session)?);
                Ok(Reply::Updated)
            }
            Request::Activity(id) => {
                let index = sessions
                    .iter()
                    .position(|s| s.id == id)
                    .ok_or(io::ErrorKind::NotFound)?;
                // Only shells need a submitted-line hint from the GUI. Agent menus,
                // commands and queued prompts can all consume Enter without sending.
                if sessions[index]
                    .agent
                    .as_ref()
                    .is_some_and(|a| a.launch != gsp_core::Launch::Returned)
                {
                    return Ok(Reply::Updated);
                }
                let mut next = sessions.clone();
                next[index..].rotate_left(1);
                let mut labels = organization.clone();
                labels.touch(id);
                persist(&next, &labels)?;
                sessions = next;
                organization = labels;
                Ok(Reply::Updated)
            }
            Request::Create(ref workspace) | Request::CreateAgent(ref workspace) => {
                let agent = matches!(request, Request::CreateAgent(_)).then(Default::default);
                let terminal =
                    backend.create(workspace, agent.as_ref(), settings.shell.as_deref())?;
                let session = Session {
                    id: conversations::next_id(&sessions),
                    workspace: workspace.clone(),
                    terminal,
                    agent,
                };
                let mut labels = organization.clone();
                labels.touch(session.id);
                let mut next = sessions.clone();
                next.push(session.clone());
                let reply = record_launch(&backend, &mut observers, &session, &next, &labels)?;
                sessions = next;
                organization = labels;
                Ok(reply)
            }
            // Unlike Quit All, release only the daemon and its observers.
            Request::PrepareUpgrade => Ok(Reply::Stopped),
            Request::RequestQuit | Request::QuitAll => {
                if matches!(request, Request::RequestQuit) {
                    let n = backend.running(&sessions)?;
                    if n > 0 {
                        return Ok(Reply::ConfirmQuit(n));
                    }
                }
                backend.stop(&sessions)?;
                Ok(Reply::Stopped)
            }
        })();
        let stopped = matches!(result, Ok(Reply::Stopped));
        let response = result.map_err(|e| e.to_string());
        let _ = send(
            &mut stream,
            postcard::to_stdvec(&response).map_err(io::Error::other)?,
        );
        if let Some(view) = viewing {
            // EOF also releases the view if the GUI crashes.
            thread::spawn(move || {
                let _ = stream.read_exact(&mut [0]);
                drop(view);
            });
        }
        if stopped {
            break;
        }
    }
    Ok(())
}

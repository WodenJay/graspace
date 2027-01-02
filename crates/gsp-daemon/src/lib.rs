mod backend;
mod login;
pub use login::login_ready;
#[cfg(unix)]
pub use login::prepare_desktop_environment;
mod output;
pub use output::{previous_shells, saved_output};
mod cleanup;
mod conversations;
mod files;
mod foreground;
mod git;
mod terminal_path;
pub use files::{
    Files,
    tabs::{OpenTab, Tabs},
};
mod history;
mod places;
mod records;
mod sessions;
mod settings;
pub use settings::executable;
#[cfg(all(debug_assertions, feature = "ui-smoke"))]
mod smoke;
mod sound;
mod storage;
pub use storage::FILES as STORED_FILES;
mod updates;
pub use updates::install_update;
pub mod uninstall;
pub mod upgrade;
pub mod window;
use backend::Backend;
pub use backend::set_detached_size;
use gsp_core::{Organize, Reply, Request, Response, Session, Sidebar};
use interprocess::local_socket::{GenericFilePath, ListenerOptions, Stream, prelude::*};
use sessions::Sessions;
use std::{
    collections::VecDeque,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

pub fn background_command(path: &Path) -> std::process::Command {
    let command = upgrade::hidden(path);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe extern "C" {
            fn setsid() -> i32;
        }
        // The test supervisor kills its whole process group on interruption.
        if std::env::var_os("GSP_TEST_ROOT").is_none() {
            let mut command = command;
            // SAFETY: setsid is async-signal-safe. Keep the launch terminal's
            // Ctrl+C and hangup signals out of both background processes.
            unsafe {
                command.pre_exec(|| {
                    if setsid() == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            return command;
        }
    }
    command
}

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
        let (bytes, stream) = self.exchange_bytes(request)?;
        let response: Response = postcard::from_bytes(&bytes).map_err(io::Error::other)?;
        Ok((response?, stream))
    }
    fn exchange_bytes(&self, request: Request) -> io::Result<(Vec<u8>, Stream)> {
        let connect = || Stream::connect(self.address.as_path().to_fs_name::<GenericFilePath>()?);
        let connection = connect();
        // On immediate reopen, the old window may still own the last pipe
        // instance. Retry only the connection, never an issued command.
        #[cfg(windows)]
        let connection = {
            let mut result = connection;
            for _ in 0..20 {
                if !matches!(&result, Err(err) if err.raw_os_error() == Some(231)) {
                    break;
                }
                thread::sleep(std::time::Duration::from_millis(5));
                result = connect();
            }
            result
        };
        let mut stream = connection?;
        send(
            &mut stream,
            postcard::to_stdvec(&request).map_err(io::Error::other)?,
        )?;
        Ok((receive(&mut stream)?, stream))
    }
    /// A rollback waits for the previous daemon, which can describe sessions
    /// differently. Any complete reply shows that it serves requests.
    fn answers(&self) -> bool {
        self.exchange_bytes(Request::Sessions).is_ok()
    }
    /// Keep this connection open only while a focused window shows the pane.
    pub fn viewing(&self, id: u64) -> io::Result<Viewing> {
        let (_, stream) = self.exchange(Request::Viewing(id))?;
        Ok(Viewing { _stream: stream })
    }
    /// Hands over or asks for the login shell's exports, then waits for the PATH
    /// agents start with. None if this window can rely on its own.
    pub fn login_path(&self) -> io::Result<Option<std::ffi::OsString>> {
        let Some(offer) = login::offer() else {
            return Ok(None);
        };
        match self.request(Request::LoginEnvironment(offer))? {
            Reply::LoginPath(path) => Ok(path),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn sessions(&self) -> io::Result<Vec<Session>> {
        match self.request(Request::Sessions)? {
            Reply::Sessions(rows) => Ok(rows),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn add_workspace(&self, path: &Path) -> io::Result<gsp_core::Workspace> {
        match self.request(Request::AddWorkspace(path.to_owned()))? {
            Reply::Workspace(workspace) => Ok(workspace),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn create(&self, workspace: u64) -> io::Result<Session> {
        match self.request(Request::Create(workspace))? {
            Reply::Created(row) => Ok(row),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn create_agent(&self, workspace: u64, kind: gsp_core::AgentKind) -> io::Result<Session> {
        match self.request(Request::CreateAgent(workspace, kind))? {
            Reply::Created(row) => Ok(row),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn open_conversation(
        &self,
        workspace: u64,
        kind: gsp_core::AgentKind,
        id: &str,
    ) -> io::Result<Session> {
        match self.request(Request::OpenConversation(workspace, kind, id.to_owned()))? {
            Reply::Created(session) => Ok(session),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn diff(
        &self,
        workspace: u64,
        key: gsp_core::Selection,
        group: String,
        path: String,
    ) -> io::Result<Option<gsp_core::Diff>> {
        match self.request(Request::Diff(workspace, key, group, path))? {
            Reply::Diff(data) => Ok(data),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn details(
        &self,
        workspace: u64,
        key: gsp_core::Selection,
    ) -> io::Result<Option<gsp_core::Details>> {
        match self.request(Request::Details(workspace, key))? {
            Reply::Details(data) => Ok(data),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn graph(&self, workspace: u64, limit: usize) -> io::Result<Option<gsp_core::Graph>> {
        match self.request(Request::Graph(workspace, limit))? {
            Reply::Graph(graph) => Ok(graph),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn conversations(
        &self,
        workspace: u64,
    ) -> io::Result<Option<Vec<gsp_core::PastConversation>>> {
        match self.request(Request::Conversations(workspace))? {
            Reply::Conversations(rows) => Ok(rows),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn usage(&self) -> io::Result<gsp_core::Usage> {
        match self.request(Request::Usage)? {
            Reply::Usage(usage) => Ok(usage),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn history_folders(&self) -> io::Result<Option<Vec<gsp_core::HistoryFolder>>> {
        match self.request(Request::HistoryFolders)? {
            Reply::HistoryFolders(folders) => Ok(folders),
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
        self.archive_request(Request::Archive { id, confirmed })
    }
    pub fn archive_workspace(&self, id: u64, confirmed: bool) -> io::Result<bool> {
        self.archive_request(Request::ArchiveWorkspace { id, confirmed })
    }
    fn archive_request(&self, request: Request) -> io::Result<bool> {
        match self.request(request)? {
            Reply::Updated => Ok(true),
            Reply::ConfirmArchive => Ok(false),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn remove(
        &self,
        target: gsp_core::ListTarget,
        confirmed: bool,
    ) -> io::Result<gsp_core::Removal> {
        match self.request(Request::Remove { target, confirmed })? {
            Reply::Removal(result) => Ok(result),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn undo_remove(&self, id: u64) -> io::Result<()> {
        self.request(Request::UndoRemove(id))?;
        Ok(())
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
    save_with(path, |file| file.write_all(&bytes))
}

fn save_with<T>(path: &Path, write: impl FnOnce(&mut fs::File) -> io::Result<T>) -> io::Result<T> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    let result = write(tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(result)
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
        #[cfg(target_os = "macos")]
        if std::env::var("GSP_TEST_BUNDLE").as_deref() == Ok("reopen") {
            return tray::run(home, true);
        }
        return serve(home, || {}, std::time::Instant::now, |_, _| {});
    }
    tray::run(home, false)
}

fn create_home(home: &Path) -> io::Result<()> {
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
    dir.recursive(true).create(home)
}

pub fn serve(
    home: &Path,
    ready: impl FnOnce(),
    clock: impl Fn() -> std::time::Instant,
    mut play: impl FnMut(&'static [u8], mpsc::Sender<std::time::Instant>),
) -> io::Result<()> {
    create_home(home)?;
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
    output::validate(home, &lock)?;
    files::tabs::load(home)?;
    let mut settings = settings::load(home)?;
    let mut updates = updates::Checker::new(home)?;
    let conversations = gsp_agents::Conversations::from_env();
    let history = history::History::start(home, conversations.clone())?;
    let mut sessions = Sessions::start(home, conversations)?;
    save(
        &home.join("daemon.addr"),
        postcard::to_stdvec(&(&address, sessions.socket())).map_err(io::Error::other)?,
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
    // Exercise rollback after adopting the new core, before answering any RPC.
    #[cfg(feature = "upgrade-fixture")]
    if std::env::var("GSP_TEST_FAIL_AFTER_HANDOFF").as_deref() == Ok("1") {
        gsp_herdr_client::Connection::connect(sessions.socket())?.pid()?;
        fs::write(home.join("adopted-core"), [])?;
        return Err(io::Error::other("fixture failed after core handoff"));
    }
    let mut graphs = git::Cache::default();
    let mut activation = None;
    let mut notifications = VecDeque::new();
    let mut cooldown = sound::Cooldown::default();
    sessions.resume()?;

    cleanup::start();
    let mut login = login::late();
    let mut awaiting_login: Vec<Stream> = Vec::new();
    loop {
        updates.tick();
        if let Some(found) = login.poll() {
            gsp_agents::environment::adopt(found);
            // The exports can move where agents keep their conversations.
            let conversations = gsp_agents::Conversations::from_env();
            history.follow(conversations.clone());
            sessions.follow(conversations);
        }
        if !login.loading() {
            for mut stream in awaiting_login.drain(..) {
                let path = (!login.missing())
                    .then(|| gsp_agents::environment::var_os("PATH"))
                    .flatten();
                let response = Response::Ok(Reply::LoginPath(path));
                let _ = send(&mut stream, postcard::to_stdvec(&response).unwrap());
            }
        }
        let alerts = sessions.observe(std::time::Instant::now(), settings.shell.as_deref());
        if alerts.sound && settings.notification_sounds {
            cooldown.request(clock(), &mut play);
        }
        notifications.extend(alerts.desktop);
        if !settings.notifications {
            notifications.clear();
        }
        let (mut stream, request) = match rx.recv_timeout(std::time::Duration::from_millis(20)) {
            Ok(item) => item,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if let Request::TerminalPath(id, paths) = request {
            let roots = sessions.workspaces();
            let origin = sessions.path_origin(id);
            thread::spawn(move || {
                let link = origin.and_then(|(session, used)| {
                    terminal_path::resolve(&session, &used, roots, &paths)
                });
                let response = Response::Ok(Reply::TerminalPath(link));
                let _ = send(&mut stream, postcard::to_stdvec(&response).unwrap());
            });
            continue;
        }
        if let Request::LoginEnvironment(offered) = request {
            login.ask(offered);
            awaiting_login.push(stream);
            continue;
        }
        if matches!(request, Request::Files) {
            let roots = sessions.workspaces();
            let home = home.to_owned();
            thread::spawn(move || {
                let _ = files::serve(stream, roots, &home);
            });
            continue;
        }
        let mut viewing = None;
        let result: io::Result<Reply> = (|| match request {
            #[cfg(all(debug_assertions, feature = "ui-smoke"))]
            _ if let Some(reply) = smoke::overview(&request, home) => Ok(reply),
            Request::OpenConversation(workspace, kind, id) => Ok(Reply::Created(
                sessions.open_conversation(&history, workspace, kind, id)?,
            )),
            Request::Diff(id, key, group, path) => Ok(Reply::Diff(graphs.diff(
                sessions.directory(id)?,
                key,
                group,
                path,
            )?)),
            Request::Details(id, key) => Ok(Reply::Details(
                graphs.details(sessions.directory(id)?, key)?,
            )),
            Request::Graph(id, limit) => {
                let mut graph = graphs.get(sessions.directory(id)?, limit);
                if let Some(gsp_core::Graph::Ready(repo)) = &mut graph {
                    sessions.place_sessions(id, &mut repo.trees);
                }
                Ok(Reply::Graph(graph))
            }
            Request::Conversations(id) => {
                Ok(Reply::Conversations(sessions.conversations(&history, id)?))
            }
            Request::Usage => Ok(Reply::Usage(
                history.usage(sessions.history_directories(), sessions.workspaces()),
            )),
            Request::HistoryFolders => Ok(Reply::HistoryFolders(
                history.folders(sessions.history_directories()),
            )),
            Request::Sessions => Ok(Reply::Sessions(sessions.list())),
            Request::Organize(change) => {
                sessions.organize(change)?;
                Ok(Reply::Updated)
            }
            Request::TakeNotification => Ok(Reply::Notification(notifications.pop_front())),
            Request::Activate(target) => {
                // Any activation raises the window. Keep one that also does more.
                if target != gsp_core::Activation::Open || activation.is_none() {
                    activation = Some(target);
                }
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
                settings::store(home, &settings, &next)?;
                settings = next;
                Ok(Reply::Updated)
            }
            Request::Sidebar => Ok(Reply::Sidebar(sessions.sidebar()?)),
            Request::ArchiveWorkspace { id, confirmed } => Ok(
                if sessions.archive(gsp_core::ListTarget::Workspace(id), confirmed)? {
                    Reply::Updated
                } else {
                    Reply::ConfirmArchive
                },
            ),
            Request::Archive { id, confirmed } => Ok(
                if sessions.archive(gsp_core::ListTarget::Session(id), confirmed)? {
                    Reply::Updated
                } else {
                    Reply::ConfirmArchive
                },
            ),
            Request::UndoRemove(id) => {
                sessions.undo_remove(id)?;
                Ok(Reply::Updated)
            }
            Request::Remove { target, confirmed } => {
                Ok(Reply::Removal(sessions.remove(target, confirmed)?))
            }
            Request::Reopen { id, confirmed } => {
                let session = sessions.reopen(id, confirmed, settings.shell.as_deref())?;
                Ok(session.map_or(Reply::ConfirmDefaults, Reply::Created))
            }
            Request::Viewing(id) => {
                viewing = Some(sessions.view(id)?);
                Ok(Reply::Updated)
            }
            Request::Activity(id) => {
                sessions.line_submitted(id)?;
                Ok(Reply::Updated)
            }
            Request::AddWorkspace(path) => Ok(Reply::Workspace(sessions.add_workspace(path)?)),
            Request::Create(workspace) => {
                let session = sessions.create(workspace, None, settings.shell.as_deref())?;
                Ok(Reply::Created(session))
            }
            Request::CreateAgent(workspace, kind) => {
                let session = sessions.create(workspace, Some(kind), settings.shell.as_deref())?;
                Ok(Reply::Created(session))
            }
            Request::Files | Request::TerminalPath(..) | Request::LoginEnvironment(_) => {
                unreachable!()
            }
            // Unlike Quit All, release only the daemon and its observers.
            Request::PrepareUpgrade => {
                history.flush(history::Shutdown::Upgrade)?;
                Ok(Reply::Stopped)
            }
            Request::RequestQuit | Request::QuitAll => {
                if matches!(request, Request::RequestQuit) {
                    let running = sessions.running()?;
                    if running > 0 {
                        return Ok(Reply::ConfirmQuit(running));
                    }
                }
                history.flush(history::Shutdown::Quit)?;
                sessions.stop()?;
                Ok(Reply::Stopped)
            }
        })();
        let stopped = matches!(result, Ok(Reply::Stopped));
        let response = result.map_err(gsp_core::Failure::from);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn background_process_leads_its_own_session() -> io::Result<()> {
        unsafe extern "C" {
            fn getsid(pid: i32) -> i32;
        }
        // Keep the child alive until we have inspected its session.
        let mut child = background_command(Path::new("/bin/cat"))
            .stdin(std::process::Stdio::piped())
            .spawn()?;
        let pid = child.id() as i32;
        let session = unsafe { getsid(pid) };
        child.wait()?;
        assert_eq!(session, pid);
        Ok(())
    }

    // An installer or uninstaller and the daemon it stops can be different builds, so these
    // bytes can never change.
    #[test]
    fn upgrade_requests_match_released_daemons() {
        let bytes = |request: Request| postcard::to_stdvec(&request).unwrap();
        assert_eq!(bytes(Request::Sessions), [0]);
        assert_eq!(bytes(Request::QuitAll), [2]);
        assert_eq!(bytes(Request::PrepareUpgrade), [3]);
        let stopped = postcard::from_bytes::<Response>(&[0, 2]).unwrap();
        assert!(matches!(stopped, Ok(Reply::Stopped)));
    }

    #[test]
    fn a_daemon_with_another_session_format_is_ready() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let address = socket(home.path())?;
        let listener = ListenerOptions::new()
            .name(address.as_path().to_fs_name::<GenericFilePath>()?)
            .create_sync()?;
        let server = thread::spawn(move || -> io::Result<()> {
            let mut stream = listener.accept()?;
            receive(&mut stream)?;
            send(&mut stream, b"unknown sessions".to_vec())?;
            // Hang up on the second client without an answer.
            receive(&mut listener.accept()?)?;
            Ok(())
        });
        let client = Client {
            socket: address.clone(),
            address,
        };
        assert!(client.answers());
        assert!(!client.answers());
        server.join().unwrap()
    }
}

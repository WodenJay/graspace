mod backend;
mod settings;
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
        let mut stream = Stream::connect(self.address.as_path().to_fs_name::<GenericFilePath>()?)?;
        send(
            &mut stream,
            postcard::to_stdvec(&request).map_err(io::Error::other)?,
        )?;
        let response: Response =
            postcard::from_bytes(&receive(&mut stream)?).map_err(io::Error::other)?;
        response.map_err(io::Error::other)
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
    pub fn sidebar(&self) -> io::Result<Sidebar> {
        match self.request(Request::Sidebar)? {
            Reply::Sidebar(rows) => Ok(rows),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn reopen(&self, id: u64) -> io::Result<Session> {
        match self.request(Request::Reopen(id))? {
            Reply::Created(row) => Ok(row),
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

pub fn run(home: &Path) -> io::Result<()> {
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
    let mut sessions: Vec<Session> = match fs::read(&records) {
        Ok(bytes) => postcard::from_bytes(&bytes).map_err(io::Error::other)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let projects = home.join("projects");
    let mut organization: Organization = match fs::read(&projects) {
        Ok(bytes) => postcard::from_bytes(&bytes).map_err(io::Error::other)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Organization::default(),
        Err(e) => return Err(e),
    };
    let mut settings = settings::load(home)?;
    let mut backend = Backend::start(home)?;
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
    for (mut stream, request) in rx {
        let result: io::Result<Reply> = (|| match request {
            Request::Sessions => Ok(Reply::Sessions(sessions.iter().rev().cloned().collect())),
            Request::Organize(change) => {
                let mut next = organization.clone();
                next.apply(change, &sessions).map_err(io::Error::other)?;
                save(
                    &projects,
                    postcard::to_stdvec(&next).map_err(io::Error::other)?,
                )?;
                organization = next;
                Ok(Reply::Updated)
            }
            Request::Shells => Ok(Reply::Shells(settings::shells())),
            Request::Settings => Ok(Reply::Settings(settings.clone())),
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
                            command: command.flatten(),
                            label: organization.label(session.id),
                        }
                    })
                    .collect();
                Ok(Reply::Sidebar(organization.sidebar(rows)))
            }
            Request::Reopen(id) => {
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
                session.terminal = backend.create(&session.workspace, settings.shell.as_deref())?;
                let reply = Reply::Created(session.clone());
                save(
                    &records,
                    postcard::to_stdvec(&next).map_err(io::Error::other)?,
                )?;
                sessions = next;
                Ok(reply)
            }
            Request::Activity(id) => {
                let index = sessions
                    .iter()
                    .position(|s| s.id == id)
                    .ok_or(io::ErrorKind::NotFound)?;
                if index + 1 != sessions.len() {
                    let mut next = sessions.clone();
                    next[index..].rotate_left(1);
                    save(
                        &records,
                        postcard::to_stdvec(&next).map_err(io::Error::other)?,
                    )?;
                    sessions = next;
                }
                Ok(Reply::Updated)
            }
            Request::Create(workspace) => {
                let terminal = backend.create(&workspace, settings.shell.as_deref())?;
                let session = Session {
                    id: sessions.len() as u64 + 1,
                    workspace,
                    terminal,
                };
                sessions.push(session.clone());
                let bytes = postcard::to_stdvec(&sessions).map_err(io::Error::other)?;
                if let Err(e) = save(&records, bytes) {
                    sessions.pop();
                    return Err(e);
                }
                Ok(Reply::Created(session))
            }
            // Unlike Quit All, release only the daemon and its observers.
            Request::PrepareUpgrade => Ok(Reply::Stopped),
            Request::QuitAll => {
                backend.stop()?;
                Ok(Reply::Stopped)
            }
        })();
        let stopped = matches!(result, Ok(Reply::Stopped));
        let response = result.map_err(|e| e.to_string());
        let _ = send(
            &mut stream,
            postcard::to_stdvec(&response).map_err(io::Error::other)?,
        );
        if stopped {
            break;
        }
    }
    Ok(())
}

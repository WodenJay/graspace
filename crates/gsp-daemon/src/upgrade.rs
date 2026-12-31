use super::{Client, Reply, Request};
use gsp_core::InstallFailure;
use std::{
    env,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn wait(mut ready: impl FnMut() -> io::Result<bool>) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready()? {
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

pub(super) fn hidden(path: &Path) -> Command {
    let mut command = Command::new(path);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn available(lock: &File) -> io::Result<bool> {
    match lock.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn show(home: &Path) -> io::Result<()> {
    if available(&File::create(home.join("window.lock"))?)? {
        let mut child = hidden(
            &env::current_exe()?.with_file_name(format!("gsp-gui{}", env::consts::EXE_SUFFIX)),
        )
        .spawn()?;
        thread::spawn(move || child.wait());
    }
    Ok(())
}

/// Locks are released even if the installer or a window crashes.
pub struct WindowLease {
    _window: File,
    installer: File,
    daemon: File,
}

impl WindowLease {
    pub fn acquire(home: &Path) -> io::Result<Self> {
        let installer = File::create(home.join("upgrade.lock"))?;
        let window = File::create(home.join("window.lock"))?;
        window.lock_shared()?;
        Ok(Self {
            _window: window,
            daemon: File::open(home.join("daemon.lock"))?,
            installer,
        })
    }

    pub fn closing(&self) -> bool {
        if self.daemon.try_lock_shared().is_ok() {
            let _ = self.daemon.unlock();
            return true;
        }
        match self.installer.try_lock_shared() {
            Ok(()) => {
                let _ = self.installer.unlock();
                false
            }
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(_) => false,
        }
    }
}

/// Kept separate from settings so the previous daemon can report a failed install.
pub fn failure(home: &Path) -> io::Result<Option<InstallFailure>> {
    let path = home.join("install-failure");
    if !path.try_exists()? {
        return Ok(None);
    }
    let (version, reason) = postcard::from_bytes(&fs::read(path)?).map_err(io::Error::other)?;
    Ok(Some(InstallFailure { version, reason }))
}

pub(super) fn record_failure(home: &Path, version: &str, reason: &str) -> io::Result<()> {
    super::save(
        &home.join("install-failure"),
        postcard::to_stdvec(&(version, reason)).map_err(io::Error::other)?,
    )
}

struct Backup {
    path: PathBuf,
    bytes: Option<Vec<u8>>,
}

impl Backup {
    fn read(path: PathBuf) -> io::Result<Self> {
        let bytes = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        Ok(Self { path, bytes })
    }

    fn restore(self) -> io::Result<()> {
        match self.bytes {
            Some(bytes) => super::save(&self.path, bytes),
            None => match fs::remove_file(self.path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            },
        }
    }
}

fn stop(child: &mut Child) {
    // Never use QuitAll: the core and its workers belong to the next daemon.
    let _ = child.kill();
    let _ = child.wait();
}

// A pipe could keep the installer waiting for a successful, long-lived daemon.
fn startup_log() -> Option<File> {
    let root = PathBuf::from(env::var_os("GSP_TEST_ROOT")?);
    File::options()
        .append(true)
        .open(root.join("upgrade.log"))
        .ok()
}

fn replacement(binary: &Path) -> Command {
    let mut command = hidden(binary);
    if let Some(log) = startup_log() {
        command.stderr(log);
    }
    command
}

fn check_running(child: &mut Child, name: &str) -> io::Result<()> {
    if let Some(status) = child.try_wait()? {
        let message = format!("replacement {name} exited: {status}");
        if let Some(mut log) = startup_log() {
            let _ = writeln!(log, "{message}");
        }
        return Err(io::Error::other(message));
    }
    Ok(())
}

fn wait_for_daemon(home: &Path, daemon: &mut Child) -> io::Result<()> {
    // A stalled startup can accept a connection without answering it.
    let dir = home.to_owned();
    let probe =
        thread::spawn(move || wait(|| Ok(Client::connect(&dir).is_ok_and(|c| c.answers()))));
    wait(|| {
        check_running(daemon, "daemon")?;
        Ok(probe.is_finished())
    })?;
    probe.join().unwrap()
}

fn start(home: &Path, binary: &Path, reopen: bool) -> io::Result<()> {
    let mut daemon = replacement(binary).spawn()?;
    let result = (|| {
        wait_for_daemon(home, &mut daemon)?;
        if reopen {
            let mut gui =
                replacement(&binary.with_file_name(format!("gsp-gui{}", env::consts::EXE_SUFFIX)))
                    .spawn()?;
            let ready = wait(|| {
                check_running(&mut gui, "window")?;
                Ok(!available(&File::open(home.join("window.lock"))?)?)
            });
            if ready.is_err() {
                stop(&mut gui);
            }
            ready?;
        }
        Ok(())
    })();
    if result.is_err() {
        stop(&mut daemon);
    }
    result
}

// An inactive upgrade must prove startup without adopting or stopping any
// surviving terminals. Never give the probe the live core owner or socket.
fn validate(home: &Path, binary: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let temp = PathBuf::from("/tmp");
    #[cfg(windows)]
    let temp = env::temp_dir();
    let scratch = tempfile::tempdir_in(env::var_os("GSP_TEST_ROOT").map_or(temp, PathBuf::from))?;
    let dir = scratch.path();
    for name in RECORDS {
        let source = home.join(name);
        if source.try_exists()? {
            fs::copy(source, dir.join(name))?;
        }
    }
    let mut probe = replacement(binary)
        .env("GSP_DATA_DIR", dir)
        .env_remove("GSP_TEST_RELEASE_ADDR")
        .spawn()?;
    let result = (|| {
        wait_for_daemon(dir, &mut probe)?;
        Client::connect(dir)?.quit_all()?;
        wait(|| Ok(probe.try_wait()?.is_some()))
    })();
    if result.is_err() {
        stop(&mut probe);
        if let Ok(bytes) = fs::read(dir.join("owner"))
            && let Ok((socket, pid, _)) = postcard::from_bytes::<(PathBuf, u32, String)>(&bytes)
            && let Ok(mut core) = gsp_herdr_client::Connection::connect(&socket)
        {
            let _ = core.stop(pid);
        }
    }
    result
}

const RECORDS: [&str; 3] = ["sessions", "settings", super::updates::PREFERENCE];
const FAILED_START: &str = "The new version couldn’t start.";

/// Run from the new package. An inactive installation should stay inactive.
pub fn apply(home: &Path, previous: Option<&Path>) -> io::Result<()> {
    fs::create_dir_all(home)?;
    let replacement = env::current_exe()?;
    // A same-build restart has no separate installation to switch back to.
    let previous = previous.unwrap_or(&replacement);
    File::open(previous)?;
    let failure = home.join("install-failure");
    if failure.try_exists()? {
        fs::remove_file(&failure)?;
    }
    let daemon = File::create(home.join("daemon.lock"))?;
    if available(&daemon)? {
        let result = validate(home, &replacement);
        if result.is_err() {
            record_failure(home, gsp_core::VERSION, FAILED_START)?;
        }
        return result;
    }
    let client = Client::connect(home)?;
    let window = File::create(home.join("window.lock"))?;
    let reopen = !available(&window)?;
    let installer = File::create(home.join("upgrade.lock"))?;
    wait(|| available(&installer))?;
    if reopen {
        wait(|| available(&window))?;
    }
    if !matches!(client.request(Request::PrepareUpgrade)?, Reply::Stopped) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    wait(|| available(&daemon))?;
    // Only snapshot after the previous daemon's last write. Keep the *current*
    // core owner: the old daemon can hand it back to its own pinned version.
    let backup = RECORDS.map(|name| Backup::read(home.join(name)));
    drop(daemon);
    drop(installer);
    drop(window);
    let result = (|| {
        let [sessions, settings, automatic] = backup;
        let records = [sessions?, settings?, automatic?];
        if let Err(error) = start(home, &replacement, reopen) {
            for record in records {
                record.restore()?;
            }
            return Err(error);
        }
        Ok(())
    })();
    if result.is_err() {
        let record = record_failure(home, gsp_core::VERSION, FAILED_START);
        super::Backend::recover(home, previous)?;
        start(home, previous, reopen)?;
        record?;
    }
    result
}

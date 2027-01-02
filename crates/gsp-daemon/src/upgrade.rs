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

pub fn validating(home: &Path) -> bool {
    fs::metadata(home.join("daemon.lock"))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(5))
}

fn wait(ready: impl FnMut() -> io::Result<bool>) -> io::Result<()> {
    wait_until(None, ready)
}

fn wait_until(
    starting: Option<&Path>,
    mut ready: impl FnMut() -> io::Result<bool>,
) -> io::Result<()> {
    let mut deadline = Instant::now() + Duration::from_secs(30);
    while !ready()? {
        if starting.is_some_and(validating) {
            deadline = Instant::now() + Duration::from_secs(30);
        } else if Instant::now() >= deadline {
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

pub(super) fn available(lock: &File) -> io::Result<bool> {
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

// Output files are immutable: the daemon only renames, replaces or unlinks
// them. Pin the old files without copying potentially large scrollbacks.
fn snapshot_output(source: &Path, dest: &Path) -> io::Result<()> {
    if !source.try_exists()? {
        return Ok(());
    }
    fs::create_dir(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = dest.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            snapshot_output(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::hard_link(entry.path(), target)?;
        } else {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(())
}

fn backup(home: &Path) -> io::Result<tempfile::TempDir> {
    let scratch = tempfile::tempdir_in(home)?;
    copy_records(home, scratch.path())?;
    snapshot_output(&home.join("output"), &scratch.path().join("output"))?;
    Ok(scratch)
}

fn copy_records(home: &Path, dir: &Path) -> io::Result<()> {
    for name in super::storage::FILES {
        let source = home.join(name);
        if source.try_exists()? {
            fs::copy(source, dir.join(name))?;
        }
    }
    Ok(())
}

fn restore(home: &Path, scratch: tempfile::TempDir) -> io::Result<()> {
    let restore_one = |name: &str| -> io::Result<()> {
        let target = home.join(name);
        let original = scratch.path().join(name);
        if target.try_exists()? {
            fs::rename(&target, scratch.path().join(format!("failed-{name}")))?;
        }
        if original.try_exists()? {
            fs::rename(original, target)?;
        }
        Ok(())
    };
    let mut result = Ok(());
    for name in super::storage::FILES.into_iter().chain(["output"]) {
        result = result.and(restore_one(name));
    }
    // Even when one file is locked, restore the others and retain every
    // original that could not be put back.
    result.map_err(|error| {
        let saved = scratch.keep();
        io::Error::other(format!(
            "Could not restore data from {}: {error}",
            saved.display()
        ))
    })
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
    let probe = thread::spawn(move || {
        wait_until(Some(&dir), || {
            Ok(Client::connect(&dir).is_ok_and(|c| c.answers()))
        })
    });
    wait_until(Some(home), || {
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
                    .env("GSP_UPGRADE_REOPEN", "1")
                    .spawn()?;
            let ready = wait(|| {
                // It exits successfully when the user opened a window first.
                if !gui.try_wait()?.is_some_and(|status| status.success()) {
                    check_running(&mut gui, "window")?;
                }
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
fn validate(home: &Path, binary: &Path, lock: &File) -> io::Result<()> {
    #[cfg(unix)]
    let temp = PathBuf::from("/tmp");
    #[cfg(windows)]
    let temp = env::temp_dir();
    let scratch = tempfile::tempdir_in(env::var_os("GSP_TEST_ROOT").map_or(temp, PathBuf::from))?;
    super::output::validate(home, lock)?;
    let dir = scratch.path();
    copy_records(home, dir)?;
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
        let result = validate(home, &replacement, &daemon);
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
    let backup = backup(home);
    drop(daemon);
    drop(installer);
    drop(window);
    let result = match backup {
        Ok(scratch) => match start(home, &replacement, reopen) {
            Ok(()) => return Ok(()),
            Err(error) => {
                if let Err(restore_error) = restore(home, scratch) {
                    record_failure(home, gsp_core::VERSION, FAILED_START)?;
                    return Err(restore_error);
                }
                error
            }
        },
        Err(error) => error,
    };
    let record = record_failure(home, gsp_core::VERSION, FAILED_START);
    super::Backend::recover(home, previous)?;
    start(home, previous, reopen)?;
    record?;
    Err(result)
}

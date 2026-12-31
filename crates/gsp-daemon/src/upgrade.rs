use super::{Client, Reply, Request};
use std::{
    env,
    fs::File,
    io,
    path::Path,
    process::{Command, Stdio},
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

fn launch(path: &Path) -> io::Result<std::process::Child> {
    let mut command = Command::new(path);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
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
        let mut child = launch(
            &env::current_exe()?.with_file_name(format!("gsp-gui{}", env::consts::EXE_SUFFIX)),
        )?;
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

/// Run from the new package. An inactive installation should stay inactive.
pub fn apply(home: &Path) -> io::Result<()> {
    if !home.join("daemon.lock").try_exists()? {
        return Ok(());
    }
    let daemon = File::create(home.join("daemon.lock"))?;
    if available(&daemon)? {
        return Ok(());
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
    drop(daemon);
    let mut child = launch(&env::current_exe()?)?;
    wait(|| {
        if child.try_wait()?.is_some() {
            return Err(io::Error::other("replacement daemon exited"));
        }
        Ok(Client::connect(home).and_then(|c| c.sessions()).is_ok())
    })?;
    drop(installer);
    drop(window);
    if reopen {
        launch(&env::current_exe()?.with_file_name(format!("gsp-gui{}", env::consts::EXE_SUFFIX)))?;
    }
    Ok(())
}

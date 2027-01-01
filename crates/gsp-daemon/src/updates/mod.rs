mod install;
mod package;
pub use install::install_update;
mod release;

use super::Client;
use gsp_core::{Reply, Request, UpdateStatus, Updates, VERSION};
use package::{Download, Package};
use std::{
    env, fs, io,
    net::SocketAddr,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tokio::sync::{oneshot, watch};

impl Client {
    fn update_request(&self, request: Request) -> io::Result<Updates> {
        match self.request(request)? {
            Reply::Updates(state) => Ok(state),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }

    pub fn updates(&self) -> io::Result<Updates> {
        self.update_request(Request::Updates)
    }

    pub fn set_automatic_updates(&self, enabled: bool) -> io::Result<Updates> {
        self.update_request(Request::SetAutomaticUpdates(enabled))
    }

    pub fn install_update(&self, version: &str) -> io::Result<Updates> {
        self.update_request(Request::InstallUpdate(version.into()))
    }

    pub fn check_for_updates(&self) -> io::Result<Updates> {
        self.update_request(Request::CheckForUpdates)
    }
}

// Older clients replace the entire positional Settings record on save.
const FORMAT: &[u8] = b"GSP-updates-1:";
pub(super) const PREFERENCE: &str = "automatic-updates";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

pub(super) struct Checker {
    pub state: Updates,
    pub package: Option<Package>,
    dir: PathBuf,
    source: Source,
    next: Option<Instant>,
    worker: Option<Worker>,
    installer: Option<std::process::Child>,
}

struct Worker {
    automatic: bool,
    progress: watch::Receiver<UpdateStatus>,
    task: JoinHandle<Result<Option<Download>, UpdateStatus>>,
    // Dropping the sender interrupts the entire HTTP future, even stalled reads.
    _cancel: oneshot::Sender<()>,
}

impl Checker {
    pub fn new(home: &Path) -> io::Result<Self> {
        let automatic = crate::storage::load(&home.join(PREFERENCE), |bytes| {
            crate::storage::decode(bytes.strip_prefix(FORMAT).unwrap_or(bytes))
        })?
        .unwrap_or(true);
        let source = Source::for_home(home);
        let scheduled = match source {
            Source::GitHub => installed(),
            Source::Fixture(_) => true,
            Source::Disabled => false,
        };
        let dir = home.join("updates");
        let package = Package::restore(&dir);
        Ok(Self {
            state: Updates {
                automatic,
                can_install: install::enabled(source),
                install_failed: crate::upgrade::failure(home).ok().flatten(),
                status: if package.is_some() {
                    UpdateStatus::Ready
                } else {
                    UpdateStatus::Unchecked
                },
                ready: package.as_ref().map(|p| p.version.clone()),
            },
            package,
            dir,
            source,
            next: scheduled.then(Instant::now),
            worker: None,
            installer: None,
        })
    }

    pub fn set_automatic(&mut self, home: &Path, enabled: bool) -> io::Result<()> {
        super::save(
            &home.join(PREFERENCE),
            crate::storage::encode(FORMAT, &enabled)?,
        )?;
        self.state.automatic = enabled;
        if !enabled && self.worker.as_ref().is_some_and(|job| job.automatic) {
            self.worker = None;
            self.state.status = self.idle(UpdateStatus::Unchecked);
        }
        Ok(())
    }

    fn idle(&self, fallback: UpdateStatus) -> UpdateStatus {
        if self.package.is_some() {
            UpdateStatus::Ready
        } else {
            fallback
        }
    }

    pub fn tick(&mut self) {
        if let Some(child) = &mut self.installer {
            if matches!(child.try_wait(), Ok(None)) {
                return;
            }
            // A successful handoff stops this daemon before setup exits.
            self.install_failed();
        }
        if let Some(worker) = &mut self.worker {
            if !worker.task.is_finished() {
                if worker.progress.has_changed().unwrap_or(false) {
                    self.state.status = worker.progress.borrow_and_update().clone();
                }
                return;
            }
            let job = self.worker.take().unwrap();
            self.state.status = match job.task.join() {
                Ok(Ok(Some(download))) => self.publish(download),
                Ok(Ok(None)) => self.idle(UpdateStatus::Current),
                Ok(Err(status)) => status,
                Err(_) => UpdateStatus::Failed("The check stopped unexpectedly.".into()),
            };
        }
        if self.state.automatic && self.next.is_some_and(|due| Instant::now() >= due) {
            self.next = Some(Instant::now() + DAY);
            self.start(true);
        }
    }

    // Only the daemon loop may publish a result, never a cancelled worker.
    fn publish(&mut self, download: Download) -> UpdateStatus {
        let version = download.package.version.clone();
        match download.persist(&self.dir) {
            Ok(package) => {
                if let Some(old) = self.package.replace(package) {
                    let _ = fs::remove_file(old.path(&self.dir));
                }
                self.state.ready = Some(version);
                UpdateStatus::Ready
            }
            Err(_) => UpdateStatus::DownloadFailed {
                version,
                reason: "Couldn’t save the download.".into(),
            },
        }
    }

    fn install_failed(&mut self) {
        self.installer = None;
        let version = self.state.ready.take().unwrap();
        let reason = "Setup couldn’t finish the update.";
        self.state.install_failed = Some(gsp_core::InstallFailure {
            version: version.clone(),
            reason: reason.into(),
        });
        let home = self.dir.parent().unwrap();
        let _ = crate::upgrade::record_failure(home, &version, reason);
        if self.package.as_ref().unwrap().verified(&self.dir) {
            self.state.ready = Some(version);
        } else {
            self.package = None;
        }
        self.state.status = self.idle(UpdateStatus::Unchecked);
    }

    pub fn install(&mut self, version: &str) -> io::Result<()> {
        if !self.state.can_install
            || self.installer.is_some()
            || self.state.ready.as_deref() != Some(version)
        {
            return Err(io::ErrorKind::Unsupported.into());
        }
        self.worker = None;
        match install::launch(self.package.as_ref().unwrap()) {
            Ok(child) => {
                self.installer = Some(child);
                self.state.status = UpdateStatus::Installing;
            }
            Err(_) => self.install_failed(),
        }
        Ok(())
    }

    pub fn check(&mut self) {
        self.start(false);
    }

    fn start(&mut self, automatic: bool) {
        if self.worker.is_some() || self.installer.is_some() {
            return;
        }
        self.state.status = UpdateStatus::Checking;
        let source = self.source;
        let dir = self.dir.clone();
        let ready = self.state.ready.clone();
        let (progress, receiver) = watch::channel(UpdateStatus::Checking);
        let (cancel, cancelled) = oneshot::channel();
        let task = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| UpdateStatus::Failed("Couldn’t start the update check.".into()))?;
            let result = runtime.block_on(futures_lite::future::or(
                async {
                    let _ = cancelled.await;
                    Ok(None)
                },
                release::check(source, &dir, ready.as_deref(), progress),
            ));
            runtime.shutdown_background();
            result
        });
        self.worker = Some(Worker {
            automatic,
            progress: receiver,
            task,
            _cancel: cancel,
        });
    }
}

// Only versioned installation directories opt in, not cargo --release or staging.
fn installed() -> bool {
    #[cfg(windows)]
    let suffix = format!("{VERSION}/gsp-daemon.exe");
    #[cfg(target_os = "linux")]
    let suffix = format!("graspace/releases/v{VERSION}/gsp-daemon");
    #[cfg(target_os = "macos")]
    let suffix = format!("Graspace/releases/v{VERSION}/Graspace.app/Contents/MacOS/gsp-daemon");
    !cfg!(debug_assertions) && env::current_exe().is_ok_and(|exe| exe.ends_with(suffix))
}

#[derive(Clone, Copy)]
enum Source {
    GitHub,
    Fixture(SocketAddr),
    Disabled,
}

impl Source {
    fn for_home(home: &Path) -> Self {
        if env::var_os("GSP_DATA_DIR").is_some() {
            return fixture(home).map_or(Self::Disabled, Self::Fixture);
        }
        if env::var_os("GSP_SMOKE").is_some() || env::var_os("GSP_TEST_ROOT").is_some() {
            return Self::Disabled;
        }
        Self::GitHub
    }
}

fn fixture(home: &Path) -> Option<SocketAddr> {
    let addr: SocketAddr = env::var("GSP_TEST_RELEASE_ADDR").ok()?.parse().ok()?;
    let root = fs::canonicalize(env::var_os("GSP_TEST_ROOT")?).ok()?;
    #[cfg(unix)]
    let temp = Path::new("/tmp").canonicalize().ok()?;
    #[cfg(windows)]
    let temp = env::temp_dir().canonicalize().ok()?;
    (addr.ip().is_loopback()
        && root.parent()? == temp
        && home.canonicalize().ok()?.parent()? == root)
        .then_some(addr)
}

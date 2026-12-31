use super::{Client, save};
use gsp_core::{Reply, Request, UpdateStatus, Updates, VERSION};
use semver::Version;
use std::{
    env, fs, io,
    net::SocketAddr,
    path::Path,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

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

    pub fn check_for_updates(&self) -> io::Result<Updates> {
        self.update_request(Request::CheckForUpdates)
    }
}

// Older clients replace the entire positional Settings record on save.
const PREFERENCE: &str = "automatic-updates";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

pub(super) struct Checker {
    pub state: Updates,
    source: Source,
    next: Option<Instant>,
    worker: Option<JoinHandle<UpdateStatus>>,
}

impl Checker {
    pub fn new(home: &Path) -> Self {
        let automatic = match fs::read(home.join(PREFERENCE)) {
            Ok(bytes) => bytes == [1],
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        };
        let source = Source::for_home(home);
        let scheduled = match source {
            Source::GitHub => installed(),
            Source::Fixture(_) => true,
            Source::Disabled => false,
        };
        Self {
            state: Updates {
                automatic,
                status: UpdateStatus::Unchecked,
            },
            source,
            next: scheduled.then(Instant::now),
            worker: None,
        }
    }

    pub fn set_automatic(&mut self, home: &Path, enabled: bool) -> io::Result<()> {
        save(&home.join(PREFERENCE), vec![u8::from(enabled)])?;
        self.state.automatic = enabled;
        Ok(())
    }

    pub fn tick(&mut self) {
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            self.state.status =
                self.worker.take().unwrap().join().unwrap_or_else(|_| {
                    UpdateStatus::Failed("The check stopped unexpectedly.".into())
                });
        }
        if self.state.automatic && self.next.is_some_and(|due| Instant::now() >= due) {
            self.next = Some(Instant::now() + DAY);
            self.check();
        }
    }

    pub fn check(&mut self) {
        if self.worker.is_some() {
            return;
        }
        self.state.status = UpdateStatus::Checking;
        let source = self.source;
        self.worker = Some(thread::spawn(move || {
            latest(source).unwrap_or_else(|reason| UpdateStatus::Failed(reason.into()))
        }));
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

#[derive(serde::Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
}

fn latest(source: Source) -> Result<UpdateStatus, &'static str> {
    let base = match source {
        Source::GitHub => "https://api.github.com".to_owned(),
        Source::Fixture(addr) => format!("http://{addr}"),
        Source::Disabled => return Err("Update checks are unavailable."),
    };
    let agent = ureq::Agent::config_builder()
        .https_only(matches!(source, Source::GitHub))
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let response = agent
        .get(format!("{base}/repos/WodenJay/graspace/releases/latest"))
        .header("User-Agent", "Graspace")
        .call();
    let mut response = match response {
        Ok(response) if response.status() == 200 => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(UpdateStatus::Current),
        Err(ureq::Error::StatusCode(403 | 429)) => {
            return Err("GitHub limited requests. Try again later.");
        }
        Err(ureq::Error::StatusCode(500..=599)) => {
            return Err("GitHub is temporarily unavailable.");
        }
        Err(ureq::Error::Timeout(_)) => return Err("GitHub took too long to respond."),
        _ => return Err("Couldn’t reach GitHub."),
    };
    let bytes = response
        .body_mut()
        .read_to_vec()
        .map_err(|_| "Couldn’t read the release.")?;
    let release: Release =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid release information.")?;
    if release.draft || release.prerelease {
        return Ok(UpdateStatus::Current);
    }
    let tag = release
        .tag_name
        .strip_prefix('v')
        .ok_or("Invalid release version.")?;
    let version = Version::parse(tag).map_err(|_| "Invalid release version.")?;
    let running = Version::parse(VERSION).expect("Cargo package version");
    if version.pre.is_empty() && version.cmp_precedence(&running).is_gt() {
        Ok(UpdateStatus::Available(tag.to_owned()))
    } else {
        Ok(UpdateStatus::Current)
    }
}

use semver::Version;
use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const INSTALLED: &str = ".graspace-installed";

fn plain(path: &Path) -> io::Result<fs::Metadata> {
    let metadata = path.symlink_metadata()?;
    #[cfg(windows)]
    let link = std::os::windows::fs::MetadataExt::file_attributes(&metadata) & 0x400 != 0;
    #[cfg(unix)]
    let link = metadata.is_symlink();
    if link {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(metadata)
}

fn version(dir: &Path) -> Option<Version> {
    let name = dir.file_name()?.to_str()?;
    #[cfg(unix)]
    let name = name.strip_prefix('v')?;
    Version::parse(name).ok()
}

fn runtime_pin(dir: &Path) -> Option<&str> {
    let pin = dir.file_name()?.to_str()?.strip_prefix("herdr-")?;
    Version::parse(pin).is_ok().then_some(pin)
}

/// The process ID and executable of everything running.
fn running() -> Vec<(u32, PathBuf)> {
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        ProcessRefreshKind::new().with_exe(UpdateKind::Always),
    );
    system
        .processes()
        .values()
        .filter_map(|p| {
            let exe = p.exe()?;
            let exe = exe.canonicalize().unwrap_or_else(|_| exe.to_owned());
            Some((p.pid().as_u32(), exe))
        })
        .collect()
}

/// Whether any release or core installed under `root` is running. A custom
/// install folder can also hold the uninstaller and unrelated programs.
pub(super) fn in_use(root: &Path) -> bool {
    running().iter().any(|(pid, exe)| {
        *pid != std::process::id()
            && exe
                .ancestors()
                .find(|dir| dir.parent() == Some(root))
                .is_some_and(|dir| version(dir).is_some() || runtime_pin(dir).is_some())
    })
}

fn manifest(dir: &Path, header: &str) -> io::Result<String> {
    let path = dir.join(INSTALLED);
    if plain(dir)?.is_dir()
        && plain(&path)?.is_file()
        && !dir.join("graspace-files.txt").try_exists()?
    {
        let text = fs::read_to_string(path)?;
        if text.lines().next() == Some(header) {
            return Ok(text);
        }
    }
    Err(io::ErrorKind::InvalidData.into())
}

// Never join a path supplied by a manifest. Walk real entries, refusing the
// entire tree on unexpected contents (including junctions in a custom path).
fn inventory(
    root: &Path,
    dir: &Path,
    files: &HashSet<&Path>,
    paths: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let relative = path.strip_prefix(root).unwrap();
        let metadata = plain(&path)?;
        if relative == Path::new(INSTALLED) {
            continue;
        }
        if !files.contains(relative) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if metadata.is_dir() {
            inventory(root, &path, files, paths)?;
        } else if !metadata.is_file() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        paths.push(path);
    }
    Ok(())
}

fn remove(dir: &Path, header: &str) -> io::Result<()> {
    let contents = manifest(dir, header)?;
    let files = contents.lines().skip(1).map(Path::new).collect();
    let mut paths = Vec::new();
    inventory(dir, dir, &files, &mut paths)?;
    for path in paths {
        if !path.canonicalize()?.starts_with(dir) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if plain(&path)?.is_dir() {
            fs::remove_dir(path)?;
        } else {
            fs::remove_file(path)?;
        }
    }
    // Keep ownership evidence through partial failures for the next attempt.
    fs::remove_file(dir.join(INSTALLED))?;
    fs::remove_dir(dir)
}

fn sweep(root: &Path, current: &Version) -> io::Result<bool> {
    let mut candidates = Vec::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        let header = if let Some(old) = version(&path)
            && old.cmp_precedence(current).is_lt()
        {
            format!("Graspace {old}")
        } else if let Some(pin) = runtime_pin(&path)
            && pin != gsp_herdr_client::VERSION
        {
            format!("herdr-core {pin}")
        } else {
            continue;
        };
        if plain(&path).is_ok_and(|m| m.is_dir())
            && plain(&path.join(INSTALLED)).is_ok_and(|m| m.is_file())
        {
            candidates.push((path, header));
        }
    }
    if candidates.is_empty() {
        return Ok(false);
    }
    // A daemon serving another data home can outlive an upgrade. Only the
    // newest activated release can decide which runtime is obsolete.
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if let Some(newer) = version(&path)
            && newer.cmp_precedence(current).is_gt()
            && manifest(&path, &format!("Graspace {newer}")).is_ok()
        {
            return Ok(false);
        }
    }
    // The old server can outlive several daemons. Its helpers and any windows
    // have independent lifetimes, so inspect all executable paths, not just PIDs.
    let running = running();
    let me = env::current_exe()?.canonicalize()?;
    if !running.iter().any(|(_, exe)| *exe == me) {
        return Ok(true);
    }
    let mut retry = false;
    for (dir, old) in candidates {
        if running.iter().any(|(_, exe)| exe.starts_with(&dir)) || remove(&dir, &old).is_err() {
            retry = true;
        }
    }
    Ok(retry)
}

pub(super) fn release(exe: &Path) -> Option<&Path> {
    let depth = if cfg!(target_os = "macos") { 4 } else { 1 };
    exe.ancestors().nth(depth)
}

pub(super) fn start() {
    let Ok(exe) = env::current_exe() else {
        return;
    };
    let Some(dir) = release(&exe) else {
        return;
    };
    let Some(current) = version(dir) else { return };
    if plain(dir).is_err() {
        return;
    }
    let Ok(dir) = dir.canonicalize() else { return };
    thread::spawn(move || {
        // The replacement can serve requests before the window has reopened.
        // Only the installer knows when rollback is no longer possible.
        let mut retry = Duration::from_secs(1);
        loop {
            if manifest(&dir, &format!("Graspace {current}")).is_ok()
                && matches!(sweep(dir.parent().unwrap(), &current), Ok(false))
            {
                break;
            }
            thread::sleep(retry);
            retry = (retry * 2).min(Duration::from_secs(60));
        }
    });
}

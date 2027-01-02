use super::{Backend, Client, cleanup, upgrade};
use std::{env, fs::File, io, path::Path};

/// Quit everything that runs from this installation, so its files can be removed.
pub fn stop(home: &Path) -> io::Result<()> {
    let exe = env::current_exe()?.canonicalize()?;
    let root = cleanup::release(&exe)
        .and_then(Path::parent)
        .ok_or(io::ErrorKind::InvalidData)?;
    if !cleanup::in_use(root) {
        return Ok(());
    }
    // Windows close once nobody holds this lock, so don't keep it while waiting.
    if upgrade::available(&File::open(home.join("daemon.lock"))?)? {
        // After a crash the core may be gone too. The wait below decides.
        let _ = Backend::stop_orphan(home);
    } else {
        Client::connect(home)?.quit_all()?;
    }
    upgrade::wait(|| Ok(!cleanup::in_use(root)))
}

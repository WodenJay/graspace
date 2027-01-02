//! Keeps one window per data folder. Opening Graspace again brings it forward.
use super::{Client, upgrade};
use gsp_core::Activation;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// Hold this until everything the window saves has reached the daemon. The
/// lock is released even if the process crashes.
#[must_use]
pub struct Claim {
    _lock: File,
}

/// Exists while another start waits for the window to come forward.
fn request(home: &Path) -> PathBuf {
    home.join("window.show")
}

pub fn requested(home: &Path) -> bool {
    request(home).exists()
}

/// Tells every waiting start that the window is in front.
pub fn shown(home: &Path) -> io::Result<()> {
    match fs::remove_file(request(home)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// None means that the open window came forward instead.
pub fn claim(home: &Path) -> io::Result<Option<Claim>> {
    const PATIENCE: Duration = Duration::from_secs(30);
    super::create_home(home)?;
    // Older installers probe window.lock, and it only proves an opened window.
    let lock = File::create(home.join("window-owner.lock"))?;
    if upgrade::available(&lock)? {
        return Ok(Some(Claim { _lock: lock }));
    }
    // Windows lets only the process the user just started pass on the foreground.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        // SAFETY: takes no pointers. A refusal only leaves the window flashing.
        AllowSetForegroundWindow(ASFW_ANY);
    }
    File::create(request(home))?;
    let mut asked = false;
    let mut deadline = Instant::now() + PATIENCE;
    loop {
        if !requested(home) {
            return Ok(None);
        }
        // The owner was closing, or gave up on its own stuck window. Past the
        // deadline its whole process is stuck, and the user still needs a window.
        if upgrade::available(&lock)? || Instant::now() >= deadline {
            return Ok(Some(Claim { _lock: lock }));
        }
        if !asked {
            // The owner can still be starting the daemon.
            asked = Client::connect(home)
                .and_then(|client| client.activate(Activation::Open))
                .is_ok();
        }
        if upgrade::validating(home) {
            deadline = Instant::now() + PATIENCE;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_starts_yield_to_the_window_or_replace_a_closed_one() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let other = tempfile::tempdir()?;
        let owner = claim(home.path())?.unwrap();
        assert!(claim(other.path())?.is_some(), "another data folder");
        thread::scope(|scope| {
            let starts = [(); 2].map(|()| scope.spawn(|| claim(home.path())));
            while starts.iter().any(|start| !start.is_finished()) {
                shown(home.path())?;
                thread::sleep(Duration::from_millis(10));
            }
            for start in starts {
                assert!(start.join().unwrap()?.is_none());
            }
            let next = scope.spawn(|| claim(home.path()));
            while !requested(home.path()) {
                thread::yield_now();
            }
            drop(owner);
            assert!(next.join().unwrap()?.is_some());
            Ok(())
        })
    }
}

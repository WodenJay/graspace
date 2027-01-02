//! Gives desktop launches the exports of the user's login shell.
#[cfg(unix)]
mod capture;
mod late;
#[cfg(any(unix, test))]
use gsp_agents::environment::Variables;
pub(crate) use late::Late;
use std::{
    env,
    ffi::OsStr,
    sync::atomic::{AtomicBool, Ordering},
};

/// Tells a child process that its environment is complete ("1"), or that reading the
/// login shell already failed ("0") and must not delay its startup again.
const READY: &str = "GSP_LOGIN_READY";

static INCOMPLETE: AtomicBool = AtomicBool::new(false);

/// How long a window may wait for the login shell.
#[cfg(unix)]
const STARTUP: std::time::Duration = std::time::Duration::from_secs(3);
/// How long the daemon keeps trying behind an open window.
#[cfg(unix)]
const BACKGROUND: std::time::Duration = std::time::Duration::from_secs(30);

/// What to pass on as `GSP_LOGIN_READY`.
pub fn login_ready() -> (&'static str, &'static str) {
    let incomplete = INCOMPLETE.load(Ordering::Relaxed);
    (READY, if incomplete { "0" } else { "1" })
}

/// Only desktop launches participate. A failed read asks the daemon to retry.
pub(crate) fn offer() -> Option<super::Request> {
    let exports = if INCOMPLETE.load(Ordering::Relaxed) {
        None
    } else if env::var_os(READY)? == "1" {
        Some(env::vars_os().collect())
    } else {
        return None;
    };
    Some(super::Request::LoginEnvironment(exports))
}

pub(crate) fn late() -> Late {
    #[cfg(unix)]
    let read = |cancel: &AtomicBool| read_shell(BACKGROUND, cancel);
    #[cfg(windows)]
    let read = |_: &AtomicBool| None;
    Late::new(INCOMPLETE.load(Ordering::Relaxed), read)
}

#[cfg(unix)]
pub fn prepare_desktop_environment() {
    use std::{io::IsTerminal, os::unix::process::CommandExt, process::Command};

    if std::io::stdin().is_terminal()
        || std::io::stdout().is_terminal()
        || std::io::stderr().is_terminal()
        || [
            "GSP_TEST_ROOT",
            "GSP_TEST_BUNDLE",
            "GSP_SMOKE",
            "GSP_DATA_DIR",
        ]
        .iter()
        .any(|key| env::var_os(key).is_some())
    {
        return;
    }
    if let Some(ready) = env::var_os(READY) {
        INCOMPLETE.store(ready == "0", Ordering::Relaxed);
        return;
    }
    // Re-exec before opening the window so detection, the daemon and herdr-core
    // inherit the same exports without mutating a live process's environment.
    if let Ok(exe) = env::current_exe()
        && let Some(found) = read_shell(STARTUP, &AtomicBool::new(false))
    {
        let _ = Command::new(exe)
            .args(env::args_os().skip(1))
            .envs(found)
            .env(READY, "1")
            .exec();
    }
    INCOMPLETE.store(true, Ordering::Relaxed);
}

#[cfg(unix)]
fn read_shell(limit: std::time::Duration, cancel: &AtomicBool) -> Option<Variables> {
    let shell = std::path::PathBuf::from(env::var_os("SHELL")?);
    if !shell.is_absolute() {
        return None;
    }
    let mut command = std::process::Command::new(shell);
    command.current_dir(env::home_dir()?);
    parse(&capture::capture(&mut command, limit, cancel).ok()?)
}

/// Whether an export describes the user's setup rather than the process that read it.
fn applies(key: &OsStr) -> bool {
    key != "PWD"
        && key != "OLDPWD"
        && key != "SHLVL"
        && key != "_"
        && !key.as_encoded_bytes().starts_with(b"GSP_")
}

#[cfg(any(unix, test))]
fn parse(output: &[u8]) -> Option<Variables> {
    // Ignore startup banners. Never apply a truncated environment.
    let marker = b"\0GSP\0";
    let start = output.windows(marker.len()).position(|w| w == marker)?;
    let entries = output[start + marker.len()..].strip_suffix(&[0])?;
    let mut found = Variables::new();
    for entry in entries.split(|&b| b == 0) {
        let eq = entry.iter().position(|&b| b == b'=')?;
        let key = OsStr::new(std::str::from_utf8(&entry[..eq]).ok()?);
        if key.is_empty() {
            return None;
        }
        let value = &entry[eq + 1..];
        #[cfg(unix)]
        let value: &OsStr = std::os::unix::ffi::OsStrExt::from_bytes(value);
        #[cfg(windows)]
        let value = std::str::from_utf8(value).ok()?;
        if applies(key) {
            found.push((key.to_owned(), value.into()));
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn desktop_launch_finds_agents_and_passes_shell_exports_to_children() {
        if env::var_os("GSP_LOGIN_TEST_CHILD").is_some() {
            for a in gsp_agents::ALL {
                assert!(a.launcher().is_ok(), "{}", a.name());
            }
            assert!(env::var("PI_CODING_AGENT_DIR").as_deref() == Ok("a=b"));
            assert!(env::var("TEST_API_KEY").as_deref() == Ok("first\nsecond"));
            return;
        }
        let bin = tempfile::tempdir().unwrap();
        for a in gsp_agents::ALL {
            let path = bin.path().join(format!(
                "{}{}",
                a.required_commands()[0],
                env::consts::EXE_SUFFIX
            ));
            fs::write(&path, []).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        #[cfg(unix)]
        {
            fs::write(bin.path().join(".bashrc"), r#"export PATH="$HOME:$PATH""#).unwrap();
        }
        let mut child = Command::new(env::current_exe().unwrap());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut child, 0x08000000);
        child
            .env_clear()
            .env("PATH", "")
            .env("GSP_LOGIN_TEST_CHILD", "1")
            .arg("desktop_launch_finds_agents_and_passes_shell_exports_to_children");
        #[cfg(windows)]
        let output = format!(
            "welcome\0GSP\0PATH={}\0PI_CODING_AGENT_DIR=a=b\0TEST_API_KEY=first\nsecond\0",
            bin.path().display()
        )
        .into_bytes();
        #[cfg(unix)]
        let output = capture::capture(
            Command::new("/bin/bash")
                .env_clear()
                .env("HOME", bin.path())
                .env("PATH", "")
                .env("PI_CODING_AGENT_DIR", "a=b")
                .env("TEST_API_KEY", "first\nsecond"),
            std::time::Duration::from_secs(60),
            &AtomicBool::new(false),
        )
        .unwrap();
        child.envs(parse(&output).unwrap());
        assert!(child.status().unwrap().success());
    }
}

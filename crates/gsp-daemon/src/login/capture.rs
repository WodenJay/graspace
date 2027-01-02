//! Runs the user's login shell to read what it exports.
use std::{
    io::{self, Read},
    os::{
        fd::OwnedFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const PRINT: &str = r"printf '\000GSP\000'; exec /usr/bin/env -0";

// Login Bash can skip .bashrc entirely, including nvm's PATH setup, but most profiles load it
// themselves. Reading the startup files here, in Bash's own order, shows whether one did.
const BASH: &str = r#"
# Keep profile jobs in the shell's process group so cancellation reaches them.
set +m
trap 'if [[ ${BASH_SOURCE[0]-} != "${GSP_FILE-}" ]]; then GSP_FILE=${BASH_SOURCE[0]-}; if [[ $GSP_FILE -ef ~/.bashrc ]]; then GSP_BASHRC=1; trap - DEBUG; set +T; fi; fi' DEBUG
set -T
if [[ -r /etc/profile ]]; then . /etc/profile; fi
if [[ -r ~/.bash_profile ]]; then . ~/.bash_profile
elif [[ -r ~/.bash_login ]]; then . ~/.bash_login
elif [[ -r ~/.profile ]]; then . ~/.profile; fi
if [[ -z ${GSP_BASHRC-} ]]; then
  trap - DEBUG; set +T
  if [[ -r ~/.bashrc ]]; then . ~/.bashrc; fi
fi
"#;

pub(super) fn capture(
    shell: &mut Command,
    limit: Duration,
    cancel: &AtomicBool,
) -> io::Result<Vec<u8>> {
    let (mut reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    if std::path::Path::new(shell.get_program()).ends_with("bash") {
        shell.args(["--noprofile", "-ilc", &format!("{BASH}{PRINT}")]);
    } else {
        shell.args(["-ilc", PRINT]);
    }
    let mut child = shell
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(OwnedFd::from(writer))
        .process_group(0)
        .spawn()?;

    // A startup script can hang, flood stdout or leave a background writer.
    // Stop at shell exit instead of waiting for all inherited handles to close.
    let deadline = Instant::now() + limit;
    let mut output = Vec::new();
    const LIMIT: u64 = 1024 * 1024;
    while Instant::now() < deadline && !cancel.load(Ordering::Relaxed) {
        let finished = match child.try_wait() {
            Ok(Some(status)) if status.success() => true,
            Ok(Some(_)) => return Err(io::ErrorKind::InvalidData.into()),
            Ok(None) => false,
            Err(_) => break,
        };
        let mut available = reader.by_ref().take(LIMIT + 1 - output.len() as u64);
        let read = available.read_to_end(&mut output);
        if output.len() as u64 > LIMIT || read.is_err_and(|e| e.kind() != io::ErrorKind::WouldBlock)
        {
            if finished {
                return Err(io::ErrorKind::InvalidData.into());
            }
            break;
        }
        if finished {
            return Ok(output);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    // SAFETY: the unreaped shell leads its own process group.
    unsafe { kill(-(child.id() as i32), 9) };
    let _ = child.wait();
    Err(io::ErrorKind::TimedOut.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::login::parse;
    use std::{fs, path::Path};

    const PATIENT: Duration = Duration::from_secs(60);

    fn bash(home: &Path) -> Command {
        let mut shell = Command::new("/bin/bash");
        shell
            .env_clear()
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin");
        shell
    }

    #[test]
    fn bashrc_loads_once_whether_or_not_the_profile_loads_it() {
        for profile in [
            None,
            Some("export OTHER=1"),
            Some(r#"if [ -n "$BASH_VERSION" ]; then . "$HOME/.bashrc"; fi"#),
            Some("rc=~/.bashrc; load() { . \"$rc\"; }; load"),
        ] {
            let home = tempfile::tempdir().unwrap();
            fs::write(
                home.path().join(".bashrc"),
                "case $- in *i*) ;; *) return;; esac\nexport LOADS=x$LOADS\n",
            )
            .unwrap();
            if let Some(profile) = profile {
                fs::write(home.path().join(".profile"), profile).unwrap();
            }
            let output = capture(&mut bash(home.path()), PATIENT, &AtomicBool::new(false));
            let found = parse(&output.unwrap()).unwrap();
            let loads = found.iter().find(|(key, _)| key == "LOADS");
            assert_eq!(loads.unwrap().1, "x", "{profile:?}");
        }
    }

    #[test]
    fn a_hanging_profile_ends_with_its_children() {
        for cancelled in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let marker = home.path().join("child");
            fs::write(
                home.path().join(".bashrc"),
                "(sleep 2; echo alive > ~/child) & sleep 60",
            )
            .unwrap();
            let cancel = AtomicBool::new(cancelled);
            let started = Instant::now();
            assert!(capture(&mut bash(home.path()), Duration::from_secs(1), &cancel).is_err());
            assert!(started.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_secs(3));
            assert!(!marker.exists());
        }
    }
}

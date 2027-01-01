use std::process::Command;

#[cfg(unix)]
pub fn prepare_desktop_environment() {
    use std::{env, io::IsTerminal, os::unix::process::CommandExt};

    if std::io::stdin().is_terminal()
        || std::io::stdout().is_terminal()
        || std::io::stderr().is_terminal()
        || [
            "GSP_LOGIN_READY",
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
    // Re-exec before opening the window so detection, the daemon and herdr-core
    // inherit the same exports without mutating a live process's environment.
    if let Ok(exe) = env::current_exe()
        && let Some(shell) = env::var_os("SHELL").map(std::path::PathBuf::from)
        && shell.is_absolute()
        && let Some(home) = env::home_dir()
        && let Ok(output) = capture(Command::new(shell).current_dir(home))
    {
        let mut command = Command::new(exe);
        if apply(&mut command, &output).is_some() {
            let _ = command
                .args(env::args_os().skip(1))
                .env("GSP_LOGIN_READY", "1")
                .exec();
        }
    }
}

#[cfg(unix)]
fn capture(shell: &mut Command) -> std::io::Result<Vec<u8>> {
    use std::{
        io::{self, Read},
        os::{
            fd::OwnedFd,
            unix::{net::UnixStream, process::CommandExt},
        },
        process::Stdio,
        time::{Duration, Instant},
    };

    let (mut reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    // Login Bash can skip .bashrc entirely, including nvm's PATH setup.
    let mut script = String::new();
    if std::path::Path::new(shell.get_program()).ends_with("bash") {
        let commands = gsp_agents::ALL
            .iter()
            .flat_map(|a| a.required_commands().iter().copied())
            .collect::<Vec<_>>()
            .join(" ");
        script.push_str(&format!(
            "if [[ -r ~/.bashrc ]] && ! type -P {commands} >/dev/null; then . ~/.bashrc; fi; "
        ));
    }
    script.push_str(r"printf '\000GSP\000'; exec /usr/bin/env -0");
    let mut child = shell
        .args(["-ilc", &script])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(OwnedFd::from(writer))
        .process_group(0)
        .spawn()?;

    // A startup script can hang, flood stdout or leave a background writer.
    // Stop at shell exit instead of waiting for all inherited handles to close.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut output = Vec::new();
    const LIMIT: u64 = 1024 * 1024;
    while Instant::now() < deadline {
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

fn apply(command: &mut Command, output: &[u8]) -> Option<()> {
    // Ignore startup banners. Never apply a truncated environment.
    let marker = b"\0GSP\0";
    let start = output.windows(marker.len()).position(|w| w == marker)?;
    let entries = output[start + marker.len()..].strip_suffix(&[0])?;
    for entry in entries.split(|&b| b == 0) {
        let eq = entry.iter().position(|&b| b == b'=')?;
        let key = std::str::from_utf8(&entry[..eq]).ok()?;
        if key.is_empty() {
            return None;
        }
        if matches!(key, "PWD" | "OLDPWD" | "SHLVL" | "_") || key.starts_with("GSP_") {
            continue;
        }
        let value = &entry[eq + 1..];
        #[cfg(unix)]
        let value: &std::ffi::OsStr = std::os::unix::ffi::OsStrExt::from_bytes(value);
        #[cfg(windows)]
        let value = std::str::from_utf8(value).ok()?;
        command.env(key, value);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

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
        let output = capture(
            Command::new("/bin/bash")
                .arg("--noprofile")
                .env_clear()
                .env("HOME", bin.path())
                .env("PATH", "")
                .env("PI_CODING_AGENT_DIR", "a=b")
                .env("TEST_API_KEY", "first\nsecond"),
        )
        .unwrap();
        apply(&mut child, &output).unwrap();
        assert!(child.status().unwrap().success());
    }
}

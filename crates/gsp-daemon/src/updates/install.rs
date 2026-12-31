use super::{Source, installed, package::Package};
use std::{
    env, fs, io,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

pub(super) fn enabled(source: Source) -> bool {
    // Enable real installations per platform only after hosted upgrade and rollback pass.
    const PLATFORM_PROVEN: bool = false;
    match source {
        Source::GitHub => PLATFORM_PROVEN && installed(),
        Source::Disabled => false,
        Source::Fixture(_) => {
            cfg!(debug_assertions)
                && env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
                && env::var("INSTALL_RUNNER").as_deref() == Ok("github-hosted")
                && env::var("GSP_TEST_APP_INSTALL").as_deref() == Ok("1")
                && env::var_os("GSP_TEST_OLD_DAEMON")
                    .and_then(|path| fs::canonicalize(path).ok())
                    .is_some_and(|old| {
                        env::current_exe()
                            .and_then(fs::canonicalize)
                            .is_ok_and(|exe| exe == old)
                    })
        }
    }
}

fn hidden(path: &Path) -> Command {
    let mut command = Command::new(path);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

// A separate process owns the staging directory and waits for Setup even after
// PrepareUpgrade ends the daemon. Stay inside the test supervisor's process tree.
pub(super) fn launch(package: &Package) -> io::Result<Child> {
    let mut child = hidden(&env::current_exe()?)
        .arg("--install-update")
        .stdin(Stdio::piped())
        .spawn()?;
    if let Err(error) = serde_json::to_writer(child.stdin.take().unwrap(), package) {
        let _ = child.wait();
        return Err(error.into());
    }
    Ok(child)
}

fn run(mut command: Command) -> io::Result<ExitStatus> {
    let mut child = command.spawn()?;
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(windows)]
fn setup(file: &Path) -> io::Result<Command> {
    let mut setup = hidden(file);
    setup.args(["/VERYSILENT", "/SP-", "/SUPPRESSMSGBOXES", "/NORESTART"]);
    Ok(setup)
}

#[cfg(unix)]
fn setup(file: &Path) -> io::Result<Command> {
    let stage = file.parent().unwrap();
    let mut tar = hidden(Path::new("/usr/bin/tar"));
    tar.arg("-xzf").arg(file).arg("-C").arg(stage);
    if !run(tar)?.success() {
        return Err(io::Error::other("could not unpack update"));
    }
    let name = file
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .trim_end_matches(".tar.gz");
    Ok(hidden(&stage.join(name).join("install.sh")))
}

pub fn install_update(home: &Path) -> io::Result<()> {
    let source = Source::for_home(home);
    if !enabled(source) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let package: Package = serde_json::from_reader(io::stdin().lock())?;
    let dir = home.join("updates");
    let lock = fs::File::create(dir.join("install.lock"))?;
    lock.try_lock()?;
    // Verify the private copy, not a path a later download or cleanup could replace.
    let marker = dir.join("ready.json");
    let ready = serde_json::to_vec(&package)?;
    if fs::read(&marker)? != ready {
        return Err(io::ErrorKind::InvalidData.into());
    }
    semver::Version::parse(&package.version).map_err(io::Error::other)?;
    let stage = tempfile::tempdir_in(&dir)?;
    let file = package.path(stage.path());
    fs::copy(package.path(&dir), &file)?;
    if !package.verified(stage.path()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let status = run(setup(&file)?)?;
    if status.success() && fs::read(&marker).ok() == Some(ready) {
        let _ = fs::remove_file(marker);
        let _ = fs::remove_file(package.path(&dir));
    }
    if matches!(source, Source::Fixture(_)) {
        crate::save(
            &home.join("installer-exit"),
            status.code().unwrap_or(-1).to_string().into_bytes(),
        )?;
    }
    if !status.success() {
        return Err(io::Error::other(format!("installer exited with {status}")));
    }
    Ok(())
}

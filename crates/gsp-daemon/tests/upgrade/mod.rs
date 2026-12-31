use super::{Daemon, Home, connect};
use gsp_core::Organize::{CreateProject, Pin, Rename};
use gsp_herdr_client::Connection;
use std::{env, fs, io, path::Path, process::Command, time::Duration};

// Read the command's own PID and per-process nonce, not the shell PID. The
// second marker cannot be in scrollback until we create the file after setup.
const PULSE: &str = r#"
$id = "$PID-$([guid]::NewGuid())"
while (Test-Path ./pulse.ps1) {
    if (Test-Path ./upgraded) { "after:$id;" } else { "before:$id;" }
    Start-Sleep -Milliseconds 200
}
"#;

fn pulse(socket: &Path, terminal: &str, prefix: &str) -> io::Result<String> {
    let mut rpc = Connection::connect(socket)?;
    for _ in 0..200 {
        let text = rpc.read(terminal)?;
        if let Some(id) = text
            .lines()
            .find_map(|line| line.trim().strip_prefix(prefix)?.strip_suffix(';'))
        {
            return Ok(id.to_owned());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(io::Error::other(format!("no {prefix} command output")))
}

fn command(file: &Path, home: &Path) -> Command {
    let mut command = Command::new(file);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    command
        .env("GSP_DATA_DIR", home)
        .env_remove("GSP_HERDR")
        .env("XDG_STATE_HOME", home)
        .env("XDG_CONFIG_HOME", home);
    command
}

pub fn rollback(fault: &str) -> io::Result<()> {
    let home = Home::new()?;
    let home = home.path();
    let stub = env::current_exe()?;
    let mut old = super::start(home, &stub)?;
    let client = connect(home)?;
    let mut settings = client.settings()?;
    settings.notifications = false;
    client.set_settings(&settings)?;
    let session = client.create(home)?;
    client.organize(CreateProject("Work".into(), Some(session.id)))?;
    client.organize(Pin(session.id, true))?;
    let before = client.sidebar()?;
    fs::write(home.join("old-core"), [])?;
    fs::write(home.join(fault), [])?;
    let status = super::upgrade_command(home, &stub)?.status()?;
    assert!(!status.success());
    assert!(old.0.try_wait()?.is_some_and(|s| s.success()));
    let restored = connect(home)?;
    assert_eq!(restored.settings()?, settings);
    assert_eq!(restored.sessions()?, [session]);
    let after = restored.sidebar()?;
    assert!(after.rows[0].live);
    assert_eq!(after.projects, before.projects);
    assert_eq!(after.rows[0].label, before.rows[0].label);
    let failure = gsp_daemon::upgrade::failure(home)?.unwrap();
    assert_eq!(failure.version, gsp_core::VERSION);
    assert!(!failure.reason.is_empty());
    assert!(super::upgrade_command(home, &stub)?.status()?.success());
    assert!(gsp_daemon::upgrade::failure(home)?.is_none());
    connect(home)?.quit_all()
}

pub fn run(installer: &Path) -> io::Result<()> {
    if env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || env::var("INSTALL_RUNNER").as_deref() != Ok("github-hosted")
    {
        return Err(io::Error::other("upgrade requires a GitHub-hosted runner"));
    }
    let old = env::var_os("GSP_TEST_OLD_DAEMON").unwrap();
    let expected = env::var_os("GSP_TEST_NEW_DAEMON").unwrap();
    let rollback = expected == old;
    // Drop Home before Daemon so the old daemon can stop its own core on failure.
    let mut daemon;
    let home = Home::new()?;
    daemon = Daemon(command(Path::new(&old), home.path()).spawn()?);
    let client = connect(home.path())?;
    let mut settings = client.settings()?;
    settings.notifications = false;
    settings.font_size = 18;
    client.set_settings(&settings)?;
    fs::write(home.path().join("pulse.ps1"), PULSE)?;
    let session = client.create(home.path())?;
    client.organize(Rename(session.id, "Build".into()))?;
    client.organize(CreateProject("Work".into(), Some(session.id)))?;
    client.organize(Pin(session.id, true))?;
    let before = client.sidebar()?;
    assert!(before.rows[0].label.pinned);
    assert_eq!(before.projects, ["Work"]);
    Connection::connect(&client.socket)?
        .send(&session.terminal, "pwsh -NoProfile -File ./pulse.ps1\r")?;
    let id = pulse(&client.socket, &session.terminal, "before:")?;

    let mut setup = command(installer, home.path());
    #[cfg(windows)]
    setup.args(["/VERYSILENT", "/SP-", "/SUPPRESSMSGBOXES", "/NORESTART"]);
    let status = setup.status()?;
    assert_eq!(
        status.success(),
        !rollback,
        "unexpected setup result: {status}"
    );
    assert!(
        daemon.0.try_wait()?.is_some_and(|s| s.success()),
        "old daemon still running or failed"
    );
    let next = connect(home.path())?;
    let executable = fs::canonicalize(expected)?;
    let system = sysinfo::System::new_all();
    assert!(
        system.processes().values().any(|p| p
            .exe()
            .is_some_and(|path| fs::canonicalize(path).as_ref().ok() == Some(&executable))),
        "no daemon running from {}",
        executable.display()
    );
    let mut core = Connection::connect(&next.socket)?;
    if rollback {
        assert!(home.path().join("adopted-core").exists());
        assert_eq!(core.identity()?.1, "0.1.22");
        let failure = gsp_daemon::upgrade::failure(home.path())?.unwrap();
        assert_eq!(failure.version, "0.0.0-1");
        assert!(!failure.reason.is_empty());
    } else {
        core.pid()?;
    }
    drop(core);
    fs::write(home.path().join("upgraded"), [])?;
    assert_eq!(pulse(&next.socket, &session.terminal, "after:")?, id);
    assert_eq!(next.sessions()?, [session]);
    assert_eq!(next.settings()?, settings);
    let after = next.sidebar()?;
    assert_eq!(after.projects, before.projects);
    assert!(after.rows[0].live);
    assert_eq!(after.rows[0].label, before.rows[0].label);
    next.quit_all()
}

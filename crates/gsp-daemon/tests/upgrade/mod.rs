use super::{Daemon, Home, connect};
use gsp_core::Organize::{Pin, Rename, RenameWorkspace};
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
        .env("PI_CODING_AGENT_DIR", home.join("adapter"))
        .env_remove("PI_CODING_AGENT_SESSION_DIR")
        .env_remove("GSP_HERDR")
        .env("XDG_STATE_HOME", home)
        .env("XDG_CONFIG_HOME", home);
    command
}

pub fn cleanup() -> io::Result<()> {
    let home = Home::new()?;
    let root = home.path().join("Custom Apps");
    let prefix = if cfg!(windows) { "" } else { "v" };
    let release = |version: &str| root.join(format!("{prefix}{version}"));
    let old = release("0.0.0-0");
    let active = release("0.0.0");
    let daemon = format!("gsp-daemon{}", env::consts::EXE_SUFFIX);
    let bin = if cfg!(target_os = "macos") {
        "Graspace.app/Contents/MacOS/"
    } else {
        ""
    };
    let package = |version: &str| -> io::Result<_> {
        let dir = release(version);
        fs::create_dir_all(dir.join(bin))?;
        let dirs = if bin.is_empty() {
            ""
        } else {
            "Graspace.app\nGraspace.app/Contents\nGraspace.app/Contents/MacOS\n"
        };
        fs::write(
            dir.join("graspace-files.txt"),
            format!("Graspace {version}\n{dirs}{bin}{daemon}\n"),
        )?;
        Ok(dir)
    };
    let activate = |dir: &Path| {
        fs::rename(
            dir.join("graspace-files.txt"),
            dir.join(".graspace-installed"),
        )
    };
    package("0.0.0")?;
    activate(&package("0.0.0-0")?)?;
    let extracted = package("0.0.0-1")?;
    let helper = package("0.0.0-2")?;
    activate(&helper)?;
    let stub = helper.join(format!("{bin}{daemon}"));
    fs::copy(env::current_exe()?, &stub)?;
    let unrelated = release("0.0.0-3");
    fs::create_dir(&unrelated)?;
    fs::write(unrelated.join(&daemon), b"user file")?;
    #[cfg(windows)]
    let (blocked, handle) = {
        use std::os::windows::fs::OpenOptionsExt;
        let blocked = package("0.0.0-4")?;
        activate(&blocked)?;
        let file = blocked.join(&daemon);
        fs::write(&file, b"locked")?;
        let handle = fs::OpenOptions::new().read(true).share_mode(0).open(file)?;
        (blocked, handle)
    };
    let exe = active.join(format!("{bin}{daemon}"));
    fs::copy(super::daemon_exe(), &exe)?;
    let pin = gsp_herdr_client::VERSION;
    let runtime = root.join(format!("herdr-{pin}"));
    fs::write(exe.with_file_name("herdr-version.txt"), pin)?;
    fs::create_dir(&runtime)?;
    let core_name = format!("herdr-core{}", env::consts::EXE_SUFFIX);
    let core = runtime.join(&core_name);
    fs::copy(env::current_exe()?, &core)?;
    let receipt = |dir: &Path, version: &str, file: &str| {
        fs::write(
            dir.join(".graspace-installed"),
            format!("herdr-core {version}\n{file}\n"),
        )
    };
    receipt(&runtime, pin, &core_name)?;
    let obsolete = root.join("herdr-0.1.21");
    fs::create_dir(&obsolete)?;
    receipt(&obsolete, "0.1.21", &daemon)?;
    let unknown = root.join("herdr-0.1.20");
    fs::create_dir(&unknown)?;
    receipt(&unknown, "0.1.20", &daemon)?;
    fs::write(unknown.join("notes"), b"keep")?;
    let busy = root.join("herdr-0.1.22");
    fs::create_dir(&busy)?;
    receipt(&busy, "0.1.22", &daemon)?;
    let worker = busy.join(&daemon);
    fs::copy(env::current_exe()?, &worker)?;
    let mut child = Daemon(
        command(&worker, home.path())
            .arg("--wait-for-cleanup")
            .spawn()?,
    );
    let mut running = Daemon(command(&exe, home.path()).env("GSP_HERDR", &stub).spawn()?);
    let client = connect(home.path())?;
    assert!(old.is_dir());
    assert!(obsolete.is_dir());
    activate(&active)?;
    wait_removed(&old)?;
    #[cfg(windows)]
    {
        assert!(blocked.is_dir());
        drop(handle);
        wait_removed(&blocked)?;
    }
    wait_removed(&obsolete)?;
    assert!(worker.is_file());
    child.0.kill()?;
    child.0.wait()?;
    wait_removed(&busy)?;
    assert_eq!(fs::read(unknown.join("notes"))?, b"keep");
    assert!(runtime.join(".graspace-installed").is_file());
    assert!(core.is_file());
    assert!(stub.is_file());
    client.quit_all()?;
    assert!(running.0.wait()?.success());
    let mut restarted = Daemon(command(&exe, home.path()).spawn()?);
    let client = connect(home.path())?;
    wait_removed(&helper)?;
    assert!(extracted.is_dir(), "uninstalled archive deleted");
    assert_eq!(fs::read(unrelated.join(&daemon))?, b"user file");
    client.quit_all()?;
    assert!(restarted.0.wait()?.success());
    Ok(())
}

pub fn uninstall() -> io::Result<()> {
    let home = Home::new()?;
    let root = home.path().join("Custom Apps");
    let release = if cfg!(target_os = "macos") {
        "v0.0.0/Graspace.app/Contents/MacOS"
    } else if cfg!(windows) {
        "0.0.0"
    } else {
        "v0.0.0"
    };
    let pin = gsp_herdr_client::VERSION;
    let install = |source: &Path, dir: &str, name: &str| -> io::Result<_> {
        let file = root
            .join(dir)
            .join(format!("{name}{}", env::consts::EXE_SUFFIX));
        fs::create_dir_all(file.parent().unwrap())?;
        fs::copy(source, &file)?;
        Ok(file)
    };
    let stub = env::current_exe()?;
    let exe = install(&super::daemon_exe(), release, "gsp-daemon")?;
    fs::write(exe.with_file_name("herdr-version.txt"), pin)?;
    install(&stub, &format!("herdr-{pin}"), "herdr-core")?;
    let unrelated = install(&stub, "Other", "tool")?;
    let mut unrelated = Daemon(
        command(&unrelated, home.path())
            .arg("--wait-for-cleanup")
            .spawn()?,
    );
    let stop = |data: &Path| command(&exe, data).arg("--stop").status();

    let mut daemon = Daemon(command(&exe, home.path()).spawn()?);
    let client = connect(home.path())?;
    let mut settings = client.settings()?;
    settings.font_size = 18;
    client.set_settings(&settings)?;
    // Another data folder's daemon cannot be found, so its files stay in use.
    assert!(!stop(&root)?.success());
    assert!(daemon.0.try_wait()?.is_none());
    assert!(stop(home.path())?.success());
    assert!(daemon.0.try_wait()?.is_some_and(|exit| exit.success()));
    assert!(Connection::connect(&client.socket).is_err());

    let mut crashed = Daemon(command(&exe, home.path()).spawn()?);
    let client = connect(home.path())?;
    assert_eq!(client.settings()?, settings);
    crashed.0.kill()?;
    crashed.0.wait()?;
    assert!(Connection::connect(&client.socket).is_ok());
    assert!(stop(home.path())?.success());
    assert!(Connection::connect(&client.socket).is_err());
    assert!(stop(home.path())?.success(), "nothing left to stop");
    assert!(unrelated.0.try_wait()?.is_none());
    Ok(())
}

fn wait_removed(path: &Path) -> io::Result<()> {
    for _ in 0..200 {
        if !path.try_exists()? {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(io::Error::other(format!(
        "obsolete release: {}",
        path.display()
    )))
}

pub fn inactive() -> io::Result<()> {
    let home = Home::new()?;
    let home = home.path();
    let failed = super::upgrade_command(home, &home.join("missing-core"))?.status()?;
    assert!(!failed.success());
    let root = env::var_os("GSP_TEST_ROOT").unwrap();
    let log = fs::read_to_string(Path::new(&root).join("upgrade.log"))?;
    assert!(log.contains("Error:"), "missing startup stderr: {log}");
    assert!(log.contains("replacement daemon exited: "), "{log}");
    assert!(gsp_daemon::upgrade::failure(home)?.is_some());
    assert!(
        super::upgrade_command(home, &env::current_exe()?)?
            .status()?
            .success()
    );
    assert!(gsp_daemon::upgrade::failure(home)?.is_none());
    assert!(fs::File::open(home.join("daemon.lock"))?.try_lock().is_ok());
    assert!(!home.join("owner").exists());
    Ok(())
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
    client.set_automatic_updates(true)?;
    let session = client.create(client.add_workspace(home)?.id)?;
    client.organize(RenameWorkspace(session.workspace_id, "Work".into()))?;
    client.organize(Pin(session.id, true))?;
    let before = client.sidebar()?;
    let output = home.join("output/GSP11-1.gz");
    let earlier = output.with_extension("shells").join("0");
    fs::create_dir_all(earlier.parent().unwrap())?;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut encoder, b"keep")?;
    let bytes = encoder.finish()?;
    fs::write(&output, &bytes)?;
    fs::write(&earlier, &bytes)?;
    fs::write(home.join("history-v6"), [0, 0])?;
    fs::write(
        home.join("editor-tabs"),
        include_bytes!("../preservation/current/editor-tabs"),
    )?;
    let tabs = client.files()?.tabs()?;
    fs::write(home.join("old-core"), [])?;
    fs::write(home.join(fault), [])?;
    let status = super::upgrade_command(home, &stub)?.status()?;
    assert!(!status.success());
    assert!(old.0.try_wait()?.is_some_and(|s| s.success()));
    assert_eq!(fs::read(&output)?, bytes);
    assert_eq!(fs::read(&earlier)?, bytes);
    assert!(!home.join("output/GSP11-2.gz").exists());
    assert_eq!(fs::read(home.join("history-v6"))?, [0, 0]);
    assert!(!home.join("history-v7").exists());
    let restored = connect(home)?;
    assert_eq!(restored.settings()?, settings);
    assert_eq!(restored.files()?.tabs()?, tabs);
    assert!(restored.updates()?.automatic);
    assert_eq!(restored.sessions()?, [session]);
    let after = restored.sidebar()?;
    assert!(after.rows[0].live);
    assert_eq!(after.workspaces, before.workspaces);
    assert_eq!(after.rows[0].label, before.rows[0].label);
    let failure = gsp_daemon::upgrade::failure(home)?.unwrap();
    assert_eq!(failure.version, gsp_core::VERSION);
    assert_eq!(restored.updates()?.install_failed.as_ref(), Some(&failure));
    assert!(!failure.reason.is_empty());
    assert!(super::upgrade_command(home, &stub)?.status()?.success());
    assert!(gsp_daemon::upgrade::failure(home)?.is_none());
    let upgraded = connect(home)?;
    assert_eq!(upgraded.files()?.tabs()?, tabs);
    upgraded.quit_all()
}

fn cold_start(home: &Path, executable: &Path, old: &Path) -> io::Result<()> {
    let mut restarted = Daemon(command(executable, home).spawn()?);
    let client = connect(home)?;
    wait_removed(old)?;
    assert_eq!(
        Connection::connect(&client.socket)?.identity()?.1,
        gsp_herdr_client::VERSION
    );
    wait_removed(&old.parent().unwrap().join("herdr-0.1.22"))?;
    client.quit_all()?;
    assert!(restarted.0.wait()?.success());
    Ok(())
}

fn wait_for(mut ready: impl FnMut() -> io::Result<bool>) -> io::Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(330);
    while !ready()? {
        if std::time::Instant::now() >= deadline {
            return Err(io::Error::other("app upgrade timed out"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

// Go through Launch Services: executing Contents/MacOS/gsp-gui directly
// would not establish that the installed unsigned bundle can open.
#[cfg(target_os = "macos")]
fn open_bundle(home: &Path, new_instance: bool) -> io::Result<()> {
    let link = Path::new(&env::var_os("HOME").unwrap()).join("Applications/Graspace.app");
    fs::File::create(home.join("window.lock"))?;
    let mut open = Command::new("/usr/bin/open");
    if new_instance {
        open.arg("-n");
    }
    assert!(
        open.args(["-g", "-j", "--env", "GSP_TEST_BUNDLE=1", "--env"])
            .arg(format!("GSP_DATA_DIR={}", home.display()))
            .arg("--env")
            .arg(format!("PI_CODING_AGENT_DIR={}/adapter", home.display()))
            .arg("--env")
            .arg(format!(
                "PI_CODING_AGENT_SESSION_DIR={}/adapter/sessions",
                home.display()
            ))
            .arg(link)
            .status()?
            .success()
    );
    wait_for_window(home, true)
}

#[cfg(target_os = "macos")]
fn wait_for_window(home: &Path, open: bool) -> io::Result<()> {
    let lease = fs::File::open(home.join("window.lock"))?;
    wait_for(|| match lease.try_lock() {
        Ok(()) => {
            lease.unlock()?;
            Ok(!open)
        }
        Err(fs::TryLockError::WouldBlock) => Ok(open),
        Err(error) => Err(error.into()),
    })
}

pub fn run(installer: &Path) -> io::Result<()> {
    if env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || env::var("INSTALL_RUNNER").as_deref() != Ok("github-hosted")
    {
        return Err(io::Error::other("upgrade requires a GitHub-hosted runner"));
    }
    if env::var("GSP_TEST_UPGRADE").as_deref() == Ok("fresh") {
        let home = Home::new()?;
        let mut launch = command(installer, home.path());
        if cfg!(target_os = "macos") {
            launch.env("GSP_TEST_BUNDLE", "reopen");
        }
        let mut daemon = Daemon(launch.spawn()?);
        let client = connect(home.path())?;
        let mut core = Connection::connect(&client.socket)?;
        assert_eq!(core.identity()?.1, gsp_herdr_client::VERSION);
        fs::write(home.path().join("pulse.ps1"), PULSE)?;
        let session = client.create(client.add_workspace(home.path())?.id)?;
        core.send(&session.terminal, "pwsh -NoProfile -File ./pulse.ps1\r")?;
        pulse(&client.socket, &session.terminal, "before:")?;
        #[cfg(windows)]
        if let Some(uninstaller) = env::var_os("GSP_TEST_UNINSTALLER") {
            let stored = || {
                gsp_daemon::STORED_FILES
                    .into_iter()
                    .filter(|name| home.path().join(name).is_file())
                    .collect::<Vec<_>>()
            };
            let before = stored();
            let status = command(Path::new(&uninstaller), home.path())
                .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
                .status()?;
            assert!(status.success(), "uninstall: {status}");
            assert!(daemon.0.try_wait()?.is_some_and(|exit| exit.success()));
            assert!(Connection::connect(&client.socket).is_err());
            // The uninstaller exits just before it removes itself.
            wait_removed(Path::new(&uninstaller).parent().unwrap())?;
            assert!(before.contains(&"sessions"));
            assert!(before.iter().all(|name| stored().contains(name)));
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        {
            open_bundle(home.path(), true)?;
            // Ask only the GUI to exit. Wait for its claim, not just the window lease.
            let close = fs::File::open(home.path().join("upgrade.lock"))?;
            close.lock()?;
            wait_for_window(home.path(), false)?;
            fs::File::open(home.path().join("window-owner.lock"))?.lock()?;
            drop(close);

            open_bundle(home.path(), false)?;
            assert!(daemon.0.try_wait()?.is_none());
        }
        client.quit_all()?;
        assert!(daemon.0.wait()?.success());
        #[cfg(target_os = "macos")]
        wait_for_window(home.path(), false)?;
        return Ok(());
    }
    let old = env::var_os("GSP_TEST_OLD_DAEMON").unwrap();
    let expected = env::var_os("GSP_TEST_NEW_DAEMON").unwrap();
    let rollback = expected == old;
    // Drop Home before Daemon so the old daemon can stop its own core on failure.
    let mut daemon;
    let home = Home::new()?;
    let depth = if cfg!(target_os = "macos") { 4 } else { 1 };
    let old_release = Path::new(&old).ancestors().nth(depth).unwrap();
    let mode = env::var("GSP_TEST_UPGRADE").unwrap();
    let fixture = env::var("GSP_TEST_FIXTURE").unwrap();
    let same_pin = fixture != "changed";
    let mut setup = command(installer, home.path());
    #[cfg(windows)]
    setup.args(["/VERYSILENT", "/SP-", "/SUPPRESSMSGBOXES", "/NORESTART"]);
    if mode == "dormant" {
        assert!(setup.status()?.success());
        assert!(Path::new(&old).is_file());
        return cold_start(home.path(), Path::new(&expected), old_release);
    }
    let mut launch = command(Path::new(&old), home.path());
    let server = if mode == "app" {
        let server = std::net::TcpListener::bind("127.0.0.1:0")?;
        server.set_nonblocking(true)?;
        launch
            .env("GSP_TEST_RELEASE_ADDR", server.local_addr()?.to_string())
            .env("GSP_TEST_APP_INSTALL", "1");
        #[cfg(target_os = "macos")]
        launch.env("GSP_TEST_BUNDLE", "1");
        // Keep the replacement and rollback daemons offline.
        fs::write(home.path().join("automatic-updates"), [0])?;
        Some(server)
    } else {
        None
    };
    daemon = Daemon(launch.spawn()?);
    let client = connect(home.path())?;
    let mut settings = client.settings()?;
    settings.notifications = false;
    settings.font_size = 18;
    client.set_settings(&settings)?;
    let original_settings = fs::read(home.path().join("settings"))?;
    fs::write(home.path().join("pulse.ps1"), PULSE)?;
    let session = client.create(client.add_workspace(home.path())?.id)?;
    client.organize(Rename(session.id, "Build".into()))?;
    client.organize(RenameWorkspace(session.workspace_id, "Work".into()))?;
    client.organize(Pin(session.id, true))?;
    let before = client.sidebar()?;
    assert!(before.rows[0].label.pinned);
    assert_eq!(before.workspace(session.workspace_id).name, "Work");
    Connection::connect(&client.socket)?
        .send(&session.terminal, "pwsh -NoProfile -File ./pulse.ps1\r")?;
    let id = pulse(&client.socket, &session.terminal, "before:")?;
    let original_pid = Connection::connect(&client.socket)?.identity()?.0;
    // An interrupted cleanup left only the receipt. Its disappearance proves
    // the new daemon ran a sweep while the live command still needed the old core.
    let idle = old_release.with_added_extension("1");
    if same_pin {
        fs::create_dir(&idle)?;
        fs::write(idle.join(".graspace-installed"), "Graspace 0.0.0-0.1\n")?;
    }

    if let Some(server) = server {
        let download = || -> io::Result<String> {
            client.check_for_updates()?;
            let version = super::updates::serve_package(&server, installer)?;
            wait_for(|| Ok(client.updates()?.ready.as_ref() == Some(&version)))?;
            Ok(version)
        };
        assert!(client.updates()?.can_install);
        let version = download()?;
        assert!(client.install_update("99.0.0").is_err());
        if same_pin {
            let file = home
                .path()
                .join("updates")
                .join(installer.file_name().unwrap());
            fs::write(file, b"corrupt")?;
            client.install_update(&version)?;
            wait_for(|| Ok(client.updates()?.ready.is_none()))?;
            assert_eq!(client.updates()?.install_failed.unwrap().version, version);
            assert_eq!(download()?, version);
        }
        // Exercise the handoff of an already open bundle on upgrade and rollback.
        #[cfg(target_os = "macos")]
        if !same_pin {
            open_bundle(home.path(), true)?;
        }
        assert!(daemon.0.try_wait()?.is_none());
        assert_eq!(
            client.install_update(&version)?.status,
            gsp_core::UpdateStatus::Installing
        );
        let result = home.path().join("installer-exit");
        wait_for(|| result.try_exists())?;
        assert_eq!(
            fs::read_to_string(result)?,
            if rollback { "1" } else { "0" }
        );
        assert!(daemon.0.try_wait()?.is_some_and(|exit| exit.success()));
        if rollback {
            let state = connect(home.path())?.updates()?;
            assert_eq!(state.ready.as_ref(), Some(&version));
            assert!(state.can_install);
        }
    } else {
        let status = setup.status()?;
        assert_eq!(
            status.success(),
            !rollback,
            "unexpected setup result: {status}"
        );
    }
    assert!(
        daemon.0.try_wait()?.is_some_and(|s| s.success()),
        "old daemon still running or failed"
    );
    let next = connect(home.path())?;
    let executable = fs::canonicalize(expected)?;
    let system = sysinfo::System::new_all();
    let running = |binary: &Path| {
        system.processes().values().any(|p| {
            p.exe()
                .is_some_and(|path| fs::canonicalize(path).as_deref().ok() == Some(binary))
        })
    };
    assert!(
        running(&executable),
        "no daemon running from {}",
        executable.display()
    );
    #[cfg(target_os = "macos")]
    if mode == "app" && !same_pin {
        // No second launch: the installer must have reopened the expected build.
        assert!(running(&executable.with_file_name("gsp-gui")));
        wait_for_window(home.path(), true)?;
    }
    drop(system);
    let mut core = Connection::connect(&next.socket)?;
    if rollback {
        // Manual: the replacement cannot read the previous settings. In-app:
        // the new core has already taken over when startup fails.
        assert_eq!(home.path().join("adopted-core").exists(), mode == "app");
        assert_eq!(fs::read(home.path().join("settings"))?, original_settings);
        assert_eq!(core.identity()?.1, "0.1.22");
        let failure = gsp_daemon::upgrade::failure(home.path())?.unwrap();
        assert_eq!(failure.version, "0.0.0");
        assert_eq!(next.updates()?.install_failed.as_ref(), Some(&failure));
        assert!(!failure.reason.is_empty());
    } else {
        assert!(next.updates()?.ready.is_none());
        assert!(next.updates()?.install_failed.is_none());
        let pid = core.pid()?;
        if same_pin {
            wait_removed(&idle)?;
            assert_eq!(pid, original_pid);
            if fixture == "legacy" {
                assert!(Path::new(&old).is_file());
            } else {
                wait_removed(old_release)?;
            }
        }
    }
    drop(core);
    fs::write(home.path().join("upgraded"), [])?;
    assert_eq!(pulse(&next.socket, &session.terminal, "after:")?, id);
    assert_eq!(next.settings()?, settings);
    let after = next.sidebar()?;
    assert_eq!(next.sessions()?, std::slice::from_ref(&session));
    assert_eq!(after.workspaces, before.workspaces);
    assert!(after.rows[0].live);
    assert_eq!(after.rows[0].label, before.rows[0].label);
    #[cfg(target_os = "macos")]
    if mode == "app" && same_pin {
        open_bundle(home.path(), true)?;
    }
    if !rollback {
        let new = next.create(session.workspace_id)?;
        Connection::connect(&next.socket)?
            .send(&new.terminal, "pwsh -NoProfile -File ./pulse.ps1\r")?;
        assert_ne!(pulse(&next.socket, &new.terminal, "after:")?, id);
    }
    next.quit_all()?;
    #[cfg(target_os = "macos")]
    if mode == "app" {
        // Let the GUI observe shutdown before the cold start retakes daemon.lock.
        wait_for_window(home.path(), false)?;
    }
    if !rollback {
        // Quit replies just before the old daemon releases its startup lock.
        fs::File::open(home.path().join("daemon.lock"))?.lock_shared()?;
        cold_start(home.path(), &executable, old_release)?;
    }
    Ok(())
}

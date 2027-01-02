#![windows_subsystem = "windows"]

use gsp_core::{Organize::*, PLAYGROUND};
use gsp_daemon::Client;
use std::{
    env, io,
    path::Path,
    process::{Child, Command},
    sync::Mutex,
    time::Duration,
};

use gsp_herdr_client::Connection;

mod common;
mod endings;
mod files;
mod graph;
mod history;
mod preservation;
mod sounds;
mod updates;
mod upgrade;

struct Home(tempfile::TempDir);
impl Home {
    fn new() -> io::Result<Self> {
        Ok(Self(tempfile::tempdir_in(
            env::var_os("GSP_TEST_ROOT").unwrap(),
        )?))
    }
    fn path(&self) -> &Path {
        self.0.path()
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        // A failed assertion may kill the daemon while its backend is still alive.
        let _ = std::fs::remove_file(self.path().join("foreign"));
        let _ = std::fs::remove_file(self.path().join("old-core"));
        let _ = Client::connect(self.path()).and_then(|c| c.quit_all());
        if let Ok(bytes) = std::fs::read(self.path().join("owner"))
            && let Ok((socket, pid, _)) =
                postcard::from_bytes::<(std::path::PathBuf, u32, String)>(&bytes)
            && let Ok(mut rpc) = Connection::connect(&socket)
        {
            let _ = rpc.stop(pid);
        }
    }
}

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn daemon_exe() -> std::path::PathBuf {
    // The worktree wrapper releases the shared build lock after copying both binaries.
    env::var_os("GSP_TEST_DAEMON")
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_gsp-daemon").into())
        .into()
}

fn daemon_command(home: &Path, binary: &Path) -> io::Result<Command> {
    configured_command(home, binary, Command::new(daemon_exe()))
}

fn configured_command(home: &Path, binary: &Path, mut command: Command) -> io::Result<Command> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    for key in [
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "USERPROFILE",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
    ] {
        command.env(key, home);
    }
    command
        .env("PI_CODING_AGENT_DIR", home.join("adapter"))
        .env_remove("PI_CODING_AGENT_SESSION_DIR");
    if binary == env::current_exe()? {
        let path = env::var_os("PATH").unwrap_or_default();
        command.env(
            "PATH",
            env::join_paths(std::iter::once(home.to_owned()).chain(env::split_paths(&path)))
                .unwrap(),
        );
    }
    command
        .env_remove("GSP_TEST_RELEASE_ADDR")
        .env("GSP_DATA_DIR", home)
        .env("GSP_HERDR", binary)
        .env("XDG_STATE_HOME", home)
        .env("XDG_CONFIG_HOME", home);
    Ok(command)
}

fn start(home: &Path, binary: &Path) -> io::Result<Daemon> {
    Ok(Daemon(daemon_command(home, binary)?.spawn()?))
}

fn upgrade_command(home: &Path, binary: &Path) -> io::Result<Command> {
    let mut command = daemon_command(home, binary)?;
    command.arg("--upgrade").arg(daemon_exe());
    Ok(command)
}

fn connect(home: &Path) -> io::Result<Client> {
    for _ in 0..400 {
        if let Ok(client) = Client::connect(home)
            && client.sessions().is_ok()
        {
            return Ok(client);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err(io::Error::other("daemon not ready"))
}

fn main() -> io::Result<()> {
    match env::args().nth(1).as_deref() {
        Some("--wait-for-cleanup") => loop {
            std::thread::park();
        },
        Some("serve") => return stub(),
        Some("sound-daemon") => return sounds::daemon(),
        Some("--gsp-supervise") => return common::supervise(),
        Some("--gsp-tests") => {}
        _ => return common::run(),
    }
    #[cfg(windows)]
    common::contain()?;
    if let Some(installer) = env::var_os("GSP_TEST_INSTALLER") {
        return upgrade::run(Path::new(&installer));
    }
    // Slowest first, so a long scenario doesn't start last and run alone.
    let mut scenarios: Vec<(&str, Scenario)> = vec![
        ("conversations", Box::new(conversations)),
        ("sounds", Box::new(sounds::check)),
        ("history", Box::new(history::check)),
        ("pending_spend", Box::new(history::pending_spend)),
        ("graph", Box::new(graph::check)),
        ("files", Box::new(files::check)),
        ("editor_tabs", Box::new(editor_tabs)),
        ("preservation", Box::new(preservation::check)),
        ("current", Box::new(preservation::current)),
        ("remove_agent", Box::new(remove_agent)),
    ];
    if let Some(file) = env::var_os("GSP_TEST_HERDR") {
        let core = file.clone();
        scenarios.push(("real", Box::new(move || real(Path::new(&core)))));
        scenarios.push((
            "endings",
            Box::new(move || endings::check(Path::new(&file))),
        ));
    } else {
        eprintln!("GSP_TEST_HERDR is not set: skipping real and endings");
    }
    scenarios.extend([
        ("playground_resume", Box::new(playground_resume) as Scenario),
        ("updates", Box::new(updates::run)),
        ("workspaces", Box::new(workspaces)),
        ("arrangement", Box::new(arrangement)),
        ("old_store", Box::new(old_store)),
        ("damaged_data", Box::new(damaged_data)),
        ("inactive", Box::new(upgrade::inactive)),
        ("fail-start", Box::new(|| upgrade::rollback("fail-start"))),
        ("fail-core", Box::new(|| upgrade::rollback("fail-core"))),
        ("failed_observation", Box::new(failed_observation)),
        ("unused_agent", Box::new(unused_agent)),
        ("continued_output", Box::new(continued_output)),
        ("kept_output", Box::new(kept_output)),
        ("remove_workspace", Box::new(remove_workspace)),
        ("archive_workspace", Box::new(archive_workspace)),
        ("archive", Box::new(archive)),
        ("recovery", Box::new(recovery)),
        ("sidebar_order", Box::new(sidebar_order)),
        ("lifecycle", Box::new(lifecycle)),
    ]);
    let names: Vec<_> = env::args().skip(2).collect();
    for name in &names {
        if !["cleanup", "uninstall"].contains(&name.as_str())
            && !scenarios.iter().any(|(key, _)| key == name)
        {
            return Err(io::Error::other(format!(
                "unknown background scenario: {name}"
            )));
        }
    }
    let selected = |key: &str| names.is_empty() || names.iter().any(|name| name == key);
    // Copies executables. On Linux, a concurrent fork could still hold one open for writing.
    if selected("cleanup") {
        upgrade::cleanup()?;
    }
    if selected("uninstall") {
        upgrade::uninstall()?;
    }
    scenarios.retain(|(key, _)| selected(key));
    run_all(scenarios)
}

type Scenario = Box<dyn FnOnce() -> io::Result<()> + Send>;

// Each scenario has its own home, daemon and ports, and mostly waits on them.
fn run_all(scenarios: Vec<(&str, Scenario)>) -> io::Result<()> {
    let queue = Mutex::new(scenarios.into_iter());
    let next = || queue.lock().unwrap().next();
    let work = || -> io::Result<()> {
        while let Some((name, scenario)) = next() {
            scenario().map_err(|error| io::Error::other(format!("{name}: {error}")))?;
        }
        Ok(())
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .try_for_each(|worker| worker.join().unwrap())
    })
}

fn sidebar_order() -> io::Result<()> {
    let home = Home::new()?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    let workspace = client.add_workspace(home.path())?;
    let live = client.create(workspace.id)?;
    let ended = client.create(workspace.id)?;
    let view = client.viewing(ended.id)?;
    std::fs::write(home.path().join("shell-exit"), [])?;
    wait_for(&client, |rows| {
        rows[0].session.id == ended.id && !rows[0].live
    })?;
    drop(view);
    wait_for(&client, |rows| rows[0].session.id == live.id)?;
    for pinned in [false, true] {
        if pinned {
            client.organize(Pin(live.id, true))?;
            client.organize(Pin(ended.id, true))?;
        }
        let sidebar = client.sidebar()?;
        assert_eq!(sidebar.rows[0].session.id, live.id);
        assert_eq!(sidebar.rows[1].session.id, ended.id);
        assert!(!sidebar.rows[1].live);
        let updated = sidebar.page(false, "", gsp_core::Sort::Updated, None);
        assert_eq!(updated[0].session.id, ended.id);
    }
    client.quit_all()
}

fn lifecycle() -> io::Result<()> {
    let home = Home::new()?;
    let binary = env::current_exe()?;
    let mut daemon = start(home.path(), &binary)?;
    let client = connect(home.path())?;
    assert!(client.sessions()?.is_empty());
    let mut settings = client.settings()?;
    assert_eq!(settings.color_mode, gsp_core::ColorMode::System);
    assert_eq!(settings.new_buttons, [gsp_core::NewButton::Unset; 2]);
    assert!(settings.notifications);
    assert!(settings.copy_on_select);
    settings.copy_on_select = false;
    settings.notifications = false;
    settings.new_buttons = [
        gsp_core::NewButton::Terminal,
        gsp_core::NewButton::Agent(gsp_agents::DEFAULT.kind()),
    ];
    settings.light_theme = gsp_core::Theme::CodeLight;
    settings.dark_theme = gsp_core::Theme::OneDark;
    settings.font_size = 18;
    settings.font = "Consolas".into();
    settings.color_mode = gsp_core::ColorMode::Dark;
    client.set_settings(&settings)?;
    assert_eq!(connect(home.path())?.settings()?, settings);
    let session = client.create(client.add_workspace(home.path())?.id)?;
    assert_eq!(session.workspace, home.path());
    assert_eq!(session.terminal, "t7");
    assert!(!client.shells()?.is_empty());
    settings.shell = Some(home.path().join("missing"));
    assert!(client.set_settings(&settings).is_err());
    settings.shell = Some(binary.clone());
    client.set_settings(&settings)?;
    let other = home.path().join("other");
    std::fs::create_dir(&other)?;
    let second = client.create(client.add_workspace(&other)?.id)?;
    #[cfg(unix)]
    let shell_argv = serde_json::to_vec(&(&binary, "-l"))?;
    #[cfg(windows)]
    let shell_argv = serde_json::to_vec(&[&binary])?;
    assert_eq!(std::fs::read(home.path().join("argv"))?, shell_argv);
    assert_eq!(client.sessions()?, [second.clone(), session.clone()]);
    client.activity(session.id)?;
    assert!(client.activity(999).is_err());
    let rows = client.sidebar()?.rows;
    assert_eq!(rows[0].title(), "vim");
    assert_eq!(client.request_quit()?, 1);
    assert_eq!(rows[1].title(), "other");
    client.organize(Rename(session.id, "  My notes  ".into()))?;
    assert_eq!(client.sidebar()?.rows[0].title(), "My notes");
    client.organize(Pin(second.id, true))?;
    let pinned = client.sidebar()?;
    assert_eq!(pinned.rows.len(), 2);
    assert_eq!(pinned.rows[0].session, session);
    assert_eq!(pinned.rows[1].session, second);
    assert!(pinned.rows[1].label.pinned);
    client.organize(Pin(second.id, false))?;
    assert!(!client.sidebar()?.rows[1].label.pinned);
    assert!(client.reopen(session.id).is_err());
    std::fs::write(home.path().join("exit"), [])?;
    assert!(!client.sidebar()?.rows[0].live);
    let resumed = client.reopen(session.id)?;
    assert_eq!(std::fs::read(home.path().join("argv"))?, shell_argv);
    assert_eq!(resumed.id, session.id);
    assert_eq!(resumed.workspace, session.workspace);
    assert_ne!(resumed.terminal, session.terminal);
    client.organize(RenameWorkspace(second.workspace_id, "Research".into()))?;
    let mut duplicate = start(home.path(), &binary)?;
    assert!(duplicate.0.wait()?.success());
    drop(daemon);
    daemon = start(home.path(), &binary)?;
    assert_eq!(
        connect(home.path())?.sessions()?,
        [resumed.clone(), second.clone()]
    );
    let restored = connect(home.path())?;
    let sidebar = restored.sidebar()?;
    assert_eq!(sidebar.rows[0].title(), "My notes");
    assert_eq!(sidebar.workspace(second.workspace_id).name, "Research");
    assert_eq!(sidebar.rows[1].session, second);
    assert!(sidebar.rows[1].live);
    assert_eq!(restored.settings()?, settings);
    let old = home.path().join("old-core");
    std::fs::write(home.path().join("busy-core"), [])?;
    std::fs::write(&old, [])?;
    let mut upgrade = Daemon(upgrade_command(home.path(), &binary)?.spawn()?);
    for _ in 0..100 {
        if daemon.0.try_wait()?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        daemon.0.try_wait()?.is_some_and(|s| s.success()),
        "previous daemon still running"
    );
    assert!(upgrade.0.wait()?.success());
    let next = connect(home.path())?;
    assert!(!old.exists(), "previous core did not get server.restart");
    let records = next.sessions()?;
    let foreign = home.path().join("foreign");
    std::fs::write(&foreign, [])?;
    assert!(next.quit_all().is_err());
    std::fs::remove_file(foreign)?;
    assert_eq!(next.request_quit()?, 0);
    assert_eq!(next.socket, client.socket);
    assert_eq!(records, [resumed, second]);
    Ok(())
}

fn arrangement() -> io::Result<()> {
    let home = Home::new()?;
    let program = env::current_exe()?;
    let mut daemon = start(home.path(), &program)?;
    let client = connect(home.path())?;
    let a = client.add_workspace(home.path())?.id;
    let add = |client: &gsp_daemon::Client, name: &str| -> io::Result<u64> {
        let path = home.path().join(name);
        std::fs::create_dir(&path)?;
        Ok(client.add_workspace(&path)?.id)
    };
    let shell = client.create(a)?;
    let b = add(&client, "Experiments")?;
    let pinned = client.create(b)?;
    let hidden = client.create(b)?;
    client.organize(Pin(pinned.id, true))?;
    client.organize(Select(shell.id))?;
    client.organize(MoveWorkspace(PLAYGROUND, None))?;
    client.organize(MoveWorkspace(b, Some(a)))?;
    for id in [PLAYGROUND, b] {
        client.organize(ToggleWorkspace(id))?;
    }
    let ids = |s: &gsp_core::Sidebar| s.workspaces.iter().map(|w| w.id).collect::<Vec<_>>();
    let before = client.sidebar()?;
    assert_eq!(ids(&before), [b, a, PLAYGROUND]);
    assert_eq!(
        before.rows.iter().map(|r| r.session.id).collect::<Vec<_>>(),
        [pinned.id, hidden.id, shell.id]
    );
    daemon.0.kill()?;
    daemon.0.wait()?;
    let _restart = start(home.path(), &program)?;
    let client = connect(home.path())?;
    let after = client.sidebar()?;
    assert_eq!(after.workspaces, before.workspaces);
    assert_eq!(after.selected, Some(shell.id));
    assert!(after.workspace(b).folded && after.workspace(PLAYGROUND).folded);
    assert!(!after.workspace(a).folded);
    assert!(after.rows[0].label.pinned);
    let page = after.page(false, "", gsp_core::Sort::Updated, None);
    assert_eq!(page[0].session.workspace_id, b);
    assert_eq!(page[2].session.workspace_id, a);
    assert!(client.archive_workspace(a, true)?);
    for change in [
        MoveWorkspace(a, None),
        MoveWorkspace(b, Some(a)),
        MoveWorkspace(b, Some(99)),
        MoveWorkspace(99, None),
        MoveWorkspace(b, Some(b)),
    ] {
        client.organize(change)?;
    }
    let c = add(&client, "Reports")?;
    client.organize(Unarchive(shell.id))?;
    assert_eq!(ids(&client.sidebar()?), [b, a, PLAYGROUND, c]);
    client.organize(Reveal(pinned.id))?;
    assert!(client.sidebar()?.workspace(b).folded);
    client.organize(Reveal(hidden.id))?;
    assert!(!client.sidebar()?.workspace(b).folded);
    client.organize(ToggleWorkspace(b))?;
    client.create(b)?;
    assert!(!client.sidebar()?.workspace(b).folded);
    client.quit_all()
}

fn workspaces() -> io::Result<()> {
    let home = Home::new()?;
    let dir = home.path().join("Design");
    std::fs::create_dir(&dir)?;
    let mut command = daemon_command(home.path(), &env::current_exe()?)?;
    for key in ["TEMP", "TMP", "TMPDIR"] {
        command.env(key, home.path());
    }
    let mut daemon = Daemon(command.spawn()?);
    let client = connect(home.path())?;
    let first = client.sidebar()?;
    assert!(!first.workspace(PLAYGROUND).folded);
    client.organize(ToggleWorkspace(PLAYGROUND))?;
    client.quit_all()?;
    daemon.0.wait()?;
    let _restarted = Daemon(command.spawn()?);
    let client = connect(home.path())?;
    assert!(client.sidebar()?.workspace(PLAYGROUND).folded);
    client.organize(ToggleWorkspace(PLAYGROUND))?;
    assert_eq!(first.workspaces.len(), 1);
    let playground = &first.workspaces[0];
    assert_eq!(playground.name, "Playground");
    assert_eq!(
        playground.directory,
        home.path().join("graspace-playground")
    );
    assert!(
        client
            .organize(RenameWorkspace(playground.id, "Other".into()))
            .is_err()
    );
    assert!(!playground.directory.exists());
    let work = client.add_workspace(&dir)?;
    assert_eq!(work.name, "Design");
    assert_eq!(client.sidebar()?.selected_workspace, Some(work.id));
    client.organize(RenameWorkspace(work.id, "Review".into()))?;
    std::fs::create_dir(&playground.directory)?;
    assert_eq!(client.add_workspace(&playground.directory)?, *playground);
    let same = client.add_workspace(&dir.join(""))?;
    assert_eq!(same.id, work.id);
    assert_eq!(same.name, "Review");
    assert_eq!(same.directory, dir);
    #[cfg(windows)]
    assert_eq!(client.add_workspace(&home.path().join("DESIGN"))?, same);
    let link = home.path().join("link");
    link_directory(&dir, &link)?;
    assert_eq!(client.add_workspace(&link)?, same);
    let sidebar = client.sidebar()?;
    assert_eq!(sidebar.selected_workspace, Some(work.id));
    assert_eq!(sidebar.workspaces, [playground.clone(), same.clone()]);
    std::fs::remove_dir(&playground.directory)?;
    client.create(client.add_workspace(home.path())?.id)?;
    let shell = client.create(playground.id)?;
    assert_eq!(shell.workspace, playground.directory);
    assert!(shell.workspace.is_dir());
    let sidebar = client.sidebar()?;
    assert_eq!(sidebar.rows[0].session.id, shell.id);
    assert_eq!(
        sidebar.page(false, "", gsp_core::Sort::Updated, None)[0]
            .session
            .id,
        shell.id
    );
    assert!(client.organize(SetPlaygroundDirectory(link)).is_err());
    let custom = home.path().join("Experiments");
    std::fs::create_dir(&custom)?;
    client.organize(SetPlaygroundDirectory(custom.clone()))?;
    assert_eq!(client.add_workspace(&custom)?.id, playground.id);
    assert_eq!(client.sidebar()?.selected_workspace, Some(playground.id));
    assert_eq!(client.create(playground.id)?.workspace, custom);
    assert!(client.sessions()?.contains(&shell));
    client.organize(ToggleWorkspace(PLAYGROUND))?;
    assert!(client.archive(shell.id, true)?);
    client.organize(Unarchive(shell.id))?;
    assert!(client.sidebar()?.workspace(PLAYGROUND).folded);
    client.quit_all()
}

fn link_directory(dir: &Path, link: &Path) -> io::Result<()> {
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir, link)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        assert!(
            Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(link)
                .arg(dir)
                .creation_flags(0x08000000)
                .status()?
                .success()
        );
    }
    Ok(())
}

fn playground_resume() -> io::Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let root = Home::new()?;
    let home = root.path();
    let program = stub_pi(home)?;
    let mut command = daemon_command(home, &env::current_exe()?)?;
    let alias = home.join("alias");
    let target = home.join("target");
    std::fs::create_dir(&target)?;
    link_directory(&target, &alias)?;
    for key in ["TEMP", "TMP", "TMPDIR"] {
        command.env(key, &alias);
    }
    let mut daemon = Daemon(command.spawn()?);
    let client = connect(home)?;
    let session = client.create_agent(PLAYGROUND, gsp_agents::DEFAULT.kind())?;
    assert!(!client.sidebar()?.workspace(PLAYGROUND).folded);
    let original = &session.workspace;
    assert_eq!(original, &alias.join("graspace-playground"));
    // Resolve the entire path, including short ancestors like RUNNER~1 on CI.
    let resolved = dunce::canonicalize(target.join("graspace-playground"))?;
    saved_in(home, &resolved, "abc", "Try it")?;
    let cwd = STANDARD.encode(resolved.to_str().unwrap());
    let wire = report(&format!("argv=cGk=,LS1zZXNzaW9u,YWJj:cwd={cwd}"));
    record_acceptance(
        home,
        &resolved,
        &session.terminal,
        &wire,
        &["pi", "--session", "abc"],
    )?;
    emit(home, &session.terminal, &wire)?;
    wait_for(&client, |rows| rows[0].title() == "Try it")?;
    assert_eq!(client.sidebar()?.rows[0].session.workspace, *original);
    client.organize(SetPlaygroundDirectory(home.to_owned()))?;
    client.organize(ToggleWorkspace(PLAYGROUND))?;
    client.quit_all()?;
    daemon.0.wait()?;
    std::fs::remove_dir(original)?;
    let _daemon = Daemon(command.spawn()?);
    let client = connect(home)?;
    let sidebar = client.sidebar()?;
    assert!(sidebar.workspace(PLAYGROUND).folded);
    assert_eq!(sidebar.workspace(PLAYGROUND).directory, home);
    assert!(!original.exists());
    let resumed = client.reopen(session.id)?;
    assert_eq!(resumed.workspace, *original);
    assert!(original.is_dir());
    assert_eq!(
        std::fs::read(home.join("argv"))?,
        serde_json::to_vec(&serde_json::json!([program, "--session", "abc"]))?
    );
    client.quit_all()
}

fn editor_tabs() -> io::Result<()> {
    use gsp_core::FileContent;
    use gsp_daemon::{OpenTab, Tabs};
    let home = Home::new()?;
    let root = home.path();
    let binary = env::current_exe()?;
    let mut daemon = start(root, &binary)?;
    let client = connect(root)?;
    let workspace = client.add_workspace(root)?.id;
    let mut files = client.files()?;
    assert_eq!(files.tabs()?, Tabs::default());
    let path = root.join("draft.txt");
    std::fs::write(&path, "before\r\n")?;
    let FileContent::Text(original) = files.open(workspace, Path::new("draft.txt"))? else {
        panic!()
    };
    let mut tabs = Tabs {
        current: 2,
        open: vec![
            OpenTab {
                workspace,
                path: root.join("gone"),
                tree: None,
                preview: false,
                draft: None,
            },
            OpenTab {
                workspace,
                path: root.join("sessions"),
                tree: None,
                preview: true,
                draft: None,
            },
            OpenTab {
                workspace,
                path,
                tree: None,
                preview: false,
                draft: Some((original, "你好\n".into())),
            },
        ],
    };
    files.store_tabs(&tabs)?;
    tabs.open.remove(0);
    tabs.current = 1;
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());
    let daemon = start(root, &binary)?;
    let mut files = connect(root)?.files()?;
    assert_eq!(files.tabs()?, tabs);
    // A snapshot can exceed one IPC frame.
    tabs.open[1].draft.as_mut().unwrap().1 = "x".repeat(16 * 1024 * 1024);
    files.store_tabs(&tabs)?;
    drop(daemon);
    let _daemon = start(root, &binary)?;
    let mut files = connect(root)?.files()?;
    assert_eq!(files.tabs()?, tabs);
    files.store_tabs(&Tabs::default())?;
    assert_eq!(files.tabs()?, Tabs::default());
    let record = root.join("editor-tabs");
    std::fs::write(&record, b"GSP2")?;
    assert!(files.store_tabs(&tabs).is_err());
    assert_eq!(std::fs::read(record)?, b"GSP2");
    Ok(())
}

fn damaged_data() -> io::Result<()> {
    let home = Home::new()?;
    let binary = env::current_exe()?;
    let _daemon = start(home.path(), &binary)?;
    let client = connect(home.path())?;
    let path = home.path().join("history-v7");
    std::fs::write(&path, b"broken")?;
    assert!(!upgrade_command(home.path(), &binary)?.status()?.success());
    assert_eq!(std::fs::read(path)?, b"broken");
    client.quit_all()?;

    let output = ["output/GSP11-1.gz", "output/GSP11-1.shells/0"];
    for name in gsp_daemon::STORED_FILES.into_iter().chain(output) {
        let home = Home::new()?;
        let path = home.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap())?;
        let bytes = b"broken";
        std::fs::write(&path, bytes)?;
        assert_rejected(home.path(), name)?;
        assert_eq!(std::fs::read(&path)?, bytes);
        assert!(
            !upgrade_command(home.path(), &env::current_exe()?)?
                .status()?
                .success(),
            "{name}"
        );
        assert!(gsp_daemon::upgrade::failure(home.path())?.is_some());
        assert_eq!(std::fs::read(path)?, bytes);
    }
    Ok(())
}

fn old_store() -> io::Result<()> {
    let home = Home::new()?;
    let path = home.path().join("sessions");
    let bytes = b"GSP5\x01\x01\x02/w\x00\x00\x00\x00\x00\x00\x00\x00\x00";
    std::fs::write(&path, bytes)?;
    assert_rejected(home.path(), "sessions")?;
    assert_eq!(std::fs::read(path)?, bytes);
    Ok(())
}

fn assert_rejected(home: &Path, name: &str) -> io::Result<()> {
    use std::process::Stdio;
    let mut daemon = Daemon(
        daemon_command(home, &env::current_exe()?)?
            .stderr(Stdio::piped())
            .spawn()?,
    );
    for _ in 0..300 {
        if let Some(status) = daemon.0.try_wait()? {
            let message = io::read_to_string(daemon.0.stderr.take().unwrap())?;
            assert!(
                !status.success()
                    && message
                        .replace('\\', "/")
                        .contains(&format!("{name}. The file was not changed.")),
                "{name}: {message}"
            );
            return Ok(());
        }
        assert!(
            !Client::connect(home).is_ok_and(|c| c.sessions().is_ok()),
            "accepted damaged {name}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
    Err(io::Error::other(format!("daemon hung reading {name}")))
}

fn emit(home: &Path, terminal: &str, bytes: &str) -> io::Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.join(terminal))?
        .write_all(bytes.as_bytes())
}

// Only the stand-in's accepted reports change its registry; emit() alone
// represents arbitrary terminal output, including well-formed imitations.
fn accept(home: &Path, terminal: &str, wire: &str, args: &[&str]) -> io::Result<()> {
    record_acceptance(home, home, terminal, wire, args)?;
    emit(home, terminal, wire)
}

fn record_acceptance(
    home: &Path,
    cwd: &Path,
    terminal: &str,
    wire: &str,
    args: &[&str],
) -> io::Result<()> {
    use serde_json::json;
    let (_, _, instance): (std::path::PathBuf, u32, String) =
        postcard::from_bytes(&std::fs::read(home.join("owner"))?).unwrap();
    let dir = home.join("herdr-core").join(instance);
    std::fs::create_dir_all(&dir)?;
    let time: u64 = wire
        .split_once(":time=")
        .unwrap()
        .1
        .split(':')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let offset = std::fs::metadata(home.join(terminal)).map_or(0, |f| f.len()) + wire.len() as u64;
    let record = (!args.is_empty())
        .then(|| json!({"owner":{"pid":30},"argv":args,"owner_cwd":home,"reported_cwd":cwd}));
    let word = json!({"time":time,"offset":offset,"record":record});
    let registry = json!({"terminals":{"1":{"address":terminal,"state":"live","resume":{"words":{"30":word}}}}});
    std::fs::write(dir.join("terminals.json"), serde_json::to_vec(&registry)?)
}

fn wait_for(client: &Client, check: impl Fn(&[gsp_core::SessionRow]) -> bool) -> io::Result<()> {
    for _ in 0..100 {
        if check(&client.sidebar()?.rows) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("unexpected sidebar: {:?}", client.sidebar()?);
}

fn report(payload: &str) -> String {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    format!(
        "\x1b]7577;pid=30:time={time}:{payload}:mac={}\x1b\\",
        "af".repeat(32)
    )
}
fn history(home: &Path, cwd: &Path, id: &str) -> std::path::PathBuf {
    let cwd = cwd
        .to_str()
        .unwrap()
        .trim_start_matches(['/', '\\'])
        .replace(['/', '\\', ':'], "-");
    let dir = home.join("adapter/sessions").join(format!("--{cwd}--"));
    dir.join(format!("2026-12-30_{id}.jsonl"))
}
fn saved(home: &Path, id: &str, message: &str) -> io::Result<()> {
    saved_in(home, home, id, message)
}
fn saved_in(home: &Path, cwd: &Path, id: &str, message: &str) -> io::Result<()> {
    let path = history(home, cwd, id);
    std::fs::create_dir_all(path.parent().unwrap())?;
    let header =
        serde_json::json!({"type":"session","id":id,"cwd":cwd,"timestamp":"2026-12-30T09:00:00Z"});
    let first = serde_json::json!({"type":"message","timestamp":"2026-12-30T09:01:00Z","message":{"role":"user","content":[{"type":"text","text":message}]}});
    std::fs::write(path, format!("{header}\n{first}\n"))
}
fn failed_observation() -> io::Result<()> {
    let home = Home::new()?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    std::fs::write(home.path().join("reject"), [])?;
    assert!(
        client
            .create(client.add_workspace(home.path())?.id)
            .is_err()
    );
    assert!(client.sessions()?.is_empty());
    assert!(home.path().join("killed").exists());
    client.quit_all()
}

fn unused_agent() -> io::Result<()> {
    use std::fs;
    for fail in [false, true] {
        let home = Home::new()?;
        let root = home.path();
        stub_pi(root)?;
        let _daemon = start(root, &env::current_exe()?)?;
        let client = connect(root)?;
        let row =
            client.create_agent(client.add_workspace(root)?.id, gsp_agents::DEFAULT.kind())?;
        let (_, _, instance): (std::path::PathBuf, u32, String) =
            postcard::from_bytes(&fs::read(root.join("owner"))?).unwrap();
        let screens = root.join("herdr-core").join(instance).join("screens");
        fs::create_dir_all(&screens)?;
        if fail {
            fs::write(root.join("reject-shell"), [])?;
        }
        fs::write(root.join("exit"), [])?;
        wait_for(&client, |rows| {
            !rows[0].live && rows[0].session.agent.is_none()
        })?;
        fs::write(
            screens.join(format!("{}.snap", row.terminal)),
            b"startup failed",
        )?;
        wait_for(&client, |rows| {
            rows[0].session.agent.is_none()
                && rows[0].live != fail
                && (!fail || root.join("rejected").exists())
        })?;
        if fail {
            assert_eq!(gsp_daemon::saved_output(root, row.id)?, b"startup failed");
            fs::remove_file(root.join("reject-shell"))?;
            client.reopen(row.id)?;
        }
        assert_eq!(
            gsp_daemon::previous_shells(root, row.id).next().unwrap()?,
            b"startup failed"
        );
        client.quit_all()?;
    }
    Ok(())
}

fn continued_output() -> io::Result<()> {
    use std::fs;
    let home = Home::new()?;
    let root = home.path();
    let _daemon = start(root, &env::current_exe()?)?;
    let client = connect(root)?;
    let shell = client.create(client.add_workspace(root)?.id)?;
    let (_, _, instance): (std::path::PathBuf, u32, String) =
        postcard::from_bytes(&fs::read(root.join("owner"))?).unwrap();
    let screens = root.join("herdr-core").join(instance).join("screens");
    fs::create_dir_all(&screens)?;
    fs::write(screens.join(format!("{}.snap", shell.terminal)), b"before")?;
    fs::write(root.join("exit"), [])?;
    wait_for(&client, |rows| !rows[0].live)?;
    let saved = fs::read_dir(root.join("output"))?.next().unwrap()?.path();
    let blocked = saved.with_extension("shells");
    fs::write(&blocked, [])?;
    assert!(client.reopen(shell.id).is_err());
    assert_eq!(gsp_daemon::saved_output(root, shell.id)?, b"before");
    fs::remove_file(blocked)?;

    let next = client.reopen(shell.id)?;
    assert_eq!(
        gsp_daemon::previous_shells(root, shell.id)
            .next()
            .unwrap()?,
        b"before"
    );
    // Erase-display alone is a redraw. Erasing saved lines also clears the
    // prior PTYs, even with no GUI attached and the escape split over frames.
    emit(root, &next.terminal, "\x1b[2J     \x1b[3J")?;
    wait_for(&client, |_| {
        gsp_daemon::previous_shells(root, shell.id).next().is_none()
    })?;
    fs::write(screens.join(format!("{}.snap", next.terminal)), b"after")?;
    fs::write(root.join("shell-exit"), [])?;
    wait_for(&client, |rows| !rows[0].live)?;
    assert_eq!(gsp_daemon::saved_output(root, shell.id)?, b"after");
    assert!(gsp_daemon::previous_shells(root, shell.id).next().is_none());
    client.quit_all()
}

fn kept_output() -> io::Result<()> {
    let home = Home::new()?;
    let root = home.path();
    let mut daemon = start(root, &env::current_exe()?)?;
    let client = connect(root)?;
    let shell = client.create(client.add_workspace(root)?.id)?;
    let (_, _, instance): (std::path::PathBuf, u32, String) =
        postcard::from_bytes(&std::fs::read(root.join("owner"))?).unwrap();
    let screens = root.join("herdr-core").join(instance).join("screens");
    std::fs::create_dir_all(&screens)?;
    let bytes = b"synthetic history".repeat(10000);
    let original = screens.join(format!("{}.snap", shell.terminal));
    std::fs::write(&original, &bytes)?;
    std::fs::write(root.join("exit"), [])?;
    // No window or sidebar poll while the terminal exits.
    for _ in 0..100 {
        if gsp_daemon::saved_output(root, shell.id).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let copy = std::fs::read_dir(root.join("output"))?
        .next()
        .unwrap()?
        .metadata()?;
    assert!(copy.len() < bytes.len() as u64);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(copy.permissions().mode() & 0o777, 0o600);
    }
    std::fs::remove_file(original)?;
    assert_eq!(gsp_daemon::saved_output(root, shell.id)?, bytes);
    assert!(client.archive(shell.id, false)?);
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());
    let _restart = start(root, &env::current_exe()?)?;
    let client = connect(root)?;
    assert!(!client.sidebar()?.archived[0].live);
    assert_eq!(gsp_daemon::saved_output(root, shell.id)?, bytes);
    client.remove(gsp_core::ListTarget::Session(shell.id), true)?;
    assert!(gsp_daemon::saved_output(root, shell.id).is_err());
    client.quit_all()
}

fn remove_workspace() -> io::Result<()> {
    use gsp_core::{ListTarget::*, Removal};
    let home = Home::new()?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    let dir = home.path().join("missing-folder");
    std::fs::create_dir(&dir)?;
    let file = dir.join("notes");
    std::fs::write(&file, "mine")?;
    let ws = client.add_workspace(&dir)?;
    let shell = client.create(ws.id)?;
    assert_eq!(client.remove(Session(shell.id), false)?, Removal::Confirm);
    assert!(client.sidebar()?.rows[0].live);
    assert!(client.archive(shell.id, true)?);
    assert_eq!(client.remove(Session(shell.id), false)?, Removal::Confirm);
    let other = client.create(ws.id)?;
    client.organize(Select(other.id))?;
    assert!(
        client
            .remove(Workspace(gsp_core::PLAYGROUND), true)
            .is_err()
    );
    assert_eq!(client.remove(Workspace(ws.id), false)?, Removal::Confirm);
    assert_eq!(client.sessions()?.len(), 2);
    assert_eq!(client.remove(Workspace(ws.id), true)?, Removal::Done);
    assert!(home.path().join("shell-exit").exists());
    assert_eq!(home.path().join("shell-input").exists(), !cfg!(windows));
    assert!(client.sessions()?.is_empty());
    let sidebar = client.sidebar()?;
    assert!(sidebar.archived.is_empty());
    assert_eq!(sidebar.workspaces.len(), 1);
    assert_eq!(sidebar.selected, None);
    assert_eq!(sidebar.selected_workspace, Some(gsp_core::PLAYGROUND));
    assert_eq!(std::fs::read_to_string(file)?, "mine");
    assert_eq!(std::fs::read_dir(dir)?.count(), 1);
    client.quit_all()
}

fn archive_workspace() -> io::Result<()> {
    let home = Home::new()?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    let ws = client.add_workspace(home.path())?;
    let busy = client.create(ws.id)?;
    client.organize(Select(busy.id))?;
    assert!(
        client
            .archive_workspace(gsp_core::PLAYGROUND, true)
            .is_err()
    );
    assert!(!client.archive_workspace(ws.id, false)?);
    assert!(client.sidebar()?.rows[0].live);
    assert!(client.archive_workspace(ws.id, true)?);
    let sidebar = client.sidebar()?;
    assert_eq!(sidebar.selected, None);
    assert_eq!(sidebar.selected_workspace, Some(gsp_core::PLAYGROUND));
    assert_eq!(sidebar.active_workspaces().count(), 1);
    assert_eq!(sidebar.archived[0].session.id, busy.id);
    assert!(sidebar.workspace(ws.id).archived);
    client.organize(Unarchive(busy.id))?;
    assert_eq!(client.sidebar()?.workspaces[1], ws);
    client.organize(Select(busy.id))?;
    assert!(client.archive(busy.id, false)?);
    assert_eq!(client.sidebar()?.selected_workspace, Some(ws.id));
    assert!(client.archive_workspace(ws.id, false)?);
    assert_eq!(client.add_workspace(home.path())?, ws);
    assert_eq!(client.sidebar()?.workspaces[1], ws);
    client.quit_all()
}

fn archive() -> io::Result<()> {
    let home = Home::new()?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    let busy = client.create(client.add_workspace(home.path())?.id)?;
    assert!(!client.archive(busy.id, false)?);
    assert_eq!(client.sidebar()?.rows[0].session, busy);
    assert!(!home.path().join("asked").exists());
    client.organize(Rename(busy.id, "Saved notes".into()))?;
    client.organize(RenameWorkspace(busy.workspace_id, "Work".into()))?;
    client.organize(Pin(busy.id, true))?;
    assert!(client.archive(busy.id, true)?);
    assert!(client.sidebar()?.rows.is_empty());
    assert!(home.path().join("killed").exists());
    drop(_daemon);
    let _restart = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    let archived = client.sidebar()?.archived;
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].title(), "Saved notes");
    assert!(!archived[0].label.pinned);
    assert!(!archived[0].live);
    client.organize(Unarchive(busy.id))?;
    assert_eq!(client.sidebar()?.rows, archived);
    assert!(client.archive(busy.id, false)?);
    let restored = client.reopen(busy.id)?;
    assert_eq!(client.sidebar()?.rows[0].session, restored);
    assert!(client.sidebar()?.archived.is_empty());
    browse(&client, home.path(), busy.id)?;
    client.quit_all()
}

fn browse(client: &Client, home: &Path, first: u64) -> io::Result<()> {
    use gsp_core::Sort::*;
    let other = client.create(client.add_workspace(home)?.id)?;
    client.organize(Rename(other.id, "Alpha".into()))?;
    client.activity(first)?;
    let rows = client.sidebar()?;
    assert_eq!(rows.page(false, "", Updated, None)[0].session.id, first);
    for sort in [Created, Name] {
        assert_eq!(
            rows.page(false, "", sort, Some(other.workspace_id))[0]
                .session
                .id,
            other.id
        );
    }
    assert!(rows.page(false, "", Updated, Some(0)).is_empty());
    assert!(rows.page(false, "", Updated, None)[0].updated > 0);
    assert!(client.archive(first, false)?);
    let rows = client.sidebar()?;
    assert_eq!(rows.page(true, "NOTES", Updated, None).len(), 1);
    assert_eq!(rows.search("woRK")[0].session.id, first);
    assert_eq!(rows.search(&home.display().to_string()).len(), 2);
    // A random temporary directory can match the same substring.
    assert!(rows.search("aLP").iter().any(|r| r.session.id == other.id));
    Ok(())
}

fn recovery() -> io::Result<()> {
    let dir = Home::new()?;
    let home = dir.path();
    let binary = env::current_exe()?;
    let mut daemon = start(home, &binary)?;
    let client = connect(home)?;
    let shell = client.create(client.add_workspace(home)?.id)?;
    let workspace = home.join("missing-folder");
    std::fs::create_dir(&workspace)?;
    let other = client.create(client.add_workspace(&workspace)?.id)?;
    std::fs::remove_dir(&workspace)?;
    assert!(
        client
            .create(other.workspace_id)
            .unwrap_err()
            .to_string()
            .contains("missing-folder")
    );
    assert_eq!(
        client.sidebar()?.workspace(other.workspace_id).directory,
        workspace
    );
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());
    std::fs::remove_file(home.join("argv"))?;

    let _daemon = start(home, &binary)?;
    let client = connect(home)?;
    let rows = client.sidebar()?.rows;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].session.id, other.id);
    assert_eq!(rows[0].session.id, shell.id);
    assert!(
        rows.iter()
            .all(|row| !row.live && row.session.terminal.is_empty())
    );
    assert_eq!(rows[0].title(), home.file_name().unwrap().to_str().unwrap());
    assert!(!home.join("argv").exists());
    assert!(client.archive(other.id, false)?);
    let error = client.reopen(other.id).unwrap_err().to_string();
    assert!(client.sidebar()?.archived.is_empty());
    assert!(
        error.contains("workspace")
            && error.contains("missing-folder")
            && error.contains("Restore"),
        "{error}"
    );
    assert!(!home.join("argv").exists());
    std::fs::create_dir(&workspace)?;
    let reopened = client.reopen(other.id)?;
    assert_eq!(reopened.workspace, workspace);
    assert_eq!(
        std::fs::read(home.join("cwd"))?,
        serde_json::to_vec(&workspace)?
    );
    assert_eq!(reopened.terminal, shell.terminal);
    let sidebar = client.sidebar()?;
    assert!(sidebar.overview(shell.workspace_id).is_empty());
    assert_eq!(
        sidebar.overview(other.workspace_id)[0].1[0].session.id,
        other.id
    );
    let rows = sidebar.rows;
    assert!(!rows[0].live);
    assert!(rows[1].live);
    client.quit_all()
}

fn remove_agent() -> io::Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use gsp_core::{ListTarget, Removal};
    let dir = Home::new()?;
    let home = dir.path();
    saved(home, "abc", "Previous message")?;
    let pi = history(home, home, "abc");
    let bytes = std::fs::read(&pi)?;
    let mut daemon = start(home, &env::current_exe()?)?;
    let client = connect(home)?;
    let ws = client.add_workspace(home)?;
    history::folders(&client, 1)?;
    assert_eq!(client.conversations(ws.id)?.unwrap()[0].id, "abc");
    let agent = client.create(ws.id)?;
    let cwd = STANDARD.encode(home.to_str().unwrap());
    let resume = report(&format!("argv=cGk=,LS1zZXNzaW9u,YWJj:cwd={cwd}"));
    std::fs::write(home.join("child"), [])?;
    accept(home, &agent.terminal, &resume, &["pi", "--session", "abc"])?;
    wait_for(&client, |rows| rows[0].title() == "Previous message")?;
    let target = ListTarget::Session(agent.id);
    assert_eq!(client.remove(target, false)?, Removal::Confirm);
    let (_, _, instance): (std::path::PathBuf, u32, String) =
        postcard::from_bytes(&std::fs::read(home.join("owner"))?).unwrap();
    let screens = home.join("herdr-core").join(instance).join("screens");
    std::fs::create_dir_all(&screens)?;
    std::fs::write(screens.join(format!("{}.snap", agent.terminal)), b"kept")?;
    std::fs::write(home.join("exit"), [])?;
    client.organize(Select(agent.id))?;
    assert_eq!(client.remove(target, false)?, Removal::Undo);
    assert!(client.sessions()?.is_empty());
    assert_eq!(client.sidebar()?.selected_workspace, Some(ws.id));
    assert_eq!(client.sidebar()?.undo_remove, Some(agent.id));
    assert!(client.conversations(ws.id)?.unwrap().is_empty());
    assert!(client.archive_workspace(ws.id, false)?);
    client.undo_remove(agent.id)?;
    assert_eq!(client.sidebar()?.archived[0].session.id, agent.id);
    client.organize(Unarchive(agent.id))?;
    assert_eq!(client.conversations(ws.id)?.unwrap()[0].id, "abc");
    assert_eq!(client.sidebar()?.rows[0].title(), "Previous message");
    assert_eq!(gsp_daemon::saved_output(home, agent.id)?, b"kept");
    assert_eq!(client.remove(target, false)?, Removal::Undo);
    // Quit discards the pending Undo even before its deadline.
    assert_eq!(client.sidebar()?.undo_remove, Some(agent.id));
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());
    std::fs::remove_file(home.join("exit"))?;
    let _restart = start(home, &env::current_exe()?)?;
    let client = connect(home)?;
    history::folders(&client, 1)?;
    assert_eq!(client.sidebar()?.undo_remove, None);
    assert!(client.undo_remove(agent.id).is_err());
    assert!(client.conversations(ws.id)?.unwrap().is_empty());
    assert!(gsp_daemon::saved_output(home, agent.id).is_err());
    let shell = client.create(ws.id)?;
    accept(home, &shell.terminal, &resume, &["pi", "--session", "abc"])?;
    wait_for(&client, |rows| rows[0].title() == "Previous message")?;
    assert_eq!(client.conversations(ws.id)?.unwrap()[0].id, "abc");
    std::fs::write(home.join("exit"), [])?;
    assert_eq!(
        client.remove(ListTarget::Workspace(ws.id), true)?,
        Removal::Done
    );
    let usage = history::totals(&client)?;
    assert_eq!(usage.iter().map(|r| r.sessions).sum::<u64>(), 1);
    assert_eq!(usage.iter().map(|r| r.turns).sum::<u64>(), 1);
    assert!(usage.iter().all(|r| r.workspace.is_none()));
    let added = client.add_workspace(home)?;
    assert!(client.conversations(added.id)?.unwrap().is_empty());
    assert_eq!(std::fs::read(pi)?, bytes);
    client.quit_all()
}

fn stub_pi(home: &Path) -> io::Result<std::path::PathBuf> {
    stub_agent(home, "pi")
}

fn stub_agent(home: &Path, name: &str) -> io::Result<std::path::PathBuf> {
    let mut program = home.join(name);
    if cfg!(windows) {
        program.set_extension("cmd");
    }
    std::fs::write(&program, [])?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(program)
}

fn conversations() -> io::Result<()> {
    use std::io::Write;
    let dir = Home::new()?;
    let home = dir.path();
    let program = stub_pi(home)?;
    let mut daemon = start(home, &env::current_exe()?)?;
    let client = connect(home)?;
    let session =
        client.create_agent(client.add_workspace(home)?.id, gsp_agents::DEFAULT.kind())?;
    let rows = client.sidebar()?.rows;
    assert_eq!(rows[0].session, session);
    assert_eq!(rows[0].title(), "New session");
    assert_eq!(
        std::fs::read(home.join("argv"))?,
        serde_json::to_vec(&[&program])?
    );
    let shell = client.create(client.add_workspace(home)?.id)?;
    std::fs::write(home.join("child"), [])?;
    emit(home, &shell.terminal, "\x1b]0;π - Review - api\x07")?;
    wait_for(&client, |rows| {
        rows[0].session.id == shell.id && rows[0].title() == "Review"
    })?;
    use gsp_core::Status;
    let status = home.join("status");
    std::fs::write(&status, "working")?;
    wait_for(&client, |rows| rows[0].status == Status::Working)?;
    assert!(!client.archive(shell.id, false)?);
    std::fs::write(&status, "blocked")?;
    wait_for(&client, |rows| rows[0].status == Status::Blocked)?;
    let alert = client.take_notification()?.unwrap();
    assert_eq!(alert.session, shell.id);
    assert_eq!(alert.title, "Review");
    assert_eq!(
        client.sidebar()?.rows[0].activity.progress.as_deref(),
        Some("Allow access?")
    );
    assert_eq!(alert.status, Status::Blocked);
    client.organize(Pin(session.id, true))?;
    let pinned = client.sidebar()?;
    assert_eq!(pinned.rows[0].session.id, session.id);
    assert_eq!(pinned.rows[1].status, Status::Blocked);
    client.organize(Pin(session.id, false))?;
    assert_eq!(client.request_quit()?, 1);
    client.activate(gsp_core::Activation::Session(alert.session))?;
    assert_eq!(
        connect(home)?.take_activation()?,
        Some(gsp_core::Activation::Session(shell.id))
    );
    assert!(client.take_activation()?.is_none());
    assert!(!client.archive(shell.id, false)?);
    assert!(!home.join("asked").exists());
    std::fs::remove_file(&status)?;
    wait_for(&client, |rows| rows[0].status == Status::None)?;
    saved(home, "abc", "Check build")?;
    use base64::{Engine, engine::general_purpose::STANDARD};
    let cwd = STANDARD.encode(home.to_str().unwrap());
    let resume = report(&format!("argv=cGk=,LS1zZXNzaW9u,YWJj:cwd={cwd}"));
    saved(home, "xyz", "Unrelated")?;
    emit(
        home,
        &session.terminal,
        &resume
            .replace("pid=30:", "pid=4294967294:")
            .replace("YWJj", "eHl6"),
    )?;
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(history(home, home, "abc"))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    writeln!(
        log,
        r#"{{"type":"message","message":{{"role":"user","timestamp":{now}}}}}"#
    )?;
    accept(
        home,
        &session.terminal,
        &resume,
        &["pi", "--session", "abc"],
    )?;
    wait_for(&client, |rows| rows[0].title() == "Check build")?;
    let send = |client: &Client| -> io::Result<()> {
        writeln!(
            &log,
            r#"{{"type":"message","message":{{"role":"user","content":"Next"}}}}"#
        )?;
        wait_for(client, |rows| {
            rows.iter()
                .max_by_key(|row| row.updated)
                .unwrap()
                .session
                .id
                == session.id
        })
    };
    let view = client.viewing(shell.id)?;
    let before = client.sidebar()?.rows[0].updated;
    assert_eq!(client.sidebar()?.rows[0].session.id, session.id);
    std::fs::write(&status, "done")?;
    wait_for(&client, |rows| {
        rows[0].session.id == shell.id && rows[0].status == Status::None
    })?;
    assert!(client.sidebar()?.rows[0].updated > before);
    drop(view);
    assert!(client.take_notification()?.is_none());
    send(&client)?;
    drop(client);
    std::fs::write(home.join("turn"), "2")?;
    let client = connect(home)?;
    wait_for(&client, |rows| {
        rows[0].session.id == shell.id && rows[0].status == Status::Done
    })?;
    let alert = client.take_notification()?.unwrap();
    assert_eq!(alert.session, shell.id);
    assert_eq!(alert.status, Status::Done);
    send(&client)?;
    let view = client.viewing(session.id)?;
    assert_eq!(client.sidebar()?.rows[0].status, Status::Done);
    drop(view);
    let view = client.viewing(shell.id)?;
    let reading = client.sidebar()?;
    assert_eq!(reading.rows[0].session.id, shell.id);
    assert_eq!(reading.rows[0].status, Status::None);
    drop(view);
    wait_for(&client, |rows| rows[0].session.id == session.id)?;
    let acknowledged = client.sidebar()?;
    drop(daemon);
    daemon = start(home, &env::current_exe()?)?;
    let client = connect(home)?;
    assert_eq!(client.sidebar()?, acknowledged);
    assert!(client.take_notification()?.is_none());
    std::fs::write(&status, "working")?;
    wait_for(&client, |rows| rows[1].status == Status::Working)?;
    let mut settings = client.settings()?;
    settings.notifications = false;
    client.set_settings(&settings)?;
    std::fs::write(home.join("turn"), "3")?;
    std::fs::write(&status, "failed")?;
    wait_for(&client, |rows| {
        rows[0].session.id == shell.id && rows[0].status == Status::Done
    })?;
    let view = client.viewing(shell.id)?;
    assert_eq!(client.sidebar()?.rows[0].status, Status::None);
    drop(view);
    settings.notifications = true;
    client.set_settings(&settings)?;
    assert!(client.take_notification()?.is_none());
    drop(log);
    client.organize(Rename(session.id, "Manual title".into()))?;
    std::fs::write(home.join("exit"), [])?;
    let reopened = client.reopen(session.id)?;
    assert_eq!(reopened.id, session.id);
    assert_eq!(
        std::fs::read(home.join("argv"))?,
        serde_json::to_vec(&serde_json::json!([program, "--session", "abc"]))?
    );
    let provisional =
        client.create_agent(client.add_workspace(home)?.id, gsp_agents::DEFAULT.kind())?;
    let titles = |client: &Client| -> io::Result<std::collections::BTreeMap<_, _>> {
        Ok(client
            .sidebar()?
            .rows
            .iter()
            .map(|row| (row.session.id, row.title().into_owned()))
            .collect())
    };
    let mut before = titles(&client)?;
    for (id, title) in &mut before {
        if *id == provisional.id || *id == shell.id {
            *title = home.file_name().unwrap().to_string_lossy().into_owned();
        }
    }
    client.quit_all()?;
    assert!(home.join("agent-exit").exists());
    assert!(daemon.0.wait()?.success());
    std::fs::remove_file(home.join("argv"))?;
    std::fs::remove_file(home.join("exit"))?;
    std::fs::remove_file(home.join("shell-exit"))?;
    let _daemon = start(home, &env::current_exe()?)?;
    let client = connect(home)?;
    assert_eq!(titles(&client)?, before);
    assert!(!home.join("argv").exists());
    std::fs::remove_file(history(home, home, "abc"))?;
    let error = client.reopen(session.id).unwrap_err().to_string();
    assert!(
        error.contains("conversation") && error.contains("Restore"),
        "{error}"
    );
    assert!(!home.join("argv").exists());
    saved(home, "abc", "Check build")?;
    let recovered = client.reopen(session.id)?;
    assert_eq!(
        std::fs::read(home.join("argv"))?,
        serde_json::to_vec(&serde_json::json!([program, "--session", "abc"]))?
    );
    accept(
        home,
        &recovered.terminal,
        &resume,
        &["pi", "--session", "abc"],
    )?;
    emit(
        home,
        &recovered.terminal,
        &format!(
            "\x1b]0;π - Recovered - {}\x07",
            home.file_name().unwrap().to_string_lossy()
        ),
    )?;
    wait_for(&client, |rows| {
        rows.iter().any(|r| {
            r.title() == "Manual title"
                && r.session.agent.as_ref().and_then(|a| a.title.as_deref()) == Some("Recovered")
        })
    })?;
    let sidebar = client.sidebar()?;
    assert_eq!(sidebar.rows[0].session.id, recovered.id);
    let ended = sidebar
        .rows
        .iter()
        .find(|r| r.session.id == provisional.id)
        .unwrap();
    assert!(!ended.live && ended.session.agent.is_none());
    assert!(client.reopen(provisional.id)?.agent.is_none());
    client.quit_all()
}

fn real(binary: &Path) -> io::Result<()> {
    eprintln!("Testing real herdr-core: {}", binary.display());
    let home = Home::new()?;
    let config = home.path().join("herdr-core");
    std::fs::create_dir(&config)?;
    std::fs::write(
        config.join("config.toml"),
        "socket = 'unrelated.sock'\nhistory_mb = 'invalid'\n",
    )?;
    let mut daemon = start(home.path(), binary)?;
    let client = connect(home.path())?;
    let check = (|| -> io::Result<u64> {
        let session = client.create(client.add_workspace(home.path())?.id)?;
        let mut rpc = Connection::connect(&client.socket)?;
        let command = if cfg!(windows) {
            "if ($env:XDG_CONFIG_HOME -eq $env:GSP_DATA_DIR) { Write-Output (3100 + 27) }\r"
        } else {
            "[ \"$XDG_CONFIG_HOME\" = \"$GSP_DATA_DIR\" ] && echo $((3100 + 27))\r"
        };
        rpc.send(&session.terminal, command)?;
        for _ in 0..200 {
            if rpc.read(&session.terminal)?.contains("3127") {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // ConPTY may still name the shell as foreground while it waits on a program.
        // The typed text can show up twice, so wait for what only the program prints.
        let (command_line, printed) = if cfg!(windows) {
            ("ping -n 60 127.0.0.1\r", "TTL=")
        } else {
            ("sh -c 'echo $((6100 + 27)); sleep 60'\r", "6127")
        };
        rpc.send(&session.terminal, command_line)?;
        let mut running = false;
        for _ in 0..100 {
            running = rpc.read(&session.terminal)?.contains(printed);
            if running {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(running, "the command did not start");
        #[cfg(unix)]
        {
            // herdr-core only looks for a new foreground about twice a second.
            let mut seen = false;
            for _ in 0..100 {
                seen = rpc.live_terminals()?[&session.terminal].at_root == Some(false);
                if seen {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            assert!(seen, "herdr-core still names the shell");
        }
        assert!(!client.archive(session.id, false)?, "a command is running");
        rpc.send(&session.terminal, "\x03")?;
        // A closed pane must leave its size behind, or reopening it reflows the program.
        gsp_daemon::set_detached_size(home.path(), (91, 31))?;
        Connection::connect(&client.socket)?
            .attach(&session.terminal, 91, 31)?
            .detach()?;
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(rpc.live_terminals()?[&session.terminal].size, (91, 31));
        drop(rpc);
        drop(client);
        daemon.0.kill()?;
        daemon.0.wait()?;
        daemon = start(home.path(), binary)?;
        let next = connect(home.path())?;
        let mut rpc = Connection::connect(&next.socket)?;
        if next.sessions()? != [session.clone()] || !rpc.read(&session.terminal)?.contains("3127") {
            return Err(io::Error::other("missing earlier output"));
        }
        rpc.send(&session.terminal, &command.replace("3100", "4100"))?;
        for _ in 0..200 {
            if rpc.read(&session.terminal)?.contains("4127") {
                rpc.send(&session.terminal, "exit\r")?;
                wait_for(&next, |rows| !rows[0].live)?;
                endings::assert_output(home.path(), session.id, "4127")?;
                let shell = next.reopen(session.id)?;
                rpc.send(&shell.terminal, &command.replace("3100", "5100"))?;
                for _ in 0..200 {
                    if rpc.read(&shell.terminal)?.contains("5127") {
                        return Ok(shell.id);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(io::Error::other(
            "shell did not respond after daemon restart",
        ))
    })();
    Client::connect(home.path())?.quit_all()?;
    assert!(daemon.0.wait()?.success());
    endings::assert_output(home.path(), check?, "5127")
}

fn output(mut stream: interprocess::local_socket::Stream) -> io::Result<()> {
    use serde_json::{Value, json};
    use std::io::{Read, Write};
    let mut header = [0; 9];
    stream.read_exact(&mut header)?;
    let mut data = vec![0; u32::from_le_bytes(header[5..].try_into().unwrap()) as usize];
    stream.read_exact(&mut data)?;
    let request: Value = serde_json::from_slice(&data)?;
    assert_eq!(request["method"], "terminal.attach");
    let params = &request["params"];
    let observer = params["observe"] == true;
    let file =
        Path::new(&env::var_os("GSP_DATA_DIR").unwrap()).join(params["terminal"].as_str().unwrap());
    if file.with_file_name("reject").exists() {
        return Ok(());
    }
    let mut credits = interprocess::TryClone::try_clone(&stream)?;
    let agent = file.clone();
    std::thread::spawn(move || {
        if observer {
            let _ = io::copy(&mut credits, &mut io::sink());
            return;
        }
        for _ in 0..2 {
            let mut frame = [0; 10];
            if credits.read_exact(&mut frame).is_err() || frame != [1, 0, 0, 0, 0, 1, 0, 0, 0, 3] {
                return;
            }
        }
        std::fs::write(agent.with_file_name("agent-exit"), []).unwrap();
        std::fs::write(agent.with_file_name("shell-exit"), []).unwrap();
    });
    let mut send = |channel: u32, bytes: &[u8]| {
        stream.write_all(&channel.to_le_bytes())?;
        stream.write_all(&[0])?;
        stream.write_all(&(bytes.len() as u32).to_le_bytes())?;
        stream.write_all(bytes)
    };
    let mut offset = std::fs::metadata(&file).map_or(0, |m| m.len() as usize);
    send(
        0,
        &serde_json::to_vec(&json!({"jsonrpc":"2.0","id":request["id"],"result":{"channel":1}}))?,
    )?;
    loop {
        if let Ok(bytes) = std::fs::read(&file)
            && bytes.len() > offset
        {
            let (start, rest) = bytes[offset..].split_at(12.min(bytes.len() - offset));
            send(1, start)?;
            if !rest.is_empty() {
                send(1, rest)?;
            }
            offset = bytes.len();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn stub() -> io::Result<()> {
    use interprocess::local_socket::{GenericFilePath, ListenerOptions, prelude::*};
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    assert!(env::var("HC_SESSION").unwrap().starts_with("graspace-"));
    let socket = env::var("HC_SOCKET").unwrap();
    let old = Path::new(&env::var_os("GSP_DATA_DIR").unwrap()).join("old-core");
    if std::fs::remove_file(old.with_file_name("fail-core")).is_ok() {
        return Err(io::Error::other("core failed during restart"));
    }
    // herdr-core exits successfully while its predecessor still holds the lock.
    if std::fs::remove_file(old.with_file_name("busy-core")).is_ok() {
        return Ok(());
    }
    #[cfg(unix)]
    let _ = std::fs::remove_file(&socket);
    let listener = ListenerOptions::new()
        .name(socket.as_str().to_fs_name::<GenericFilePath>()?)
        .create_sync()?;
    let mut number = 6;
    for stream in listener.incoming() {
        let stream = stream?;
        for line in BufReader::new(&stream).lines() {
            let request: Value = serde_json::from_str(&line?)?;
            let result = match request["method"].as_str().unwrap() {
                "server.status" => {
                    let foreign = Path::new(&env::var_os("GSP_DATA_DIR").unwrap())
                        .join("foreign")
                        .exists();
                    json!({"pid":if foreign {0}else{std::process::id()},"version":if old.exists() {"0.1.22"}else{"0.1.23"}})
                }
                "hello" => json!({"framed":true}),
                "terminal.run" if old.with_file_name("reject-shell").exists() => {
                    std::fs::write(old.with_file_name("rejected"), [])?;
                    json!(null)
                }
                "terminal.run" => {
                    let params = &request["params"];
                    assert!(params.get("keep").is_none());
                    assert!(Path::new(params["argv"][0].as_str().unwrap()).is_absolute());
                    let mut cwd = std::path::PathBuf::from(env::var("GSP_DATA_DIR").unwrap());
                    if number == 7 && cwd.join("other").is_dir() {
                        cwd.push("other");
                    } else if cwd.join("Experiments").is_dir() {
                        cwd.push("Experiments");
                    } else if cwd.join("alias").is_dir() {
                        cwd.push("alias");
                        cwd.push("graspace-playground");
                    } else if cwd.join("graspace-playground").is_dir() {
                        cwd.push("graspace-playground");
                    } else if cwd.join("missing-folder").is_dir() {
                        cwd.push("missing-folder");
                    }
                    assert_eq!(params["cwd"], cwd.to_str().unwrap());
                    std::fs::write(
                        old.with_file_name("cwd"),
                        serde_json::to_vec(&params["cwd"])?,
                    )?;
                    std::fs::write(
                        old.with_file_name("argv"),
                        serde_json::to_vec(&params["argv"])?,
                    )?;

                    number += 1;
                    json!({"address":format!("t{number}")})
                }
                "terminal.send" => {
                    if request["params"]["terminal"] == "t8" {
                        std::fs::write(old.with_file_name("shell-input"), [])?;
                        assert_eq!(request["params"]["text"], "\x03\x04");
                        std::fs::write(old.with_file_name("shell-exit"), [])?;
                    } else {
                        assert_eq!(request["params"]["terminal"], "t7");
                        assert_eq!(request["params"]["text"], "\x03");
                    }
                    std::fs::write(old.with_file_name("asked"), [])?;
                    json!({})
                }
                "terminal.kill" => {
                    if cfg!(windows) && request["params"]["terminal"] == "t8" {
                        std::fs::write(old.with_file_name("shell-exit"), [])?;
                    } else {
                        assert_eq!(request["params"]["terminal"], "t7");
                        assert!(old.with_file_name("asked").exists());
                        std::fs::write(old.with_file_name("killed"), [])?;
                    }
                    json!({})
                }
                "terminal.list"
                    if !old.exists()
                        && std::fs::remove_file(old.with_file_name("fail-start")).is_ok() =>
                {
                    // Model an incompatible migration before the new daemon is ready.
                    let output = old.with_file_name("output");
                    std::fs::remove_file(output.join("GSP11-1.gz"))?;
                    std::fs::remove_dir_all(output.join("GSP11-1.shells"))?;
                    std::fs::write(output.join("GSP11-2.gz"), b"future format")?;
                    for name in gsp_daemon::STORED_FILES {
                        std::fs::write(old.with_file_name(name), b"future format")?;
                    }
                    json!(null)
                }
                "terminal.list" => {
                    let exited = Path::new(&env::var_os("GSP_DATA_DIR").unwrap())
                        .join("exit")
                        .exists();
                    let child = old.with_file_name("child").exists();
                    let turn = std::fs::read_to_string(old.with_file_name("turn"))
                        .ok()
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(1);
                    let status = std::fs::read_to_string(old.with_file_name("status"))
                        .ok()
                        .map(|state| {
                            let msg = if state == "blocked" {
                                "**Allow** access?"
                            } else {
                                "Checking files"
                            };
                            json!({"state":state,"app":"pi","msg":msg})
                        });
                    let first_status = std::fs::read_to_string(old.with_file_name("first-status"))
                        .ok()
                        .map(|state| json!({"state":state,"app":"pi"}));
                    json!({"terminals":[
                        {"address":"t7","state":if exited {"finished"} else {"live"},"pid":7,"status":first_status,"turn":turn,"foreground":{"pid":30,"name":"vim"}},
                        {"address":"t8","state":if old.with_file_name("shell-exit").exists() {"finished"} else {"live"},"status":status,"status_ms":1780000000000_u64,"turn":turn,"pid":8,"foreground":{"pid":if child {30}else{8},"name":if child {"node"}else{"sh"}}}
                    ]})
                }
                "server.restart" => {
                    std::fs::remove_file(&old)?;
                    json!({})
                }
                "server.stop" => json!({}),
                other => panic!("unexpected {other}"),
            };
            writeln!(
                &mut &stream,
                "{}",
                json!({"jsonrpc":"2.0","id":request["id"],"result":result})
            )?;
            if request["method"] == "hello" {
                let stream = interprocess::TryClone::try_clone(&stream)?;
                std::thread::spawn(move || {
                    let _ = output(stream);
                });
                break;
            }
            if request["method"] == "server.stop" || request["method"] == "server.restart" {
                return Ok(());
            }
        }
    }
    Ok(())
}

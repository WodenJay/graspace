#![windows_subsystem = "windows"]

use gsp_core::{Group, Organize::*};
use gsp_daemon::Client;
use std::{
    env, io,
    path::Path,
    process::{Child, Command},
    time::Duration,
};

use gsp_herdr_client::Connection;

struct Home(tempfile::TempDir);
impl Home {
    fn new() -> io::Result<Self> {
        #[cfg(unix)]
        let dir = tempfile::tempdir_in("/tmp")?;
        #[cfg(windows)]
        let dir = tempfile::tempdir()?;
        Ok(Self(dir))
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

fn start(home: &Path, binary: &Path) -> io::Result<Daemon> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_gsp-daemon"));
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
    Ok(Daemon(
        command
            .env("GSP_DATA_DIR", home)
            .env("GSP_HERDR", binary)
            .env("XDG_STATE_HOME", home)
            .env("XDG_CONFIG_HOME", home)
            .spawn()?,
    ))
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
    if env::args().nth(1).as_deref() == Some("serve") {
        return stub();
    }
    if let Some(file) = env::var_os("GSP_TEST_HERDR") {
        real(Path::new(&file))?;
    }
    let home = Home::new()?;
    let binary = env::current_exe()?;
    let mut daemon = start(home.path(), &binary)?;
    let client = connect(home.path())?;
    assert!(client.sessions()?.is_empty());
    let mut settings = client.settings()?;
    assert_eq!(settings.scheme, gsp_core::Scheme::FollowTheme);
    settings.theme = gsp_core::Theme::Light;
    settings.font_size = 18;
    settings.font = "Consolas".into();
    settings.scheme = gsp_core::Scheme::Dark;
    client.set_settings(&settings)?;
    assert_eq!(connect(home.path())?.settings()?, settings);
    let session = client.create(home.path())?;
    assert_eq!(session.workspace, home.path());
    assert_eq!(session.terminal, "t7");
    assert!(!client.shells()?.is_empty());
    settings.shell = Some(home.path().join("missing"));
    assert!(client.set_settings(&settings).is_err());
    settings.shell = Some(binary.clone());
    client.set_settings(&settings)?;
    let other = home.path().join("other");
    std::fs::create_dir(&other)?;
    let second = client.create(&other)?;
    assert_eq!(client.sessions()?, [second.clone(), session.clone()]);
    client.activity(session.id)?;
    assert!(client.activity(999).is_err());
    let rows = client.sidebar()?.rows;
    assert_eq!(rows[0].title(), "vim");
    assert_eq!(rows[1].title(), "other");
    client.organize(Rename(session.id, "  My notes  ".into()))?;
    assert_eq!(client.sidebar()?.rows[0].title(), "My notes");
    client.organize(CreateProject("Work".into(), Some(second.id)))?;
    client.organize(Move(session.id, Some("Work".into())))?;
    client.organize(Pin(second.id, true))?;
    let pinned = client.sidebar()?;
    assert_eq!(pinned.rows.len(), 2);
    assert_eq!(pinned.rows[0].session, second);
    assert_eq!(pinned.rows[0].group(), Group::Pinned);
    assert_eq!(pinned.rows[1].group(), Group::Project("Work".into()));
    client.organize(Pin(second.id, false))?;
    let grouped = client.sidebar()?;
    assert_eq!(grouped.rows[0].session, session);
    assert_eq!(grouped.rows[1].group(), Group::Project("Work".into()));
    client.organize(CreateProject("Side".into(), None))?;
    client.organize(Move(second.id, Some("Side".into())))?;
    let moved = client.sidebar()?;
    assert_eq!(moved.rows.len(), 2);
    assert_eq!(moved.rows[1].group(), Group::Project("Side".into()));
    client.organize(Move(second.id, None))?;
    assert_eq!(client.sidebar()?.rows[1].group(), Group::Unsorted);
    client.organize(RemoveProject("Side".into()))?;
    client.organize(Move(second.id, Some("Work".into())))?;
    assert!(client.reopen(session.id).is_err());
    std::fs::write(home.path().join("exit"), [])?;
    assert!(!client.sidebar()?.rows[0].live);
    let resumed = client.reopen(session.id)?;
    assert_eq!(resumed.id, session.id);
    assert_eq!(resumed.workspace, session.workspace);
    assert_ne!(resumed.terminal, session.terminal);
    client.organize(Toggle(Group::Projects))?;
    client.organize(Toggle(Group::Project("Work".into())))?;
    client.organize(RenameProject("Work".into(), "Research".into()))?;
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
    assert_eq!(sidebar.projects, ["Research"]);
    assert!(sidebar.collapsed.contains(&Group::Projects));
    assert!(
        sidebar
            .collapsed
            .contains(&Group::Project("Research".into()))
    );
    assert!(
        sidebar
            .rows
            .iter()
            .all(|r| r.group() == Group::Project("Research".into()))
    );
    restored.organize(RemoveProject("Research".into()))?;
    assert!(
        restored
            .organize(Move(second.id, Some("Research".into())))
            .is_err()
    );
    let removed = restored.sidebar()?;
    assert!(removed.projects.is_empty());
    assert!(removed.rows.iter().all(|r| r.group() == Group::Unsorted));
    assert_eq!(removed.rows[1].session, second);
    assert!(removed.rows[1].live);
    assert_eq!(restored.settings()?, settings);
    let old = home.path().join("old-core");
    std::fs::write(&old, [])?;
    let mut upgrade = Command::new(env!("CARGO_BIN_EXE_gsp-daemon"));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut upgrade, 0x08000000);
    let mut upgrade = Daemon(
        upgrade
            .arg("--upgrade")
            .env("GSP_DATA_DIR", home.path())
            .env("GSP_HERDR", &binary)
            .spawn()?,
    );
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
    next.quit_all()?;
    assert_eq!(next.socket, client.socket);
    assert_eq!(records, [resumed, second]);
    Ok(())
}

fn real(binary: &Path) -> io::Result<()> {
    eprintln!("Testing real herdr-core: {}", binary.display());
    let home = Home::new()?;
    let config = home.path().join("herdr-core");
    std::fs::create_dir(&config)?;
    std::fs::write(config.join("config.toml"), "socket = 'unrelated.sock'\n")?;
    let mut daemon = start(home.path(), binary)?;
    let client = connect(home.path())?;
    let check = (|| -> io::Result<()> {
        let session = client.create(home.path())?;
        let mut rpc = Connection::connect(&client.socket)?;
        let command = if cfg!(windows) {
            "Write-Output (3100 + 27)\r"
        } else {
            "echo $((3100 + 27))\r"
        };
        rpc.send(&session.terminal, command)?;
        for _ in 0..200 {
            if rpc.read(&session.terminal)?.contains("3127") {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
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
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(io::Error::other(
            "shell did not respond after daemon restart",
        ))
    })();
    Client::connect(home.path())?.quit_all()?;
    assert!(daemon.0.wait()?.success());
    check
}

fn stub() -> io::Result<()> {
    use interprocess::local_socket::{GenericFilePath, ListenerOptions, prelude::*};
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    assert!(env::var("HC_SESSION").unwrap().starts_with("graspace-"));
    let socket = env::var("HC_SOCKET").unwrap();
    let old = Path::new(&env::var_os("GSP_DATA_DIR").unwrap()).join("old-core");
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
                "terminal.run" => {
                    let params = &request["params"];
                    assert!(params.get("keep").is_none());
                    assert!(Path::new(params["argv"][0].as_str().unwrap()).is_absolute());
                    let mut cwd = std::path::PathBuf::from(env::var("GSP_DATA_DIR").unwrap());
                    if number == 7 {
                        cwd.push("other");
                    }
                    assert_eq!(params["cwd"], cwd.to_str().unwrap());
                    if number >= 7 {
                        assert_eq!(params["argv"][0], env::current_exe()?.to_str().unwrap());
                    }
                    number += 1;
                    json!({"address":format!("t{number}")})
                }
                "terminal.list" => {
                    let exited = Path::new(&env::var_os("GSP_DATA_DIR").unwrap())
                        .join("exit")
                        .exists();
                    json!({"terminals":[
                        {"address":"t7","state":if exited {"finished"} else {"live"},"pid":7,"foreground":{"pid":30,"name":"vim"}},
                        {"address":"t8","state":"live","pid":8,"foreground":{"pid":8,"name":"sh"}}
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
            if request["method"] == "server.stop" || request["method"] == "server.restart" {
                return Ok(());
            }
        }
    }
    Ok(())
}

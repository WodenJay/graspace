use super::{Home, connect, start};
use gsp_core::HistoryFolder;
use gsp_daemon::Client;
use std::{
    env, fs, io, thread,
    time::{Duration, Instant},
};

pub(super) fn folders(client: &Client, count: usize) -> io::Result<Vec<HistoryFolder>> {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if let Some(rows) = client.history_folders()?
            && rows.len() == count
        {
            return Ok(rows);
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(io::Error::other("history scan timed out"))
}

pub(super) fn totals(client: &Client) -> io::Result<Vec<gsp_core::UsageRow>> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let gsp_core::Usage::Ready(rows) = client.usage()? {
            return Ok(rows);
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(25));
    }
}

enum Storage {
    Default,
    Environment,
    Global,
    Project,
}

fn usage(storage: Storage) -> io::Result<()> {
    use serde_json::json;
    let home = Home::new()?;
    let mut command = super::daemon_command(home.path(), &env::current_exe()?)?;
    let cwd = home.path().join("work");
    let global = home.path().join("adapter");
    fs::create_dir_all(&global)?;
    fs::create_dir_all(cwd.join(".pi"))?;
    let configure = |dir: &std::path::Path, value: &str| {
        fs::write(
            dir.join("settings.json"),
            json!({"sessionDir":value}).to_string(),
        )
    };
    let root = match storage {
        Storage::Default => super::history(home.path(), &cwd, "one")
            .parent()
            .unwrap()
            .to_owned(),
        Storage::Environment => {
            configure(&global, "ignored")?;
            configure(&cwd.join(".pi"), "ignored")?;
            command.env("PI_CODING_AGENT_SESSION_DIR", "custom");
            cwd.join("custom")
        }
        Storage::Global => {
            command.env_remove("PI_CODING_AGENT_DIR");
            let agent = home.path().join(".pi/agent");
            fs::create_dir_all(&agent)?;
            configure(&agent, "~/custom")?;
            home.path().join("custom")
        }
        Storage::Project => {
            configure(&global, "~/ignored")?;
            // The global scan must not mistake the project for a subagent.
            configure(&cwd.join(".pi"), "../ignored/subagents/project")?;
            home.path().join("ignored/subagents/project")
        }
    };
    fs::create_dir_all(root.join("subagents"))?;
    let header = |id, dir: &std::path::Path| json!({"type":"session","id":id,"cwd":dir,"timestamp":"2026-01-02T11:00:00Z"});
    let user = |id| json!({"type":"message","id":id,"timestamp":"2026-01-02T11:01:00Z","message":{"role":"user","content":"Private"}});
    let answer = |id, model, cost| json!({"type":"message","id":id,"parentId":"q","timestamp":"2026-01-02T11:02:00Z","message":{"role":"assistant","model":model,"usage":{"input":10,"output":5,"reasoning":3,"cacheRead":20,"cacheWrite":2,"cost":{"total":cost}}}});
    let copied = format!("{}\n{}\n", user("q"), answer("a", "red", 0.25));
    fs::write(
        root.join("one.jsonl"),
        format!(
            "{}\n{copied}{}\n",
            header("one", &cwd),
            answer("branch", "red", 0.)
        ),
    )?;
    fs::write(
        root.join("fork.jsonl"),
        format!(
            "{}\n{copied}{}\n{}\n",
            header("fork", &cwd),
            user("next"),
            answer("b", "blue", 0.5)
        ),
    )?;
    fs::write(
        root.join("subagents/child.jsonl"),
        format!(
            "{}\n{}\n{}\n",
            header("child", home.path()),
            user("child-q"),
            answer("child-a", "blue", 1.)
        ),
    )?;
    let _daemon = super::Daemon(command.spawn()?);
    let client = connect(home.path())?;
    if matches!(storage, Storage::Global) {
        assert_eq!(folders(&client, 1)?[0].directory, cwd);
    }
    let workspace = client.add_workspace(&cwd)?;
    let rows = totals(&client)?;
    assert_eq!(rows.iter().map(|r| r.tokens).sum::<u64>(), 148);
    assert_eq!(rows.iter().map(|r| r.cost).sum::<f64>(), 1.75);
    assert_eq!(rows.iter().map(|r| r.sessions).sum::<u64>(), 2);
    assert_eq!(rows.iter().map(|r| r.turns).sum::<u64>(), 2);
    let folders = client.history_folders()?.unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].directory, cwd);
    assert_eq!(client.conversations(workspace.id)?.unwrap().len(), 2);
    let child_only = client.add_workspace(home.path())?;
    assert!(client.conversations(child_only.id)?.unwrap().is_empty());
    assert_eq!(
        rows.iter()
            .filter(|r| r.workspace == Some(workspace.id))
            .map(|r| r.tokens)
            .sum::<u64>(),
        111
    );
    assert_eq!(
        rows.iter()
            .filter(|r| r.model == "blue")
            .map(|r| r.tokens)
            .sum::<u64>(),
        74
    );
    fs::remove_file(root.join("subagents/child.jsonl"))?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while totals(&client)?.iter().map(|r| r.tokens).sum::<u64>() != 111 {
        assert!(Instant::now() < deadline, "usage did not refresh");
        thread::sleep(Duration::from_millis(50));
    }
    client.quit_all()
}

fn named_file() -> io::Result<()> {
    let home = Home::new()?;
    let cwd = home.path();
    super::stub_pi(cwd)?;
    super::saved(cwd, "one", "Hello")?;
    let file = super::history(cwd, cwd, "one");
    fs::rename(&file, file.with_file_name("one.jsonl"))?;
    super::saved(cwd, "misplaced", "Wrong bucket")?;
    let wrong = super::history(cwd, cwd, "misplaced");
    fs::rename(wrong, cwd.join("adapter/sessions/misplaced.jsonl"))?;
    let _daemon = start(cwd, &env::current_exe()?)?;
    let client = connect(cwd)?;
    let ws = client.add_workspace(cwd)?;
    folders(&client, 1)?;
    let rows = client.conversations(ws.id)?.unwrap();
    assert!(client.open_conversation(ws.id, "misplaced").is_err());
    assert_eq!(
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["one"]
    );
    client
        .open_conversation(ws.id, &rows[0].id)
        .expect("listed history must open");
    client.quit_all()
}

pub fn check() -> io::Result<()> {
    named_file()?;
    usage(Storage::Project)?;
    usage(Storage::Environment)?;
    usage(Storage::Global)?;
    usage(Storage::Default)?;
    let home = Home::new()?;
    let cwd = home.path().join("code");
    let root = super::history(home.path(), &cwd, "one")
        .parent()
        .unwrap()
        .to_owned();
    let old = home.path().to_owned();
    fs::create_dir_all(root.join("subagents"))?;
    fs::create_dir(&cwd)?;
    let header = serde_json::json!({"type":"session","id":"one","cwd":cwd,"timestamp":"2026-01-02T03:04:05Z"});
    let original = format!("{header}\n");
    fs::write(root.join("one.jsonl"), &original)?;
    fs::write(root.join("subagents/child.jsonl"), &original)?;
    for (id, dir) in [
        ("old", old.clone()),
        ("fork", cwd.clone()),
        ("missing", home.path().join("deleted")),
    ] {
        let row = serde_json::json!({"type":"session","id":id,"cwd":dir,"timestamp":"2026-01-01T00:00:00Z","parentSession":"original.jsonl"});
        let file = super::history(home.path(), &dir, id);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, format!("{row}\n"))?;
    }
    fs::write(root.join("broken.jsonl"), b"not json")?;
    let mut daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    let first = folders(&client, 2)?;
    assert_eq!(first[1].directory, old);
    assert_eq!(first[0].directory, cwd);
    assert_eq!(first[0].last_used, 1767323045000);
    assert_eq!(first[0].count, 2);
    assert_eq!(client.sidebar()?.workspaces.len(), 1);
    assert!(client.sessions()?.is_empty());
    let ws = client.add_workspace(&cwd)?;
    let rows = client.conversations(ws.id)?.unwrap();
    assert_eq!(
        rows.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["one", "fork"]
    );
    assert_eq!(rows[0].title, "Untitled");
    assert_eq!(fs::read_to_string(root.join("one.jsonl"))?, original);
    client.quit_all()?;
    daemon.0.wait()?;

    // The next daemon can still offer unchanged history even when Windows
    // allows metadata checks but denies a fresh read of its contents.
    #[cfg(windows)]
    let _lock = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(root.join("one.jsonl"))?
    };
    let program = super::stub_pi(home.path())?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    assert_eq!(folders(&client, 2)?, first);
    let message = serde_json::json!({"type":"message","timestamp":"2026-01-03T12:00:00Z","message":{"role":"user","content":"<skill name=\"check\">instructions</skill>\n\nHi"}});
    let mut file =
        fs::OpenOptions::new()
            .append(true)
            .open(super::history(home.path(), &old, "old"))?;
    use io::Write;
    write!(file, "invalid\n{message}\n{{")?;
    drop(file);
    fs::remove_dir(&cwd)?;
    let changed = folders(&client, 1)?;
    assert_eq!(changed[0].directory, old);
    assert_eq!(changed[0].last_used, 1767441600000);
    let ws = client.add_workspace(&old)?;
    let rows = client.conversations(ws.id)?.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Hi");

    // A filename is not an argument, even when it contains shell syntax.
    let path = super::history(home.path(), &old, "external").with_file_name("a&b_external.jsonl");
    fs::create_dir_all(path.parent().unwrap())?;
    let header = serde_json::json!({"type":"session","id":"external","cwd":old,"timestamp":"2026-01-04T12:00:00Z"});
    let name = serde_json::json!({"type":"session_info","name":"Trace retry","timestamp":"2026-01-04T12:01:00Z"});
    let body = format!("{header}\n{message}\n{name}\n");
    fs::write(&path, &body)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let rows = client.conversations(ws.id)?.unwrap();
        if rows.len() == 2 {
            assert_eq!(rows[0].title, "Trace retry");
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(50));
    }
    fs::write(&path, body.replace("external", "different"))?;
    assert!(client.open_conversation(ws.id, "external").is_err());
    assert!(client.sessions()?.is_empty());
    fs::write(&path, body)?;
    let session = client.open_conversation(ws.id, "external")?;
    assert_eq!(session.workspace_id, ws.id);
    assert_eq!(session.workspace, old);
    assert_eq!(
        fs::read(home.path().join("argv"))?,
        serde_json::to_vec(&serde_json::json!([program, "--session", "external"]))?
    );
    assert_eq!(client.open_conversation(ws.id, "external")?, session);
    fs::write(home.path().join("exit"), [])?;
    client.archive(session.id, true)?;
    let restored = client.open_conversation(ws.id, "external")?;
    assert_eq!(restored.id, session.id);
    assert!(restored.is_dormant());
    assert_eq!(client.sidebar()?.rows[0].session.id, session.id);
    client.remove(gsp_core::ListTarget::Session(session.id), true)?;
    assert_eq!(client.conversations(ws.id)?.unwrap().len(), 1);
    assert!(client.open_conversation(ws.id, "external").is_err());
    client.quit_all()?;
    Ok(())
}

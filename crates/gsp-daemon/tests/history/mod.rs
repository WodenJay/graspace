use super::{Home, connect, start};
use gsp_core::HistoryFolder;
use gsp_daemon::Client;
use std::{
    env, fs, io, thread,
    time::{Duration, Instant},
};

fn folders(client: &Client, count: usize) -> io::Result<Vec<HistoryFolder>> {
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

pub fn check() -> io::Result<()> {
    let home = Home::new()?;
    let root = home.path().join("adapter/sessions/--test--");
    let cwd = home.path().join("code");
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
        fs::write(root.join(format!("{id}.jsonl")), format!("{row}\n"))?;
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
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(root.join("old.jsonl"))?;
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

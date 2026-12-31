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

fn usage() -> io::Result<()> {
    use serde_json::json;
    let home = Home::new()?;
    let root = home.path().join("adapter/sessions/test");
    fs::create_dir_all(root.join("subagents"))?;
    let cwd = home.path().join("work");
    fs::create_dir(&cwd)?;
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
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    let workspace = client.add_workspace(&cwd)?;
    let rows = totals(&client)?;
    assert_eq!(rows.iter().map(|r| r.tokens).sum::<u64>(), 148);
    assert_eq!(rows.iter().map(|r| r.cost).sum::<f64>(), 1.75);
    assert_eq!(rows.iter().map(|r| r.sessions).sum::<u64>(), 2);
    assert_eq!(rows.iter().map(|r| r.turns).sum::<u64>(), 2);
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

pub fn check() -> io::Result<()> {
    usage()?;
    let home = Home::new()?;
    let root = home.path().join("adapter/sessions/--test--");
    let cwd = home.path().join("code");
    let old = home.path().join("old");
    fs::create_dir_all(root.join("subagents"))?;
    fs::create_dir(&cwd)?;
    fs::create_dir(&old)?;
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
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    assert_eq!(folders(&client, 2)?, first);
    let message = serde_json::json!({"type":"message","timestamp":"2026-01-03T12:00:00Z","message":{"role":"user","content":"Hi"}});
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
    client.quit_all()?;
    Ok(())
}

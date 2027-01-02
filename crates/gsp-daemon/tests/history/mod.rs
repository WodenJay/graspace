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
    wait_for_totals(client, |_| true)
}

fn wait_for_totals(
    client: &Client,
    ready: impl Fn(&[gsp_core::UsageRow]) -> bool,
) -> io::Result<Vec<gsp_core::UsageRow>> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let gsp_core::Usage::Ready(rows) = client.usage()?
            && ready(&rows)
        {
            return Ok(rows);
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(25));
    }
}

pub(super) fn pending_spend() -> io::Result<()> {
    use std::io::Write;
    let home = Home::new()?;
    let root = home.path();
    let binary = env::current_exe()?;
    for upgrade in [false, true] {
        let mut daemon = start(root, &binary)?;
        let client = connect(root)?;
        // The first scan saves immediately. Only later changes exercise the shutdown flush.
        totals(&client)?;
        let id = if upgrade { "handover" } else { "quit" };
        super::saved(root, id, "hello")?;
        let path = super::history(root, root, id);
        let answer = serde_json::json!({"type":"message","id":id,"timestamp":"2026-12-30T09:02:00Z","message":{"role":"assistant","model":id,"usage":{"input":100}}});
        writeln!(fs::OpenOptions::new().append(true).open(&path)?, "{answer}")?;
        let recorded = wait_for_totals(&client, |rows| {
            rows.iter().any(|r| r.model == id && r.tokens == 100)
        })?;
        fs::remove_file(path)?;
        if upgrade {
            assert!(super::upgrade_command(root, &binary)?.status()?.success());
        } else {
            client.quit_all()?;
            daemon.0.wait()?;
            daemon = start(root, &binary)?;
        }
        let next = connect(root)?;
        assert_eq!(totals(&next)?, recorded);
        next.quit_all()?;
        daemon.0.wait()?;
    }
    Ok(())
}

fn usage() -> io::Result<()> {
    use serde_json::json;
    let home = Home::new()?;
    let cwd = home.path().join("work");
    let root = cwd.join("custom");
    let mut command = super::daemon_command(home.path(), &env::current_exe()?)?;
    command.env("PI_CODING_AGENT_SESSION_DIR", "custom");
    fs::create_dir_all(root.join("subagents"))?;
    let header = |id, dir: &std::path::Path| json!({"type":"session","id":id,"cwd":dir,"timestamp":"2026-01-02T11:00:00Z"});
    let user = |id| json!({"type":"message","id":id,"timestamp":"2026-01-02T11:01:00Z","message":{"role":"user","content":"Private"}});
    let answer = |id, model, cost| json!({"type":"message","id":id,"parentId":"q","timestamp":"2026-01-02T11:02:00Z","message":{"role":"assistant","model":model,"usage":{"input":10,"output":5,"reasoning":3,"cacheRead":20,"cacheWrite":2,"cost":{"total":cost}}}});
    let copied = format!("{}\n{}\n", user("q"), answer("a", "red", 0.25));
    let path = root.join("one.jsonl");
    let original = format!(
        "{}\n{copied}{}\n",
        header("one", &cwd),
        answer("", "red", 0.)
    );
    fs::write(&path, &original)?;
    fs::write(
        root.join("fork.jsonl"),
        format!(
            "{}\n{copied}{}\n{}\n",
            header("zz-fork", &cwd),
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
    let mut daemon = super::Daemon(command.spawn()?);
    let client = connect(home.path())?;
    let workspace = client.add_workspace(&cwd)?;
    let rows = totals(&client)?;
    assert!(rows.iter().all(|r| r.kind == gsp_agents::DEFAULT.kind()));
    assert_eq!(rows.iter().map(|r| r.tokens).sum::<u64>(), 148);
    assert_eq!(rows.iter().filter_map(|r| r.cost).sum::<f64>(), 1.75);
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
    let before = wait_for_totals(&client, |rows| {
        rows.iter().any(|r| r.workspace == Some(child_only.id))
    })?;
    fs::remove_file(root.join("subagents/child.jsonl"))?;
    fs::remove_file(&path)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let past = client.conversations(workspace.id)?.unwrap();
        if past.len() == 1 {
            assert_eq!(past[0].id, "zz-fork");
            break;
        }
        assert!(Instant::now() < deadline, "history did not refresh");
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(totals(&client)?, before);
    client.quit_all()?;
    daemon.0.wait()?;

    let _daemon = super::Daemon(command.spawn()?);
    let client = connect(home.path())?;
    assert_eq!(totals(&client)?, before);
    client.quit_all()
}

fn claude() -> io::Result<()> {
    use serde_json::json;
    let home = Home::new()?;
    let cwd = home.path();
    let config = cwd.join("external");
    let project = config.join("projects/opaque");
    fs::create_dir_all(&project)?;
    let id = "8a50eeed-fadb-485a-9511-c62127e9f7ac";
    super::saved(cwd, id, "Older pi prompt")?;
    let first = json!({"type":"user","sessionId":id,"cwd":cwd,"timestamp":"2026-12-29T08:00:00Z","message":{"content":"Explore"}});
    let answer =
        json!({"type":"assistant","sessionId":id,"cwd":config,"timestamp":"2026-12-31T10:00:00Z"});
    let path = project.join(format!("{id}.jsonl"));
    let name = json!({"type":"custom-title","sessionId":id,"customTitle":"Gateway"});
    let ai = json!({"type":"ai-title","sessionId":id,"aiTitle":"Generated"});
    fs::write(&path, format!("{first}\n{answer}\n{name}\n{ai}\n"))?;
    let other = "8a50eeed-fadb-485a-9511-c62127e9f7ad";
    let mut prompt = first.clone();
    prompt["sessionId"] = json!(other);
    prompt["cwd"] = json!(config);
    prompt["message"]["content"] = json!([{"type":"text","text":"Read logs"}]);
    let title = json!({"type":"ai-title","sessionId":other,"aiTitle":"Diagnose"});
    fs::write(
        project.join(format!("{other}.jsonl")),
        format!("{prompt}\n{title}\n"),
    )?;
    let unnamed = "8a50eeed-fadb-485a-9511-c62127e9f7ae";
    prompt["sessionId"] = json!(unnamed);
    fs::write(project.join(format!("{unnamed}.jsonl")), prompt.to_string())?;
    let nested = project.join(id).join("subagents");
    fs::create_dir_all(&nested)?;
    fs::write(nested.join(format!("{id}.jsonl")), first.to_string())?;
    let program = super::stub_agent(cwd, "claude")?;
    let mut command = super::daemon_command(cwd, &env::current_exe()?)?;
    let _daemon = super::Daemon(command.env("CLAUDE_CONFIG_DIR", &config).spawn()?);
    let client = connect(cwd)?;
    let ws = client.add_workspace(cwd)?;
    let suggestions = folders(&client, 2)?;
    assert_eq!(suggestions[1].directory, config);
    let second = client.add_workspace(&config)?;
    let titles = client.conversations(second.id)?.unwrap();
    assert_eq!(titles[0].title, "Diagnose");
    assert_eq!(titles[1].title, "Read logs");
    assert_eq!(suggestions[0].count, 2);
    let rows = client.conversations(ws.id)?.unwrap();
    assert_eq!(rows[0].kind, gsp_core::AgentKind(1));
    assert_eq!(rows[0].title, "Gateway");
    assert_eq!(rows[1].title, "Older pi prompt");
    let opened = client.open_conversation(ws.id, rows[0].kind, id)?;
    assert_eq!(opened.workspace, cwd);
    assert_eq!(
        fs::read(cwd.join("argv"))?,
        serde_json::to_vec(&json!([program, "--resume", id]))?
    );
    assert_eq!(
        client.open_conversation(ws.id, rows[0].kind, id)?.id,
        opened.id
    );
    fs::remove_file(path)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while client.conversations(ws.id)?.unwrap().len() != 1 {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(25));
    }
    client.quit_all()
}

fn claude_usage() -> io::Result<()> {
    use serde_json::json;
    let home = Home::new()?;
    let cwd = home.path();
    let config = cwd.join("claude");
    let project = config.join("projects/opaque");
    let id = "8a50eeed-fadb-485a-9511-c62127e9f7ac";
    let nested = project.join(id).join("subagents");
    fs::create_dir_all(&nested)?;
    let prompt = json!({"type":"user","uuid":"u","sessionId":id,"cwd":cwd,
        "timestamp":"2026-01-01T11:00:00Z","message":{"content":"Explore"}});
    let answer = json!({"type":"assistant","sessionId":id,"cwd":cwd,
        "timestamp":"2026-01-01T11:01:00Z","message":{"id":"msg_1","model":"claude-sonnet-4-6",
        "usage":{"input_tokens":1000,"output_tokens":2000,"cache_read_input_tokens":3000,
        "cache_creation_input_tokens":4000,"cache_creation":{"ephemeral_5m_input_tokens":3000,
        "ephemeral_1h_input_tokens":1000}}}});
    let mut repeated = answer.clone();
    repeated["timestamp"] = json!("2026-01-01T11:02:00Z");
    fs::write(
        project.join(format!("{id}.jsonl")),
        format!("{prompt}\n{answer}\n{repeated}\n"),
    )?;
    let fork = "8a50eeed-fadb-485a-9511-c62127e9f7ad";
    fs::write(
        project.join(format!("{fork}.jsonl")),
        repeated.to_string().replace(id, fork),
    )?;
    let mut child = answer.clone();
    child["isSidechain"] = json!(true);
    child["message"]["id"] = json!("msg_2");
    child["timestamp"] = json!("2026-01-03T11:01:00Z");
    let mut unknown = child.clone();
    unknown["message"]["id"] = json!("msg_3");
    unknown["message"]["model"] = json!("claude-unknown");
    let mut recorded = child.clone();
    recorded["message"]["id"] = json!("msg_4");
    recorded["message"]["model"] = json!("claude-haiku-4-5");
    recorded["costUSD"] = json!(0.75);
    fs::write(
        nested.join("agent-abc.jsonl"),
        format!("{child}\n{unknown}\n{recorded}\n"),
    )?;
    let mut command = super::daemon_command(cwd, &env::current_exe()?)?;
    let _daemon = super::Daemon(command.env("CLAUDE_CONFIG_DIR", config).spawn()?);
    let client = connect(cwd)?;
    let ws = client.add_workspace(cwd)?;
    let rows = totals(&client)?;
    let responses: Vec<_> = rows
        .iter()
        .filter(|r| r.tokens > 0 && r.model == "claude-sonnet-4-6")
        .collect();
    assert_eq!(responses.len(), 2);
    assert_ne!(responses[0].date, responses[1].date);
    for row in responses {
        assert_eq!(row.kind, gsp_core::AgentKind(1));
        assert_eq!(row.workspace, Some(ws.id));
        assert_eq!(row.model, "claude-sonnet-4-6");
        assert_eq!(row.tokens, 10_000);
        assert_eq!(row.cost, Some(0.05115));
    }
    let unknown = rows.iter().find(|r| r.model == "claude-unknown").unwrap();
    assert_eq!((unknown.tokens, unknown.cost), (10_000, None));
    let recorded = rows.iter().find(|r| r.model == "claude-haiku-4-5").unwrap();
    assert_eq!(recorded.cost, Some(0.75));
    assert_eq!(rows.iter().map(|r| r.turns).sum::<u64>(), 1);
    assert_eq!(rows.iter().map(|r| r.sessions).sum::<u64>(), 2);
    client.quit_all()
}

mod codex;
mod opencode;

fn playground() -> io::Result<()> {
    use gsp_core::{Organize::SetPlaygroundDirectory, PLAYGROUND};

    let home = Home::new()?;
    let dir = home.path().join("Experiments");
    fs::create_dir(&dir)?;
    super::saved_in(home.path(), &dir, "trial", "Try it")?;
    super::stub_pi(home.path())?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    folders(&client, 1)?;
    assert!(client.conversations(PLAYGROUND)?.unwrap().is_empty());
    client.organize(SetPlaygroundDirectory(dir.clone()))?;
    let rows = client.conversations(PLAYGROUND)?.unwrap();
    assert_eq!(rows[0].id, "trial");
    let session = client
        .open_conversation(PLAYGROUND, rows[0].kind, &rows[0].id)
        .expect("open past Playground conversation");
    assert_eq!(session.workspace_id, PLAYGROUND);
    assert_eq!(session.workspace, dir);
    client.organize(gsp_core::Organize::ToggleWorkspace(PLAYGROUND))?;
    let reopened = client.open_conversation(PLAYGROUND, rows[0].kind, &rows[0].id)?;
    assert_eq!(reopened.id, session.id);
    assert!(!client.sidebar()?.workspace(PLAYGROUND).folded);
    client.organize(SetPlaygroundDirectory(home.path().to_owned()))?;
    assert!(client.conversations(PLAYGROUND)?.unwrap().is_empty());
    assert!(
        client
            .open_conversation(PLAYGROUND, rows[0].kind, &rows[0].id)
            .is_err()
    );
    client.quit_all()
}

pub fn check() -> io::Result<()> {
    playground()?;
    opencode::check()?;
    codex::check()?;
    claude_usage()?;
    claude()?;
    usage()?;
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
    let kind = rows[0].kind;
    assert_eq!(kind, gsp_agents::DEFAULT.kind());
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
    assert!(client.open_conversation(ws.id, kind, "external").is_err());
    assert!(client.sessions()?.is_empty());
    fs::write(&path, body)?;
    let session = client.open_conversation(ws.id, kind, "external")?;
    assert_eq!(session.workspace_id, ws.id);
    assert_eq!(session.agent.as_ref().unwrap().kind, kind);
    assert!(
        client
            .open_conversation(ws.id, gsp_core::AgentKind(255), "external")
            .is_err()
    );
    assert_eq!(session.workspace, old);
    assert_eq!(
        fs::read(home.path().join("argv"))?,
        serde_json::to_vec(&serde_json::json!([program, "--session", "external"]))?
    );
    assert_eq!(client.open_conversation(ws.id, kind, "external")?, session);
    fs::write(home.path().join("exit"), [])?;
    client.archive(session.id, true)?;
    let restored = client.open_conversation(ws.id, kind, "external")?;
    assert_eq!(restored.id, session.id);
    assert!(restored.is_dormant());
    assert_eq!(client.sidebar()?.rows[0].session.id, session.id);
    client.remove(gsp_core::ListTarget::Session(session.id), true)?;
    assert_eq!(client.conversations(ws.id)?.unwrap().len(), 1);
    assert!(client.open_conversation(ws.id, kind, "external").is_err());
    client.quit_all()?;
    Ok(())
}

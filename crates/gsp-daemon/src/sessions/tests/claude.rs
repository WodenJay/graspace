use super::*;

const CLAUDE: gsp_core::AgentKind = gsp_core::AgentKind(1);

#[test]
fn claude_tracks_prompts_and_live_tools() {
    let mut desk = Desk::new();
    let other = desk.start(false);
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(CLAUDE), None)
        .unwrap();
    let id = row.agent.unwrap().conversation.unwrap();
    let dir = desk.home.path().join("adapter/projects/project");
    fs::create_dir_all(&dir).unwrap();
    let mut file = fs::File::create(dir.join(format!("{id}.jsonl"))).unwrap();
    let mut append = |mut entry: Value| {
        entry["sessionId"] = json!(id);
        writeln!(file, "{entry}").unwrap();
    };
    desk.sessions.line_submitted(other.id).unwrap();
    desk.status(&row.terminal, "working", 1);
    append(json!({"type":"user","message":{"content":"ok"}}));
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, other.id);
    assert_eq!(desk.row(row.id).activity.task.as_deref(), Some("ok"));
    append(json!({"type":"user","message":{"content":"Find failures"}}));
    append(json!({"type":"user","message":{"content":"继续。"}}));
    append(json!({"type":"user","isMeta":true,"message":{"content":"injected"}}));
    append(json!({"type":"user","isCompactSummary":true,"message":{"content":"summary"}}));
    append(json!({"type":"user","message":{"content":"<task-notification>done"}}));
    append(json!({"type":"user","message":{"content":"<teammate-message teammate_id=\"a\">done"}}));
    append(json!({"type":"user","origin":{"kind":"task"},"message":{"content":"background task"}}));
    append(
        json!({"type":"assistant","message":{"content":[{"type":"text","text":"One\nTwo\nThree"},{"type":"tool_use","name":"Bash","id":"1","input":{"command":"cargo test"}}]}}),
    );
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, row.id);
    let live = desk.row(row.id).activity;
    assert_eq!(live.task.as_deref(), Some("Find failures"));
    assert_eq!(live.progress.as_deref(), Some("Two\nThree"));
    assert_eq!(live.action.as_deref(), Some("cargo test"));
    append(
        json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"1","content":"output"}]}}),
    );
    desk.tick();
    assert_eq!(desk.row(row.id).activity.action, None);
    desk.status(&row.terminal, "blocked", 1);
    desk.tick();
    assert_eq!(
        desk.row(row.id).activity.progress.as_deref(),
        Some("One\nTwo\nThree")
    );
    desk.status(&row.terminal, "idle", 1);
    desk.tick();
    assert_eq!(desk.row(row.id).activity.progress.as_deref(), Some("Three"));
    desk.check_worktrees(row.id, other.id, |name, mut args| {
        if let Some(path) = args.get_mut("path") {
            args["file_path"] = path.take();
        }
        append(json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"2","name":name.to_uppercase(),"input":args}]}}));
    });
}

#[test]
fn claude_exit_counts_only_user_messages() {
    for used in [false, true] {
        let mut desk = Desk::new();
        let row = desk
            .sessions
            .create(desk.workspace.id, Some(CLAUDE), None)
            .unwrap();
        let id = row.agent.as_ref().unwrap().conversation.as_ref().unwrap();
        let dir = desk.home.path().join("adapter/projects/project");
        fs::create_dir_all(&dir).unwrap();
        let text = if used {
            "hello"
        } else {
            "<command-name>/model</command-name>"
        };
        fs::write(
            dir.join(format!("{id}.jsonl")),
            json!({"sessionId": id,"type":"user","message":{"content":text}}).to_string(),
        )
        .unwrap();
        desk.check_exit(&row, used);
    }
}

#[test]
fn claude_starts_bound_and_resumes_only_an_existing_conversation() {
    let mut desk = Desk::new();
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(CLAUDE), None)
        .unwrap();
    let id = row.agent.unwrap().conversation.unwrap();
    assert_eq!(*desk.sessions.backend.args.borrow(), ["--session-id", &id]);
    desk.sessions.backend.listing.replace(json!([{
        "kind": "interactive", "pid": AGENT, "sessionId": id,
        "cwd": desk.workspace.directory, "name": "Investigate retries"
    }]));
    desk.print(&row.terminal, "redraw");
    desk.tick();
    assert_eq!(desk.row(row.id).title(), "Investigate retries");
    desk.sessions.backend.live.borrow_mut().clear();
    let error = desk.sessions.reopen(row.id, false, None).unwrap_err();
    assert_eq!(
        error.to_string(),
        gsp_core::Failure::ConversationNotFound.to_string()
    );

    let projects = desk.home.path().join("adapter/projects/project");
    fs::create_dir_all(&projects).unwrap();
    let record = json!({"sessionId": id, "cwd": desk.workspace.directory, "type": "user"});
    fs::write(projects.join(format!("{id}.jsonl")), record.to_string()).unwrap();
    desk.sessions.reopen(row.id, false, None).unwrap().unwrap();
    assert_eq!(*desk.sessions.backend.args.borrow(), ["--resume", &id]);
}

#[test]
fn claude_under_a_launcher_can_report_a_conversation_open_elsewhere() {
    let mut desk = Desk::new();
    let direct = desk
        .sessions
        .create(desk.workspace.id, Some(CLAUDE), None)
        .unwrap();
    let id = direct.agent.unwrap().conversation.unwrap();
    let shell = desk.start(false);
    desk.set(&shell.terminal, |live| {
        live.command = Some("node".into());
        live.at_root = Some(false);
        live.app = Some("claude".into());
        live.foreground_pid = Some(55);
    });
    desk.sessions.backend.listing.replace(json!([
        {"kind":"interactive","pid":AGENT,"sessionId":id,"cwd":desk.workspace.directory}
    ]));
    desk.print(&shell.terminal, "redraw");
    desk.tick();
    assert!(desk.row(shell.id).session.agent.is_none());
    desk.sessions.backend.listing.replace(json!([
        {"kind":"interactive","pid":55,"sessionId":id,"cwd":desk.workspace.directory}
    ]));
    desk.print(&shell.terminal, "redraw");
    desk.tick();
    assert_eq!(desk.row(shell.id).jump_to(), Some(direct.id));
    assert_eq!(desk.row(direct.id).session.terminal, direct.terminal);
}

#[test]
fn claude_in_shell_follows_only_its_process_through_switches_and_exit() {
    let mut desk = Desk::new();
    let session = desk.start(false);
    let terminal = &session.terminal;
    desk.set(terminal, |t| {
        t.command = Some("claude.exe".into());
        t.at_root = Some(false);
    });
    let a = "19e41a57-283b-4385-a02d-45325f9e577a";
    let b = "5d2f9080-43d5-4885-ba48-3bc4bf1f3870";
    let list = |desk: &Desk, pid, id, name| {
        desk.sessions.backend.listing.replace(json!([{"kind":"interactive","pid":pid,"sessionId":id,"name":name,"cwd":desk.workspace.directory}]));
        desk.print(terminal, "redraw");
    };
    list(&desk, 999, a, "Unrelated");
    desk.tick();
    let agent = desk.row(session.id).session.agent.unwrap();
    assert_eq!(agent.kind, CLAUDE);
    assert_eq!(agent.conversation, None);
    list(&desk, AGENT, a, "First");
    desk.status(terminal, "working", 0);
    desk.tick();
    assert_eq!(desk.row(session.id).status, Status::Working);
    assert_eq!(desk.sessions.running().unwrap(), 1);
    assert_eq!(
        desk.row(session.id)
            .session
            .agent
            .unwrap()
            .conversation
            .as_deref(),
        Some(a)
    );
    desk.status(terminal, "blocked", 0);
    assert_eq!(desk.tick()[0].status, Status::Blocked);
    desk.status(terminal, "done", 1);
    let alert = desk.tick().pop().unwrap();
    assert_eq!(
        (alert.title.as_str(), alert.status),
        ("First", Status::Done)
    );
    assert_eq!(desk.sessions.running().unwrap(), 0);
    assert_eq!(desk.sessions.backend.queries.get(), 2);
    list(&desk, AGENT, b, "Second");
    desk.tick();
    let rows = desk.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0]
            .session
            .agent
            .as_ref()
            .unwrap()
            .conversation
            .as_deref(),
        Some(b)
    );
    let dir = desk.home.path().join("adapter/projects/project");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join(format!("{a}.jsonl")),
        json!({"type":"user","message":{"content":"hello"}}).to_string(),
    )
    .unwrap();
    list(&desk, AGENT, a, "Updated");
    desk.tick();
    assert_eq!(desk.row(session.id).session.terminal, *terminal);
    assert_eq!(
        desk.row(session.id).session.agent.unwrap().title.as_deref(),
        Some("Updated")
    );
    desk.set(terminal, |t| {
        t.at_root = Some(true);
        t.command = None;
    });
    desk.tick();
    assert_eq!(desk.row(session.id).state(), gsp_core::SessionState::Ended);
    let row = desk.row(session.id).session;
    assert_eq!(row.agent.unwrap().conversation.as_deref(), Some(a));
    assert_eq!(desk.sessions.backend.launched.get(), 1);
}

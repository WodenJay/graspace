use super::*;

const KIND: gsp_core::AgentKind = gsp_core::AgentKind(3);

#[test]
fn opencode_tracks_prompts_and_mutable_tools_in_wal() {
    let mut desk = Desk::new();
    let other = desk.start(false);
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(KIND), None)
        .unwrap();
    let id = row.agent.unwrap().conversation.unwrap();
    let dir = desk.home.path().join("adapter");
    fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("opencode.db")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE session_v2(id TEXT PRIMARY KEY,directory TEXT);
        CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT,seq INTEGER,type TEXT,time_created INTEGER,data TEXT);
        CREATE TABLE session_part(message_id TEXT,session_id TEXT,ordinal INTEGER,type TEXT,call_id TEXT,data TEXT);").unwrap();
    db.execute(
        "INSERT INTO session_v2 VALUES (?,?)",
        rusqlite::params![id, desk.workspace.directory.to_str().unwrap()],
    )
    .unwrap();
    let message = |seq: i64, kind: &str, data: Value| {
        db.execute(
            "INSERT INTO session_message VALUES (?1,?2,?3,?4,1777716001000,?5)",
            rusqlite::params![format!("msg_{seq}"), id, seq, kind, data.to_string()],
        )
        .unwrap();
    };
    message(1, "user", json!({"text":"Check the tests"}));
    desk.sessions.line_submitted(other.id).unwrap();
    desk.status(&row.terminal, "working", 1);
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, other.id);
    assert_eq!(
        desk.row(row.id).activity.task.as_deref(),
        Some("Check the tests")
    );
    message(2, "synthetic", json!({"text":"injected"}));
    message(
        3,
        "assistant",
        json!({"content":[{"type":"text","text":"Checking."}]}),
    );
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, other.id);
    assert_eq!(
        desk.row(row.id).activity.progress.as_deref(),
        Some("Checking.")
    );
    message(4, "user", json!({"text":"go on!"}));
    message(5, "assistant", json!({"content":[]}));
    db.execute(r#"INSERT INTO session_part VALUES ('msg_5',?,0,'text',NULL,'{"type":"text","text":"One\nTwo\nThree"}')"#,[&id]).unwrap();
    let mut tool = json!({"type":"tool","name":"shell","id":"call_8","state":{"status":"running","input":{"command":"cargo test"}}});
    db.execute(
        "INSERT INTO session_part VALUES ('msg_5',?,1,'tool','call_8',?)",
        [&id, &tool.to_string()],
    )
    .unwrap();
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, row.id);
    let live = desk.row(row.id).activity;
    assert_eq!(live.task.as_deref(), Some("Check the tests"));
    assert_eq!(live.progress.as_deref(), Some("Two\nThree"));
    assert_eq!(live.action.as_deref(), Some("cargo test"));
    desk.sessions.line_submitted(other.id).unwrap();
    tool["state"]["status"] = json!("completed");
    db.execute(
        "UPDATE session_part SET data=? WHERE call_id='call_8'",
        [tool.to_string()],
    )
    .unwrap();
    desk.tick();
    assert_eq!(desk.row(row.id).activity.action, None);
    assert_eq!(desk.rows()[0].session.id, other.id);
    desk.status(&row.terminal, "blocked", 1);
    desk.tick();
    assert_eq!(
        desk.row(row.id).activity.progress.as_deref(),
        Some("One\nTwo\nThree")
    );
    desk.status(&row.terminal, "idle", 1);
    desk.tick();
    drop(desk.sessions.view(row.id).unwrap());
    assert_eq!(desk.row(row.id).activity.progress.as_deref(), Some("Three"));
    let mut seq = 5;
    desk.check_worktrees(row.id, other.id, |name, args| {
        seq += 1;
        message(seq,"assistant",json!({"content":[{"type":"tool","id":"a","name":name,"state":{"status":"completed","input":args}}]}));
    });
}

#[test]
fn opencode_legacy_parts_exclude_synthetic_and_ignored_text() {
    let mut desk = Desk::new();
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(KIND), None)
        .unwrap();
    let id = row.agent.unwrap().conversation.unwrap();
    let dir = desk.home.path().join("adapter");
    fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("opencode.db")).unwrap();
    db.execute_batch(&format!(r#"
        CREATE TABLE session(id TEXT PRIMARY KEY,directory TEXT);
        CREATE TABLE message(id TEXT PRIMARY KEY,session_id TEXT,time_created INTEGER,data TEXT);
        CREATE TABLE part(id TEXT PRIMARY KEY,session_id TEXT,message_id TEXT,data TEXT);
        INSERT INTO session VALUES ('{id}','/src/main');
        INSERT INTO message VALUES
            ('msg_1','{id}',1777716001000,'{{"role":"user"}}'),
            ('msg_2','{id}',1777716001001,'{{"role":"assistant"}}');
        INSERT INTO part VALUES
            ('prt_1','{id}','msg_1','{{"type":"text","synthetic":true,"text":"injected"}}'),
            ('prt_2','{id}','msg_1','{{"type":"text","text":"Add a test"}}'),
            ('prt_3','{id}','msg_1','{{"type":"text","ignored":true,"text":"ignored"}}'),
            ('prt_4','{id}','msg_2','{{"type":"text","text":"Writing."}}'),
            ('prt_5','{id}','msg_2','{{"type":"tool","tool":"edit","callID":"call_a","state":{{"status":"running","input":{{"filePath":"test.rs"}}}}}}');
    "#)).unwrap();
    desk.status(&row.terminal, "working", 1);
    desk.tick();
    let activity = desk.row(row.id).activity;
    assert_eq!(activity.task.as_deref(), Some("Add a test"));
    assert_eq!(activity.progress.as_deref(), Some("Writing."));
    assert_eq!(activity.action.as_deref(), Some("Edit test.rs"));

    // OpenCode can commit the message before its text part.
    let other = desk.start(false);
    desk.sessions.line_submitted(other.id).unwrap();
    db.execute(
        r#"INSERT INTO message VALUES ('msg_3',?,1777716001002,'{"role":"user"}')"#,
        [&id],
    )
    .unwrap();
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, other.id);
    db.execute(
        r#"INSERT INTO part VALUES ('prt_6',?,'msg_3','{"type":"text","text":"Continue"}')"#,
        [&id],
    )
    .unwrap();
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, row.id);
}

#[test]
fn opencode_exit_counts_only_user_messages() {
    for used in [false, true] {
        let mut desk = Desk::new();
        let row = desk
            .sessions
            .create(desk.workspace.id, Some(KIND), None)
            .unwrap();
        let id = row.agent.as_ref().unwrap().conversation.as_ref().unwrap();
        let file = desk.home.path().join("adapter/opencode.db");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let db = rusqlite::Connection::open(file).unwrap();
        db.execute_batch("CREATE TABLE session_v2(id TEXT); CREATE TABLE session_message(session_id TEXT,type TEXT,data TEXT);").unwrap();
        db.execute("INSERT INTO session_v2 VALUES (?)", [id])
            .unwrap();
        if used {
            db.execute(
                "INSERT INTO session_message VALUES (?,'user','{\"text\":\"Hi\"}')",
                [id],
            )
            .unwrap();
        }
        desk.check_exit(&row, used);
    }
}

#[test]
fn starts_bound_with_one_interrupt_and_image_paste() {
    let mut desk = Desk::new();
    let mut previous = String::new();
    for _ in 0..2 {
        let row = desk
            .sessions
            .create(desk.workspace.id, Some(KIND), None)
            .unwrap();
        let id = row.agent.unwrap().conversation.unwrap();
        assert!(id.starts_with("ses_") && id.len() <= 32);
        assert_ne!(id, previous);
        assert_eq!(*desk.sessions.backend.args.borrow(), ["--session", &id]);
        previous = id;
    }
    let adapter = gsp_agents::adapter(KIND).unwrap();
    assert_eq!(adapter.required_commands(), ["opencode"]);
    assert_eq!(adapter.stop_keys(), [b"\x03"]);
    assert_eq!(adapter.paste_image(), Some(&b"\x16"[..]));
}

#[test]
fn resume_requires_an_exact_current_record_even_in_wal() {
    let mut desk = Desk::new();
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(KIND), None)
        .unwrap();
    let id = row.agent.unwrap().conversation.unwrap();
    desk.sessions.backend.live.borrow_mut().clear();
    let file = desk.home.path().join("adapter/opencode.db");
    let missing = |desk: &mut Desk| {
        let error = desk.sessions.reopen(row.id, false, None).unwrap_err();
        assert_eq!(
            error.to_string(),
            gsp_core::Failure::ConversationNotFound.to_string()
        );
        assert_eq!(desk.sessions.backend.launched.get(), 1);
    };
    missing(&mut desk);
    assert!(!file.exists());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let db = rusqlite::Connection::open(&file).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE session(id TEXT PRIMARY KEY);")
        .unwrap();
    db.execute("INSERT INTO session VALUES (?)", [&id]).unwrap();
    missing(&mut desk);
    db.execute_batch("CREATE TABLE session_v2(id TEXT PRIMARY KEY);")
        .unwrap();
    db.execute("INSERT INTO session_v2 VALUES (?)", [id.to_uppercase()])
        .unwrap();
    missing(&mut desk);
    db.execute("INSERT INTO session_v2 VALUES (?)", [&id])
        .unwrap();
    desk.sessions.reopen(row.id, false, None).unwrap().unwrap();
    assert_eq!(*desk.sessions.backend.args.borrow(), ["--session", &id]);
}

fn report(desk: &mut Desk, terminal: &str, state: &str, id: &str) -> Vec<Notification> {
    desk.set(terminal, |live| live.app = Some("opencode".into()));
    desk.status(terminal, state, 0);
    desk.print(
        terminal,
        &format!("\x1b]7501;state={state}{id}:app=opencode:title=UmV2aWV3\x1b\\"),
    );
    desk.tick()
}

#[test]
fn direct_switches_only_on_keyed_activity_and_finishes_each_turn_once() {
    let mut desk = Desk::new();
    let first = desk
        .sessions
        .create(desk.workspace.id, Some(KIND), None)
        .unwrap();
    let original = first.agent.unwrap().conversation.unwrap();
    let t = &first.terminal;
    assert!(report(&mut desk, t, "idle", "").is_empty());
    report(&mut desk, t, "working", "");
    report(&mut desk, t, "idle", ":id=ses_other");
    assert_eq!(desk.rows().len(), 1);
    let alerts = report(&mut desk, t, "blocked", ":id=ses_other:kind=permission");
    assert_eq!(alerts.len(), 1);
    let second = alerts[0].session;
    assert_ne!(second, first.id);
    assert_eq!(desk.row(second).title(), "Review");
    assert_eq!(desk.row(second).status, Status::Blocked);
    for _ in 0..2 {
        report(&mut desk, t, "working", ":id=ses_other");
        desk.print(t, "\x1b]7501;clear:id=ses_other\x07");
        let alerts = report(&mut desk, t, "idle", "");
        assert_eq!(alerts.len(), 1);
        assert_eq!(
            (alerts[0].session, alerts[0].status),
            (second, Status::Done)
        );
        assert!(report(&mut desk, t, "idle", "").is_empty());
        assert_eq!(desk.row(second).status, Status::Done);
    }
    desk.print(t, "\x1b]2;OC | Other tab\x07");
    report(&mut desk, t, "idle", "");
    assert_eq!(desk.row(second).title(), "Review");
    desk.print(
        t,
        "\x1b]7501;state=working:id=ses_other:app=opencode\x07\x1b]7501;clear:id=ses_other\x07",
    );
    assert_eq!(report(&mut desk, t, "idle", "").len(), 1);
    report(&mut desk, t, "working", &format!(":id={original}"));
    assert_eq!(desk.row(first.id).status, Status::Working);
    assert_eq!(desk.rows().len(), 2);
}

#[test]
fn a_failure_followed_by_idle_finishes_once() {
    let mut desk = Desk::new();
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(KIND), None)
        .unwrap();
    let t = &row.terminal;
    for _ in 0..2 {
        report(&mut desk, t, "working", "");
        let alerts = report(&mut desk, t, "error", "");
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].status, Status::Done);
        drop(desk.sessions.view(row.id).unwrap());
        assert!(report(&mut desk, t, "error", "").is_empty());
        assert!(report(&mut desk, t, "idle", "").is_empty());
        assert_eq!(desk.row(row.id).status, Status::None);
    }
}

#[test]
fn idle_shell_launch_is_recognized_by_process_not_title_alone() {
    let mut desk = Desk::new();
    let shell = desk.start(false);
    let t = &shell.terminal;
    desk.set(t, |live| {
        live.at_root = Some(false);
        live.command = Some("other".into());
    });
    desk.print(t, "\x1b]2;OC | Not an agent\x07");
    desk.tick();
    assert!(desk.row(shell.id).session.agent.is_none());
    desk.set(t, |live| live.command = Some("opencode".into()));
    desk.print(t, "redraw");
    desk.tick();
    let row = desk.row(shell.id);
    assert_eq!(row.session.agent.as_ref().unwrap().kind, KIND);
    assert_eq!(conversation(&row), None);
}

#[test]
fn shell_reports_show_title_and_status_but_never_assume_a_selected_tab() {
    let mut desk = Desk::new();
    let shell = desk.start(false);
    let t = &shell.terminal;
    report(&mut desk, t, "working", ":id=ses_echo");
    assert!(desk.row(shell.id).session.agent.is_none());
    desk.set(t, |live| live.at_root = Some(false));
    desk.print(t, "\x1b]2;OC | Review\x07");
    report(&mut desk, t, "working", ":id=ses_other");
    let row = desk.row(shell.id);
    assert_eq!(row.title(), "Review");
    assert_eq!(row.status, Status::Working);
    let agent = row.session.agent.unwrap();
    assert_eq!(agent.kind, KIND);
    assert_eq!(agent.conversation, None);
    assert!(desk.sessions.backend.args.borrow().is_empty());

    assert_eq!(report(&mut desk, t, "idle", "").len(), 1);
    desk.print(t, "\x1b]7501;state=working:id=ses_other:app=opencode\x07");
    let alerts = report(&mut desk, t, "idle", "");
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].status, Status::Done);
    assert_eq!(conversation(&desk.row(shell.id)), None);
    assert!(desk.tick().is_empty());
}

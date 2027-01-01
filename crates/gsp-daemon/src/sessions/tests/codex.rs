use super::*;

const CODEX: gsp_core::AgentKind = gsp_core::AgentKind(2);

#[test]
fn codex_exit_counts_only_user_messages() {
    for used in [false, true] {
        let mut desk = Desk::new();
        let row = desk
            .sessions
            .create(desk.workspace.id, Some(CODEX), None)
            .unwrap();
        let cwd = desk.workspace.directory.clone();
        let path = rollout(&desk, A, &cwd);
        if !used {
            let meta = json!({"type":"session_meta", "payload":{"id":A, "cwd":cwd}});
            fs::write(path, format!("{meta}\n")).unwrap();
        }
        #[cfg(windows)]
        let _writer = writer(&desk, A);
        #[cfg(windows)]
        desk.set("t1", |t| t.foreground_pid = Some(std::process::id()));
        #[cfg(unix)]
        desk.report("t1", &Wire::new(&cwd, &["/bin/codex", "resume", A]));
        desk.tick();
        assert_eq!(conversation(&desk.row(row.id)), Some(A));
        desk.sessions.backend.stop_session(&row, true).unwrap();
        desk.tick();
        let after = desk.row(row.id);
        assert_eq!(after.live, !used);
        assert_eq!(after.session.agent.is_some(), used);
    }
}

#[test]
fn unknown_opens_the_picker_instead_of_starting_over() {
    let mut desk = Desk::new();
    let session = desk
        .sessions
        .create(desk.workspace.id, Some(CODEX), None)
        .unwrap();
    let adapter = gsp_agents::adapter(CODEX).unwrap();
    assert_eq!(adapter.stop_keys(), &[&b"\x03"[..]]);
    assert_eq!(adapter.paste_image(), Some(&b"\x16"[..]));
    let mut expected = Vec::new();
    if cfg!(windows) {
        expected.push("--no-daemon");
    }
    assert_eq!(*desk.sessions.backend.args.borrow(), expected);
    desk.sessions.backend.live.borrow_mut().clear();
    desk.tick();
    assert!(desk.row(session.id).session.agent.is_some());
    desk.sessions
        .reopen(session.id, false, None)
        .unwrap()
        .unwrap();
    expected.push("resume");
    assert_eq!(*desk.sessions.backend.args.borrow(), expected);
}

#[test]
fn typed_command_ends_its_shell_even_without_an_id() {
    let mut desk = Desk::new();
    let row = desk.start(false);
    let terminal = &row.terminal;
    desk.set(terminal, |t| {
        t.command = Some("other".into());
        t.at_root = Some(false);
    });
    desk.print(terminal, "\x1b]0;Not an agent\x07");
    desk.tick();
    assert!(desk.row(row.id).session.agent.is_none());
    desk.set(terminal, |t| t.command = Some("codex.exe".into()));
    desk.print(terminal, "redraw");
    desk.status(terminal, "working", 0);
    desk.tick();
    assert_eq!(
        desk.row(row.id).session.running_agent().unwrap().kind,
        CODEX
    );
    assert_eq!(desk.row(row.id).status, Status::Working);
    desk.print(terminal, "\x1b]2;Investigate retries\x07");
    desk.status(terminal, "blocked", 0);
    let alert = desk.tick().pop().unwrap();
    assert_eq!(
        (alert.title.as_str(), alert.status),
        ("Investigate retries", Status::Blocked)
    );
    desk.status(terminal, "done", 1);
    assert_eq!(desk.tick()[0].status, Status::Done);
    desk.set(terminal, |t| {
        t.at_root = Some(true);
        t.command = None;
    });
    desk.tick();
    let after = desk.row(row.id);
    assert!(!after.live);
    assert_eq!(
        crate::saved_output(desk.home.path(), row.id).unwrap(),
        b"final"
    );
    assert_eq!(after.title(), "Investigate retries");
    assert_eq!(conversation(&after), None);
    assert_eq!(desk.sessions.backend.launched.get(), 1);
    assert!(desk.sessions.backend.args.borrow().is_empty());
}

const A: &str = "01a2cfa8-21ff-76f0-b8a5-18b2aafaab5b";
const B: &str = "01a2cfa8-3082-78e2-8778-6bc723fa5bf4";

#[cfg(windows)]
fn writer(desk: &Desk, id: &str) -> fs::File {
    let dir = desk.home.path().join("adapter/thread-writer-locks");
    fs::create_dir_all(&dir).unwrap();
    let file = fs::File::create(dir.join(format!("{id}.lock"))).unwrap();
    file.lock().unwrap();
    file
}

#[cfg(windows)]
#[test]
fn only_one_held_writer_belongs_to_the_foreground() {
    let mut desk = Desk::new();
    let id = desk
        .sessions
        .create(desk.workspace.id, Some(CODEX), None)
        .unwrap()
        .id;
    let first = writer(&desk, A);
    drop(writer(&desk, B));
    desk.tick();
    assert_eq!(conversation(&desk.row(id)), None, "different process");
    desk.set("t1", |t| t.foreground_pid = Some(std::process::id()));
    desk.tick();
    assert_eq!(conversation(&desk.row(id)), Some(A));
    // The writer can be locked before the conversation has its first message.
    rollout(&desk, A, &desk.workspace.directory);
    desk.print("t1", "redraw");
    desk.tick();
    assert_eq!(desk.row(id).title(), "Trace the retry");
    let second = writer(&desk, B);
    desk.tick();
    let rows = desk.rows();
    assert_eq!(rows.len(), 2);
    assert!(!desk.row(id).live);
    assert_eq!(conversation(&desk.row(id)), Some(A));
    let unknown = rows.iter().find(|r| r.live).unwrap();
    assert_eq!(conversation(unknown), None);
    desk.tick();
    assert_eq!(desk.rows().len(), 2);
    drop((first, second));
    desk.sessions.backend.live.borrow_mut().clear();
    desk.sessions
        .reopen(unknown.session.id, false, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        *desk.sessions.backend.args.borrow(),
        ["--no-daemon", "resume"]
    );
    let _picked = writer(&desk, A);
    desk.set("t2", |t| t.foreground_pid = Some(std::process::id()));
    desk.tick();
    assert_eq!(desk.row(id).session.terminal, "t2");
    assert_eq!(desk.rows().len(), 1);
}

fn rollout(desk: &Desk, id: &str, cwd: &Path) -> PathBuf {
    let dir = desk.home.path().join("adapter/sessions/2026/12/31");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("rollout-2026-12-31T09-00-00-{id}.jsonl"));
    let meta = json!({"type":"session_meta", "payload":{"id":id, "cwd":cwd}});
    let prompt =
        json!({"type":"event_msg", "payload":{"type":"user_message","message":"Trace the retry"}});
    fs::write(&path, format!("{meta}\n{prompt}\n")).unwrap();
    path
}

#[test]
fn resume_uses_the_picked_conversations_directory_and_refuses_a_missing_rollout() {
    let mut desk = Desk::new();
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(CODEX), None)
        .unwrap();
    let cwd = desk.home.path().join("other project");
    fs::create_dir(&cwd).unwrap();
    #[cfg(windows)]
    let _held = {
        desk.set(&row.terminal, |t| {
            t.foreground_pid = Some(std::process::id())
        });
        let held = writer(&desk, A);
        desk.tick();
        assert_eq!(conversation(&desk.row(row.id)), Some(A));
        held
    };
    let path = rollout(&desk, A, &cwd);
    desk.print(&row.terminal, "redraw");
    #[cfg(unix)]
    desk.report(
        &row.terminal,
        &Wire::new(&cwd, &["/opt/bin/codex", "resume", A]),
    );
    desk.tick();
    assert_eq!(desk.row(row.id).title(), "Trace the retry");
    desk.sessions.backend.live.borrow_mut().clear();
    let resumed = desk.sessions.reopen(row.id, false, None).unwrap().unwrap();
    assert_eq!(resumed.workspace, cwd);
    let mut expected = vec!["resume", "--cd", cwd.to_str().unwrap(), A];
    if cfg!(windows) {
        expected.insert(0, "--no-daemon");
    }
    assert_eq!(*desk.sessions.backend.args.borrow(), expected);
    fs::remove_file(path).unwrap();
    desk.sessions.backend.live.borrow_mut().clear();
    let error = desk.sessions.reopen(row.id, false, None).unwrap_err();
    assert_eq!(
        error.to_string(),
        gsp_core::Failure::ConversationNotFound.to_string()
    );
    assert_eq!(desk.sessions.backend.launched.get(), 2);
}

#[test]
fn a_switch_needs_a_confirmed_foreground_report_on_unix_and_a_writer_on_windows() {
    let mut desk = Desk::new();
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(CODEX), None)
        .unwrap();
    let cwd = desk.workspace.directory.clone();
    rollout(&desk, A, &cwd);
    rollout(&desk, B, &cwd);
    let first = Wire::new(&cwd, &["/opt/bin/codex", "resume", A]);
    let other = Wire::new(&cwd, &["/opt/bin/codex", "resume", B, "--no-daemon"]);
    desk.print("t1", &first.text(AGENT));
    desk.tick();
    assert_eq!(conversation(&desk.row(row.id)), None);
    desk.set("t1", |t| t.foreground_pid = Some(8));
    desk.report("t1", &other);
    assert_eq!(conversation(&desk.row(row.id)), None);
    desk.set("t1", |t| t.foreground_pid = Some(AGENT));
    desk.report("t1", &first);
    #[cfg(windows)]
    assert_eq!(conversation(&desk.row(row.id)), None);
    #[cfg(unix)]
    {
        assert_eq!(conversation(&desk.row(row.id)), Some(A));
        desk.report("t1", &Wire::new(&cwd, &["/opt/bin/unrelated", "resume", B]));
        assert_eq!(desk.rows().len(), 1);
        desk.report("t1", &other);
        let rows = desk.rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(conversation(rows.iter().find(|r| r.live).unwrap()), Some(B));
        desk.report("t1", &first);
        assert!(desk.row(row.id).live);

        // A clear has no argv to distinguish it from another agent's report.
        desk.report("t1", &Wire::clear());
        desk.tick();
        desk.tick();
        let rows = desk.rows();
        assert!(!desk.row(row.id).live);
        assert_eq!(conversation(rows.iter().find(|r| r.live).unwrap()), None);
    }
}

use super::*;

const CODEX: gsp_core::AgentKind = gsp_core::AgentKind(2);

#[test]
fn codex_tracks_prompts_and_live_tools() {
    let mut desk = Desk::new();
    let other = desk.start(false);
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(CODEX), None)
        .unwrap();
    let cwd = desk.workspace.directory.clone();
    let path = rollout(&desk, A, &cwd);
    #[cfg(windows)]
    let _writer = writer(&desk, A);
    #[cfg(windows)]
    desk.set(&row.terminal, |t| {
        t.foreground_pid = Some(std::process::id())
    });
    #[cfg(unix)]
    desk.report(
        &row.terminal,
        &Wire::new(&cwd, &["/bin/codex", "resume", A]),
    );
    desk.sessions.line_submitted(other.id).unwrap();
    desk.status(&row.terminal, "working", 1);
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, other.id);
    assert_eq!(
        desk.row(row.id).activity.task.as_deref(),
        Some("Trace the retry")
    );
    let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
    let mut append = |kind: &str, payload: Value| {
        writeln!(
            file,
            "{}",
            json!({"timestamp":"2026-05-02T10:00:01.000Z","type":kind,"payload":payload})
        )
        .unwrap();
    };
    append(
        "event_msg",
        json!({"type":"user_message","message":"Continue!"}),
    );
    append(
        "event_msg",
        json!({"type":"agent_message","message":"One\nTwo\nThree"}),
    );
    append(
        "response_item",
        json!({"type":"function_call","name":"exec_command","arguments":r#"{"cmd":"cargo test"}"#,"call_id":"call_7"}),
    );
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, row.id);
    let live = desk.row(row.id).activity;
    assert_eq!(live.task.as_deref(), Some("Trace the retry"));
    assert_eq!(live.progress.as_deref(), Some("Two\nThree"));
    assert_eq!(live.action.as_deref(), Some("cargo test"));
    append(
        "response_item",
        json!({"type":"function_call_output","call_id":"call_7","output":"ok"}),
    );
    desk.tick();
    assert_eq!(desk.row(row.id).activity.action, None);
    append("event_msg", json!({"type":"task_started"}));
    append(
        "response_item",
        json!({"type":"message","role":"user","content":[{"type":"input_text","text":"go on"}]}),
    );
    desk.tick();
    desk.sessions.line_submitted(other.id).unwrap();
    append(
        "event_msg",
        json!({"type":"user_message","message":"go on"}),
    );
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, other.id, "one send, two records");
    desk.status(&row.terminal, "blocked", 1);
    desk.tick();
    assert_eq!(
        desk.row(row.id).activity.progress.as_deref(),
        Some("One\nTwo\nThree")
    );
    desk.status(&row.terminal, "idle", 1);
    desk.tick();
    assert_eq!(desk.row(row.id).activity.progress.as_deref(), Some("Three"));
    desk.check_worktrees(row.id, other.id, |name, args| {
        let item = if name == "edit" {
            json!({"type":"custom_tool_call","call_id":"c","name":"apply_patch","input":format!("*** Update File: {}",args["path"].as_str().unwrap())})
        } else {
            json!({"type":"function_call","call_id":"c","name":if name=="bash" {"exec_command"} else {name},"arguments":args.to_string()})
        };
        append("response_item",item);
    });
}

#[test]
fn codex_follows_an_edited_conversation_into_its_new_file() {
    let mut desk = Desk::new();
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(CODEX), None)
        .unwrap();
    let cwd = desk.workspace.directory.clone();
    rollout(&desk, A, &cwd);
    #[cfg(windows)]
    let _writer = writer(&desk, A);
    #[cfg(windows)]
    desk.set(&row.terminal, |t| {
        t.foreground_pid = Some(std::process::id())
    });
    #[cfg(unix)]
    desk.report(
        &row.terminal,
        &Wire::new(&cwd, &["/bin/codex", "resume", A]),
    );
    desk.status(&row.terminal, "working", 1);
    for _ in 0..2 {
        desk.tick();
        let task = desk.row(row.id).activity.task;
        assert_eq!(task.as_deref(), Some("Trace the retry"));
    }
    let now = jiff::Zoned::now();
    let dir = desk.home.path().join("adapter/sessions");
    let dir = dir.join(now.strftime("%Y/%m/%d").to_string());
    fs::create_dir_all(&dir).unwrap();
    let time = now.strftime("%Y-%m-%dT%H-%M-%S");
    let mut file = fs::File::create(dir.join(format!("rollout-{time}-{A}_{B}.jsonl"))).unwrap();
    // Codex creates the file before it writes the header.
    desk.tick();
    let base = json!({"thread_id":A,"end_ordinal_exclusive":1,"end_byte_offset":1});
    for entry in [
        json!({"type":"session_meta","payload":{"id":A,"cwd":cwd,"history_base":base}}),
        json!({"type":"event_msg","payload":{"type":"user_message","message":"Trace the hang"}}),
        json!({"type":"event_msg","payload":{"type":"agent_message","message":"Checking."}}),
    ] {
        writeln!(file, "{entry}").unwrap();
    }
    desk.tick();
    let live = desk.row(row.id).activity;
    assert_eq!(live.task.as_deref(), Some("Trace the hang"));
    assert_eq!(live.progress.as_deref(), Some("Checking."));
    assert_eq!(desk.rows().len(), 1);
}

#[test]
fn codex_reads_paginated_and_raw_rollouts_plain_or_compressed() {
    for compressed in [true, false] {
        let mut desk = Desk::new();
        let row = desk
            .sessions
            .create(desk.workspace.id, Some(CODEX), None)
            .unwrap();
        let cwd = desk.workspace.directory.clone();
        let path = rollout(&desk, A, &cwd);
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        for entry in [
            json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"u1","content":[{"type":"text","text":"Check the timeout"}]}}}),
            json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"a1","content":[{"type":"Text","text":"Reviewing."}]}}}),
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# AGENTS.md instructions for /project\n<INSTRUCTIONS>secret</INSTRUCTIONS>"},{"type":"input_text","text":"<environment_context>secret</environment_context>"}]}}),
            json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","call_id":"patch","input":"*** Begin Patch\n*** Add File: notes.txt\n+ok\n*** End Patch"}}),
        ] {
            writeln!(file, "{entry}").unwrap();
        }
        drop(file);
        if compressed {
            let bytes = fs::read(&path).unwrap();
            fs::write(
                path.with_extension("jsonl.zst"),
                zstd::encode_all(bytes.as_slice(), 1).unwrap(),
            )
            .unwrap();
            fs::remove_file(&path).unwrap();
        }
        #[cfg(windows)]
        let _writer = writer(&desk, A);
        #[cfg(windows)]
        desk.set(&row.terminal, |t| {
            t.foreground_pid = Some(std::process::id())
        });
        #[cfg(unix)]
        desk.report(
            &row.terminal,
            &Wire::new(&cwd, &["/bin/codex", "resume", A]),
        );
        desk.status(&row.terminal, "working", 1);
        desk.tick();
        let activity = desk.row(row.id).activity;
        assert_eq!(activity.task.as_deref(), Some("Check the timeout"));
        assert_eq!(activity.progress.as_deref(), Some("Reviewing."));
        assert_eq!(activity.action.as_deref(), Some("Apply_patch notes.txt"));
        if compressed {
            let result = json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"patch","output":"ok"}});
            let mut stream = fs::OpenOptions::new()
                .append(true)
                .open(path.with_extension("jsonl.zst"))
                .unwrap();
            stream
                .write_all(&zstd::encode_all(result.to_string().as_bytes(), 1).unwrap())
                .unwrap();
            desk.tick();
            assert_eq!(
                desk.row(row.id).activity.action.as_deref(),
                Some("Apply_patch notes.txt")
            );
            stream
                .write_all(&zstd::encode_all(&b"\n"[..], 1).unwrap())
                .unwrap();
            desk.tick();
            assert_eq!(desk.row(row.id).activity.action, None);
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap();
        if compressed {
            let bytes = zstd::decode_all(fs::File::open(path.with_extension("jsonl.zst")).unwrap())
                .unwrap();
            file.write_all(&bytes).unwrap();
        }
        for entry in [
            json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"patch","output":"ok"}}),
            json!({"type":"event_msg","payload":{"type":"task_started"}}),
            json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<subagent_notification>secret</subagent_notification>"},{"type":"input_text","text":"# Context from my IDE setup:\n## My request for Codex:\nTrace the hang"}]}}),
            json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"Checking."}]}}),
        ] {
            writeln!(file, "{entry}").unwrap();
        }
        desk.tick();
        let activity = desk.row(row.id).activity;
        assert_eq!(activity.task.as_deref(), Some("Trace the hang"));
        assert_eq!(activity.progress.as_deref(), Some("Checking."));
        assert_eq!(activity.action, None);
    }
}

#[test]
fn codex_bare_records_ignore_runtime_context_and_retry_partial_writes() {
    let mut desk = Desk::new();
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(CODEX), None)
        .unwrap();
    let dir = desk.home.path().join("adapter/sessions");
    fs::create_dir_all(&dir).unwrap();
    let mut file =
        fs::File::create(dir.join(format!("rollout-2025-05-07T17-24-21-{A}.jsonl"))).unwrap();
    writeln!(
        file,
        "{}",
        json!({"id":A,"timestamp":"2025-05-07T17:24:21Z"})
    )
    .unwrap();
    for text in [
        "Check the release",
        "<user_shell_command>ls</user_shell_command>",
        "<hook_prompt hook_run_id=\"1\">retry</hook_prompt>",
        "<codex_internal_context source=\"goal\">hidden</codex_internal_context>",
    ] {
        writeln!(
            file,
            "{}",
            json!({"type":"message","role":"user","content":[{"type":"input_text","text":text}]})
        )
        .unwrap();
    }
    writeln!(file,"{}",json!({"type":"message","role":"assistant","content":[{"type":"output_text","text":"Building."}]})).unwrap();
    write!(file,"{}",json!({"type":"function_call","call_id":"c1","name":"shell","arguments":r#"{"command":["cargo","build"]}"#})).unwrap();
    #[cfg(windows)]
    let _writer = writer(&desk, A);
    #[cfg(windows)]
    desk.set(&row.terminal, |t| {
        t.foreground_pid = Some(std::process::id())
    });
    #[cfg(unix)]
    desk.report(
        &row.terminal,
        &Wire::new(&desk.workspace.directory, &["/bin/codex", "resume", A]),
    );
    desk.status(&row.terminal, "working", 1);
    desk.tick();
    let activity = desk.row(row.id).activity;
    assert_eq!(activity.task.as_deref(), Some("Check the release"));
    assert_eq!(activity.progress.as_deref(), Some("Building."));
    assert_eq!(activity.action, None);
    writeln!(file).unwrap();
    desk.tick();
    assert_eq!(
        desk.row(row.id).activity.action.as_deref(),
        Some("cargo build")
    );
}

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
        desk.check_exit(&row, used);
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
    assert_eq!(desk.row(row.id).session.agent.as_ref().unwrap().kind, CODEX);
    assert_eq!(desk.row(row.id).status, Status::Working);
    name(&desk, B, "Investigate retries");
    desk.print(
        terminal,
        "\x1b]2;[ . ] Action Required | Investigate retries | work\x07",
    );
    desk.status(terminal, "blocked", 0);
    let alert = desk.tick().pop().unwrap();
    assert_eq!(
        (alert.title.as_str(), alert.status),
        ("Investigate retries", Status::Blocked)
    );
    // A new conversation has no name yet.
    desk.print(terminal, "\x1b]2;⠋ work\x07");
    desk.tick();
    assert_eq!(desk.row(row.id).title(), "New session");
    desk.print(terminal, "\x1b]2;Investigate retries | work\x07");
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

#[test]
fn codex_keeps_its_name_while_the_window_title_changes() {
    let mut desk = Desk::new();
    let row = desk
        .sessions
        .create(desk.workspace.id, Some(CODEX), None)
        .unwrap();
    let cwd = desk.workspace.directory.clone();
    rollout(&desk, A, &cwd);
    #[cfg(windows)]
    let _writer = writer(&desk, A);
    #[cfg(windows)]
    desk.set("t1", |t| t.foreground_pid = Some(std::process::id()));
    #[cfg(unix)]
    desk.report("t1", &Wire::new(&cwd, &["/bin/codex", "resume", A]));
    desk.print("t1", "\x1b]0;work\x07");
    desk.tick();
    assert_eq!(desk.row(row.id).title(), "Trace the retry");

    // Another thread can have the name of this project.
    name(&desk, B, "work");
    name(&desk, A, "Fix login | timeout");
    desk.status("t1", "working", 1);
    desk.tick();
    assert_eq!(desk.row(row.id).title(), "Fix login | timeout");
    let saved = || fs::read(desk.home.path().join("sessions")).unwrap();
    let before = saved();
    for activity in ["⠋ ", "⠙ ", "● ⠹ ", "● ", ""] {
        desk.print(
            "t1",
            &format!("\x1b]0;{activity}Fix login | timeout | work\x07"),
        );
        desk.sessions.observe(desk.now, None);
        assert!(saved() == before, "{activity}");
    }
    desk.print(
        "t1",
        "\x1b]0;[ ! ] Action Required | Fix login | timeout | work\x07",
    );
    desk.status("t1", "blocked", 1);
    let alert = desk.tick().pop().unwrap();
    assert_eq!(
        (alert.title.as_str(), alert.status),
        ("Fix login | timeout", Status::Blocked)
    );

    let rename = gsp_core::Organize::Rename(row.id, "Mine".into());
    desk.sessions.organize(rename).unwrap();
    name(&desk, A, "Audit");
    desk.status("t1", "done", 2);
    assert_eq!(desk.tick()[0].title, "Mine");
    assert_eq!(desk.row(row.id).title(), "Mine");
}

/// Names a thread the way Codex does.
fn name(desk: &Desk, id: &str, name: &str) {
    let dir = desk.home.path().join("adapter");
    fs::create_dir_all(&dir).unwrap();
    let mut index = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("session_index.jsonl"))
        .unwrap();
    writeln!(index, "{}", json!({"id":id,"thread_name":name})).unwrap();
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

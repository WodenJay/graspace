mod codex;
mod opencode;

use super::*;
use crate::backend::{Feed, Live};
use gsp_agents::Conversations;
use gsp_core::{Organize, Status};
use gsp_herdr_client::{Accepted, LiveTerminal};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    fs,
    io::Write,
    rc::Rc,
};

const AGENT: u32 = 30;
const CLAUDE: gsp_core::AgentKind = gsp_core::AgentKind(1);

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

type Printed = Rc<RefCell<VecDeque<io::Result<Vec<u8>>>>>;

#[derive(Default)]
struct Fake {
    screens: PathBuf,
    reject: bool,
    listing: RefCell<Value>,
    queries: Cell<u32>,
    launched: Cell<u32>,
    args: RefCell<Vec<String>>,
    live: RefCell<Live>,
    printed: RefCell<HashMap<String, Printed>>,
    // By terminal, like herdr-core's file.
    registry: RefCell<serde_json::Map<String, Value>>,
}

impl Terminals for Fake {
    fn query(
        &self,
        adapter: &dyn gsp_agents::Adapter,
    ) -> io::Result<std::sync::mpsc::Receiver<Vec<u8>>> {
        assert_eq!(adapter.query().unwrap(), ["agents", "--json"]);
        self.queries.set(self.queries.get() + 1);
        let (send, recv) = std::sync::mpsc::channel();
        send.send(self.listing.borrow().to_string().into_bytes())
            .unwrap();
        Ok(recv)
    }
    fn live(&self) -> io::Result<Live> {
        Ok(self.live.borrow().clone())
    }

    fn launch(&self, session: &Session, _: Option<&Path>, args: &[&str]) -> io::Result<String> {
        self.args
            .replace(args.iter().map(|s| s.to_string()).collect());
        if self.reject {
            return Err(io::Error::other("launch rejected"));
        }
        self.launched.set(self.launched.get() + 1);
        let terminal = format!("t{}", self.launched.get());
        let state = LiveTerminal {
            size: (80, 24),
            command: None,
            app: None,
            at_root: Some(session.agent.is_none()),
            foreground_pid: Some(AGENT),
            status: None,
            since_ms: Some(1),
            kind: None,
            message: None,
            turn: 0,
        };
        self.live.borrow_mut().insert(terminal.clone(), state);
        Ok(terminal)
    }

    fn follow(&self, terminal: &str) -> io::Result<Feed> {
        if !self.live.borrow().contains_key(terminal) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let printed = Printed::default();
        let feed = printed.clone();
        self.printed.borrow_mut().insert(terminal.into(), printed);
        Ok(Box::new(move || feed.borrow_mut().pop_front().transpose()))
    }

    fn accepted(&self) -> Accepted {
        serde_json::from_value(json!({"terminals":*self.registry.borrow()})).unwrap()
    }

    fn runs_under(&self, pid: u32, ancestor: u32) -> bool {
        pid == ancestor
    }

    fn stop_session(&self, row: &Session, _: bool) -> io::Result<bool> {
        self.live.borrow_mut().remove(&row.terminal);
        fs::write(
            self.screens.join(format!("{}.snap", row.terminal)),
            b"final",
        )?;
        Ok(true)
    }

    fn stop(&mut self, _: &[Session]) -> io::Result<()> {
        self.live.borrow_mut().clear();
        Ok(())
    }
}

fn open(home: &Path, backend: Fake) -> io::Result<Sessions<Fake>> {
    Ok(Sessions {
        records: Store::load(home)?,
        output: Output::new(home, Some(backend.screens.clone())),
        backend,
        observers: Observers::new(Conversations::in_agent_directory(home.join("adapter"))),
        retry: Retry::default(),
    })
}

fn fixture(home: &Path) -> io::Result<Sessions<Fake>> {
    let screens = home.join("screens");
    fs::create_dir(&screens)?;
    let backend = Fake {
        screens,
        ..Default::default()
    };
    let mut sessions = open(home, backend)?;
    sessions.records.change(|r| {
        r.launched(Session {
            id: 1,
            workspace_id: gsp_core::PLAYGROUND,
            workspace: home.to_owned(),
            terminal: "first".into(),
            agent: None,
        })
    })?;
    Ok(sessions)
}

#[test]
fn a_late_snapshot_survives_a_failed_reopen_and_retry() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let root = home.path();
    let mut sessions = fixture(root)?;
    assert!(!sessions.sidebar()?.rows[0].live);
    fs::write(root.join("screens/first.snap"), b"last line")?;
    sessions.backend.reject = true;
    assert!(sessions.reopen(1, true, None).is_err());
    assert_eq!(crate::saved_output(root, 1)?, b"last line");
    assert!(crate::previous_shells(root, 1).next().is_none());

    sessions.backend.reject = false;
    sessions.reopen(1, true, None)?.unwrap();
    assert_eq!(
        crate::previous_shells(root, 1).next().unwrap()?,
        b"last line"
    );
    Ok(())
}

#[test]
fn undo_retains_saved_output_until_the_deadline() -> io::Result<()> {
    use std::time::{Duration, Instant};
    let home = tempfile::tempdir()?;
    let root = home.path();
    let mut sessions = fixture(root)?;
    fs::write(root.join("screens/first.snap"), b"kept")?;
    sessions.sidebar()?;
    let mut records = sessions.records;
    let now = Instant::now();
    records.change(|r| r.remove(ListTarget::Session(1), Some(now)))?;
    records.expire_undo(now + Duration::from_secs(5))?;
    assert_eq!(crate::saved_output(root, 1)?, b"kept");
    records.expire_undo(now + Duration::from_secs(6))?;
    assert!(records.try_change(|r| r.undo_remove(1)).is_err());
    assert!(crate::saved_output(root, 1).is_err());
    Ok(())
}

#[test]
fn archive_keeps_the_snapshot_published_by_stop() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let mut sessions = fixture(home.path())?;
    assert!(sessions.archive(ListTarget::Session(1), true)?);
    assert!(sessions.sidebar()?.archived[0].session.is_dormant());
    assert_eq!(crate::saved_output(home.path(), 1)?, b"final");
    Ok(())
}

/// Drives sessions the way the daemon loop does, half a second at a time.
struct Desk {
    home: tempfile::TempDir,
    sessions: Sessions<Fake>,
    workspace: gsp_core::Workspace,
    now: Instant,
    offset: u64,
}

impl Desk {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let work = home.path().join("work");
        fs::create_dir(&work).unwrap();
        fs::create_dir(home.path().join("screens")).unwrap();
        let backend = Fake {
            screens: home.path().join("screens"),
            ..Default::default()
        };
        let mut sessions = open(home.path(), backend).unwrap();
        let workspace = sessions.add_workspace(work).unwrap();
        Self {
            home,
            sessions,
            workspace,
            now: Instant::now(),
            offset: 0,
        }
    }

    fn start(&mut self, agent: bool) -> Session {
        self.sessions
            .create(
                self.workspace.id,
                agent.then(|| gsp_agents::DEFAULT.kind()),
                None,
            )
            .unwrap()
    }

    fn tick(&mut self) -> Vec<Notification> {
        self.now += Duration::from_millis(500);
        self.sessions.observe(self.now)
    }

    fn set(&self, terminal: &str, edit: impl FnOnce(&mut LiveTerminal)) {
        edit(
            self.sessions
                .backend
                .live
                .borrow_mut()
                .get_mut(terminal)
                .unwrap(),
        );
    }

    fn status(&self, terminal: &str, status: &str, turn: u64) {
        self.set(terminal, |t| {
            t.status = Some(status.into());
            t.turn = turn;
        });
    }

    fn print(&self, terminal: &str, text: &str) {
        let printed = &self.sessions.backend.printed.borrow()[terminal];
        printed.borrow_mut().push_back(Ok(text.into()));
    }

    /// herdr-core confirms the report printed last.
    fn accept(&mut self, terminal: &str, report: &Wire) {
        self.offset += 1;
        let record = (!report.args.is_empty())
            .then(|| json!({"owner":{"pid":AGENT},"argv":report.args,"reported_cwd":report.cwd}));
        let word = json!({"time":report.time,"offset":self.offset,"record":record});
        self.sessions.backend.registry.borrow_mut().insert(
            terminal[1..].into(),
            json!({"address":terminal,"state":"live","resume":{"words":{"30":word}}}),
        );
    }

    fn report(&mut self, terminal: &str, report: &Wire) {
        self.print(terminal, &report.text(AGENT));
        self.accept(terminal, report);
        self.tick();
    }

    fn resume(&self, id: &str) -> Wire {
        Wire::new(&self.workspace.directory, &["pi", "--session", id])
    }

    fn save(&self, cwd: &Path, id: &str, prompt: &str) -> PathBuf {
        save(&folder(self.home.path(), cwd), cwd, id, prompt)
    }

    fn rows(&mut self) -> Vec<SessionRow> {
        self.sessions.sidebar().unwrap().rows
    }

    fn row(&mut self, id: u64) -> SessionRow {
        self.rows()
            .into_iter()
            .find(|row| row.session.id == id)
            .unwrap()
    }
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
    let row = desk.row(session.id).session;
    assert!(row.running_agent().is_none());
    assert_eq!(row.agent.unwrap().conversation.as_deref(), Some(a));
    assert_eq!(desk.sessions.backend.launched.get(), 1);
}

fn folder(home: &Path, cwd: &Path) -> PathBuf {
    let cwd = cwd.to_str().unwrap().trim_start_matches(['/', '\\']);
    let name = cwd.replace(['/', '\\', ':'], "-");
    home.join("adapter/sessions").join(format!("--{name}--"))
}

fn save(folder: &Path, cwd: &Path, id: &str, prompt: &str) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let path = folder.join(format!("2026-12-30_{id}.jsonl"));
    let header = json!({"type":"session","id":id,"cwd":cwd,"timestamp":"2026-12-30T09:00:00Z"});
    fs::write(&path, format!("{header}\n")).unwrap();
    say(&path, json!({"role":"user","content":prompt}));
    path
}

fn say(path: &Path, message: Value) {
    let mut log = fs::OpenOptions::new().append(true).open(path).unwrap();
    writeln!(log, "{}", json!({"type":"message","message":message})).unwrap();
}

/// What pi prints about its conversation. No arguments means it has none.
struct Wire {
    args: Vec<String>,
    cwd: PathBuf,
    time: u64,
}

impl Wire {
    fn new(cwd: &Path, args: &[&str]) -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        Self {
            args: args.iter().map(|arg| arg.to_string()).collect(),
            cwd: cwd.to_owned(),
            time: now.unwrap().as_secs(),
        }
    }

    fn clear() -> Self {
        Self::new(Path::new(""), &[])
    }

    fn text(&self, pid: u32) -> String {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let body = if self.args.is_empty() {
            "clear=1".into()
        } else {
            let args: Vec<_> = self.args.iter().map(|a| STANDARD.encode(a)).collect();
            let cwd = STANDARD.encode(self.cwd.to_str().unwrap());
            format!("argv={}:cwd={cwd}", args.join(","))
        };
        let (time, mac) = (self.time, "af".repeat(32));
        format!("\x1b]7577;pid={pid}:time={time}:{body}:mac={mac}\x1b\\")
    }
}

fn conversation(row: &SessionRow) -> Option<&str> {
    row.session.agent.as_ref()?.conversation.as_deref()
}

#[test]
fn a_running_agent_supplies_its_stop_and_image_keys() {
    let session = Desk::new().start(true);
    let adapter = gsp_agents::adapter(session.running_agent().unwrap().kind).unwrap();
    assert_eq!(adapter.stop_keys(), &[&b"\x03"[..], &b"\x03"[..]]);
    assert_eq!(adapter.paste_image(), Some(&b"\x16"[..]));
}

#[test]
fn an_unknown_kind_never_launches_the_default_agent() {
    let mut desk = Desk::new();
    assert!(
        desk.sessions
            .create(desk.workspace.id, Some(gsp_core::AgentKind(255)), None)
            .is_err()
    );
    assert!(desk.rows().is_empty());
}

#[test]
fn a_report_counts_only_once_herdr_core_and_the_foreground_confirm_it() {
    let mut desk = Desk::new();
    let id = desk.start(true).id;
    for name in ["abc", "def"] {
        let work = desk.workspace.directory.clone();
        desk.save(&work, name, name);
    }
    let (abc, def) = (desk.resume("abc"), desk.resume("def"));

    // Any program can print a well-formed report about a real conversation.
    desk.print("t1", &abc.text(AGENT));
    desk.tick();
    assert_eq!(conversation(&desk.row(id)), None);
    // herdr-core can write its registry after the output arrives.
    desk.accept("t1", &abc);
    desk.tick();
    assert_eq!(conversation(&desk.row(id)), Some("abc"));
    assert_eq!(desk.row(id).title(), "abc");

    // Neither a replay nor an unconfirmed report changes that.
    for forged in [&abc, &def, &Wire::clear()] {
        desk.print("t1", &forged.text(AGENT));
        for _ in 0..4 {
            desk.tick();
        }
    }
    // A confirmed report from a background process doesn't either.
    desk.set("t1", |t| t.foreground_pid = Some(8));
    desk.report("t1", &def);
    desk.tick();
    assert_eq!(desk.rows().len(), 1);
    assert_eq!(conversation(&desk.row(id)), Some("abc"));
}

#[test]
fn a_session_is_followed_again_after_its_viewer_breaks() {
    let mut desk = Desk::new();
    let id = desk.start(true).id;
    desk.status("t1", "working", 0);
    desk.tick();
    desk.sessions.backend.printed.borrow()["t1"]
        .borrow_mut()
        .push_back(Err(io::ErrorKind::BrokenPipe.into()));
    desk.tick();
    desk.tick();
    assert_eq!(desk.row(id).status, Status::Working);
    assert!(desk.sessions.view(id).is_ok());
    desk.print("t1", "\x1b]0;π - Review - work\x07");
    desk.tick();
    assert_eq!(desk.row(id).title(), "Review");
    desk.status("t1", "done", 1);
    assert_eq!(desk.tick()[0].status, Status::Done);
}

#[test]
fn a_finished_turn_stays_read_in_the_next_daemon() {
    let mut desk = Desk::new();
    let id = desk.start(true).id;
    desk.status("t1", "done", 1);
    assert_eq!(desk.tick()[0].session, id);
    assert_eq!(desk.row(id).status, Status::Done);
    drop(desk.sessions.view(id).unwrap());
    let read = desk.row(id);
    assert_eq!(read.status, Status::None);
    assert_eq!(
        read.session.running_agent().unwrap().kind,
        gsp_agents::DEFAULT.kind()
    );
    assert!(read.activity.since_ms > Some(1), "idle since it was read");

    let backend = std::mem::take(&mut desk.sessions.backend);
    desk.sessions = open(desk.home.path(), backend).unwrap();
    desk.sessions.resume().unwrap();
    assert!(desk.tick().is_empty());
    assert_eq!(desk.row(id), read);
    desk.status("t1", "done", 2);
    assert_eq!(desk.tick().len(), 1);
}

#[test]
fn sent_messages_order_sessions_and_replies_describe_them() {
    let mut desk = Desk::new();
    let work = desk.workspace.directory.clone();
    let log = desk.save(&work, "abc", "Earlier");
    let (other, agent) = (desk.start(false).id, desk.start(true).id);
    let abc = desk.resume("abc");
    desk.report("t2", &abc);
    desk.sessions.line_submitted(other).unwrap();
    desk.sessions.line_submitted(agent).unwrap();
    assert_eq!(desk.rows()[0].session.id, other, "Enter is not a message");

    desk.status("t2", "working", 0);
    desk.set("t2", |t| t.message = Some("Checking files".into()));
    say(&log, json!({"role":"assistant","content":[]}));
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, other);
    assert_eq!(
        desk.row(agent).activity.detail.as_deref(),
        Some("Checking files")
    );

    // pi can still be writing the line.
    let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
    write!(file, r#"{{"type":"message","message":{{"role":"user","#).unwrap();
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, other);
    writeln!(file, r#""content":"sent"}}}}"#).unwrap();
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, agent);

    let call = json!({"type":"toolCall","id":"1","name":"read","arguments":{"path":"plan.md"}});
    say(&log, json!({"role":"assistant","content":[call]}));
    desk.tick();
    assert_eq!(
        desk.row(agent).activity.detail.as_deref(),
        Some("read plan.md")
    );
    say(&log, json!({"role":"toolResult","toolCallId":"1"}));
    desk.tick();
    assert_eq!(
        desk.row(agent).activity.detail.as_deref(),
        Some("Checking files"),
        "the tool has finished"
    );
    let groups = desk.sessions.sidebar().unwrap();
    let groups = groups.overview(desk.workspace.id);
    let groups: Vec<_> = groups
        .iter()
        .map(|(s, rows)| (*s, rows[0].session.id))
        .collect();
    assert_eq!(groups, [(Status::Working, agent), (Status::None, other)]);

    let thought = json!({"type":"thinking","thinking":"private"});
    let text = "First\nSecond\n**Third**\n```rust\nsecret\n```\n[Fourth](url)\nShip `it`?";
    let text = json!({"type":"text","text":text});
    say(&log, json!({"role":"assistant","content":[thought,text]}));
    desk.status("t2", "blocked", 0);
    desk.tick();
    assert_eq!(
        desk.row(agent).activity.detail.as_deref(),
        Some("Third\nFourth\nShip it?")
    );
}

#[test]
fn a_conversation_in_another_folder_keeps_the_workspace() {
    let mut desk = Desk::new();
    let first = desk.start(false);
    desk.set("t1", |t| t.at_root = Some(false));
    let other = desk.home.path().join("other");
    fs::create_dir_all(other.join(".pi")).unwrap();
    fs::write(
        other.join(".pi/settings.json"),
        r#"{"sessionDir":"custom"}"#,
    )
    .unwrap();
    let custom = other.join("custom");
    let agent = desk.home.path().join("adapter");
    save(&custom, &other, "xyz", "Check other");
    let args = [
        "pi",
        "--agent-dir",
        agent.to_str().unwrap(),
        "--session-dir",
        custom.to_str().unwrap(),
        "--session",
        "xyz",
    ];
    desk.report("t1", &Wire::new(&other, &args));
    let row = desk.row(first.id);
    assert_eq!(row.title(), "Check other");
    assert_eq!(row.session.workspace, other);
    assert_eq!(row.session.workspace_id, first.workspace_id);
    assert!(!row.session.agent.unwrap().restricted);

    let work = desk.workspace.directory.clone();
    desk.save(&work, "abc", "Limited");
    let limited = Wire::new(&work, &["pi", "--session", "abc", "--no-tools"]);
    desk.report("t1", &limited);
    let row = desk.rows().remove(0);
    assert_eq!(row.title(), "Limited");
    assert_eq!(row.session.workspace, work);
    // Reopening drops --no-tools, so it must ask first.
    desk.sessions.backend.live.borrow_mut().clear();
    let id = row.session.id;
    assert!(desk.sessions.reopen(id, false, None).unwrap().is_none());
    assert!(desk.sessions.reopen(id, true, None).unwrap().is_some());
}

#[test]
fn reopening_checks_the_reported_conversation_before_launch() {
    let mut desk = Desk::new();
    let log = desk.save(&desk.workspace.directory, "abc", "Original");
    let first = desk.start(false);
    desk.set("t1", |t| t.at_root = Some(false));
    desk.report("t1", &desk.resume("abc"));
    let agent = desk.row(first.id).session.agent.unwrap();
    assert_eq!(agent.kind, gsp_agents::DEFAULT.kind());
    desk.sessions.backend.live.borrow_mut().clear();
    fs::remove_file(log).unwrap();
    assert!(desk.sessions.reopen(first.id, true, None).is_err());
    desk.save(&desk.workspace.directory, "abc", "Original");
    desk.sessions.reopen(first.id, true, None).unwrap().unwrap();
    assert_eq!(*desk.sessions.backend.args.borrow(), ["--session", "abc"]);
}

#[test]
fn a_new_conversation_leaves_the_old_one_ended() {
    let mut desk = Desk::new();
    let work = desk.workspace.directory.clone();
    desk.save(&work, "abc", "Earlier");
    let old = desk.start(true).id;
    let abc = desk.resume("abc");
    desk.report("t1", &abc);
    let rename = Organize::Rename(old, "Mine".into());
    desk.sessions.organize(rename).unwrap();
    desk.report("t1", &Wire::clear());
    desk.tick();
    desk.tick();
    let rows = desk.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].title().as_ref(), rows[0].live),
        ("New session", true)
    );
    assert_eq!((rows[1].title().as_ref(), rows[1].live), ("Mine", false));

    // Going back to it restores the row, archived or not.
    desk.sessions
        .archive(ListTarget::Session(old), true)
        .unwrap();
    desk.report("t1", &abc);
    let rows = desk.rows();
    assert_eq!(rows.len(), 1, "an unnamed conversation leaves no row");
    assert_eq!((rows[0].session.id, rows[0].live), (old, true));
}

#[test]
fn a_failed_save_delays_updates_without_losing_them() -> io::Result<()> {
    let mut desk = Desk::new();
    let id = desk.start(true).id;
    let file = desk.home.path().join("sessions");
    let saved = desk.home.path().join("saved");
    fs::rename(&file, &saved)?;
    fs::create_dir(&file)?;
    desk.print("t1", "\x1b]0;π - Review - work\x07");
    desk.status("t1", "done", 1);
    assert!(desk.tick().is_empty());
    assert!(!desk.sessions.sidebar()?.updates_delayed);
    let soon = desk.now + Duration::from_millis(20);
    assert!(desk.sessions.observe(soon).is_empty());
    assert!(!desk.sessions.sidebar()?.updates_delayed, "retried at once");
    desk.tick();
    assert!(desk.sessions.sidebar()?.updates_delayed);
    assert_eq!(desk.row(id).title(), "Review");

    fs::remove_dir(&file)?;
    assert_eq!(desk.tick()[0].title, "Review");
    assert!(!desk.sessions.sidebar()?.updates_delayed);
    let records = Store::load(desk.home.path())?;
    let agent = records.get(id)?.agent.as_ref().unwrap();
    assert_eq!(agent.title.as_deref(), Some("Review"));
    Ok(())
}

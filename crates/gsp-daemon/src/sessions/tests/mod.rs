mod claude;
mod codex;
mod opencode;

use super::*;
use crate::backend::{Feed, Live};
use gsp_agents::Conversations;
use gsp_core::{Notification, Organize, Status};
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

type Printed = Rc<RefCell<VecDeque<io::Result<Vec<u8>>>>>;

#[derive(Default)]
struct Fake {
    screens: PathBuf,
    reject: bool,
    stuck: bool,
    alive: Option<u32>,
    /// What ConPTY does not tell about the shell.
    children: RefCell<Vec<(u32, String)>>,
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

    fn argv(&self, _: u32) -> Vec<String> {
        self.args.borrow().clone()
    }

    fn alive(&self, pid: u32) -> bool {
        self.alive == Some(pid)
    }

    fn children(&self, _: u32) -> Vec<(u32, String)> {
        self.children.borrow().clone()
    }

    fn runs_under(&self, pid: u32, ancestor: u32) -> bool {
        pid == ancestor
    }

    fn stop_session(&self, row: &Session, _: &LiveTerminal, _: Foreground) -> io::Result<()> {
        if self.stuck {
            return Err(io::Error::other("stop failed"));
        }
        self.live.borrow_mut().remove(&row.terminal);
        fs::write(
            self.screens.join(format!("{}.snap", row.terminal)),
            b"final",
        )
    }

    fn stop(&mut self, _: &[Session]) -> io::Result<()> {
        self.live.borrow_mut().clear();
        Ok(())
    }
}

fn open(home: &Path, backend: Fake) -> io::Result<Sessions<Fake>> {
    Ok(Sessions {
        records: Store::load(home)?,
        endings: Endings::new(Output::new(home, Some(backend.screens.clone()))),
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
fn an_unreadable_pi_report_does_not_discard_the_session() {
    let mut desk = Desk::new();
    let row = desk.start(true);
    desk.report("t1", &desk.resume("missing"));
    desk.sessions.stop_terminal(&row, true).unwrap();
    desk.tick();
    let after = desk.row(row.id);
    assert!(!after.live && after.session.agent.is_some());
    assert_eq!(conversation(&after), None);
}

#[test]
fn one_off_commands_never_take_over_a_shell() {
    for args in [
        &["claude", "--version"][..],
        &["claude", "-p", "hello"],
        &["codex", "exec"],
        &["codex", "--model", "MODEL", "exec", "hello"],
        &["claude", "--model=opus", "mcp", "list"],
        &["opencode", "--log-level", "INFO", "run"],
        &["pi", "--provider", "example", "list"],
        &["opencode", "run"],
        &["node", "/lib/pi-coding-agent/dist/cli.js", "--print"],
    ] {
        let mut desk = Desk::new();
        let shell = desk.start(false);
        desk.sessions
            .backend
            .args
            .replace(args.iter().map(|s| s.to_string()).collect());
        desk.set("t1", |t| {
            t.at_root = Some(false);
            t.command = Some(args[0].into());
        });
        desk.print("t1", "redraw");
        desk.tick();
        assert!(desk.row(shell.id).session.agent.is_none(), "{args:?}");
        desk.set("t1", |t| t.at_root = Some(true));
        desk.tick();
        assert!(desk.row(shell.id).live);
    }
}

#[test]
fn a_program_hidden_behind_the_shell_is_still_running() {
    let mut desk = Desk::new();
    let shell = desk.start(false);
    let target = ListTarget::Session(shell.id);
    for names in [&["cargo.exe"][..], &["cargo.exe", "pi.exe"]] {
        let children = names.iter().map(|name| (40, name.to_string())).collect();
        desk.sessions.backend.children.replace(children);
        desk.report("t1", &desk.resume("missing"));
        assert!(desk.row(shell.id).session.agent.is_none());
        assert_eq!(desk.sessions.running().unwrap(), 1);
        assert!(!desk.sessions.archive(target, false).unwrap());
    }

    desk.sessions.backend.children.take();
    assert_eq!(desk.sessions.running().unwrap(), 0);
    assert!(desk.sessions.archive(target, false).unwrap());
}

#[cfg(windows)]
#[test]
fn an_agent_hidden_behind_the_shell_can_clear_its_conversation() {
    let mut desk = Desk::new();
    let shell = desk.start(false);
    desk.save(&desk.workspace.directory, "abc", "Earlier");
    let running = vec![(AGENT, "pi.exe".into())];
    desk.sessions.backend.children.replace(running);
    desk.sessions.backend.alive = Some(AGENT);
    desk.report("t1", &desk.resume("abc"));
    assert_eq!(conversation(&desk.row(shell.id)), Some("abc"));
    desk.report("t1", &Wire::clear());
    desk.print("t1", "\x1b]0;π - work\x07");
    desk.tick();
    let rows = desk.rows();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].live && conversation(&rows[0]).is_none());
    assert_eq!(conversation(&rows[1]), Some("abc"));
}

#[test]
fn typed_pi_keeps_resume_when_its_first_report_is_unreadable() {
    let mut desk = Desk::new();
    let row = desk.start(false);
    desk.enter_pi();
    desk.report("t1", &desk.resume("missing"));
    desk.set("t1", |t| t.at_root = Some(true));
    desk.tick();
    let after = desk.row(row.id);
    assert!(!after.live && after.session.agent.is_some());
    assert_eq!(conversation(&after), None);
}

#[test]
fn a_shell_that_cannot_stop_holds_up_nothing_else() {
    let mut desk = Desk::new();
    let shell = desk.start(false).id;
    desk.enter_pi();
    desk.report("t1", &desk.resume("missing"));
    let agent = desk.start(true).id;
    let unused = desk.start(true).id;
    desk.sessions.backend.stuck = true;
    desk.sessions.backend.live.borrow_mut().remove("t3");
    desk.set("t1", |t| t.at_root = Some(true));
    desk.status("t2", "done", 1);
    let heard: Vec<_> = desk.tick().iter().map(|n| n.session).collect();
    assert_eq!(heard, [agent]);
    assert!(desk.tick().is_empty());
    desk.tick();
    desk.tick();
    assert!(desk.row(unused).live, "continues as a shell");

    desk.enter_pi();
    desk.sessions.backend.stuck = false;
    desk.tick();
    assert!(desk.row(shell).live, "in use again");
    desk.set("t1", |t| t.at_root = Some(true));
    desk.tick();
    assert!(!desk.row(shell).live);
}

#[test]
fn a_shell_that_exits_with_an_unused_agent_stays_ended() {
    let mut desk = Desk::new();
    let row = desk.start(false);
    desk.enter_pi();
    desk.tick();
    assert!(desk.row(row.id).session.agent.is_some());
    desk.sessions.stop_terminal(&row, true).unwrap();
    desk.tick();
    let after = desk.row(row.id);
    assert!(!after.live && after.session.agent.is_none());
}

#[test]
fn a_view_stays_active_when_an_unused_agent_returns_to_the_shell() {
    let mut desk = Desk::new();
    let row = desk.start(false);
    let _view = desk.sessions.view(row.id).unwrap();
    desk.enter_pi();
    desk.tick();
    desk.set("t1", |t| t.at_root = Some(true));
    desk.tick();
    desk.enter_pi();
    desk.status("t1", "done", 1);
    assert!(desk.tick().is_empty());
    assert_eq!(desk.row(row.id).status, Status::None);
}

#[test]
fn typed_pi_survives_suspension_then_reuses_the_shell() {
    let mut desk = Desk::new();
    let row = desk.start(false);
    for _ in 0..2 {
        desk.enter_pi();
        desk.tick();
        assert_eq!(
            desk.row(row.id).session.agent.unwrap().kind,
            gsp_agents::DEFAULT.kind()
        );
        desk.sessions.backend.alive = Some(AGENT);
        desk.set("t1", |t| {
            t.command = None;
            t.at_root = Some(true)
        });
        desk.tick();
        assert!(desk.row(row.id).session.agent.is_some());
        desk.sessions.backend.alive = None;
        desk.tick();
        let after = desk.row(row.id);
        assert!(after.live && after.session.agent.is_none());
        assert_eq!(after.session.terminal, row.terminal);
        assert_eq!(desk.rows().len(), 1);
    }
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
fn archive_keeps_the_snapshot_published_by_stop() {
    let mut desk = Desk::new();
    let id = desk.start(false).id;
    assert!(
        desk.sessions
            .archive(ListTarget::Session(id), true)
            .unwrap()
    );
    let archived = desk.sessions.sidebar().unwrap().archived;
    assert!(archived[0].session.is_dormant());
    assert_eq!(crate::saved_output(desk.home.path(), id).unwrap(), b"final");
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

    fn check_worktrees(&mut self, agent: u64, terminal: u64, mut call: impl FnMut(&str, Value)) {
        let trees = ["", "nested tree", "../peer"].map(|name| gsp_core::Worktree {
            path: if name == "../peer" {
                self.home.path().join("peer")
            } else {
                self.workspace.directory.join(name)
            },
            name: name.into(),
            head: "abc".into(),
            changes: None,
            sessions: vec![],
        });
        let absolute = self.workspace.directory.join("new.md");
        let mut check = |index: usize| {
            self.tick();
            let mut reply = trees.clone();
            self.sessions.place_sessions(self.workspace.id, &mut reply);
            assert!(reply[0].sessions.contains(&terminal));
            for (i, tree) in reply.iter_mut().enumerate() {
                assert_eq!(tree.sessions.contains(&agent), i == index, "{}", tree.name);
                tree.sessions.clear();
            }
            assert_eq!(reply, trees, "attribution must not change Git data");
        };
        check(0);
        call("edit", json!({"path":"nested tree/dir/../file.rs"}));
        check(1);
        call("read", json!({"path":"README.md"}));
        check(1);
        call("unknown", json!({}));
        check(1);
        call("edit", json!({"path":"../peer-other/outside"}));
        check(1);
        call("bash", json!({"command":"cargo test","workdir":"../peer"}));
        check(2);
        call(
            "bash",
            json!({"command":"cd \"nested tree\" && cargo test"}),
        );
        check(1);
        call("bash", json!({"command":"git -C ../peer status"}));
        check(2);
        call("edit", json!({"path":absolute}));
        check(0);
    }

    fn check_exit(&mut self, row: &Session, used: bool) {
        self.sessions.stop_terminal(row, true).unwrap();
        self.tick();
        let after = self.row(row.id);
        assert_eq!(after.live, !used);
        assert_eq!(after.session.agent.is_some(), used);
    }

    fn enter_pi(&self) {
        self.set("t1", |t| {
            t.command = Some("pi".into());
            t.at_root = Some(false);
        });
        self.print("t1", "redraw");
    }

    fn tick(&mut self) -> Vec<Notification> {
        self.now += Duration::from_millis(500);
        self.sessions.observe(self.now, None).desktop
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
    let adapter = gsp_agents::adapter(session.agent.as_ref().unwrap().kind).unwrap();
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
fn viewing_defers_exit_but_not_a_request_for_input() {
    let mut desk = Desk::new();
    let first = desk.start(true).id;
    let second = desk.start(true).id;
    let view = desk.sessions.view(second).unwrap();
    desk.sessions.backend.live.borrow_mut().remove("t2");
    desk.tick();
    assert!(!desk.row(second).live);
    assert_eq!(desk.rows()[0].session.id, second);
    drop(view);
    assert_eq!(desk.rows()[0].session.id, first);

    let third = desk.start(true).id;
    let view = desk.sessions.view(first).unwrap();
    desk.status("t1", "blocked", 0);
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, first);
    desk.status("t1", "working", 0);
    desk.tick();
    assert_eq!(desk.rows()[0].session.id, first);
    drop(view);
    assert_eq!(desk.rows()[0].session.id, third);
}

#[test]
fn reading_clears_the_dot_before_releasing_the_row() {
    let mut desk = Desk::new();
    let done = desk.start(true).id;
    desk.status("t1", "done", 1);
    desk.tick();
    let newer = desk.start(true).id;
    let view = desk.sessions.view(done).unwrap();
    assert_eq!(desk.row(done).status, Status::None);
    assert_eq!(desk.rows()[0].session.id, done);
    drop(view);
    assert_eq!(desk.rows()[0].session.id, newer);
}

#[test]
fn sidebar_prioritizes_attention_but_interleaves_working_and_idle() {
    let mut desk = Desk::new();
    let done = desk.start(true).id;
    desk.status("t1", "done", 1);
    desk.tick();
    let older = desk.start(true).id;
    let working = desk.start(true).id;
    desk.status("t3", "working", 0);
    desk.tick();
    let newer = desk.start(true).id;
    let ids = desk
        .rows()
        .into_iter()
        .map(|r| r.session.id)
        .collect::<Vec<_>>();
    assert_eq!(ids, [done, newer, working, older]);
}

#[test]
fn overview_combines_waiting_and_finished_by_latest_activity() {
    use gsp_core::SessionState::*;
    let mut desk = Desk::new();
    let waiting = desk.start(true).id;
    let finished = desk.start(true).id;
    desk.status("t1", "blocked", 0);
    desk.status("t2", "done", 1);
    desk.tick();
    let mut sidebar = desk.sessions.sidebar().unwrap();
    sidebar.rows.sort_by_key(|r| r.session.id);
    sidebar.rows[0].updated = 1;
    sidebar.rows[1].updated = 2;
    let groups = sidebar.overview(desk.workspace.id);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].0, NeedsYou);
    let rows: Vec<_> = groups[0]
        .1
        .iter()
        .map(|r| (r.session.id, r.status))
        .collect();
    assert_eq!(rows, [(finished, Status::Done), (waiting, Status::Blocked)]);
}

#[test]
fn session_state_follows_the_terminal_and_view() {
    use gsp_core::SessionState::*;
    let mut desk = Desk::new();
    let id = desk.start(true).id;
    assert_eq!(desk.row(id).state(), Idle);
    desk.status("t1", "working", 0);
    desk.tick();
    assert_eq!(desk.row(id).state(), Working);
    desk.status("t1", "blocked", 0);
    assert_eq!(desk.tick()[0].status, Status::Blocked);
    drop(desk.sessions.view(id).unwrap());
    assert!(desk.tick().is_empty());
    assert_eq!(desk.row(id).state(), NeedsYou);
    desk.status("t1", "done", 1);
    assert_eq!(desk.tick()[0].status, Status::Done);
    assert_eq!(desk.row(id).state(), NeedsYou);
    drop(desk.sessions.view(id).unwrap());
    assert!(desk.tick().is_empty());
    assert_eq!(desk.row(id).state(), Idle);
    desk.status("t1", "done", 2);
    desk.tick();
    assert_eq!(desk.row(id).state(), NeedsYou);
    desk.sessions.backend.live.borrow_mut().clear();
    desk.tick();
    assert_eq!(desk.row(id).state(), Ended);
}

#[test]
fn a_failed_turn_is_finished_not_waiting() {
    let mut desk = Desk::new();
    let id = desk.start(true).id;
    for (turn, report) in [(1, "error"), (2, "failed")] {
        desk.status("t1", "working", turn - 1);
        desk.tick();
        desk.status("t1", report, turn);
        assert_eq!(desk.tick()[0].status, Status::Done);
        assert_eq!(desk.row(id).status, Status::Done);
        assert_eq!(desk.sessions.running().unwrap(), 0);
        drop(desk.sessions.view(id).unwrap());
        assert!(desk.tick().is_empty());
        assert_eq!(desk.row(id).status, Status::None);
    }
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
        read.session.agent.as_ref().unwrap().kind,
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
        desk.row(agent).activity.progress.as_deref(),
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
    say(&log, json!({"role":"user","content":"Continue!"}));
    say(
        &log,
        json!({"role":"user","content":"<system-reminder>injected</system-reminder>"}),
    );
    say(
        &log,
        json!({"role":"assistant","content":[{"type":"text","text":"Checking the plan"},call]}),
    );
    desk.tick();
    let working = desk.row(agent).activity;
    assert_eq!(working.task.as_deref(), Some("sent"));
    assert_eq!(working.progress.as_deref(), Some("Checking the plan"));
    assert_eq!(working.action.as_deref(), Some("Read plan.md"));
    say(&log, json!({"role":"toolResult","toolCallId":"1"}));
    desk.tick();
    assert_eq!(
        desk.row(agent).activity.action.as_deref(),
        None,
        "the tool has finished"
    );
    let groups = desk.sessions.sidebar().unwrap();
    let groups = groups.overview(desk.workspace.id);
    let groups: Vec<_> = groups
        .iter()
        .map(|(s, rows)| (*s, rows[0].session.id))
        .collect();
    assert_eq!(
        groups,
        [
            (gsp_core::SessionState::Working, agent),
            (gsp_core::SessionState::Idle, other)
        ]
    );

    desk.check_worktrees(agent, other, |name, args| {
        say(&log, json!({"role":"assistant","content":[{"type":"toolCall","id":"2","name":name,"arguments":args}]}));
    });

    let thought = json!({"type":"thinking","thinking":"private"});
    let text = "First\nSecond\n**Third**\n```rust\nsecret\n```\n[Fourth](url)\nShip `it`?";
    let text = json!({"type":"text","text":text});
    say(&log, json!({"role":"assistant","content":[thought,text]}));
    desk.status("t2", "blocked", 0);
    desk.tick();
    assert_eq!(
        desk.row(agent).activity.progress.as_deref(),
        Some("Third\nFourth\nShip it?")
    );
    desk.status("t2", "idle", 0);
    desk.tick();
    assert_eq!(
        desk.row(agent).activity.progress.as_deref(),
        Some("Ship it?")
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
    desk.set("t1", |t| t.at_root = Some(true));
    desk.tick();
    assert!(!desk.row(first.id).live);
    fs::remove_file(log).unwrap();
    assert!(desk.sessions.reopen(first.id, true, None).is_err());
    desk.save(&desk.workspace.directory, "abc", "Original");
    desk.sessions.reopen(first.id, true, None).unwrap().unwrap();
    assert_eq!(*desk.sessions.backend.args.borrow(), ["--session", "abc"]);
    desk.sessions.backend.live.borrow_mut().clear();
    desk.tick();
    let resumed = desk.row(first.id);
    assert!(!resumed.live);
    assert_eq!(conversation(&resumed), Some("abc"));
}

#[test]
fn quitting_a_used_pi_keeps_only_the_resumable_session() {
    let mut desk = Desk::new();
    desk.save(&desk.workspace.directory, "abc", "Earlier");
    let other = desk.start(false);
    let row = desk.start(true);
    desk.report(&row.terminal, &desk.resume("abc"));
    desk.check_exit(&row, true);
    let resumed = desk.sessions.reopen(row.id, true, None).unwrap().unwrap();
    desk.report(&resumed.terminal, &desk.resume("abc"));
    desk.report(&resumed.terminal, &Wire::clear());
    // pi can still be shutting down long after clearing the resume command.
    desk.now += Duration::from_secs(5);
    desk.tick();
    assert!(desk.row(row.id).live);
    desk.check_exit(&resumed, true);
    let rows = desk.rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].session.id, other.id);
    assert_eq!(rows[1].session.id, row.id);
    assert_eq!(conversation(&rows[1]), Some("abc"));
}

#[test]
fn pi_restoring_its_title_on_exit_keeps_the_saved_output() {
    let mut desk = Desk::new();
    desk.save(&desk.workspace.directory, "abc", "Earlier");
    let row = desk.start(true);
    desk.report("t1", &desk.resume("abc"));
    desk.report("t1", &Wire::clear());
    desk.print("t1", "\x1b[?20");
    desk.print("t1", "04l\x1b]0;π - work\x07");
    desk.tick();
    desk.sessions.stop_terminal(&row, true).unwrap();
    desk.tick();

    let rows = desk.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session.id, row.id);
    assert!(!rows[0].live);
    assert_eq!(conversation(&rows[0]), Some("abc"));
    assert_eq!(
        crate::saved_output(desk.home.path(), row.id).unwrap(),
        b"final"
    );
}

#[test]
fn an_unused_pi_continues_with_a_shell_in_place() {
    let mut desk = Desk::new();
    let row = desk.start(true);
    let _view = desk.sessions.view(row.id).unwrap();
    desk.print("t1", "\x1b[?2004l\x1b]0;π - work\x07");
    desk.tick();
    desk.sessions
        .organize(Organize::Rename(row.id, "Mine".into()))
        .unwrap();
    desk.sessions.stop_terminal(&row, true).unwrap();
    desk.tick();
    assert_eq!(desk.rows().len(), 1);
    let after = desk.row(row.id);
    assert!(after.live && after.session.agent.is_none());
    assert_eq!(after.title(), "Mine");
    assert_eq!(after.session.workspace, row.workspace);
    assert_eq!(
        crate::previous_shells(desk.home.path(), row.id)
            .next()
            .unwrap()
            .unwrap(),
        b"final"
    );
}

#[test]
fn clearing_then_exiting_keeps_only_the_first_conversation() {
    let mut desk = Desk::new();
    desk.save(&desk.workspace.directory, "abc", "Earlier");
    let old = desk.start(true);
    desk.print("t1", "\x1b[?2004l\x1b[?2004h");
    desk.report("t1", &desk.resume("abc"));
    desk.report("t1", &Wire::clear());
    desk.print("t1", "\x1b]0;π - work\x07");
    desk.tick();
    desk.sessions.stop_terminal(&old, true).unwrap();
    desk.tick();
    let rows = desk.rows();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].live && rows[0].session.agent.is_none());
    assert!(!rows[1].live);
    assert_eq!(conversation(&rows[1]), Some("abc"));
}

#[test]
fn npm_launchers_show_the_agent_before_it_reports() {
    use gsp_core::AgentKind;
    for (script, kind, returns_to_shell) in [
        (
            r"C:\npm\@mariozechner\pi-coding-agent\dist\cli.js",
            gsp_agents::DEFAULT.kind(),
            true,
        ),
        ("/lib/@anthropic-ai/claude-code/cli.js", AgentKind(1), false),
        ("/lib/@openai/codex/bin/codex.js", AgentKind(2), false),
        ("/lib/opencode-ai/bin/opencode", AgentKind(3), false),
    ] {
        let mut desk = Desk::new();
        let shell = desk.start(false);
        desk.sessions
            .backend
            .args
            .replace(vec!["node".into(), script.to_string()]);
        desk.set("t1", |t| {
            t.at_root = Some(false);
            t.command = Some("node.exe".into());
        });
        desk.print("t1", "redraw");
        desk.tick();
        assert_eq!(desk.row(shell.id).session.agent.unwrap().kind, kind);
        desk.set("t1", |t| {
            t.at_root = Some(true);
            t.command = None;
        });
        desk.tick();
        let after = desk.row(shell.id);
        assert_eq!(after.live, returns_to_shell);
        assert_eq!(after.session.agent.is_none(), returns_to_shell);
    }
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
    // The new session's title can arrive before herdr-core confirms the clear.
    let clear = Wire::clear();
    desk.print("t1", &clear.text(AGENT));
    desk.print("t1", "\x1b]0;π - work\x07");
    desk.tick();
    assert_eq!(desk.rows().len(), 1);
    desk.accept("t1", &clear);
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
    assert!(desk.sessions.observe(soon, None).desktop.is_empty());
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

#[test]
fn a_past_conversation_opens_its_session_in_another_workspace() {
    let mut desk = Desk::new();
    let work = desk.workspace.directory.clone();
    desk.save(&work, "abc", "Fix login");
    let history = crate::history::History::start(
        desk.home.path(),
        Conversations::in_agent_directory(desk.home.path().join("adapter")),
    )
    .unwrap();
    let first = desk
        .sessions
        .create(gsp_core::PLAYGROUND, None, None)
        .unwrap();
    desk.set("t1", |t| t.at_root = Some(false));
    desk.report("t1", &desk.resume("abc"));
    let deadline = Instant::now() + Duration::from_secs(8);
    while desk
        .sessions
        .conversations(&history, desk.workspace.id)
        .unwrap()
        .is_none_or(|past| past.is_empty())
    {
        assert!(Instant::now() < deadline, "history was not read");
        std::thread::sleep(Duration::from_millis(10));
    }
    for live in [true, false] {
        if !live {
            desk.set("t1", |t| t.at_root = Some(true));
            desk.tick();
        }
        for _ in 0..2 {
            let kind = gsp_agents::DEFAULT.kind();
            let opened = desk
                .sessions
                .open_conversation(&history, desk.workspace.id, kind, "abc".into())
                .unwrap();
            assert_eq!(opened.id, first.id);
        }
        let rows = desk.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].live, live);
    }
    assert_eq!(desk.sessions.backend.launched.get(), 1);
}

/// Earlier versions could leave several sessions for one conversation.
#[test]
fn leftover_sessions_never_run_their_conversation_twice() {
    let mut desk = Desk::new();
    let work = desk.workspace.directory.clone();
    desk.save(&work, "abc", "Fix login");
    let history = crate::history::History::start(
        desk.home.path(),
        Conversations::in_agent_directory(desk.home.path().join("adapter")),
    )
    .unwrap();
    let pi = gsp_agents::DEFAULT.kind();
    let workspace_id = desk.workspace.id;
    let mut ended = |workspace_id, kind| {
        desk.sessions
            .records
            .change(|r| {
                let id = r.next_id();
                r.launched(Session {
                    id,
                    workspace_id,
                    workspace: work.clone(),
                    terminal: String::new(),
                    agent: Some(gsp_core::Agent {
                        kind,
                        conversation: Some("abc".into()),
                        ..Default::default()
                    }),
                });
                id
            })
            .unwrap()
    };
    let kinds = (0..4).map(gsp_core::AgentKind);
    let others: Vec<_> = kinds
        .filter(|kind| *kind != pi)
        .map(|kind| (kind, ended(gsp_core::PLAYGROUND, kind)))
        .collect();
    let first = ended(gsp_core::PLAYGROUND, pi);
    let second = ended(workspace_id, pi);
    let open = |desk: &mut Desk, kind| {
        desk.sessions
            .open_conversation(&history, workspace_id, kind, "abc".into())
            .unwrap()
            .id
    };
    for (kind, id) in others {
        assert_eq!(open(&mut desk, kind), id);
    }
    assert_eq!(open(&mut desk, pi), second, "prefer the workspace at hand");

    for (resumed, other) in [(second, first), (first, second)] {
        let row = desk.sessions.reopen(resumed, false, None).unwrap().unwrap();
        desk.report(&row.terminal, &desk.resume("abc"));
        assert!(
            desk.row(resumed).live,
            "the terminal stays where it started"
        );
        assert!(!desk.row(other).live);
        assert_eq!(open(&mut desk, pi), resumed);
        let launched = desk.sessions.backend.launched.get();
        let opened = desk.sessions.reopen(other, false, None).unwrap().unwrap();
        assert_eq!(opened.id, resumed);
        assert_eq!(desk.sessions.backend.launched.get(), launched);
        desk.sessions.backend.live.borrow_mut().clear();
        desk.tick();
    }
}

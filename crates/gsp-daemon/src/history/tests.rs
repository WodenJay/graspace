use super::index::Index;
use gsp_agents::{Conversation, Conversations, Event, HistoryRoots, Scan, Snapshot, Transcripts};
use gsp_core::AgentKind;
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

fn header(home: &Path) -> Value {
    json!({"type":"session","id":"one","cwd":home,"timestamp":"2026-01-02T11:00:00Z"})
}

fn answer(id: &str, usage: Value) -> Value {
    json!({"type":"message","id":id,"timestamp":"2026-01-02T11:02:00Z","message":{
        "role":"assistant","model":"red","usage":usage}})
}

/// Reloads the saved index each time, as a new daemon would.
fn spent(home: &Path, roots: &HistoryRoots) -> (u64, f64, u64) {
    let mut index = Index::load(home).unwrap();
    index.refresh(roots, |_| {}).unwrap();
    index.save().unwrap();
    let rows = Index::load(home).unwrap().usage(&[]);
    (
        rows.iter().map(|row| row.tokens).sum(),
        rows.iter().filter_map(|row| row.cost).sum(),
        rows.iter().map(|row| row.sessions).sum(),
    )
}

#[test]
fn usage_keeps_the_last_totals_until_the_new_ones_are_ready() {
    use gsp_core::{Usage, Workspace};
    let home = tempfile::tempdir().unwrap();
    let mut index = Index::load(home.path()).unwrap();
    let page = super::usage::Snapshot::default();
    assert!(matches!(page.read(Vec::new()), Usage::Scanning(_)));
    page.update(&index, false);
    let last = page.read(Vec::new());
    assert_eq!(last, Usage::Ready(Vec::new()));
    page.update(&index, false);

    let roots = HistoryRoots::from([(AgentKind(3), database(&[("a", 10)]))]);
    assert!(index.refresh(&roots, |_| {}).unwrap());
    page.update(&index, true); // Only the past conversations list is open.
    let workspace = Workspace {
        id: 1,
        directory: std::env::temp_dir(),
        name: "New".into(),
        folded: false,
        archived: false,
    };
    assert_eq!(page.read(vec![workspace.clone()]), last);
    page.update(&index, false);
    assert_eq!(
        page.read(Vec::new()),
        Usage::Ready(index.usage(&[workspace]))
    );
    page.update(&index, false);
    assert_eq!(page.read(Vec::new()), Usage::Ready(index.usage(&[])));
}

#[test]
fn idle_history_saves_then_serves_the_last_answers_even_if_reload_fails() -> io::Result<()> {
    use gsp_core::Usage;
    use std::{
        thread,
        time::{Duration, Instant},
    };
    let temp = tempfile::tempdir()?;
    let home = temp.path();
    let sessions = home.join("sessions");
    fs::create_dir(&sessions)?;
    fs::write(
        home.join("settings.json"),
        json!({"sessionDir":sessions}).to_string(),
    )?;
    let path = sessions.join("one.jsonl");
    let write = |tokens| {
        let header = header(home);
        let user = json!({"type":"message","timestamp":"2026-01-02T11:01:00Z","message":{"role":"user","content":"Hello"}});
        let answer = answer("a", json!({"input":tokens}));
        fs::write(&path, format!("{header}\n{user}\n{answer}\n"))
    };
    let cache = home.join("history-v7");
    write(10)?;
    let history = super::History::with_intervals(
        home,
        Conversations::in_agent_directory(home.to_owned()),
        Duration::from_millis(10),
        Duration::from_secs(60),
        Duration::from_millis(300),
    )?;
    let read = || history.usage(vec![], vec![]);
    let wait = |tokens| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Usage::Ready(rows) = read()
                && rows.iter().map(|r| r.tokens).sum::<u64>() == tokens
            {
                return Usage::Ready(rows);
            }
            assert!(Instant::now() < deadline, "waiting for {tokens} tokens");
            thread::sleep(Duration::from_millis(5));
        }
    };
    wait(10);
    write(200)?;
    let last = wait(200);
    assert_eq!(Index::load(home)?.usage(&[])[0].tokens, 10);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Index::load(home)?.usage(&[])[0].tokens != 200 {
        assert!(Instant::now() < deadline, "no idle save");
        thread::sleep(Duration::from_millis(10));
    }
    let saved = fs::read(&cache)?;
    fs::write(&cache, b"bad")?;
    write(3000)?;
    assert_eq!(read(), last);
    assert!(history.flush(super::Shutdown::Upgrade).is_err());
    let past = history
        .conversations(vec![], home, &Default::default())
        .unwrap();
    assert_eq!(past[0].id, "one");
    let key = crate::records::directory_key(home)?;
    assert_eq!(
        history.find(&key, past[0].kind, "one"),
        Some((home.to_owned(), past[0].clone()))
    );
    assert_eq!(read(), last);
    assert_eq!(fs::read(&cache)?, b"bad");
    fs::write(&cache, saved)?;
    assert_eq!(read(), last);
    wait(3000);
    fs::remove_file(path)?;
    history.flush(super::Shutdown::Quit)?;
    assert_eq!(Index::load(home)?.usage(&[])[0].tokens, 3000);
    Ok(())
}

#[test]
fn database_history_survives_a_failed_scan_after_release() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let mut index = Index::load(home.path())?;
    let kind = AgentKind(3);
    let mut roots = HistoryRoots::from([(kind, database(&[("a", 10)]))]);
    index.refresh(&roots, |_| {})?;
    index.release()?;
    roots.insert(
        kind,
        Scan::Database(Box::new(|| Err(io::Error::other("busy")))),
    );
    index.refresh(&roots, |_| {})?;
    assert_eq!(index.resumable(&roots).next().unwrap().id, "one");
    Ok(())
}

#[test]
fn damaged_history_with_unchanged_metadata_is_not_replaced() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let mut index = Index::load(home.path())?;
    let scan = |tokens| HistoryRoots::from([(AgentKind(3), database(tokens))]);
    index.refresh(&scan(&[("one", 10)]), |_| {})?;
    index.save()?;
    index.refresh(&scan(&[("two", 20)]), |_| {})?;
    let path = home.path().join("history-v7");
    let metadata = path.metadata()?;
    let broken = vec![255; metadata.len() as usize];
    fs::write(&path, &broken)?;
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_modified(metadata.modified()?)?;
    assert!(index.save().is_err());
    assert_eq!(fs::read(path)?, broken);
    Ok(())
}

#[test]
fn scans_keep_spending_in_memory_until_saved() {
    let home = tempfile::tempdir().unwrap();
    let mut index = Index::load(home.path()).unwrap();
    let roots = HistoryRoots::from([(AgentKind(3), database(&[("a", 10)]))]);
    index.refresh(&roots, |_| {}).unwrap();
    index.refresh(&HistoryRoots::new(), |_| {}).unwrap();
    assert_eq!(index.usage(&[])[0].tokens, 10);
    assert!(!home.path().join("history-v7").exists());
    let path = home.path().join("history-v7");
    fs::create_dir(&path).unwrap();
    assert!(index.save().is_err());
    fs::remove_dir(path).unwrap();
    index.save().unwrap();
    assert_eq!(spent(home.path(), &HistoryRoots::new()).0, 10);
}

#[test]
fn rewriting_or_deleting_a_conversation_keeps_its_spending() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let sessions = home.join("sessions");
    fs::create_dir(&sessions).unwrap();
    let path = sessions.join("one.jsonl");
    let pi = Conversations::in_agent_directory(home.to_owned());
    let spent = || spent(home, &pi.roots(Vec::new()));
    let header = header(home);
    let answer = |id, cost| answer(id, json!({"input":10,"output":5,"cost":{"total":cost}}));
    let write = |rows: &[&Value]| {
        let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
        fs::write(&path, text).unwrap();
    };
    let first = answer("a", 0.25);
    write(&[&header, &first]);
    assert_eq!(spent(), (15, 0.25, 1));
    write(&[&header, &first, &answer("b", 0.5)]);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert_eq!(spent(), (15, 0.25, 1));
    }
    assert_eq!(spent(), (30, 0.75, 1));
    // A rewrite can correct a price.
    write(&[&header, &first, &answer("b", 0.125)]);
    assert_eq!(spent(), (30, 0.375, 1));
    // Deletion, an older backup and a partial rewrite cannot undo spending.
    fs::remove_file(&path).unwrap();
    assert_eq!(spent(), (30, 0.375, 1));
    write(&[&header, &first]);
    assert_eq!(spent(), (30, 0.375, 1));
    write(&[&header]);
    assert_eq!(spent(), (30, 0.375, 1));
}

#[test]
fn claude_workflow_agents_count_toward_spending_only() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let id = "8a50eeed-fadb-485a-9511-c62127e9f7ac";
    let project = home.join("projects/opaque");
    let run = project.join(id).join("subagents/workflows/wf_57e32c23-ec4");
    fs::create_dir_all(&run).unwrap();
    let claude = Conversations::in_agent_directory(home.to_owned());
    let spent = || spent(home, &claude.roots(Vec::new()));
    let answer = |message, cost| {
        json!({"type":"assistant","sessionId":id,"cwd":home,"timestamp":"2026-01-02T11:02:00Z",
            "costUSD":cost,"message":{"id":message,"usage":{"input_tokens":10}}})
        .to_string()
    };
    fs::write(project.join(format!("{id}.jsonl")), answer("main", 0.25)).unwrap();
    fs::write(run.join("../../agent-a.jsonl"), answer("a", 0.5)).unwrap();
    assert_eq!(spent(), (20, 0.75, 1));
    // An index saved without these files picks them up.
    fs::write(run.join("agent-b.jsonl"), answer("b", 1.)).unwrap();
    fs::write(run.join("agent-c.jsonl"), answer("c", 2.)).unwrap();
    assert_eq!(spent(), (40, 3.75, 1));
}

#[test]
fn usage_stored_from_one_file_of_an_edited_conversation_is_corrected() {
    const ID: &str = "01a2cfa8-21ff-76f0-b8a5-18b2aafaab5b";
    const EDIT: &str = "01b00000-0000-7000-8000-000000000001";
    let row = |ordinal: u64, kind: &str, payload: Value| json!({"timestamp":"2026-12-01T11:00:00Z","ordinal":ordinal,"type":kind,"payload":payload});
    let total = |ordinal, tokens: u64| {
        let info = json!({"total_token_usage":{"input_tokens":tokens,"output_tokens":0}});
        let count = json!({"type":"token_count","info":info});
        row(ordinal, "event_msg", count)
    };
    for original_first in [true, false] {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let dir = home.join("sessions/2026/12/01");
        fs::create_dir_all(&dir).unwrap();
        let write = |name: String, rows: [Value; 3]| {
            let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
            fs::write(dir.join(format!("rollout-2026-12-01T{name}.jsonl")), text).unwrap();
        };
        let original = || {
            let meta = row(0, "session_meta", json!({"id":ID,"cwd":home}));
            let rows = [meta, total(1, 1000), total(2, 9000)];
            write(format!("11-00-00-{ID}"), rows);
        };
        let edited = |last| {
            let base = json!({"thread_id":ID,"end_ordinal_exclusive":2,"end_byte_offset":1});
            let meta = json!({"id":ID,"cwd":home,"history_base":base});
            let rows = [row(2, "session_meta", meta), total(3, 1200), total(4, last)];
            write(format!("12-00-00-{ID}_{EDIT}"), rows);
        };
        let codex = Conversations::in_agent_directory(home.to_owned());
        let spent = || spent(home, &codex.roots(Vec::new()));
        // Only one file was ever counted, as before both were read.
        if original_first {
            original();
            assert_eq!(spent().0, 9000);
            edited(1500);
        } else {
            edited(1500);
            assert_eq!(spent().0, 300);
            original();
        }
        assert_eq!(spent(), (9500, 0., 1));
        edited(1700);
        assert_eq!(spent(), (9700, 0., 1));
    }
}

fn event(id: &str, turn: bool, tokens: u64) -> Event {
    Event {
        id: id.into(),
        timestamp: 1,
        turn,
        model: None,
        provider: None,
        tokens,
        cost: None,
    }
}

fn conversation(kind: AgentKind, id: &str, events: Vec<Event>) -> Conversation {
    Conversation {
        kind,
        id: id.into(),
        directory: std::env::temp_dir(),
        started: 0,
        last_used: 0,
        subagent: false,
        title: String::new(),
        events,
        injected: Vec::new(),
        itemized: Vec::new(),
    }
}

/// A database whose only conversation has these responses, by id and tokens.
fn database(responses: &'static [(&'static str, u64)]) -> Scan {
    Scan::Database(Box::new(|| {
        let events = responses
            .iter()
            .map(|&(id, tokens)| event(id, false, tokens));
        Ok(Snapshot {
            current: vec![conversation(AgentKind(3), "one", events.collect())],
            usage_only: Vec::new(),
        })
    }))
}

/// The first rules count the text in "injected" as a turn, and a running total
/// on top of the answer it covers.
struct Corrected {
    rules: u8,
    files: &'static [&'static str],
}

impl Transcripts for Corrected {
    fn rules(&self) -> u8 {
        self.rules
    }
    fn visit(&self, add: &mut dyn FnMut(PathBuf, SystemTime, u64, bool)) {
        for file in self.files {
            add(file.into(), SystemTime::UNIX_EPOCH, 1, false);
        }
    }
    fn read(&self, path: &Path, _: bool) -> io::Result<Option<Conversation>> {
        let id = path.to_str().unwrap();
        let named = |name| format!("{id} {name}");
        let mut events = vec![
            event(&named("answer"), false, 10),
            event(&named("prompt"), true, 0),
        ];
        let injected = (named("injected"), 1);
        let first = self.rules == 0;
        if first {
            events.extend([event(&injected.0, true, 0), event(&named("lost"), true, 0)]);
            events.push(event("", false, 7));
        }
        let mut record = conversation(AgentKind(1), id, events);
        if !first {
            record.injected.push(injected);
            record.itemized.push(1);
        }
        Ok(Some(record))
    }
    fn resumable(&self, _: &Path, _: &Conversation) -> bool {
        true
    }
}

#[test]
fn new_rules_correct_the_usage_of_transcripts_that_still_exist() {
    let home = tempfile::tempdir().unwrap();
    let counted = |rules, files| {
        let scan = Scan::Files(Box::new(Corrected { rules, files }));
        let roots = HistoryRoots::from([(AgentKind(1), scan)]);
        let (tokens, ..) = spent(home.path(), &roots);
        let rows = Index::load(home.path()).unwrap().usage(&[]);
        (tokens, rows.iter().map(|row| row.turns).sum::<u64>())
    };
    assert_eq!(counted(0, &["here", "deleted"]), (34, 6));
    // Only the turn now known to be injected and the total now known to be
    // covered go. The lost turn may be real.
    assert_eq!(counted(1, &["here"]), (27, 5));
}

#[test]
fn a_running_total_is_never_added_to_its_itemized_responses() {
    let home = tempfile::tempdir().unwrap();
    let scans: [(&[_], u64); 4] = [
        (&[("", 100)], 100),
        (&[("a", 60)], 100),
        (&[("a", 60), ("b", 40)], 100),
        // Itemized responses add up once the total is gone.
        (&[("c", 5)], 105),
    ];
    for (events, expected) in scans {
        let roots = HistoryRoots::from([(AgentKind(3), database(events))]);
        assert_eq!(spent(home.path(), &roots).0, expected, "{events:?}");
    }
}

use super::index::Index;
use gsp_agents::{Conversation, Conversations, Event, HistoryRoots, Scan, Snapshot, Transcripts};
use gsp_core::AgentKind;
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Reloads the saved index each time, as a new daemon would.
fn spent(home: &Path, roots: &HistoryRoots) -> (u64, f64, u64) {
    Index::load(home).unwrap().refresh(roots, |_| {});
    let rows = Index::load(home).unwrap().usage(&[]);
    (
        rows.iter().map(|row| row.tokens).sum(),
        rows.iter().filter_map(|row| row.cost).sum(),
        rows.iter().map(|row| row.sessions).sum(),
    )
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
    let header = json!({"type":"session","id":"one","cwd":home,"timestamp":"2026-01-02T11:00:00Z"});
    let answer = |id, cost| {
        json!({"type":"message","id":id,"timestamp":"2026-01-02T11:02:00Z","message":{
            "role":"assistant","model":"red","usage":{"input":10,"output":5,"cost":{"total":cost}}}})
    };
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

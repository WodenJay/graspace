use super::index::Index;
use gsp_agents::{Conversation, Conversations, Event, HistoryRoots, Scan, Snapshot};
use gsp_core::AgentKind;
use serde_json::{Value, json};
use std::{fs, io, path::Path};

/// Reloads the saved index each time, as a new daemon would.
fn spent(home: &Path, roots: &HistoryRoots) -> (u64, f64, u64) {
    Index::load(home).refresh(roots, |_| {});
    let rows = Index::load(home).usage(&[]);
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
fn an_update_from_v0_3_0_keeps_the_spending_of_deleted_conversations() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let roots = HistoryRoots::from([(AgentKind(3), Box::new(Database(&[("a", 60)])) as _)]);
    assert_eq!(spent(home, &roots).0, 60);
    let old = home.join("history-v6");
    fs::rename(home.join("history-v7"), &old).unwrap();
    let bytes = fs::read(&old).unwrap();
    assert_eq!(spent(home, &HistoryRoots::new()).0, 60);
    // Rolling back must find it as it was.
    assert_eq!(fs::read(old).unwrap(), bytes);
}

/// A database whose only conversation has these responses, by id and tokens.
struct Database(&'static [(&'static str, u64)]);

impl Scan for Database {
    fn snapshot(&self) -> io::Result<Snapshot> {
        let events = self.0.iter().map(|&(id, tokens)| Event {
            id: id.into(),
            timestamp: 1,
            turn: false,
            model: None,
            provider: None,
            tokens,
            cost: None,
        });
        Ok(Snapshot {
            current: vec![Conversation {
                kind: AgentKind(3),
                id: "one".into(),
                directory: std::env::temp_dir(),
                started: 0,
                last_used: 0,
                subagent: false,
                title: String::new(),
                events: events.collect(),
            }],
            usage_only: Vec::new(),
        })
    }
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
        let roots = HistoryRoots::from([(AgentKind(3), Box::new(Database(events)) as _)]);
        assert_eq!(spent(home.path(), &roots).0, expected, "{events:?}");
    }
}

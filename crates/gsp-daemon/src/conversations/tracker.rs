use crate::{backend::Live, records::Records};
use gsp_agents::Report;
use gsp_core::{Agent, Launch, Notification, Session, Status};
use gsp_herdr_client::LiveTerminal;
use std::{
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

/// Held while a focused window shows the session.
pub type View = Arc<()>;

/// Decides what one terminal's reports and state mean for its session.
#[derive(Default)]
pub struct Tracker {
    clear: Option<Instant>,
    child_seen: bool,
    status: Status,
    // The turn this terminal has shown as done since it was last seen working.
    done: Option<u64>,
    viewed: Weak<()>,
}

impl Tracker {
    pub fn status(&self) -> Status {
        self.status
    }

    pub fn view(&mut self) -> View {
        if self.status == Status::Done {
            self.status = Status::None;
        }
        let view = self.viewed.upgrade().unwrap_or_default();
        self.viewed = Arc::downgrade(&view);
        view
    }

    /// Whether to check again even without a new report.
    pub fn due(&self, now: Instant) -> bool {
        self.clear.is_some_and(|at| at <= now)
    }

    /// Reports must come from the terminal's foreground process. `sent` tells
    /// whether the user sent a message in the session since the last check.
    pub fn check(
        &mut self,
        records: &mut Records,
        terminal: &str,
        reports: Vec<Report>,
        live: &Live,
        now: Instant,
        sent: impl FnOnce(&Session) -> bool,
    ) -> Option<Notification> {
        let state = live.get(terminal);
        if let Some(state) = state {
            for report in reports {
                self.report(records, terminal, report, state, live, now);
            }
        }
        self.foreground(records, terminal, state, now);

        // The terminal can belong to another row by now.
        let row = records.at(terminal)?.clone();
        let previous = self.status;
        let finished = self.update(records, &row, state);
        if sent(&row) || finished {
            records.touch(row.id);
        }
        let blocked = self.status == Status::Blocked && previous != Status::Blocked;
        if self.is_viewed() || !(finished || blocked) {
            return None;
        }
        let title = records.label(row.id).name.or(row.agent?.title);
        Some(Notification {
            session: row.id,
            title: title.unwrap_or_else(|| "New session".into()),
            status: self.status,
        })
    }

    fn is_viewed(&self) -> bool {
        self.viewed.strong_count() > 0
    }

    /// True if the agent finished a turn that was not known before.
    fn update(
        &mut self,
        records: &mut Records,
        row: &Session,
        state: Option<&LiveTerminal>,
    ) -> bool {
        let status = state
            .and_then(|state| state.status.as_deref())
            .map_or(Status::None, |status| gsp_agents::DEFAULT.status(status));
        let turn = state
            .filter(|_| status == Status::Done)
            .map(|state| state.turn);
        let repeated = turn.is_some() && self.done == turn;
        self.done = turn;
        self.status = Status::None;
        if row.running_agent().is_none() {
            return false;
        }
        self.status = status;
        let Some(turn) = turn else {
            return false;
        };
        // A reattached viewer sees the current turn, not necessarily a new one.
        // Neither does switching conversations finish it again.
        let unread = !self.is_viewed() && !repeated;
        let finished = records.finish_turn(row.id, turn, unread) && !repeated;
        if !records.unread(row.id) {
            self.status = Status::None;
        }
        finished
    }

    fn report(
        &mut self,
        records: &mut Records,
        terminal: &str,
        report: Report,
        state: &LiveTerminal,
        live: &Live,
        now: Instant,
    ) {
        let agent = records.at(terminal).and_then(|row| row.agent.as_ref());
        // A shell can echo agent titles and reports, even with its own PID.
        if agent.is_none_or(|a| a.launch != Launch::Direct) && state.at_root != Some(false) {
            return;
        }
        if let Report::Clear { pid, .. } = report {
            // Both /new and /quit clear the resume command. Let exit win.
            if agent.is_some_and(|a| a.reporter == Some(pid)) {
                self.clear = Some(now + Duration::from_millis(900));
            }
            return;
        }
        let Some(agent) = records.start_reporting(terminal) else {
            return;
        };
        match report {
            Report::Title(name) => {
                if self.clear.is_none() && name.is_some() && agent.duplicate.is_none() {
                    agent.title = name;
                }
            }
            Report::Identity {
                id,
                title,
                restricted,
                resume_directory,
                pid,
                ..
            } => {
                if agent.reporter.is_some_and(|previous| previous != pid) {
                    return;
                }
                self.clear = None;
                let incoming = Agent {
                    conversation: Some(id),
                    title,
                    restricted,
                    reporter: Some(pid),
                    launch: agent.launch,
                    duplicate: None,
                };
                records.identify(terminal, incoming, resume_directory, |other| {
                    live.contains_key(other)
                });
            }
            Report::Clear { .. } => unreachable!(),
        }
    }

    fn foreground(
        &mut self,
        records: &mut Records,
        terminal: &str,
        state: Option<&LiveTerminal>,
        now: Instant,
    ) {
        let Some(agent) = records.at(terminal).and_then(|row| row.agent.as_ref()) else {
            return;
        };
        let reporter = agent.reporter;
        if agent.launch == Launch::InShell {
            match state.and_then(|t| t.at_root) {
                Some(false) => self.child_seen = true,
                Some(true) if self.child_seen => {
                    self.child_seen = false;
                    self.clear = None;
                    records.agent_returned(terminal);
                }
                _ => (),
            }
        }
        if self.due(now) {
            self.clear = None;
            if state.is_some() {
                let agent = Agent {
                    reporter,
                    ..Default::default()
                };
                records.new_conversation(terminal, agent, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gsp_core::Organize::*;

    const PID: u32 = 30;

    struct Fixture {
        records: Records,
        tracker: Tracker,
        live: Live,
        now: Instant,
    }

    impl Fixture {
        /// Session 1 is an agent in terminal "a", session 2 a shell in "b".
        fn new() -> Self {
            let mut records = Records::default();
            for (id, terminal, agent) in [(1, "a", Some(Agent::default())), (2, "b", None)] {
                records.launched(Session {
                    id,
                    workspace_id: 0,
                    workspace: "/w".into(),
                    terminal: terminal.into(),
                    agent,
                });
            }
            let mut fixture = Self {
                records,
                tracker: Tracker::default(),
                live: Live::new(),
                now: Instant::now(),
            };
            fixture.set("a", Some(false), "idle", 0);
            fixture.set("b", Some(false), "idle", 0);
            fixture
        }

        fn set(&mut self, terminal: &str, at_root: Option<bool>, status: &str, turn: u64) {
            let state = LiveTerminal {
                size: (80, 24),
                command: None,
                at_root,
                foreground_pid: Some(PID),
                status: Some(status.into()),
                since_ms: None,
                kind: None,
                message: None,
                turn,
            };
            self.live.insert(terminal.into(), state);
        }

        fn check(&mut self, terminal: &str, reports: Vec<Report>) -> Option<Notification> {
            let (records, now) = (&mut self.records, self.now);
            self.tracker
                .check(records, terminal, reports, &self.live, now, |_| false)
        }

        fn ids(&self) -> Vec<u64> {
            self.records.rows().iter().map(|row| row.id).collect()
        }

        fn agent(&self, id: u64) -> &Agent {
            self.records.get(id).unwrap().agent.as_ref().unwrap()
        }
    }

    fn conversation(id: &str) -> Vec<Report> {
        vec![Report::Identity {
            id: id.into(),
            title: Some(format!("About {id}")),
            restricted: false,
            argv: Vec::new(),
            reported_cwd: "/w".into(),
            resume_directory: "/w".into(),
            pid: PID,
            time: 0,
        }]
    }

    fn clear() -> Vec<Report> {
        vec![Report::Clear { pid: PID, time: 0 }]
    }

    #[test]
    fn alerts_once_per_turn_even_if_another_terminal_had_the_same_number() {
        let mut f = Fixture::new();
        f.set("a", Some(false), "done", 1);
        assert_eq!(f.check("a", conversation("x")).unwrap().session, 1);
        assert!(f.check("a", vec![]).is_none());
        f.records.mark_read(1);

        // The conversation resumes in the shell and finishes that one's turn 1.
        f.live.remove("a");
        f.tracker = Tracker::default();
        f.set("b", Some(false), "done", 1);
        let alert = f.check("b", conversation("x")).unwrap();
        assert_eq!((alert.session, alert.status), (1, Status::Done));
        assert_eq!(alert.title, "About x");
        assert_eq!(f.ids(), [1]);
    }

    #[test]
    fn switching_conversations_does_not_finish_the_same_turn_again() {
        let mut f = Fixture::new();
        f.set("a", Some(false), "done", 1);
        assert!(f.check("a", conversation("x")).is_some());
        for id in ["y", "x"] {
            assert!(f.check("a", conversation(id)).is_none());
            let row = f.records.at("a").unwrap().id;
            assert!(!f.records.unread(row));
        }
        f.set("a", Some(false), "working", 1);
        f.check("a", vec![]);
        f.set("a", Some(false), "done", 2);
        assert_eq!(f.check("a", vec![]).unwrap().session, 1);
    }

    #[test]
    fn a_viewed_turn_is_already_read() {
        let mut f = Fixture::new();
        let view = f.tracker.view();
        f.set("a", Some(false), "done", 1);
        assert!(f.check("a", conversation("x")).is_none());
        assert_eq!(f.tracker.status(), Status::None);
        drop(view);
        assert!(f.check("a", vec![]).is_none());
        f.set("a", Some(false), "blocked", 2);
        assert_eq!(f.check("a", vec![]).unwrap().status, Status::Blocked);
        assert!(f.check("a", vec![]).is_none());
    }

    #[test]
    fn a_new_conversation_inherits_only_the_workspace() {
        let mut f = Fixture::new();
        f.check("a", conversation("x"));
        f.records.organize(Rename(1, "Mine".into())).unwrap();
        f.check("a", clear());
        assert_eq!(f.ids(), [1, 2], "wait in case the agent is exiting");
        f.now += Duration::from_secs(1);
        f.check("a", vec![]);
        assert_eq!(f.ids(), [1, 2, 3]);
        assert_eq!(f.records.at("a").unwrap().id, 3);
        assert_eq!(f.records.label(1).name.as_deref(), Some("Mine"));
        assert_eq!(f.records.label(3).name, None);
        assert_eq!(f.records.get(3).unwrap().workspace_id, 0);
    }

    #[test]
    fn an_exiting_agent_starts_no_conversation() {
        let mut f = Fixture::new();
        f.check("b", conversation("x"));
        f.check("b", clear());
        f.set("b", Some(true), "idle", 0);
        f.now += Duration::from_secs(1);
        f.check("b", vec![]);
        assert_eq!(f.ids(), [1, 2]);
        assert!(f.records.get(2).unwrap().running_agent().is_none());

        // The shell can echo a title, but only a new agent gets a row.
        let title = || vec![Report::Title(Some("Next".into()))];
        f.check("b", title());
        assert_eq!(f.ids(), [1, 2]);
        f.set("b", Some(false), "idle", 0);
        f.check("b", title());
        assert_eq!(f.ids(), [1, 2, 3]);
        assert_eq!(f.agent(3).title.as_deref(), Some("Next"));
    }

    #[test]
    fn a_conversation_open_elsewhere_points_to_its_session() {
        let mut f = Fixture::new();
        f.check("a", conversation("x"));
        f.tracker = Tracker::default();
        f.check("b", conversation("x"));
        assert_eq!(f.ids(), [1, 2]);
        assert_eq!(f.agent(2).duplicate, Some(1));
        assert_eq!(f.records.at("a").unwrap().id, 1);
    }

    #[test]
    fn a_discarded_session_leaves_nothing_to_the_next_one() {
        let mut f = Fixture::new();
        f.check("a", conversation("x"));
        f.records.archive(1);
        f.live.remove("a");
        f.records.organize(Rename(2, "Temporary".into())).unwrap();
        f.records.organize(Select(2)).unwrap();
        f.set("b", Some(false), "done", 1);
        f.tracker = Tracker::default();
        f.check("b", vec![Report::Title(Some("Draft".into()))]);
        assert!(f.records.unread(2));

        f.check("b", conversation("x"));
        assert_eq!(f.ids(), [1]);
        let sidebar = f.records.sidebar(Vec::new());
        assert_eq!(sidebar.selected, Some(1), "selection follows the terminal");
        assert_eq!(
            f.records.next_id(),
            3,
            "a stale command must not target a new session"
        );
        assert_eq!(f.records.label(2), Default::default());
        assert_eq!(f.records.updated(2), 0);
        assert!(!f.records.unread(2));
    }
}

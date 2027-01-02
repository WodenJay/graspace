use super::turn::Turn;
use crate::{backend::Live, foreground::Foreground, records::Records};
use gsp_agents::Identity;
use gsp_core::{Agent, Notification, Session};
use std::time::{Duration, Instant};

enum PendingClear {
    UnnamedTitle,
    Deadline(Instant),
}

/// A report that came from the terminal's agent.
pub enum Event {
    /// Display text only, so nothing confirms it.
    Title(Option<String>),
    /// The window's title, which can show more than a name.
    Window(String),
    Activity {
        id: Option<String>,
        title: Option<String>,
        working: bool,
    },
    Ambiguous,
    Unverified,
    Clear {
        pid: u32,
    },
    Conversation {
        pid: u32,
        identity: Identity,
    },
}

/// What a terminal runs, and what it reported about that.
pub struct Seen {
    pub foreground: Foreground,
    pub events: Vec<(gsp_core::AgentKind, Event)>,
}

/// Decides what one terminal's reports and state mean for its session.
#[derive(Default)]
pub struct Tracker {
    clear: Option<PendingClear>,
    window: Option<String>,
    pub turn: Turn,
}

impl Tracker {
    /// Whether to check again even without a new report.
    pub fn due(&self, now: Instant) -> bool {
        matches!(self.clear, Some(PendingClear::Deadline(at)) if at <= now)
    }

    /// `read` tells whether the user sent a message in the session since the last
    /// check, and can correct its title from the window's.
    pub fn check(
        &mut self,
        records: &mut Records,
        terminal: &str,
        Seen { foreground, events }: Seen,
        live: &Live,
        now: Instant,
        read: impl FnOnce(&mut Session, Option<&str>) -> bool,
    ) -> (bool, Option<Notification>) {
        let state = live.get(terminal);
        // A shell can echo agent titles and reports, even with its own PID.
        if state.is_some()
            && let Some(owner) = foreground.owner()
        {
            for event in events {
                self.report(records, terminal, event, owner, live, now);
            }
        }
        if matches!(foreground, Foreground::Prompt | Foreground::Busy) {
            self.clear = None;
            self.window = None;
        } else if state.is_some() && self.due(now) {
            self.finish_clear(records, terminal);
        }

        // The terminal can belong to another row by now.
        let Some(mut row) = records.at(terminal).cloned() else {
            return (false, None);
        };
        let change = self.turn.update(records, &row, state);
        let sent = read(&mut row, self.window.as_deref());
        if let Some(agent) = &row.agent {
            records.retitle(row.id, &agent.title);
        }
        if sent || change.finished {
            records.touch(row.id);
        }
        let desktop = change.alert.map(|status| Notification {
            session: row.id,
            title: records
                .label(row.id)
                .name
                .or_else(|| row.agent.and_then(|a| a.title))
                .unwrap_or_else(|| "New session".into()),
            status,
        });
        (change.sound, desktop)
    }

    fn report(
        &mut self,
        records: &mut Records,
        terminal: &str,
        (kind, event): (gsp_core::AgentKind, Event),
        owner: u32,
        live: &Live,
        now: Instant,
    ) {
        let agent = records.at(terminal).and_then(|row| row.agent.as_ref());
        if agent.is_some_and(|a| a.kind != kind) {
            return;
        }
        if let Event::Clear { pid } = event {
            if agent.is_some_and(|a| a.reporter == Some(pid)) {
                // Pi clears on both /new and /quit. A slow quit can outlast
                // any deadline, so wait for a title from the active editor.
                self.clear = Some(
                    if gsp_agents::adapter(kind).is_ok_and(|a| a.titles_after_clear()) {
                        PendingClear::UnnamedTitle
                    } else {
                        PendingClear::Deadline(now + Duration::from_millis(900))
                    },
                );
            }
            return;
        }
        let Some(agent) = records.start_reporting(terminal, kind, owner) else {
            return;
        };
        match event {
            Event::Activity { id, title, working } => {
                if working {
                    self.turn.working();
                }
                let Some(id) = id else { return };
                let incoming = Agent {
                    kind,
                    conversation: Some(id),
                    title: title.clone(),
                    launch: agent.launch,
                    ..Default::default()
                };
                let directory = records.at(terminal).unwrap().workspace.clone();
                records.identify(terminal, incoming, directory, |other| {
                    live.contains_key(other)
                });
                if let Some(title) = title
                    && let Some(agent) = records.start_reporting(terminal, kind, owner)
                    && agent.duplicate.is_none()
                {
                    agent.title = Some(title);
                }
            }
            Event::Title(None) if matches!(self.clear, Some(PendingClear::UnnamedTitle)) => {
                self.finish_clear(records, terminal);
            }
            Event::Window(title) => self.window = Some(title),
            Event::Title(name) => {
                if self.clear.is_none() && name.is_some() && agent.duplicate.is_none() {
                    agent.title = name;
                }
            }
            Event::Conversation { pid, identity } => {
                if agent.reporter.is_some_and(|previous| previous != pid) {
                    return;
                }
                self.clear = None;
                let incoming = Agent {
                    kind: agent.kind,
                    conversation: Some(identity.id),
                    title: identity.title,
                    restricted: identity.restricted,
                    reporter: Some(pid),
                    launch: agent.launch,
                    duplicate: None,
                    unverified: false,
                };
                records.identify(terminal, incoming, identity.directory, |other| {
                    live.contains_key(other)
                });
            }
            Event::Unverified => agent.unverified = true,
            Event::Ambiguous => {
                if agent.conversation.is_some() || agent.duplicate.is_some() {
                    self.window = None;
                    records.new_conversation(
                        terminal,
                        Agent {
                            kind,
                            ..Default::default()
                        },
                        None,
                    );
                }
            }
            Event::Clear { .. } => unreachable!(),
        }
    }

    fn finish_clear(&mut self, records: &mut Records, terminal: &str) {
        self.clear = None;
        self.window = None;
        let Some(agent) = records.at(terminal).and_then(|row| row.agent.as_ref()) else {
            return;
        };
        let next = Agent {
            kind: agent.kind,
            reporter: agent.reporter,
            ..Default::default()
        };
        records.new_conversation(terminal, next, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gsp_core::{Organize::*, Status};
    use gsp_herdr_client::LiveTerminal;

    const PID: u32 = 30;

    struct Fixture {
        records: Records,
        tracker: Tracker,
        live: Live,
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
            };
            fixture.set("a", Some(false), "idle", 0);
            fixture.set("b", Some(false), "idle", 0);
            fixture
        }

        fn set(&mut self, terminal: &str, at_root: Option<bool>, status: &str, turn: u64) {
            let state = LiveTerminal {
                size: (80, 24),
                command: None,
                app: None,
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

        fn check(&mut self, terminal: &str, events: Vec<Event>) -> Option<Notification> {
            let prompt = self.live.get(terminal).and_then(|t| t.at_root) == Some(true);
            let foreground = if prompt {
                Foreground::Prompt
            } else {
                Foreground::Agent {
                    owner: PID,
                    adapter: gsp_agents::DEFAULT,
                }
            };
            self.tracker
                .check(
                    &mut self.records,
                    terminal,
                    Seen {
                        foreground,
                        events: events
                            .into_iter()
                            .map(|e| (gsp_agents::DEFAULT.kind(), e))
                            .collect(),
                    },
                    &self.live,
                    Instant::now(),
                    |_, _| false,
                )
                .1
        }

        fn ids(&self) -> Vec<u64> {
            self.records.rows().iter().map(|row| row.id).collect()
        }

        fn agent(&self, id: u64) -> &Agent {
            self.records.get(id).unwrap().agent.as_ref().unwrap()
        }
    }

    fn conversation(id: &str) -> Vec<Event> {
        vec![Event::Conversation {
            pid: PID,
            identity: Identity {
                id: id.into(),
                title: Some(format!("About {id}")),
                restricted: false,
                directory: "/w".into(),
            },
        }]
    }

    fn clear() -> Vec<Event> {
        vec![Event::Clear { pid: PID }]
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
        let view = f.tracker.turn.view();
        f.set("a", Some(false), "done", 1);
        assert!(f.check("a", conversation("x")).is_none());
        assert_eq!(f.tracker.turn.status(), Status::None);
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
        f.check("a", vec![Event::Title(None)]);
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
        f.check("b", vec![]);
        assert_eq!(f.ids(), [1, 2]);
        assert_eq!(f.agent(2).conversation.as_deref(), Some("x"));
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
        f.check("b", vec![Event::Title(Some("Draft".into()))]);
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

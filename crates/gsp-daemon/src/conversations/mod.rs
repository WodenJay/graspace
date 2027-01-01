//! Follows the agent conversations in running terminals.
mod query;
mod tracker;
mod turn;

use crate::{
    backend::{Feed, Live, Terminals},
    records::Store,
};
use gsp_agents::{Conversations, Messages, Parser, Report};
use gsp_core::{Activity, Notification, Session, Status};
use gsp_herdr_client::{Accepted, LiveTerminal};
use std::{
    collections::HashMap,
    io,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use tracker::{Event, Tracker};
pub use turn::View;

type Tagged = (gsp_core::AgentKind, Report);

struct Observer {
    /// None until the terminal can be followed again.
    feed: Option<Feed>,
    recent: u32,
    parser: Parser,
    inbox: Inbox,
    messages: Option<(gsp_core::AgentKind, Box<dyn Messages>)>,
    tracker: Tracker,
    query: query::Query,
}

// The view can outlive the terminal observer when the shell exits.
struct Viewed {
    lease: Weak<()>,
    attention: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    TerminalClosed,
    ReturnedToShell,
}

pub struct Observers {
    pub(crate) conversations: Conversations,
    terminals: HashMap<String, Observer>,
    viewed: HashMap<u64, Viewed>,
    check_at: Option<Instant>,
    // The feeds have moved past these, so both outlive a failed check.
    due: Vec<(String, Vec<Tagged>)>,
    notifications: Vec<Notification>,
    pub exited: Vec<(String, Exit)>,
    pub waiting: HashMap<String, Instant>,
}

impl Observers {
    pub fn new(conversations: Conversations) -> Self {
        Self {
            conversations,
            terminals: HashMap::new(),
            viewed: HashMap::new(),
            check_at: None,
            due: Vec::new(),
            notifications: Vec::new(),
            exited: Vec::new(),
            waiting: HashMap::new(),
        }
    }

    pub fn view(&mut self, session: &Session) -> io::Result<View> {
        let observer = self
            .terminals
            .get_mut(&session.terminal)
            .ok_or(io::ErrorKind::NotFound)?;
        let turn = &mut observer.tracker.turn;
        let attention = matches!(turn.status(), Status::Done | Status::Blocked);
        let view = turn.view();
        self.viewed.retain(|_, v| v.lease.strong_count() > 0);
        self.viewed.entry(session.id).or_insert_with(|| Viewed {
            lease: Arc::downgrade(&view),
            attention,
        });
        Ok(view)
    }

    /// Keep the highest group shown during a view without freezing the actual state.
    pub fn order_sidebar(&mut self, rows: &mut [gsp_core::SessionRow]) {
        use gsp_core::SessionState::*;
        self.viewed.retain(|_, v| v.lease.strong_count() > 0);
        for row in rows.iter() {
            if row.state() == NeedsYou
                && let Some(view) = self.viewed.get_mut(&row.session.id)
            {
                view.attention = true;
            }
        }
        rows.sort_by_key(|row| match self.viewed.get(&row.session.id) {
            Some(view) => u8::from(!view.attention),
            None => match row.state() {
                NeedsYou => 0,
                Working | Idle => 1,
                Ended => 2,
            },
        });
    }

    pub fn activity(
        &self,
        records: &Store,
        session: &Session,
        state: &LiveTerminal,
    ) -> (Status, Activity) {
        let message = state.message.as_deref();
        let (status, since_ms, detail) = match self.terminals.get(&session.terminal) {
            Some(Observer {
                tracker, messages, ..
            }) => {
                let status = tracker.turn.status();
                let since = tracker.turn.since(records, session, state);
                (
                    status,
                    since,
                    messages
                        .as_ref()
                        .and_then(|(_, m)| m.detail(status, message)),
                )
            }
            None => (Status::None, state.since_ms, None),
        };
        let activity = Activity {
            since_ms,
            kind: state.kind.clone(),
            detail: detail.or_else(|| state.kind.clone()),
        };
        (status, activity)
    }

    pub fn attach(&mut self, terminal: &str, feed: Option<Feed>) {
        let observer = Observer {
            feed,
            recent: 0,
            parser: Parser::default(),
            inbox: Default::default(),
            messages: Default::default(),
            tracker: Default::default(),
            query: query::Query::attached(),
        };
        self.terminals.insert(terminal.to_owned(), observer);
    }

    /// Runs on every daemon loop, so it only queries herdr-core, its registry
    /// and the process table once a terminal has something to check.
    pub fn drain(
        &mut self,
        terminals: &impl Terminals,
        records: &mut Store,
        output: &crate::output::Output,
        now: Instant,
    ) -> io::Result<Vec<Notification>> {
        records.flush()?;
        if self.notifications.is_empty() {
            self.check(terminals, records, output, now)?;
            records.flush()?;
        }
        Ok(std::mem::take(&mut self.notifications))
    }

    fn check(
        &mut self,
        terminals: &impl Terminals,
        records: &mut Store,
        output: &crate::output::Output,
        now: Instant,
    ) -> io::Result<()> {
        let periodic = self.check_at.is_none_or(|at| at <= now);
        // Retry the same bounded batch before reading any more output.
        if self.due.is_empty() {
            if periodic {
                self.check_at = Some(now + Duration::from_millis(500));
            }
            self.collect(terminals, records, output, periodic, now);
        }
        let lost = periodic && self.terminals.values().any(|o| o.feed.is_none());
        if self.due.is_empty() && !lost {
            return Ok(());
        }
        let mut live = terminals.live()?;
        let due: Vec<_> = std::mem::take(&mut self.due)
            .into_iter()
            .map(|(terminal, reports)| {
                let row = records.at(&terminal);
                if let (Some(row), Some(state)) = (row, live.get_mut(&terminal))
                    && !self.terminals[&terminal]
                        .query
                        .interactive(terminals, row, state)
                {
                    return (terminal, Vec::new());
                }
                let trust = |(kind, report)| {
                    self.trust(terminals, row?, &live, kind, report)
                        .map(|event| (kind, event))
                };
                let mut events: Vec<_> = reports.into_iter().filter_map(trust).collect();
                if periodic && let (Some(row), Some(state)) = (row, live.get(&terminal)) {
                    self.terminals.get_mut(&terminal).unwrap().query.update(
                        terminals,
                        &self.conversations,
                        row,
                        state,
                        &mut events,
                    );
                }
                (terminal, events)
            })
            .collect();
        if !due.is_empty() {
            records.observe(|records| {
                for (terminal, events) in due {
                    let observer = self.terminals.get_mut(&terminal).unwrap();

                    let messages = &mut observer.messages;
                    self.notifications.extend(observer.tracker.check(
                        records,
                        &terminal,
                        events,
                        &live,
                        now,
                        |row| {
                            let kind = row.agent.as_ref().map(|a| a.kind);
                            if messages.as_ref().map(|m| m.0) != kind {
                                *messages = kind
                                    .and_then(|k| Some((k, self.conversations.get(k)?.messages())));
                            }
                            messages.as_mut().is_some_and(|(_, m)| m.sent(row))
                        },
                    ));
                    if let Some(agent) = records.at(&terminal).and_then(|r| r.agent.as_ref()) {
                        match live.get(&terminal) {
                            None => self.exited.push((terminal, Exit::TerminalClosed)),
                            Some(state)
                                if state.at_root == Some(true)
                                    && let gsp_core::Launch::InShell(pid) = agent.launch
                                    && !terminals.alive(pid)
                                    && !agent
                                        .reporter
                                        .is_some_and(|p| p != pid && terminals.alive(p)) =>
                            {
                                self.exited.push((terminal, Exit::ReturnedToShell));
                                observer.tracker.turn.reset();
                                observer.messages = None;
                            }
                            _ => {}
                        }
                    }
                }
            });
        }
        for (terminal, exit) in &self.exited {
            if *exit == Exit::TerminalClosed {
                self.terminals.remove(terminal);
            }
        }
        if lost {
            self.terminals.retain(|terminal, observer| {
                if observer.feed.is_none() {
                    if !live.contains_key(terminal) || records.at(terminal).is_none() {
                        return false;
                    }
                    // The connection can break while the terminal runs on.
                    observer.parser = Parser::default();
                    if let Ok(feed) = terminals.follow(terminal) {
                        observer.query = query::Query::attached();
                        observer.feed = Some(feed);
                    }
                }
                true
            });
        }
        Ok(())
    }

    fn collect(
        &mut self,
        terminals: &impl Terminals,
        records: &Store,
        output: &crate::output::Output,
        periodic: bool,
        now: Instant,
    ) {
        let mut accepted = None;
        for (terminal, observer) in &mut self.terminals {
            let Some(row) = records.at(terminal) else {
                observer.feed = None;
                continue;
            };
            let reports = observer.poll(row, output);
            let reports = observer.inbox.confirm(reports, periodic, now, |report| {
                let registry = accepted.get_or_insert_with(|| terminals.accepted());
                accepted_offset(registry, terminal, report)
            });
            if !reports.is_empty()
                || (periodic && (row.agent.is_some() || observer.query.due()))
                || observer.tracker.due(now)
            {
                self.due.push((terminal.clone(), reports));
            }
        }
    }

    /// herdr-core has confirmed the report by now. Look for its conversation
    /// on disk only if the process in the foreground sent it.
    fn trust(
        &self,
        terminals: &impl Terminals,
        row: &Session,
        live: &Live,
        kind: gsp_core::AgentKind,
        report: Report,
    ) -> Option<Event> {
        let in_foreground = |pid| {
            live.get(&row.terminal)
                .and_then(|terminal| terminal.foreground_pid)
                .is_some_and(|foreground| terminals.runs_under(pid, foreground))
        };
        match report {
            Report::Title(name) => Some(Event::Title(name)),
            // Direct launches have keyed titles. A window title may already
            // describe a different, still idle conversation.
            Report::ShellTitle(_)
                if row
                    .agent
                    .as_ref()
                    .is_some_and(|a| a.launch == gsp_core::Launch::Direct) =>
            {
                None
            }
            Report::Activity { id, title, working } => {
                let state = live.get(&row.terminal)?;
                let command = gsp_agents::adapter(kind).ok()?.required_commands()[0];
                if state.app.as_deref() != Some(command) {
                    return None;
                }
                // A shell launch may have multiple tabs; only show its terminal title.
                if row
                    .agent
                    .as_ref()
                    .is_none_or(|a| a.launch != gsp_core::Launch::Direct)
                {
                    return Some(Event::Activity {
                        id: None,
                        title: None,
                        working,
                    });
                }
                Some(Event::Activity { id, title, working })
            }
            Report::TerminalTitle(name) | Report::ShellTitle(name) => {
                if row.agent.is_none() {
                    let state = live.get(&row.terminal)?;
                    let program = state
                        .command
                        .as_deref()
                        .and_then(|s| std::path::Path::new(s).file_name()?.to_str())
                        .unwrap_or_default();
                    if !gsp_agents::adapter(kind)
                        .ok()?
                        .recognizes(program, state.app.as_deref())
                    {
                        return None;
                    }
                }
                Some(Event::Title(Some(name)))
            }
            Report::Clear { pid, .. } => in_foreground(pid).then_some(Event::Clear { pid }),
            Report::Resume { pid, resume, .. } => {
                if !in_foreground(pid) {
                    return None;
                }
                let identity = self
                    .conversations
                    .get(kind)?
                    .identify(&row.workspace, &resume);
                Some(match identity {
                    Some(identity) => Event::Conversation { pid, identity },
                    // The first report can precede the next process scan.
                    None if row.agent.as_ref().is_some_and(|a| a.kind == kind)
                        || query::recognized(live.get(&row.terminal)?)
                            .is_some_and(|a| a.kind() == kind) =>
                    {
                        Event::Unverified
                    }
                    None => return None,
                })
            }
        }
    }
}

impl Observer {
    fn poll(&mut self, row: &Session, output: &crate::output::Output) -> Vec<Tagged> {
        let mut reports = Vec::new();
        let Some(feed) = &mut self.feed else {
            return reports;
        };
        for _ in 0..64 {
            match feed() {
                Ok(Some(data)) => {
                    self.query.changed = true;
                    // ED 3 erases saved lines, unlike ED 2 used by redraws.
                    // The sequence may straddle two observer frames.
                    if row.agent.is_none() {
                        for &byte in &data {
                            self.recent = (self.recent << 8) | u32::from(byte);
                            if self.recent == u32::from_be_bytes(*b"\x1b[3J") {
                                output.clear_scrollback(row.id);
                            }
                        }
                    }
                    self.parser.feed(&data, row, |report| reports.push(report))
                }
                Ok(None) => break,
                Err(_) => {
                    self.feed = None;
                    break;
                }
            }
        }
        reports
    }
}

/// Reports that herdr-core has yet to confirm.
#[derive(Default)]
struct Inbox {
    pending: Vec<(Instant, Tagged)>,
    offset: u64,
}

impl Inbox {
    /// Keeps the reports that herdr-core accepted. Its registry writer runs
    /// asynchronously, so give a matching report a bounded retry without
    /// blocking other terminals or the GUI.
    fn confirm(
        &mut self,
        events: Vec<Tagged>,
        retry: bool,
        now: Instant,
        mut offset: impl FnMut(&Report) -> Option<u64>,
    ) -> Vec<Tagged> {
        let mut reports = Vec::new();
        if events.is_empty() && !retry {
            return reports;
        }
        let pending = std::mem::take(&mut self.pending);
        let events = events.into_iter().map(|event| (now, event));
        for (since, event) in pending.into_iter().chain(events) {
            if matches!(
                event.1,
                Report::Title(_)
                    | Report::TerminalTitle(_)
                    | Report::ShellTitle(_)
                    | Report::Activity { .. }
            ) {
                reports.push(event);
            } else if let Some(offset) = offset(&event.1) {
                if offset > self.offset {
                    self.offset = offset;
                    reports.push(event);
                }
            } else if now.duration_since(since) < Duration::from_secs(1) {
                if self.pending.len() == 16 {
                    self.pending.remove(0);
                }
                self.pending.push((since, event));
            }
        }
        reports
    }
}

fn accepted_offset(registry: &Accepted, terminal: &str, report: &Report) -> Option<u64> {
    let (pid, time, command) = match report {
        Report::Resume { pid, time, resume } => {
            (pid, time, Some((&resume.argv[..], resume.cwd.as_path())))
        }
        Report::Clear { pid, time } => (pid, time, None),
        Report::Title(_)
        | Report::TerminalTitle(_)
        | Report::ShellTitle(_)
        | Report::Activity { .. } => return None,
    };
    registry.offset(terminal, *pid, *time, command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_briefly_for_herdr_core_to_confirm_a_report_once() {
        let clear = || {
            vec![(
                gsp_agents::DEFAULT.kind(),
                Report::Clear { pid: 1, time: 0 },
            )]
        };
        let start = Instant::now();
        let mut inbox = Inbox::default();
        let mut confirm = |events, after, offset: Option<u64>| {
            let now = start + Duration::from_millis(after);
            inbox.confirm(events, true, now, |_| offset).len()
        };
        assert_eq!(confirm(clear(), 0, None), 0);
        assert_eq!(confirm(vec![], 500, Some(7)), 1);
        assert_eq!(confirm(clear(), 600, Some(7)), 0, "replayed");
        assert_eq!(confirm(clear(), 700, None), 0);
        assert_eq!(confirm(vec![], 1700, None), 0, "gives up");
        assert_eq!(confirm(vec![], 1800, Some(9)), 0);
    }
}

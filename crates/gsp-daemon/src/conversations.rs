use gsp_agents::{Parser, Report};
use gsp_core::{Agent, Launch, Organization, Session, Status};
use gsp_herdr_client::{Accepted, Connection, LiveTerminal, Output, Viewer};
use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

type Live = HashMap<String, LiveTerminal>;
struct Observer {
    viewer: Viewer,
    parser: Parser,
    pending: Vec<(Instant, Report)>,
    offset: u64,
    messages: gsp_agents::Messages,
    clear: Option<Instant>,
    child_seen: bool,
    status: Status,
    viewed: Weak<()>,
}
#[derive(Default)]
pub struct Observers {
    terminals: HashMap<String, Observer>,
    check_at: Option<Instant>,
    pub notifications: std::collections::VecDeque<gsp_core::Notification>,
}
impl Observers {
    pub fn viewing(&mut self, session: &Session) -> io::Result<Arc<()>> {
        let observer = self
            .terminals
            .get_mut(&session.terminal)
            .ok_or(io::ErrorKind::NotFound)?;
        if observer.status == Status::Done {
            observer.status = Status::None;
        }
        let view = observer.viewed.upgrade().unwrap_or_default();
        observer.viewed = Arc::downgrade(&view);
        Ok(view)
    }
    pub fn status(&self, session: &Session) -> Status {
        self.terminals
            .get(&session.terminal)
            .map_or(Status::None, |observer| observer.status)
    }
    pub fn attach(&mut self, socket: &Path, terminal: &str) -> io::Result<()> {
        let viewer = Connection::connect(socket)?.observe(terminal)?;
        self.terminals.insert(
            terminal.to_owned(),
            Observer {
                viewer,
                parser: Parser::default(),
                pending: Vec::new(),
                offset: 0,
                messages: Default::default(),
                clear: None,
                child_seen: false,
                status: Status::None,
                viewed: Weak::new(),
            },
        );
        Ok(())
    }
    pub fn drain(
        &mut self,
        backend: &super::backend::Backend,
        sessions: &mut Vec<Session>,
        organization: &mut Organization,
        persist: &impl Fn(&[Session], &Organization) -> io::Result<()>,
    ) -> io::Result<()> {
        let now = Instant::now();
        let check = self.check_at.is_none_or(|at| at <= now);
        if check {
            self.check_at = Some(now + Duration::from_millis(500));
        }
        let mut snapshot = None;
        let mut accepted = None;
        let mut closed = Vec::new();
        for (terminal, observer) in &mut self.terminals {
            let Some(row) = sessions.iter().find(|s| s.terminal == *terminal) else {
                closed.push(terminal.clone());
                continue;
            };
            let mut reports = Vec::new();
            for _ in 0..64 {
                match observer.viewer.poll() {
                    Ok(Some(Output::Bytes(data))) => {
                        observer
                            .parser
                            .feed(&data, &row.workspace, |r| reports.push(r))
                    }
                    Ok(None) => break,
                    _ => {
                        closed.push(terminal.clone());
                        break;
                    }
                }
            }
            // The registry writer runs asynchronously. Give a matching report
            // a bounded retry without blocking other terminals or the GUI.
            if !reports.is_empty() || (check && !observer.pending.is_empty()) {
                let mut events = std::mem::take(&mut observer.pending);
                events.extend(reports.drain(..).map(|event| (now, event)));
                for (since, event) in events {
                    if matches!(event, Report::Title(_)) {
                        reports.push(event);
                        continue;
                    }
                    let registry = accepted.get_or_insert_with(|| {
                        Accepted::read(&backend.instance).unwrap_or_default()
                    });
                    if let Some(offset) = verified_offset(registry, row, &event) {
                        if offset > observer.offset {
                            observer.offset = offset;
                            reports.push(event);
                        }
                    } else if now.duration_since(since) < Duration::from_secs(1) {
                        if observer.pending.len() == 16 {
                            observer.pending.remove(0);
                        }
                        observer.pending.push((since, event));
                    }
                }
            }
            let check_agent = check && row.agent.is_some();
            if reports.is_empty() && !check_agent && observer.clear.is_none_or(|at| at > now) {
                continue;
            }
            if snapshot.is_none() {
                snapshot = Some(Connection::connect(&backend.socket)?.live_terminals()?);
            }
            let live = snapshot.as_ref().unwrap();
            for report in reports.into_iter().map(Some).chain([None]) {
                let mut next = sessions.clone();
                let index = next
                    .iter()
                    .position(|row| row.terminal == *terminal)
                    .unwrap();
                let mut activity = false;
                if let Some(report) = report {
                    observer.apply(&mut next, index, report, live);
                    if let Some(active) = next.iter().find(|row| row.terminal == *terminal)
                        && active.id != sessions[index].id
                    {
                        // Another terminal's turn numbers say nothing about this one.
                        organization.completed.remove(&active.id);
                    }
                } else {
                    let terminal = live.get(terminal);
                    observer.foreground(&mut next, index, terminal);
                    // A delayed /new can transfer this terminal to a fresh row.
                    let index = if next[index].terminal.is_empty() {
                        next.len() - 1
                    } else {
                        index
                    };
                    let row = &next[index];
                    let previous = observer.status;
                    let finished = observer.update(row, terminal, organization);
                    activity = observer.messages.sent(row) || finished;
                    if observer.viewed.strong_count() == 0
                        && (finished
                            || (observer.status == Status::Blocked && previous != Status::Blocked))
                    {
                        let title = organization
                            .label(row.id)
                            .name
                            .or_else(|| row.agent.as_ref()?.title.clone())
                            .unwrap_or_else(|| "New session".into());
                        self.notifications.push_back(gsp_core::Notification {
                            session: row.id,
                            title,
                            status: observer.status,
                        });
                    }
                    if activity {
                        next[index..].rotate_left(1);
                    }
                }
                if activity || next != *sessions {
                    if sessions.len() != next.len() {
                        organization.follow_conversation(sessions[index].id, &next);
                    }
                    if let Some(active) = next.iter().find(|row| row.terminal == *terminal) {
                        if activity || active.id != sessions[index].id {
                            organization.touch(active.id);
                        }
                        organization.set_archived(active.id, false);
                    }
                    persist(&next, organization)?;
                    *sessions = next;
                }
            }
        }
        for terminal in closed {
            self.terminals.remove(&terminal);
        }
        Ok(())
    }
}
impl Observer {
    fn update(
        &mut self,
        row: &Session,
        live: Option<&LiveTerminal>,
        organization: &mut Organization,
    ) -> bool {
        let state = live
            .filter(|_| {
                row.agent
                    .as_ref()
                    .is_some_and(|a| a.launch != Launch::Returned)
            })
            .and_then(|t| t.status.as_deref())
            .map_or(Status::None, |state| gsp_agents::DEFAULT.status(state));
        self.status = state;
        let Some(terminal) = live.filter(|_| state == Status::Done) else {
            return false;
        };
        // A reattached viewer sees the current turn, not necessarily a new one.
        let turn = terminal.turn;
        if let Some(done) = organization.completed.get(&row.id)
            && done.turn == turn
        {
            if !done.unread {
                self.status = Status::None;
            }
            return false;
        }
        let unread = self.viewed.strong_count() == 0;
        if !unread {
            self.status = Status::None;
        }
        organization
            .completed
            .insert(row.id, gsp_core::Completion { turn, unread });
        true
    }
    fn apply(&mut self, rows: &mut Vec<Session>, mut index: usize, report: Report, live: &Live) {
        let row = &rows[index];
        let Some(terminal) = live.get(&row.terminal) else {
            return;
        };
        // A shell can echo agent titles and reports, even with its own PID.
        if !row
            .agent
            .as_ref()
            .is_some_and(|a| a.launch == Launch::Direct)
            && terminal.at_root != Some(false)
        {
            return;
        }
        if let Report::Identity { pid, .. } | Report::Clear { pid, .. } = &report
            && !terminal
                .foreground_pid
                .is_some_and(|foreground| belongs_to(*pid, foreground))
        {
            return;
        }
        if let Report::Clear { pid, .. } = report {
            // Both /new and /quit clear the resume command. Let exit win.
            if rows[index]
                .agent
                .as_ref()
                .is_some_and(|a| a.reporter == Some(pid))
            {
                self.clear = Some(Instant::now() + Duration::from_millis(900));
            }
            return;
        }
        if rows[index]
            .agent
            .as_ref()
            .is_some_and(|a| a.launch == Launch::Returned)
        {
            leave(rows, index, Agent::default());
            index = rows.len() - 1;
        }
        let agent = rows[index].agent.get_or_insert_with(|| Agent {
            launch: Launch::InShell,
            ..Default::default()
        });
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
                identify(rows, index, incoming, live);
            }
            Report::Clear { .. } => unreachable!(),
        }
    }
    fn foreground(&mut self, rows: &mut Vec<Session>, index: usize, live: Option<&LiveTerminal>) {
        let Some(agent) = &mut rows[index].agent else {
            return;
        };
        if agent.launch == Launch::InShell {
            match live.and_then(|t| t.at_root) {
                Some(false) => self.child_seen = true,
                Some(true) if self.child_seen => {
                    self.child_seen = false;
                    self.clear = None;
                    agent.launch = Launch::Returned;
                    agent.duplicate = None;
                    agent.reporter = None;
                }
                _ => (),
            }
        }
        if self.clear.is_some_and(|at| at <= Instant::now()) {
            self.clear = None;
            if live.is_some() {
                let reporter = agent.reporter;
                leave(
                    rows,
                    index,
                    Agent {
                        reporter,
                        ..Default::default()
                    },
                );
            }
        }
    }
}
fn verified_offset(registry: &Accepted, row: &Session, event: &Report) -> Option<u64> {
    match event {
        Report::Identity {
            pid, time, argv, ..
        } => registry.offset(&row.terminal, *pid, *time, Some((argv, &row.workspace))),
        Report::Clear { pid, time } => registry.offset(&row.terminal, *pid, *time, None),
        Report::Title(_) => None,
    }
}

// A shell may report a launcher rather than its child. This checks the
// process tree, not the authenticity of bytes written to the terminal.
fn belongs_to(reporter: u32, foreground: u32) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    if reporter == foreground {
        return true;
    }
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, ProcessRefreshKind::new());
    let mut current = Pid::from_u32(reporter);
    for _ in 0..32 {
        let Some(parent) = system.process(current).and_then(|p| p.parent()) else {
            return false;
        };
        if parent.as_u32() == foreground {
            return true;
        }
        current = parent;
    }
    false
}

pub fn next_id(rows: &[Session]) -> u64 {
    rows.iter().map(|s| s.id).max().unwrap_or(0) + 1
}
fn leave(rows: &mut Vec<Session>, index: usize, mut agent: Agent) {
    let id = next_id(rows);
    let old = &mut rows[index];
    if old
        .agent
        .as_ref()
        .is_some_and(|a| a.launch != Launch::Direct)
    {
        agent.launch = Launch::InShell;
    }
    let workspace = old.workspace.clone();
    let terminal = std::mem::take(&mut old.terminal);
    rows.push(Session {
        id,
        workspace,
        terminal,
        agent: Some(agent),
    });
}
fn identify(rows: &mut Vec<Session>, index: usize, mut incoming: Agent, live: &Live) {
    let current = rows[index].agent.as_ref().unwrap();
    let provisional = current.conversation.is_none();
    if let Some(target) = rows.iter().position(|row| {
        row.agent
            .as_ref()
            .is_some_and(|a| a.conversation == incoming.conversation)
    }) {
        if target != index && live.contains_key(&rows[target].terminal) {
            let id = rows[target].id;
            rows[index].agent.as_mut().unwrap().duplicate = Some(id);
            return;
        }
        let mut matched = rows[target].clone();
        incoming.title = matched.agent.and_then(|a| a.title).or(incoming.title);
        matched.agent = Some(incoming);
        // Confirming the resumed identity is not new activity.
        if target == index {
            rows[index] = matched;
            return;
        }
        matched.terminal = std::mem::take(&mut rows[index].terminal);
        let source = rows[index].id;
        rows.retain(|r| r.id != matched.id && (!provisional || r.id != source));
        rows.push(matched);
    } else if provisional {
        incoming.title = current.title.clone().or(incoming.title);
        rows[index].agent = Some(incoming);
    } else {
        leave(rows, index, incoming);
    }
}

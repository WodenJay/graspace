//! Follows the agent conversations in running terminals.
mod tracker;

use crate::{
    backend::{Backend, Live},
    records::Store,
};
use gsp_agents::{Messages, Parser, Report};
use gsp_core::{Notification, Session, Status};
use gsp_herdr_client::{Accepted, Output, Viewer};
use std::{
    collections::HashMap,
    io,
    time::{Duration, Instant},
};
use tracker::Tracker;
pub use tracker::View;

struct Observer {
    viewer: Viewer,
    recent: u32,
    parser: Parser,
    inbox: Inbox,
    messages: Messages,
    tracker: Tracker,
}

#[derive(Default)]
struct Batch {
    due: Vec<(String, Vec<Report>)>,
    closed: Vec<String>,
}

impl Batch {
    fn ready(&mut self, live: impl FnOnce() -> io::Result<Live>) -> io::Result<(Self, Live)> {
        let live = if self.due.is_empty() {
            Live::default()
        } else {
            live()?
        };
        Ok((std::mem::take(self), live))
    }
}

#[derive(Default)]
pub struct Observers {
    terminals: HashMap<String, Observer>,
    check_at: Option<Instant>,
    notifications: Vec<Notification>,
    batch: Batch,
}

impl Observers {
    pub fn view(&mut self, session: &Session) -> io::Result<View> {
        let observer = self
            .terminals
            .get_mut(&session.terminal)
            .ok_or(io::ErrorKind::NotFound)?;
        Ok(observer.tracker.view())
    }

    pub fn status(&self, session: &Session) -> Status {
        self.terminals
            .get(&session.terminal)
            .map_or(Status::None, |observer| observer.tracker.status())
    }

    pub fn detail(
        &self,
        session: &Session,
        status: Status,
        message: Option<&str>,
    ) -> Option<String> {
        self.terminals
            .get(&session.terminal)?
            .messages
            .detail(status, message)
    }

    pub fn attach(&mut self, backend: &Backend, terminal: &str) -> io::Result<()> {
        let observer = Observer {
            viewer: backend.observe(terminal)?,
            recent: 0,
            parser: Parser::default(),
            inbox: Default::default(),
            messages: Default::default(),
            tracker: Default::default(),
        };
        self.terminals.insert(terminal.to_owned(), observer);
        Ok(())
    }

    /// Runs on every daemon loop, so it only queries herdr-core, its registry
    /// and the process table once a terminal has something to check.
    pub fn drain(
        &mut self,
        backend: &Backend,
        records: &mut Store,
        output: &crate::output::Output,
    ) -> io::Result<Vec<Notification>> {
        records.flush()?;
        if !self.notifications.is_empty() {
            return Ok(std::mem::take(&mut self.notifications));
        }
        let now = Instant::now();
        // Retry the same bounded batch before reading any more viewer output.
        if self.batch.due.is_empty() {
            self.collect(backend, records, output, now);
        }
        let (Batch { mut due, closed }, live) = self.batch.ready(|| backend.live())?;
        if !due.is_empty() {
            for (terminal, reports) in &mut due {
                reports.retain_mut(|report| {
                    from_foreground(report, terminal, &live)
                        && records
                            .at(terminal)
                            .is_some_and(|row| report.validate(&row.workspace))
                });
            }
            records.observe(|records| {
                for (terminal, reports) in due {
                    let observer = self.terminals.get_mut(&terminal).unwrap();
                    let messages = &mut observer.messages;
                    self.notifications.extend(observer.tracker.check(
                        records,
                        &terminal,
                        reports,
                        &live,
                        now,
                        |row| messages.sent(row),
                    ));
                }
            });
        }
        for terminal in closed {
            self.terminals.remove(&terminal);
        }
        records.flush()?;
        Ok(std::mem::take(&mut self.notifications))
    }

    fn collect(
        &mut self,
        backend: &Backend,
        records: &Store,
        output: &crate::output::Output,
        now: Instant,
    ) {
        let check = self.check_at.is_none_or(|at| at <= now);
        if check {
            self.check_at = Some(now + Duration::from_millis(500));
        }
        let mut accepted = None;
        let Batch { closed, due } = &mut self.batch;
        for (terminal, observer) in &mut self.terminals {
            let Some(row) = records.at(terminal) else {
                closed.push(terminal.clone());
                continue;
            };
            let (events, open) = observer.poll(row, output);
            if !open {
                closed.push(terminal.clone());
            }
            let reports = observer
                .inbox
                .confirm(row, events, check, now, |row, event| {
                    let registry = accepted.get_or_insert_with(|| backend.accepted());
                    verified_offset(registry, row, event)
                });
            if !reports.is_empty() || (check && row.agent.is_some()) || observer.tracker.due(now) {
                due.push((terminal.clone(), reports));
            }
        }
    }
}

impl Observer {
    /// Also tells whether the terminal can still report more.
    fn poll(&mut self, row: &Session, output: &crate::output::Output) -> (Vec<Report>, bool) {
        let mut reports = Vec::new();
        for _ in 0..64 {
            match self.viewer.poll() {
                Ok(Some(Output::Bytes(data))) => {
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
                    self.parser
                        .feed(&data, &row.workspace, |report| reports.push(report))
                }
                Ok(None) => break,
                _ => return (reports, false),
            }
        }
        (reports, true)
    }
}

/// Reports that herdr-core has yet to confirm.
#[derive(Default)]
struct Inbox {
    pending: Vec<(Instant, Report)>,
    offset: u64,
}

impl Inbox {
    /// Keeps the reports that herdr-core accepted. Its registry writer runs
    /// asynchronously, so give a matching report a bounded retry without
    /// blocking other terminals or the GUI.
    fn confirm(
        &mut self,
        row: &Session,
        events: Vec<Report>,
        retry: bool,
        now: Instant,
        mut offset: impl FnMut(&Session, &Report) -> Option<u64>,
    ) -> Vec<Report> {
        let mut reports = Vec::new();
        if events.is_empty() && !retry {
            return reports;
        }
        let pending = std::mem::take(&mut self.pending);
        let events = events.into_iter().map(|event| (now, event));
        for (since, event) in pending.into_iter().chain(events) {
            if matches!(event, Report::Title(_)) {
                reports.push(event);
            } else if let Some(offset) = offset(row, &event) {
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

fn from_foreground(report: &Report, terminal: &str, live: &Live) -> bool {
    let (Report::Identity { pid, .. } | Report::Clear { pid, .. }) = report else {
        return true;
    };
    live.get(terminal)
        .and_then(|terminal| terminal.foreground_pid)
        .is_some_and(|foreground| belongs_to(*pid, foreground))
}

fn verified_offset(registry: &Accepted, row: &Session, event: &Report) -> Option<u64> {
    match event {
        Report::Identity {
            pid,
            time,
            argv,
            reported_cwd,
            ..
        } => registry.offset(&row.terminal, *pid, *time, Some((argv, reported_cwd))),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_failure_keeps_the_last_report_of_a_closed_viewer() {
        let mut batch = Batch::default();
        batch.closed.push("a".into());
        batch
            .due
            .push(("a".into(), vec![Report::Title(Some("last".into()))]));
        assert!(batch.ready(|| Err(io::ErrorKind::TimedOut.into())).is_err());
        let (retry, _) = batch.ready(|| Ok(Live::default())).unwrap();
        assert_eq!(retry.closed, ["a"]);
        assert!(matches!(&retry.due[0].1[..], [Report::Title(Some(title))] if title == "last"));
    }

    #[test]
    fn waits_briefly_for_herdr_core_to_confirm_a_report_once() {
        let row = Session {
            id: 1,
            workspace_id: 0,
            workspace: "/w".into(),
            terminal: "a".into(),
            agent: None,
        };
        let clear = || vec![Report::Clear { pid: 1, time: 0 }];
        let start = Instant::now();
        let mut inbox = Inbox::default();
        let mut confirm = |events, after, offset: Option<u64>| {
            let now = start + Duration::from_millis(after);
            inbox.confirm(&row, events, true, now, |_, _| offset).len()
        };
        assert_eq!(confirm(clear(), 0, None), 0);
        assert_eq!(confirm(vec![], 500, Some(7)), 1);
        assert_eq!(confirm(clear(), 600, Some(7)), 0, "replayed");
        assert_eq!(confirm(clear(), 700, None), 0);
        assert_eq!(confirm(vec![], 1700, None), 0, "gives up");
        assert_eq!(confirm(vec![], 1800, Some(9)), 0);
    }
}

//! How a terminal ends: on its own, back at its shell, archived, removed or
//! with the daemon. A row that stays needs its output saved while the address
//! is still valid, and must not offer to resume an unused agent.
use super::*;
use crate::backend::Live;
use gsp_agents::Conversations;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    TerminalClosed,
    ReturnedToShell,
}

/// What is left to do for terminals that ended. Survives a failed check.
pub struct Endings {
    pub output: Output,
    exited: HashMap<String, Exit>,
    /// Unused agents whose last screen has until then to appear.
    waiting: HashMap<String, Instant>,
}

impl Endings {
    pub fn new(output: Output) -> Self {
        Self {
            output,
            exited: HashMap::new(),
            waiting: HashMap::new(),
        }
    }

    pub fn exited(&mut self, terminal: String, exit: Exit) {
        self.exited.insert(terminal, exit);
    }

    /// Only for rows whose terminal has ended, before `change` clears the address.
    pub(super) fn close(
        &mut self,
        records: &mut Store,
        conversations: &Conversations,
        rows: &[Session],
        change: impl FnOnce(&mut Records),
    ) -> io::Result<()> {
        for row in rows {
            self.output.keep(row);
        }
        let unused: Vec<_> = rows
            .iter()
            .filter(|row| conversations.unused(row))
            .map(|row| row.id)
            .collect();
        records.change(|r| {
            for id in unused {
                r.drop_agent(id);
            }
            change(r);
        })
    }
}

impl<B: Terminals> Sessions<B> {
    /// One terminal that cannot be stopped must not hold up the others.
    pub(super) fn settle(&mut self, now: Instant, shell: Option<&Path>) -> io::Result<()> {
        let mut result = Ok(());
        for (terminal, exit) in std::mem::take(&mut self.endings.exited) {
            if let Err(error) = self.end(&terminal, exit, now) {
                // The next check finds a shell at its prompt again, unless the
                // user has started something in it.
                if exit == Exit::TerminalClosed {
                    self.endings.exited.insert(terminal, exit);
                }
                result = Err(error);
            }
        }
        // herdr-core may publish the snapshot just after removing the PTY.
        // Retain its address without blocking unrelated sessions.
        let mut waiting = std::mem::take(&mut self.endings.waiting);
        waiting.retain(|terminal, deadline| {
            let Some(row) = self.records.at(terminal) else {
                return false;
            };
            self.endings.output.keep(row);
            if now < *deadline && !self.endings.output.copied(row) {
                return true;
            }
            // Failed launches leave the ended row available for New shell.
            let _ = self.reopen(row.id, true, shell);
            false
        });
        self.endings.waiting = waiting;
        result
    }

    fn end(&mut self, terminal: &str, exit: Exit, now: Instant) -> io::Result<()> {
        let Some(row) = self.records.at(terminal) else {
            return Ok(());
        };
        if self.observers.conversations.unused(row) {
            let id = row.id;
            let direct = row
                .agent
                .as_ref()
                .is_some_and(|a| a.launch == gsp_core::Launch::Direct);
            self.records.change(|r| r.drop_agent(id))?;
            if direct {
                let deadline = now + Duration::from_secs(1);
                self.endings.waiting.insert(terminal.into(), deadline);
            }
        } else if exit == Exit::ReturnedToShell {
            let mut shell = row.clone();
            shell.agent = None;
            self.stop_terminal(&shell, true)?;
            self.endings.output.keep(row);
        }
        Ok(())
    }

    /// False if it has ongoing work and the user has yet to confirm.
    pub(super) fn stop_terminal(&self, row: &Session, confirmed: bool) -> io::Result<bool> {
        let Some(live) = self.backend.live()?.remove(&row.terminal) else {
            return Ok(true);
        };
        // Stop what was checked, not what a later look would find.
        let foreground = Foreground::read(&self.backend, row, &live);
        if !confirmed && foreground.busy(row, &live) {
            return Ok(false);
        }
        self.backend.stop_session(row, &live, foreground)?;
        Ok(true)
    }

    pub fn stop(&mut self) -> io::Result<()> {
        self.records.change(|r| r.expire())?;
        self.backend.stop(self.records.rows())?;
        let rows = self.list();
        self.endings.close(
            &mut self.records,
            &self.observers.conversations,
            &rows,
            Records::forget_terminals,
        )
    }

    pub(super) fn keep_ended(&mut self) {
        self.endings
            .output
            .tick(self.records.rows(), || self.backend.live());
    }

    pub(super) fn refresh(&mut self) -> io::Result<Live> {
        let live = self.backend.live()?;
        for row in self.records.rows() {
            if !live.contains_key(&row.terminal) {
                self.endings.output.keep(row);
            }
        }
        Ok(live)
    }

    /// False asks the caller to confirm stopping ongoing work.
    pub fn archive(&mut self, target: ListTarget, confirmed: bool) -> io::Result<bool> {
        let rows = self.target_rows(target)?;
        let live = match target {
            ListTarget::Session(_) => None,
            ListTarget::Workspace(_) => {
                let live = self.backend.live()?;
                if !confirmed && rows.iter().any(|r| live.contains_key(&r.terminal)) {
                    return Ok(false);
                }
                Some(live)
            }
        };
        for row in &rows {
            if live
                .as_ref()
                .is_none_or(|list| list.contains_key(&row.terminal))
                && !self.stop_terminal(row, confirmed)?
            {
                return Ok(false);
            }
        }
        self.endings.close(
            &mut self.records,
            &self.observers.conversations,
            &rows,
            |r| match target {
                ListTarget::Session(id) => r.archive(id),
                ListTarget::Workspace(id) => r.archive_workspace(id),
            },
        )?;
        Ok(true)
    }

    fn target_rows(&self, target: ListTarget) -> io::Result<Vec<Session>> {
        let id = match target {
            ListTarget::Workspace(id) => id,
            ListTarget::Session(id) => return Ok(vec![self.records.get(id)?.clone()]),
        };
        if id == gsp_core::PLAYGROUND {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.records.workspace(id)?;
        Ok(self
            .records
            .rows()
            .iter()
            .filter(|r| r.workspace_id == id)
            .cloned()
            .collect())
    }

    pub fn remove(&mut self, target: ListTarget, confirmed: bool) -> io::Result<Removal> {
        let rows = self.target_rows(target)?;
        if let ListTarget::Session(_) = target
            && rows[0].agent.is_some()
            && !self.backend.live()?.contains_key(&rows[0].terminal)
        {
            self.endings.output.keep(&rows[0]);
            self.records
                .change(|r| r.remove(target, Some(std::time::Instant::now())))?;
            return Ok(Removal::Undo);
        }
        if !confirmed {
            return Ok(Removal::Confirm);
        }
        let live = self.backend.live()?;
        for row in &rows {
            if live.contains_key(&row.terminal) {
                self.stop_terminal(row, true)?;
            }
        }
        self.records.change(|r| r.remove(target, None))?;
        Ok(Removal::Done)
    }
}

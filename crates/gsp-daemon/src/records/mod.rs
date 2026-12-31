//! What Graspace remembers about sessions between runs.
mod format;
mod organization;
pub(crate) use organization::directory_key;

use gsp_core::{Agent, Label, Launch, Organize, Session, SessionRow, Sidebar};
use organization::{Completion, Organization};
use std::{fs, io, ops::Deref, path::Path, path::PathBuf};

/// Read freely, but edit only through [`Store::change`].
pub struct Store {
    path: PathBuf,
    records: Records,
}

impl Deref for Store {
    type Target = Records;
    fn deref(&self) -> &Records {
        &self.records
    }
}

impl Store {
    pub fn load(home: &Path) -> io::Result<Self> {
        let path = home.join("sessions");
        let records = match fs::read(&path) {
            Ok(bytes) => match format::decode(&bytes)? {
                Some(records) => records,
                None => {
                    fs::remove_file(&path)?;
                    Records::default()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Records::default(),
            Err(e) => return Err(e),
        };
        Ok(Self { path, records })
    }

    /// An edit takes effect only once it is on disk. If it or the save fails,
    /// the records stay as they were.
    pub fn change<T>(&mut self, edit: impl FnOnce(&mut Records) -> T) -> io::Result<T> {
        self.try_change(|records| Ok(edit(records)))
    }

    pub fn try_change<T>(
        &mut self,
        edit: impl FnOnce(&mut Records) -> io::Result<T>,
    ) -> io::Result<T> {
        let mut next = self.records.clone();
        let value = edit(&mut next)?;
        if next != self.records {
            crate::save(&self.path, format::encode(&next)?)?;
            let retained: std::collections::HashSet<_> =
                next.rows().iter().map(|row| row.id).collect();
            for old in self.records.rows() {
                if !retained.contains(&old.id) {
                    crate::output::remove(self.path.parent().unwrap(), old.id);
                }
            }
            self.records = next;
        }
        Ok(value)
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Records {
    // Least recently active first.
    rows: Vec<Session>,
    organization: Organization,
}

/// Moves a session to a terminal that was just launched for it.
pub fn relaunch(session: &mut Session, terminal: String) {
    session.terminal = terminal;
    if let Some(agent) = &mut session.agent {
        agent.launch = Launch::Direct;
        detach(agent);
    }
}

/// Forgets what only a running agent process could tell.
fn detach(agent: &mut Agent) {
    agent.reporter = None;
    agent.duplicate = None;
}

impl Records {
    pub fn rows(&self) -> &[Session] {
        &self.rows
    }

    pub fn get(&self, id: u64) -> io::Result<&Session> {
        self.rows
            .iter()
            .find(|row| row.id == id)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    pub fn at(&self, terminal: &str) -> Option<&Session> {
        self.rows.iter().find(|row| row.terminal == terminal)
    }

    pub fn label(&self, id: u64) -> Label {
        self.organization.label(id)
    }

    pub fn updated(&self, id: u64) -> u64 {
        self.organization.updated(id)
    }

    pub fn sidebar(&self, rows: Vec<SessionRow>) -> Sidebar {
        self.organization.sidebar(rows)
    }

    pub fn workspace(&self, id: u64) -> io::Result<gsp_core::Workspace> {
        Ok(self.organization.workspace(id)?)
    }

    pub fn add_workspace(&mut self, path: PathBuf) -> io::Result<gsp_core::Workspace> {
        Ok(self.organization.add_workspace(path)?)
    }

    pub fn organize(&mut self, change: Organize) -> io::Result<()> {
        Ok(self.organization.apply(change, &self.rows)?)
    }

    pub fn next_id(&self) -> u64 {
        self.rows.iter().map(|s| s.id).max().unwrap_or(0) + 1
    }

    /// Makes a session the most recently active one.
    pub fn touch(&mut self, id: u64) {
        if let Some(index) = self.rows.iter().position(|row| row.id == id) {
            self.rows[index..].rotate_left(1);
            self.organization.touch(id);
        }
    }

    /// Saves a session whose terminal just started, either new or reopened.
    pub fn launched(&mut self, session: Session) {
        let id = session.id;
        self.organization.completed.remove(&id);
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            *row = session;
        } else {
            self.rows.push(session);
            self.touch(id);
        }
    }

    /// The caller has already stopped the terminal.
    pub fn archive(&mut self, id: u64) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            row.terminal.clear();
            self.organization.set_archived(id, true);
        }
    }

    pub fn unarchive(&mut self, id: u64) {
        self.organization.set_archived(id, false);
    }

    /// A new herdr-core can reuse the addresses of the terminals it lost.
    pub fn forget_terminals(&mut self) {
        if self.rows.iter().all(Session::is_dormant) {
            return;
        }
        self.organization.completed.clear();
        for row in &mut self.rows {
            row.terminal.clear();
            if let Some(agent) = &mut row.agent {
                detach(agent);
            }
        }
    }

    pub fn unread(&self, id: u64) -> bool {
        let done = self.organization.completed.get(&id);
        done.is_some_and(|done| done.unread)
    }

    pub fn mark_read(&mut self, id: u64) {
        if let Some(done) = self.organization.completed.get_mut(&id) {
            done.unread = false;
        }
    }

    /// False if this turn's completion is already known.
    pub fn finish_turn(&mut self, id: u64, turn: u64, unread: bool) -> bool {
        let completed = &mut self.organization.completed;
        if completed.get(&id).is_some_and(|done| done.turn == turn) {
            return false;
        }
        completed.insert(id, Completion { turn, unread });
        true
    }

    /// Records that an agent reports from a terminal. One that starts after an
    /// earlier agent exited to its shell gets a row of its own.
    pub fn start_reporting(&mut self, terminal: &str) -> Option<&mut Agent> {
        let row = self.at(terminal)?;
        if row.agent.is_some() && row.running_agent().is_none() {
            self.new_conversation(terminal, Agent::default());
        }
        let row = self.rows.iter_mut().find(|row| row.terminal == terminal)?;
        Some(row.agent.get_or_insert_with(|| Agent {
            launch: Launch::InShell,
            ..Default::default()
        }))
    }

    /// The agent exited to the shell that started it.
    pub fn agent_returned(&mut self, terminal: &str) {
        let row = self.rows.iter_mut().find(|row| row.terminal == terminal);
        if let Some(agent) = row.and_then(|row| row.agent.as_mut()) {
            agent.launch = Launch::Returned;
            detach(agent);
        }
    }

    /// The previous conversation keeps its row, without a terminal.
    pub fn new_conversation(&mut self, terminal: &str, mut agent: Agent) {
        let id = self.next_id();
        let Some(old) = self.at(terminal) else {
            return;
        };
        let from = old.id;
        if old
            .agent
            .as_ref()
            .is_some_and(|a| a.launch != Launch::Direct)
        {
            agent.launch = Launch::InShell;
        }
        let workspace = old.workspace.clone();
        self.rows.push(Session {
            id,
            workspace_id: old.workspace_id,
            workspace,
            terminal: String::new(),
            agent: Some(agent),
        });
        self.move_terminal(from, id);
    }

    /// The agent in a terminal named its conversation. `is_live` tells whether
    /// another terminal still runs.
    pub fn identify(
        &mut self,
        terminal: &str,
        mut incoming: Agent,
        is_live: impl Fn(&str) -> bool,
    ) {
        let find = |check: &dyn Fn(&Session) -> bool| self.rows.iter().position(check);
        let Some(source) = find(&|row| row.terminal == terminal) else {
            return;
        };
        let target = find(&|row| {
            row.agent
                .as_ref()
                .is_some_and(|a| a.conversation == incoming.conversation)
        });
        let Some(current) = &mut self.rows[source].agent else {
            return;
        };
        let provisional = current.conversation.is_none();
        let Some(target) = target else {
            if provisional {
                incoming.title = current.title.take().or(incoming.title);
                *current = incoming;
            } else {
                self.new_conversation(terminal, incoming);
            }
            return;
        };
        let (from, to) = (self.rows[source].id, self.rows[target].id);
        if source != target && is_live(&self.rows[target].terminal) {
            self.rows[source].agent.as_mut().unwrap().duplicate = Some(to);
            return;
        }
        let known = self.rows[target].agent.take().and_then(|a| a.title);
        incoming.title = known.or(incoming.title);
        self.rows[target].agent = Some(incoming);
        // Confirming the resumed identity is not new activity.
        if source != target {
            self.move_terminal(from, to);
            if provisional {
                self.rows.retain(|row| row.id != from);
                self.organization.replace(from, to);
            }
        }
    }

    fn move_terminal(&mut self, from: u64, to: u64) {
        let row = |id| move |row: &&mut Session| row.id == id;
        let terminal = self.rows.iter_mut().find(row(from)).unwrap();
        let terminal = std::mem::take(&mut terminal.terminal);
        self.rows.iter_mut().find(row(to)).unwrap().terminal = terminal;
        // Another terminal's turn numbers say nothing about this one.
        self.organization.completed.remove(&to);
        self.organization.set_archived(to, false);
        self.touch(to);
    }

    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    pub fn add_ended_sessions(&mut self, home: &Path) {
        // Simulate an ended list after a clean restart.
        self.rows.extend((1..=500).map(|id| Session {
            id,
            workspace_id: gsp_core::PLAYGROUND,
            workspace: home.join(format!("Session {id}")),
            terminal: String::new(),
            agent: None,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: u64) -> Session {
        Session {
            id,
            workspace_id: gsp_core::PLAYGROUND,
            workspace: "/w".into(),
            terminal: format!("t{id}"),
            agent: None,
        }
    }

    #[test]
    fn a_change_that_cannot_be_saved_does_not_happen() {
        let home = tempfile::tempdir().unwrap();
        let mut store = Store::load(home.path()).unwrap();
        store.change(|r| r.launched(session(1))).unwrap();
        let failed = store.try_change(|r| {
            r.archive(1);
            r.organize(Organize::SelectWorkspace(999))
        });
        assert!(failed.is_err());
        assert_eq!(store.rows(), [session(1)]);

        store.path = home.path().join("missing").join("sessions");
        assert!(store.change(|r| r.archive(1)).is_err());
        assert_eq!(store.rows(), [session(1)]);
        assert_eq!(Store::load(home.path()).unwrap().rows(), [session(1)]);
    }

    #[test]
    fn a_lost_herdr_core_leaves_sessions_without_terminals() {
        let mut records = Records::default();
        records.launched(session(1));
        records.finish_turn(1, 1, true);
        records.forget_terminals();
        assert!(records.at("t1").is_none());
        // The new terminal starts counting again.
        assert!(records.finish_turn(1, 1, true));
    }
}

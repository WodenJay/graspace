//! What Graspace remembers about sessions between runs.
mod format;
mod organization;
pub(crate) use organization::directory_key;

use gsp_core::{Agent, Label, Launch, Organize, Session, SessionRow, Sidebar};
use organization::{Completion, Organization};
use std::{io, ops::Deref, path::Path, path::PathBuf};

/// Request edits are transactional; observations cannot be replayed.
pub struct Store {
    path: PathBuf,
    records: Records,
    observed: Option<Records>,
}

impl Deref for Store {
    type Target = Records;
    fn deref(&self) -> &Records {
        self.observed.as_ref().unwrap_or(&self.records)
    }
}

impl Store {
    pub fn load(home: &Path) -> io::Result<Self> {
        let path = home.join("sessions");
        let records = crate::storage::load(&path, format::decode)?.unwrap_or_default();
        let mut store = Self {
            path,
            records,
            observed: None,
        };
        // No Undo affordance survives a daemon restart.
        if store.pending().is_some() {
            store.change(Records::expire)?;
        }
        Ok(store)
    }

    pub fn expire_undo(&mut self, now: std::time::Instant) -> io::Result<()> {
        if self
            .organization
            .pending
            .as_ref()
            .is_some_and(|p| now >= p.until)
        {
            self.change(Records::expire)?;
        }
        Ok(())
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
        let mut next = (**self).clone();
        let value = edit(&mut next)?;
        self.save(&next)?;
        self.records = next;
        self.observed = None;
        Ok(value)
    }

    /// The viewer, message cursor and tracker have already advanced. Keep
    /// their changes visible to subsequent requests even if the disk is busy.
    pub fn observe(&mut self, edit: impl FnOnce(&mut Records)) {
        let next = self.observed.get_or_insert_with(|| self.records.clone());
        edit(next);
    }

    pub fn flush(&mut self) -> io::Result<()> {
        if let Some(next) = &self.observed {
            self.save(next)?;
            self.records = self.observed.take().unwrap();
        }
        Ok(())
    }

    fn save(&self, next: &Records) -> io::Result<()> {
        if *next != self.records {
            crate::save(&self.path, format::encode(next)?)?;
            let retained: std::collections::HashSet<_> = next.output_ids().collect();
            for old in self.records.output_ids() {
                if !retained.contains(&old) {
                    crate::output::remove(self.path.parent().unwrap(), old);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq)]
pub struct Records {
    // Least recently active first.
    rows: Vec<Session>,
    organization: Organization,
}

impl Default for Records {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            organization: Organization::new(),
        }
    }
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

    /// The sessions a conversation belongs to. Data from earlier versions can
    /// have several.
    pub fn holding(
        &self,
        conversation: &(gsp_core::AgentKind, String),
        is_live: impl Fn(&Session) -> bool,
    ) -> impl Iterator<Item = &Session> {
        self.rows.iter().filter(move |row| {
            row.agent.as_ref().is_some_and(|a| {
                // While it points elsewhere, its terminal shows another conversation.
                a.key().as_ref() == Some(conversation) && !(a.duplicate.is_some() && is_live(row))
            })
        })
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

    pub fn workspaces(&self) -> Vec<gsp_core::Workspace> {
        self.organization.all()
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
        self.organization.last_session + 1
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
        self.organization.last_session = self.organization.last_session.max(id);
        self.organization.completed.remove(&id);
        self.organization.set_archived(&session, false);
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            *row = session;
        } else {
            self.organization.reveal(&session);
            self.rows.push(session);
            self.touch(id);
        }
    }

    /// The caller has already stopped the terminal.
    pub fn archive(&mut self, id: u64) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            row.terminal.clear();
            self.organization.set_archived(row, true);
        }
    }

    pub fn pending(&self) -> Option<&Session> {
        self.organization.pending.as_ref().map(|p| &p.row)
    }

    fn output_ids(&self) -> impl Iterator<Item = u64> {
        self.rows.iter().chain(self.pending()).map(|s| s.id)
    }

    pub fn removed_conversations(
        &self,
    ) -> &std::collections::BTreeSet<(gsp_core::AgentKind, String)> {
        &self.organization.removed
    }

    pub fn expire(&mut self) {
        if let Some(pending) = self.organization.pending.take() {
            self.organization.forget(pending.row.id);
        }
    }

    pub fn undo_remove(&mut self, id: u64) -> io::Result<()> {
        let Some(row) = self
            .organization
            .pending
            .take()
            .map(|p| p.row)
            .filter(|r| r.id == id)
        else {
            return Err(io::ErrorKind::NotFound.into());
        };
        if let Some(key) = row.agent.as_ref().and_then(|a| a.key()) {
            self.organization.removed.remove(&key);
        }
        self.rows.push(row);
        self.rows.sort_by_key(|r| self.organization.updated(r.id));
        Ok(())
    }

    pub fn remove(&mut self, target: gsp_core::ListTarget, undo: Option<std::time::Instant>) {
        use gsp_core::ListTarget;
        if undo.is_some()
            || matches!(target, ListTarget::Workspace(id) if self.pending().is_some_and(|s| s.workspace_id == id))
        {
            self.expire();
        }
        self.rows.retain(|row| {
            let remove = match target {
                ListTarget::Session(id) => row.id == id,
                ListTarget::Workspace(id) => row.workspace_id == id,
            };
            if remove {
                self.organization.remove(row, undo);
            }
            !remove
        });
        if let ListTarget::Workspace(id) = target {
            self.organization.remove_workspace(id);
        }
    }

    pub fn archive_workspace(&mut self, id: u64) {
        for row in self.rows.iter_mut().filter(|r| r.workspace_id == id) {
            row.terminal.clear();
            self.organization.set_archived(row, true);
        }
        self.organization.archive_workspace(id);
    }

    pub fn unarchive(&mut self, id: u64) {
        if let Some(row) = self.rows.iter().find(|r| r.id == id) {
            self.organization.set_archived(row, false);
        }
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
        done.is_some_and(|done| done.read_at.is_none())
    }

    pub fn read_at(&self, id: u64, turn: u64) -> Option<u64> {
        let done = self.organization.completed.get(&id)?;
        done.read_at.filter(|_| done.turn == turn)
    }

    pub fn mark_read(&mut self, id: u64) {
        if let Some(done) = self.organization.completed.get_mut(&id) {
            done.read_at.get_or_insert_with(organization::now_ms);
        }
    }

    pub fn last_turn(&self, id: u64) -> Option<u64> {
        self.organization.completed.get(&id).map(|done| done.turn)
    }

    /// False if this turn's completion is already known.
    pub fn finish_turn(&mut self, id: u64, turn: u64, unread: bool) -> bool {
        let completed = &mut self.organization.completed;
        if completed.get(&id).is_some_and(|done| done.turn == turn) {
            return false;
        }
        completed.insert(
            id,
            Completion {
                turn,
                read_at: (!unread).then(organization::now_ms),
            },
        );
        true
    }

    pub fn drop_agent(&mut self, id: u64) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            row.agent = None;
            self.organization.completed.remove(&id);
        }
    }

    pub fn retitle(&mut self, id: u64, title: &Option<String>) {
        let row = self.rows.iter_mut().find(|row| row.id == id);
        if let Some(agent) = row.and_then(|row| row.agent.as_mut()) {
            agent.title.clone_from(title);
        }
    }

    pub fn start_reporting(
        &mut self,
        terminal: &str,
        kind: gsp_core::AgentKind,
        owner: u32,
    ) -> Option<&mut Agent> {
        let row = self.rows.iter_mut().find(|row| row.terminal == terminal)?;
        Some(row.agent.get_or_insert_with(|| Agent {
            kind,
            launch: Launch::InShell(owner),
            ..Default::default()
        }))
    }

    /// The previous conversation keeps its row, without a terminal.
    pub fn new_conversation(
        &mut self,
        terminal: &str,
        mut agent: Agent,
        directory: Option<PathBuf>,
    ) {
        let id = self.next_id();
        let Some(old) = self.at(terminal) else {
            return;
        };
        let from = old.id;
        if let Some(previous) = &old.agent {
            agent.launch = previous.launch;
        }
        let workspace = directory.unwrap_or_else(|| old.workspace.clone());
        self.rows.push(Session {
            id,
            workspace_id: old.workspace_id,
            workspace,
            terminal: String::new(),
            agent: Some(agent),
        });
        self.organization.last_session = id;
        self.move_terminal(from, id);
    }

    /// The agent in a terminal named its conversation. `is_live` tells whether
    /// another terminal still runs.
    pub fn identify(
        &mut self,
        terminal: &str,
        mut incoming: Agent,
        directory: PathBuf,
        is_live: impl Fn(&str) -> bool,
    ) {
        let find = |check: &dyn Fn(&Session) -> bool| self.rows.iter().position(check);
        let Some(source) = find(&|row| row.terminal == terminal) else {
            return;
        };
        let matches = |agent: &Agent| {
            agent.kind == incoming.kind && agent.conversation == incoming.conversation
        };
        // Unless another terminal shows it, the conversation stays in its row
        // even if an older row has it too.
        let target = find(&|row| {
            row.terminal != terminal
                && is_live(&row.terminal)
                && row
                    .agent
                    .as_ref()
                    .is_some_and(|a| matches(a) && a.duplicate.is_none())
        })
        .or_else(|| {
            let current = self.rows[source].agent.as_ref();
            current.is_some_and(matches).then_some(source)
        })
        .or_else(|| find(&|row| row.agent.as_ref().is_some_and(matches)));
        let Some(current) = &mut self.rows[source].agent else {
            return;
        };
        if let Some(key) = incoming.key() {
            self.organization.removed.remove(&key);
            if self
                .organization
                .pending
                .as_ref()
                .and_then(|s| s.row.agent.as_ref())
                .and_then(|a| a.key())
                == Some(key)
                && let Some(pending) = self.organization.pending.take()
            {
                self.organization.forget(pending.row.id);
            }
        }
        let provisional = current.conversation.is_none();
        let Some(target) = target else {
            if provisional {
                incoming.title = current.title.take().or(incoming.title);
                *current = incoming;
                self.rows[source].workspace = directory;
            } else {
                self.new_conversation(terminal, incoming, Some(directory));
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
        self.unarchive(to);
        self.touch(to);
    }

    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    pub fn add_ended_sessions(&mut self, home: &Path) {
        self.organization.last_session = 500;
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

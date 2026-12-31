//! Keeps running terminals, their observers and the saved records in step.
use crate::{
    backend::Backend,
    conversations::{Observers, View},
    output::Output,
    records::{Store, relaunch},
};
use gsp_core::{ListTarget, Notification, Organize, Removal, Session, SessionRow, Sidebar, Status};
use std::{
    io,
    path::{Path, PathBuf},
};

pub struct Sessions {
    backend: Backend,
    output: Output,
    records: Store,
    observers: Observers,
    undo_until: Option<std::time::Instant>,
}

impl Sessions {
    pub fn start(home: &Path) -> io::Result<Self> {
        let mut records = Store::load(home)?;
        let backend = Backend::start(home, |previous| {
            // The daemon may have been offline when the old core exited.
            if let Some(instance) = previous {
                let mut old = Output::new(home, instance);
                for row in records.rows() {
                    old.keep(row);
                }
            }
            records.change(|r| r.forget_terminals())
        })?;
        #[cfg(all(debug_assertions, feature = "ui-smoke"))]
        if std::env::var_os("GSP_SMOKE").is_some()
            && records.rows().is_empty()
            && home.join("session-list").is_file()
        {
            records.change(|r| r.add_ended_sessions(home))?;
        }
        Ok(Self {
            output: Output::new(home, backend.instance()),
            backend,
            records,
            observers: Observers::default(),
            undo_until: None,
        })
    }

    /// Follows the terminals that kept running without this daemon.
    pub fn resume(&mut self) -> io::Result<()> {
        if self.records.rows().iter().all(Session::is_dormant) {
            return Ok(());
        }
        let live = self.backend.live()?;
        for session in self.records.rows() {
            if live.contains_key(&session.terminal) {
                self.observers.attach(&self.backend, &session.terminal)?;
            }
        }
        Ok(())
    }

    pub fn socket(&self) -> &Path {
        self.backend.socket()
    }

    /// Most recently active first.
    pub fn list(&self) -> Vec<Session> {
        self.records.rows().iter().rev().cloned().collect()
    }

    pub fn sidebar(&mut self) -> io::Result<Sidebar> {
        let mut live = self.backend.live()?;
        let rows = self.records.rows().iter().rev().map(|session| {
            let terminal = live.remove(&session.terminal);
            if terminal.is_none() {
                self.output.keep(session);
            }
            let status = if terminal.is_some() {
                self.observers.status(session)
            } else {
                Status::None
            };
            SessionRow {
                session: session.clone(),
                live: terminal.is_some(),
                updated: self.records.updated(session.id),
                status,
                activity: terminal
                    .as_ref()
                    .map(|t| gsp_core::Activity {
                        since_ms: self
                            .records
                            .read_at(session.id, t.turn)
                            .filter(|_| {
                                status == Status::None && t.status.as_deref() == Some("done")
                            })
                            .or(t.since_ms),
                        kind: t.kind.clone(),
                        detail: self
                            .observers
                            .detail(session, status, t.message.as_deref())
                            .or_else(|| t.kind.clone()),
                    })
                    .unwrap_or_default(),
                label: self.records.label(session.id),
                command: terminal.and_then(|t| t.command),
            }
        });
        let mut sidebar = self.records.sidebar(rows.collect());
        // Leave a second for the next GUI poll and the Undo command to arrive.
        if self.undo_until.is_none_or(|until| {
            until.saturating_duration_since(std::time::Instant::now())
                < std::time::Duration::from_secs(1)
        }) {
            sidebar.undo_remove = None;
        }
        Ok(sidebar)
    }

    pub fn organize(&mut self, change: Organize) -> io::Result<()> {
        self.records.try_change(|r| r.organize(change))
    }

    pub fn add_workspace(&mut self, path: PathBuf) -> io::Result<gsp_core::Workspace> {
        self.records.try_change(|r| r.add_workspace(path))
    }

    pub fn create(
        &mut self,
        workspace_id: u64,
        agent: bool,
        shell: Option<&Path>,
    ) -> io::Result<Session> {
        let session = Session {
            id: self.records.next_id(),
            workspace_id,
            workspace: self.records.workspace(workspace_id)?.directory,
            terminal: String::new(),
            agent: agent.then(Default::default),
        };
        self.launch(session, shell)
    }

    /// None asks the caller to confirm dropping the launch restrictions, which
    /// can grant additional tools.
    pub fn reopen(
        &mut self,
        id: u64,
        confirmed: bool,
        shell: Option<&Path>,
    ) -> io::Result<Option<Session>> {
        let mut session = self.records.get(id)?.clone();
        if self.backend.live()?.contains_key(&session.terminal) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if let Some(agent) = &mut session.agent
            && agent.restricted
        {
            if !confirmed {
                return Ok(None);
            }
            agent.restricted = false;
        }
        self.output.keep(&session);
        // Keep the restored row available for retry even if its workspace is missing.
        self.records.change(|r| r.unarchive(id))?;
        let moved = if session.agent.is_none() {
            self.output.continue_shell(id)?
        } else {
            None
        };
        let result = self.launch(session, shell);
        if result.is_err()
            && let Some(moved) = moved
        {
            self.output.restore_shell(id, moved)?;
        }
        result.map(Some)
    }

    fn launch(&mut self, mut session: Session, shell: Option<&Path>) -> io::Result<Session> {
        if session.workspace_id == gsp_core::PLAYGROUND {
            std::fs::create_dir_all(&session.workspace)?;
        }
        let terminal = self
            .backend
            .create(&session.workspace, session.agent.as_ref(), shell)?;
        relaunch(&mut session, terminal);
        let recorded = self
            .observers
            .attach(&self.backend, &session.terminal)
            .and_then(|()| self.records.change(|r| r.launched(session.clone())));
        if let Err(error) = recorded {
            // Nothing would ever show or stop a terminal without a row.
            self.backend.stop_session(&session, true)?;
            return Err(error);
        }
        Ok(session)
    }

    /// False asks the caller to confirm stopping ongoing work.
    pub fn archive(&mut self, id: u64, confirmed: bool) -> io::Result<bool> {
        if !self
            .backend
            .stop_session(self.records.get(id)?, confirmed)?
        {
            return Ok(false);
        }
        self.output.keep(self.records.get(id)?);
        self.records.change(|r| r.archive(id))?;
        Ok(true)
    }

    fn workspace_rows(&self, id: u64) -> io::Result<Vec<Session>> {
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

    pub fn archive_workspace(&mut self, id: u64, confirmed: bool) -> io::Result<bool> {
        let rows = self.workspace_rows(id)?;
        let live = self.backend.live()?;
        if !confirmed && rows.iter().any(|r| live.contains_key(&r.terminal)) {
            return Ok(false);
        }
        for row in &rows {
            if live.contains_key(&row.terminal) {
                self.backend.stop_session(row, true)?;
            }
            self.output.keep(row);
        }
        self.records.change(|r| r.archive_workspace(id))?;
        Ok(true)
    }

    pub fn remove(&mut self, target: ListTarget, confirmed: bool) -> io::Result<Removal> {
        let rows = match target {
            ListTarget::Workspace(id) => self.workspace_rows(id)?,
            ListTarget::Session(id) => vec![self.records.get(id)?.clone()],
        };
        if let ListTarget::Session(_) = target
            && rows[0].agent.is_some()
            && !self.backend.live()?.contains_key(&rows[0].terminal)
        {
            self.output.keep(&rows[0]);
            self.records.change(|r| r.remove(target, true))?;
            self.undo_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(6));
            return Ok(Removal::Undo);
        }
        if !confirmed {
            return Ok(Removal::Confirm);
        }
        let live = self.backend.live()?;
        for row in &rows {
            if live.contains_key(&row.terminal) {
                self.backend.stop_session(row, true)?;
            }
        }
        self.records.change(|r| r.remove(target, false))?;
        Ok(Removal::Done)
    }

    pub fn open_conversation(
        &mut self,
        history: &crate::history::History,
        workspace_id: u64,
        id: String,
    ) -> io::Result<Session> {
        use crate::records::directory_key;
        use gsp_core::Failure::ConversationNotFound;
        if workspace_id == gsp_core::PLAYGROUND
            || self.records.removed_conversations().contains(&id)
        {
            return Err(ConversationNotFound.into());
        }
        let directory = self.records.workspace(workspace_id)?.directory;
        if let Some(row) = self
            .records
            .rows()
            .iter()
            .rev()
            .find(|row| {
                row.workspace_id == workspace_id
                    && row.agent.as_ref().is_some_and(|a| {
                        a.duplicate.is_none() && a.conversation.as_ref() == Some(&id)
                    })
            })
            .cloned()
        {
            self.records.change(|r| r.unarchive(row.id))?;
            return Ok(row);
        }

        // Use pi's original spelling for its directory bucket. The backend
        // checks the current header and passes only a validated id to pi.
        let key = directory_key(&directory)?;
        let (workspace, row) = history.find(&key, &id).ok_or(ConversationNotFound)?;
        if directory_key(&workspace)? != key {
            return Err(ConversationNotFound.into());
        }
        self.launch(
            Session {
                id: self.records.next_id(),
                workspace_id,
                workspace,
                terminal: String::new(),
                agent: Some(gsp_core::Agent {
                    conversation: Some(id),
                    title: Some(row.title),
                    ..Default::default()
                }),
            },
            None,
        )
    }

    pub fn conversations(
        &self,
        history: &crate::history::History,
        id: u64,
    ) -> io::Result<Option<Vec<gsp_core::PastConversation>>> {
        let directory = self.records.workspace(id)?.directory;
        Ok(history.conversations(&directory, self.records.removed_conversations()))
    }

    pub fn workspaces(&self) -> Vec<gsp_core::Workspace> {
        self.records.workspaces()
    }

    pub fn undo_remove(&mut self, id: u64) -> io::Result<()> {
        self.records.try_change(|r| r.undo_remove(id))?;
        self.undo_until = None;
        Ok(())
    }

    fn expire(&mut self) -> io::Result<()> {
        self.records.change(|r| r.expire())?;
        self.undo_until = None;
        Ok(())
    }

    pub fn view(&mut self, id: u64) -> io::Result<View> {
        self.records.get(id)?;
        self.records.change(|r| r.mark_read(id))?;
        self.observers.view(self.records.get(id)?)
    }

    /// Only shells need a submitted-line hint from the GUI. Agent menus,
    /// commands and queued prompts can all consume Enter without sending.
    pub fn line_submitted(&mut self, id: u64) -> io::Result<()> {
        if self.records.get(id)?.running_agent().is_some() {
            return Ok(());
        }
        self.records.change(|r| r.touch(id))
    }

    pub fn observe(&mut self) -> io::Result<Vec<Notification>> {
        if self
            .undo_until
            .is_some_and(|end| std::time::Instant::now() >= end)
        {
            self.expire()?;
        }
        self.output.tick(self.records.rows(), &self.backend);
        self.observers
            .drain(&self.backend, &mut self.records, &self.output)
    }

    pub fn running(&self) -> io::Result<usize> {
        self.backend.running(self.records.rows())
    }

    pub fn stop(&mut self) -> io::Result<()> {
        self.expire()?;
        self.backend.stop(self.records.rows())?;
        for row in self.records.rows() {
            self.output.keep(row);
        }
        self.records.change(|r| r.forget_terminals())
    }
}

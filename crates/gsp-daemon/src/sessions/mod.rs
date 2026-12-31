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

mod lifecycle;
use lifecycle::Terminals;

#[cfg(test)]
mod tests;

pub struct Sessions<B = Backend> {
    backend: B,
    output: Output,
    records: Store,
    observers: Observers,
    undo_until: Option<std::time::Instant>,
}

impl Sessions {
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
}

impl<B: Terminals> Sessions<B> {
    /// Most recently active first.
    pub fn list(&self) -> Vec<Session> {
        self.records.rows().iter().rev().cloned().collect()
    }

    pub fn sidebar(&mut self) -> io::Result<Sidebar> {
        let mut live = self.refresh()?;
        let rows = self.records.rows().iter().rev().map(|session| {
            let terminal = live.remove(&session.terminal);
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

        // Preserve the original directory spelling for the agent's resume lookup.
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
}

impl Sessions {
    pub fn observe(&mut self) -> io::Result<Vec<Notification>> {
        if self
            .undo_until
            .is_some_and(|end| std::time::Instant::now() >= end)
        {
            self.expire()?;
        }
        self.keep_ended();
        self.observers
            .drain(&self.backend, &mut self.records, &self.output)
    }

    pub fn running(&self) -> io::Result<usize> {
        self.backend.running(self.records.rows())
    }
}

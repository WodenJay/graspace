//! Keeps running terminals, their observers and the saved records in step.
use crate::{
    backend::{Backend, Terminals},
    conversations::{Alerts, Observers, View},
    foreground::Foreground,
    output::Output,
    records::{Records, Store, relaunch},
};
use gsp_core::{ListTarget, Organize, Removal, Session, SessionRow, Sidebar};
use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

mod endings;
mod lifecycle;
pub use endings::{Endings, Exit};

#[cfg(test)]
mod tests;

pub(crate) fn placement(session: &Session, paths: &[PathBuf], roots: &[PathBuf]) -> Option<usize> {
    paths
        .iter()
        .rev()
        .chain([&session.workspace])
        .find_map(|path| {
            let path = normalized(&session.workspace.join(path));
            roots
                .iter()
                .enumerate()
                .filter(|(_, root)| path.starts_with(root))
                .max_by_key(|(_, root)| root.components().count())
                .map(|(i, _)| i)
        })
}

// Record paths may refer to deleted files. Don't access the filesystem.
pub(crate) fn normalized(path: &Path) -> PathBuf {
    #[cfg(windows)]
    let windows = path
        .to_string_lossy()
        .replace('/', "\\")
        .trim_start_matches(r"\\?\")
        .to_lowercase();
    #[cfg(windows)]
    let path = Path::new(&windows);
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                result.pop();
            }
            std::path::Component::CurDir => {}
            _ => result.push(part),
        }
    }
    result
}

pub struct Sessions<B = Backend> {
    backend: B,
    endings: Endings,
    records: Store,
    observers: Observers,
    retry: Retry,
}

/// Background checks go on after a failure, such as a full disk.
#[derive(Default)]
struct Retry {
    at: Option<Instant>,
    /// Failed more than once in a row.
    delayed: bool,
}

impl Sessions {
    pub fn socket(&self) -> &Path {
        self.backend.socket()
    }
}

impl<B: Terminals> Sessions<B> {
    /// Follows the terminals that kept running without this daemon.
    pub fn resume(&mut self) -> io::Result<()> {
        if self.records.rows().iter().all(Session::is_dormant) {
            return Ok(());
        }
        let live = self.backend.live()?;
        for session in self.records.rows() {
            let terminal = &session.terminal;
            if live.contains_key(terminal) {
                self.observers.attach(
                    terminal,
                    self.backend.follow(terminal).ok(),
                    session.agent.is_some(),
                );
            }
        }
        Ok(())
    }

    /// Returns what the user should hear about.
    pub fn observe(&mut self, now: Instant, shell: Option<&Path>) -> Alerts {
        if self.retry.at.is_some_and(|at| now < at) {
            return Alerts::default();
        }
        // What already happened is worth hearing about even if a later step fails.
        let mut notifications = Alerts::default();
        self.retry = match self.check(now, shell, &mut notifications) {
            Ok(()) => Retry::default(),
            Err(_) => Retry {
                delayed: self.retry.at.is_some(),
                at: Some(now + Duration::from_millis(500)),
            },
        };
        notifications
    }

    fn check(
        &mut self,
        now: Instant,
        shell: Option<&Path>,
        notifications: &mut Alerts,
    ) -> io::Result<()> {
        self.records.expire_undo(now)?;
        self.keep_ended();
        *notifications =
            self.observers
                .drain(&self.backend, &mut self.records, &mut self.endings, now)?;
        self.settle(now, shell)
    }

    pub fn running(&self) -> io::Result<usize> {
        let live = self.backend.live()?;
        let busy = |row: &&Session| {
            live.get(&row.terminal)
                .is_some_and(|t| Foreground::read(&self.backend, row, t).busy(row, t))
        };
        Ok(self.records.rows().iter().filter(busy).count())
    }

    /// Most recently active first.
    pub fn list(&self) -> Vec<Session> {
        self.records.rows().iter().rev().cloned().collect()
    }

    pub fn path_origin(&self, id: u64) -> Option<(Session, Vec<PathBuf>)> {
        let row = self.records.rows().iter().find(|s| s.id == id)?;
        Some((row.clone(), self.observers.locations(row).to_vec()))
    }

    // Annotate only the response, never the repository used for Git queries.
    pub fn place_sessions(&self, workspace: u64, trees: &mut [gsp_core::Worktree]) {
        let roots: Vec<_> = trees.iter().map(|tree| normalized(&tree.path)).collect();
        for session in self
            .records
            .rows()
            .iter()
            .filter(|s| s.workspace_id == workspace)
        {
            let paths = self.observers.locations(session);
            let index = placement(session, paths, &roots);
            if let Some(index) = index {
                trees[index].sessions.push(session.id);
            }
        }
    }

    pub fn sidebar(&mut self) -> io::Result<Sidebar> {
        let mut live = self.refresh()?;
        let rows = self.records.rows().iter().rev().map(|session| {
            let terminal = live.remove(&session.terminal);
            let (status, activity) = terminal
                .as_ref()
                .map(|state| self.observers.activity(&self.records, session, state))
                .unwrap_or_default();
            SessionRow {
                session: session.clone(),
                live: terminal.is_some(),
                updated: self.records.updated(session.id),
                status,
                activity,
                label: self.records.label(session.id),
                command: terminal.and_then(|t| t.command),
            }
        });
        let mut rows: Vec<_> = rows.collect();
        self.observers.order_sidebar(&mut rows);
        let mut sidebar = self.records.sidebar(rows);
        sidebar.updates_delayed = self.retry.delayed;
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
        agent: Option<gsp_core::AgentKind>,
        shell: Option<&Path>,
    ) -> io::Result<Session> {
        let session = Session {
            id: self.records.next_id(),
            workspace_id,
            workspace: self.records.workspace(workspace_id)?.directory,
            terminal: String::new(),
            agent: agent.map(|kind| gsp_core::Agent {
                kind,
                ..Default::default()
            }),
        };
        self.launch(session, shell, true)
    }

    pub fn open_conversation(
        &mut self,
        history: &crate::history::History,
        workspace_id: u64,
        kind: gsp_core::AgentKind,
        id: String,
    ) -> io::Result<Session> {
        use crate::records::directory_key;
        use gsp_core::Failure::ConversationNotFound;
        if self
            .records
            .removed_conversations()
            .contains(&(kind, id.clone()))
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
                        a.kind == kind
                            && a.duplicate.is_none()
                            && a.conversation.as_ref() == Some(&id)
                    })
            })
            .cloned()
        {
            // The Playground can have sessions left over from a previous directory.
            if workspace_id == gsp_core::PLAYGROUND
                && directory_key(&row.workspace)? != directory_key(&directory)?
            {
                return Err(ConversationNotFound.into());
            }
            self.organize(Organize::Reveal(row.id))?;
            return Ok(row);
        }

        // Preserve the original directory spelling for the agent's resume lookup.
        let key = directory_key(&directory)?;
        let (workspace, row) = history.find(&key, kind, &id).ok_or(ConversationNotFound)?;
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
                    kind,
                    conversation: Some(id),
                    title: Some(row.title),
                    ..Default::default()
                }),
            },
            None,
            false,
        )
    }

    pub fn conversations(
        &self,
        history: &crate::history::History,
        id: u64,
    ) -> io::Result<Option<Vec<gsp_core::PastConversation>>> {
        let directory = self.records.workspace(id)?.directory;
        Ok(history.conversations(
            self.history_directories(),
            &directory,
            self.records.removed_conversations(),
        ))
    }

    pub fn history_directories(&self) -> Vec<PathBuf> {
        self.workspaces()
            .into_iter()
            .map(|w| w.directory)
            .chain(self.records.rows().iter().map(|row| row.workspace.clone()))
            .collect()
    }

    pub fn directory(&self, id: u64) -> io::Result<std::path::PathBuf> {
        self.workspaces()
            .into_iter()
            .find(|w| w.id == id)
            .map(|w| w.directory)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    pub fn workspaces(&self) -> Vec<gsp_core::Workspace> {
        self.records.workspaces()
    }

    pub fn undo_remove(&mut self, id: u64) -> io::Result<()> {
        self.records.try_change(|r| r.undo_remove(id))
    }

    pub fn view(&mut self, id: u64) -> io::Result<View> {
        self.records.get(id)?;
        self.records.change(|r| r.mark_read(id))?;
        self.observers.view(self.records.get(id)?)
    }

    /// Only shells need a submitted-line hint from the GUI. Agent menus,
    /// commands and queued prompts can all consume Enter without sending.
    pub fn line_submitted(&mut self, id: u64) -> io::Result<()> {
        if self.records.get(id)?.agent.is_some() {
            return Ok(());
        }
        self.records.change(|r| r.touch(id))
    }
}

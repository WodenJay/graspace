use gsp_core::{Failure, Label, Organize, PLAYGROUND, Session, SessionRow, Sidebar, Workspace};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Completion {
    pub turn: u64,
    pub read_at: Option<u64>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Pending {
    pub row: Session,
    // A restart expires Undo immediately. Only the row belongs on disk.
    #[serde(skip, default = "Instant::now")]
    pub until: Instant,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Organization {
    pub removed: BTreeSet<(gsp_core::AgentKind, String)>,
    pub pending: Option<Pending>,
    last_workspace: u64,
    pub last_session: u64,
    labels: BTreeMap<u64, Label>,
    workspaces: Vec<Workspace>,
    selected_workspace: Option<u64>,
    temporary_playground: bool,
    archived: BTreeSet<u64>,
    updated: BTreeMap<u64, u64>,
    selected: Option<u64>,
    pub completed: BTreeMap<u64, Completion>,
}

fn name(text: &str) -> Result<String, Failure> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(Failure::InvalidName);
    }
    Ok(text.to_owned())
}

pub(crate) fn directory_key(path: &std::path::Path) -> Result<std::path::PathBuf, Failure> {
    if !path.is_absolute() || !path.is_dir() {
        return Err(Failure::WorkspaceNotFound(path.to_owned()));
    }
    let key = path
        .canonicalize()
        .map_err(|_| Failure::WorkspaceNotFound(path.to_owned()))?;
    #[cfg(windows)]
    let key = std::path::PathBuf::from(key.to_string_lossy().to_lowercase());
    Ok(key)
}

pub(super) fn now_ms() -> u64 {
    use std::time::SystemTime;
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

mod conversion;

fn playground_directory() -> std::path::PathBuf {
    std::env::temp_dir().join("graspace-playground")
}

impl Organization {
    pub(super) fn restore(mut self) -> Self {
        // The default directory follows the current user's temp directory.
        if self.temporary_playground {
            self.workspace_mut(PLAYGROUND).directory = playground_directory();
        }
        self
    }

    pub(super) fn new() -> Self {
        Self {
            workspaces: vec![Workspace {
                id: PLAYGROUND,
                name: "Playground".into(),
                directory: playground_directory(),
                folded: false,
                archived: false,
            }],
            temporary_playground: true,
            ..Self::default()
        }
    }

    pub fn workspace(&self, id: u64) -> Result<Workspace, Failure> {
        self.workspaces
            .iter()
            .find(|w| w.id == id)
            .cloned()
            .ok_or("Unknown workspace".into())
    }

    fn workspace_mut(&mut self, id: u64) -> &mut Workspace {
        self.workspaces
            .iter_mut()
            .find(|w| w.id == id)
            .expect("known workspace")
    }

    pub(super) fn all(&self) -> Vec<Workspace> {
        self.workspaces.clone()
    }

    // A drag names visible neighbors. Don't disturb an archive between
    // them if the visible order is already right, or either end went away.
    fn move_workspace(&mut self, id: u64, before: Option<u64>) {
        let position = |id| {
            self.workspaces
                .iter()
                .position(|w| w.id == id && !w.archived)
        };
        let Some(from) = position(id) else { return };
        let next = self.workspaces[from + 1..]
            .iter()
            .find(|w| !w.archived)
            .map(|w| w.id);
        if before == Some(id) || before == next {
            return;
        }
        let to = match before {
            Some(target) => {
                let Some(index) = position(target) else {
                    return;
                };
                index
            }
            None => self.workspaces.len(),
        };
        let moved = self.workspaces.remove(from);
        self.workspaces.insert(to - usize::from(from < to), moved);
    }

    fn select_workspace(&mut self, id: u64) {
        self.selected = None;
        self.selected_workspace = Some(id);
    }

    pub fn add_workspace(&mut self, directory: std::path::PathBuf) -> Result<Workspace, Failure> {
        let target = directory_key(&directory)?;
        let id = if let Some(existing) = self
            .workspaces
            .iter_mut()
            .find(|w| directory_key(&w.directory).ok().as_ref() == Some(&target))
        {
            existing.archived = false;
            existing.id
        } else {
            self.last_workspace += 1;
            self.workspaces.push(Workspace {
                id: self.last_workspace,
                name: directory
                    .file_name()
                    .unwrap_or(directory.as_os_str())
                    .to_string_lossy()
                    .into_owned(),
                directory,
                folded: false,
                archived: false,
            });
            self.last_workspace
        };
        self.select_workspace(id);
        self.workspace(id)
    }

    pub fn remove(&mut self, session: &Session, undo: Option<Instant>) {
        if let Some(id) = session.agent.as_ref().and_then(|a| a.key()) {
            self.removed.insert(id);
        }
        if self.selected == Some(session.id) {
            self.select_workspace(session.workspace_id);
        }
        if let Some(now) = undo {
            self.pending = Some(Pending {
                row: session.clone(),
                until: now + Duration::from_secs(6),
            });
        } else {
            self.forget(session.id);
        }
    }

    pub fn remove_workspace(&mut self, id: u64) {
        self.workspaces.retain(|w| w.id != id);
        if self.selected_workspace == Some(id) {
            self.select_workspace(PLAYGROUND);
        }
    }

    pub fn replace(&mut self, discarded: u64, by: u64) {
        if self.selected == Some(discarded) {
            self.selected = Some(by);
        }
        self.forget(discarded);
    }

    pub fn forget(&mut self, discarded: u64) {
        self.labels.remove(&discarded);
        self.updated.remove(&discarded);
        self.archived.remove(&discarded);
        self.completed.remove(&discarded);
    }

    pub fn touch(&mut self, id: u64) {
        let now = now_ms();
        let last = self.updated.values().max().copied().unwrap_or_default();
        self.updated.insert(id, now.max(last.saturating_add(1)));
    }

    pub fn updated(&self, id: u64) -> u64 {
        self.updated.get(&id).copied().unwrap_or_default()
    }

    pub fn label(&self, id: u64) -> Label {
        self.labels.get(&id).cloned().unwrap_or_default()
    }

    pub fn archive_workspace(&mut self, id: u64) {
        if let Some(mut pending) = self.pending.take() {
            if pending.row.workspace_id == id {
                pending.row.terminal.clear();
                self.set_archived(&pending.row, true);
            }
            self.pending = Some(pending);
        }
        self.workspace_mut(id).archived = true;
        if self.selected_workspace == Some(id) {
            self.select_workspace(PLAYGROUND);
        }
    }

    pub(super) fn reveal(&mut self, session: &Session) {
        if !self.label(session.id).pinned {
            self.workspace_mut(session.workspace_id).folded = false;
        }
    }

    pub fn set_archived(&mut self, session: &Session, archived: bool) {
        let id = session.id;
        if archived && self.selected == Some(id) {
            self.select_workspace(session.workspace_id);
        }
        if archived {
            self.labels.entry(id).or_default().pinned = false;
            self.archived.insert(id);
        } else {
            self.archived.remove(&id);
            self.workspace_mut(session.workspace_id).archived = false;
        }
    }

    pub fn sidebar(&self, rows: Vec<SessionRow>) -> Sidebar {
        let (rows, archived) = rows
            .into_iter()
            .partition(|row| !self.archived.contains(&row.session.id));
        let mut list = Sidebar {
            updates_delayed: false,
            temporary_playground: self.temporary_playground,
            selected: self.selected,
            selected_workspace: self.selected_workspace,
            rows,
            archived,
            workspaces: self.all(),
            // Leave a second for the next GUI poll and the Undo command.
            undo_remove: self
                .pending
                .as_ref()
                .filter(|p| {
                    p.until.saturating_duration_since(Instant::now()) >= Duration::from_secs(1)
                })
                .map(|p| p.row.id),
        };
        let order = list.workspace_order();
        list.rows
            .sort_by_key(|r| (order[&r.session.workspace_id], !r.label.pinned));
        list
    }

    pub fn apply(&mut self, change: Organize, sessions: &[Session]) -> Result<(), Failure> {
        let session_id = |id| {
            if sessions.iter().any(|s| s.id == id) {
                Ok(id)
            } else {
                Err(Failure::from("Unknown session"))
            }
        };
        match change {
            Organize::MoveWorkspace(id, before) => self.move_workspace(id, before),
            Organize::ToggleWorkspace(id) => {
                if let Some(w) = self
                    .workspaces
                    .iter_mut()
                    .find(|w| w.id == id && !w.archived)
                {
                    w.folded = !w.folded;
                }
            }
            Organize::SetPlaygroundDirectory(directory) => {
                let target = directory_key(&directory)?;
                if self.workspaces.iter().any(|w| {
                    w.id != PLAYGROUND && directory_key(&w.directory).as_ref() == Ok(&target)
                }) {
                    return Err(Failure::WorkspaceConflict);
                }
                self.workspace_mut(PLAYGROUND).directory = directory;
                self.temporary_playground = false;
            }
            Organize::Select(id) => {
                self.selected = Some(session_id(id)?);
                self.selected_workspace = None;
            }
            Organize::SelectWorkspace(id) => {
                self.workspace(id)?;
                self.select_workspace(id);
            }
            Organize::Unarchive(id) | Organize::Reveal(id) => {
                let session = sessions
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or("Unknown session")?;
                self.set_archived(session, false);
                if matches!(change, Organize::Reveal(_)) {
                    self.reveal(session);
                }
            }
            Organize::Rename(id, text) => {
                self.labels.entry(session_id(id)?).or_default().name = Some(name(&text)?)
            }
            Organize::Pin(id, pinned) => {
                if self.archived.contains(&id) {
                    return Err("Session is archived".into());
                }
                self.labels.entry(session_id(id)?).or_default().pinned = pinned
            }
            Organize::RenameWorkspace(id, text) => {
                let workspace = self
                    .workspaces
                    .iter_mut()
                    .find(|w| w.id == id && id != PLAYGROUND)
                    .ok_or("Cannot rename this workspace")?;
                workspace.name = name(&text)?;
            }
        }
        Ok(())
    }
}

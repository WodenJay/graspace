use gsp_core::{Failure, Label, Organize, PLAYGROUND, Session, SessionRow, Sidebar, Workspace};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Completion {
    pub turn: u64,
    pub unread: bool,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Organization {
    labels: BTreeMap<u64, Label>,
    workspaces: Vec<Workspace>,
    selected_workspace: Option<u64>,
    playground_folded: bool,
    playground_directory: Option<std::path::PathBuf>,
    archived: std::collections::BTreeSet<u64>,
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

impl Organization {
    pub fn workspace(&self, id: u64) -> Result<Workspace, Failure> {
        if id == PLAYGROUND {
            return Ok(Workspace {
                id,
                name: "Playground".into(),
                directory: self
                    .playground_directory
                    .clone()
                    .unwrap_or_else(|| std::env::temp_dir().join("graspace-playground")),
            });
        }
        self.workspaces
            .iter()
            .find(|w| w.id == id)
            .cloned()
            .ok_or("Unknown workspace".into())
    }

    fn all(&self) -> Vec<Workspace> {
        let mut list = self.workspaces.clone();
        list.push(self.workspace(PLAYGROUND).unwrap());
        list
    }

    fn select_workspace(&mut self, id: u64) {
        self.selected = None;
        self.selected_workspace = Some(id);
    }

    pub fn add_workspace(&mut self, directory: std::path::PathBuf) -> Result<Workspace, Failure> {
        let target = directory_key(&directory)?;
        let workspace = self
            .all()
            .into_iter()
            .find(|w| directory_key(&w.directory).ok().as_ref() == Some(&target))
            .unwrap_or_else(|| {
                let workspace = Workspace {
                    id: self.workspaces.last().map_or(1, |w| w.id + 1),
                    name: directory
                        .file_name()
                        .unwrap_or(directory.as_os_str())
                        .to_string_lossy()
                        .into_owned(),
                    directory,
                };
                self.workspaces.push(workspace.clone());
                workspace
            });
        self.select_workspace(workspace.id);
        Ok(workspace)
    }

    /// Ids are reused, so a discarded row must not leave anything behind.
    pub fn replace(&mut self, discarded: u64, by: u64) {
        self.labels.remove(&discarded);
        self.updated.remove(&discarded);
        self.archived.remove(&discarded);
        self.completed.remove(&discarded);
        if self.selected == Some(discarded) {
            self.selected = Some(by);
        }
    }

    pub fn touch(&mut self, id: u64) {
        use std::time::SystemTime;
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let last = self.updated.values().max().copied().unwrap_or_default();
        self.updated.insert(id, now.max(last.saturating_add(1)));
    }

    pub fn updated(&self, id: u64) -> u64 {
        self.updated.get(&id).copied().unwrap_or_default()
    }

    pub fn label(&self, id: u64) -> Label {
        self.labels.get(&id).cloned().unwrap_or_default()
    }

    pub fn set_archived(&mut self, id: u64, archived: bool) {
        if archived {
            self.labels.entry(id).or_default().pinned = false;
            self.archived.insert(id);
        } else {
            self.archived.remove(&id);
        }
    }

    pub fn sidebar(&self, rows: Vec<SessionRow>) -> Sidebar {
        let (mut rows, archived): (Vec<_>, _) = rows
            .into_iter()
            .partition(|row| !self.archived.contains(&row.session.id));
        rows.sort_by_key(|r| {
            if r.label.pinned {
                0
            } else if r.session.workspace_id == PLAYGROUND {
                u64::MAX
            } else {
                r.session.workspace_id
            }
        });
        Sidebar {
            playground_folded: self.playground_folded,
            selected: self.selected,
            selected_workspace: self.selected_workspace,
            rows,
            archived,
            workspaces: self.all(),
        }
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
            Organize::TogglePlayground => self.playground_folded = !self.playground_folded,
            Organize::SetPlaygroundDirectory(directory) => {
                let target = directory_key(&directory)?;
                if self
                    .workspaces
                    .iter()
                    .any(|w| directory_key(&w.directory).as_ref() == Ok(&target))
                {
                    return Err(Failure::WorkspaceConflict);
                }
                self.playground_directory = Some(directory);
            }
            Organize::Select(id) => {
                self.selected = Some(session_id(id)?);
                self.selected_workspace = None;
            }
            Organize::SelectWorkspace(id) => {
                self.workspace(id)?;
                self.select_workspace(id);
            }
            Organize::Unarchive(id) => {
                self.set_archived(session_id(id)?, false);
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
                    .find(|w| w.id == id)
                    .ok_or("Cannot rename this workspace")?;
                workspace.name = name(&text)?;
            }
        }
        Ok(())
    }
}

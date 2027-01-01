use crate::{SessionRow, SessionState};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub name: Option<String>,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: u64,
    pub directory: std::path::PathBuf,
    pub name: String,
    pub folded: bool,
    pub archived: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastConversation {
    pub kind: crate::AgentKind,
    pub id: String,
    pub title: String,
    pub last_used: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryFolder {
    pub directory: std::path::PathBuf,
    pub last_used: i64,
    pub count: usize,
    /// Conversation starts by local day, oldest first, ending today.
    pub activity: Vec<u32>,
}

impl HistoryFolder {
    pub const ACTIVITY_DAYS: usize = 12 * 7;
}

pub const PLAYGROUND: u64 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListTarget {
    Session(u64),
    Workspace(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Removal {
    Confirm,
    Undo,
    Done,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sidebar {
    pub updates_delayed: bool,
    pub temporary_playground: bool,
    pub selected: Option<u64>,
    pub rows: Vec<SessionRow>,
    pub archived: Vec<SessionRow>,
    pub workspaces: Vec<Workspace>,
    pub undo_remove: Option<u64>,
    pub selected_workspace: Option<u64>,
}

impl Sidebar {
    pub fn overview(&self, workspace: u64) -> Vec<(SessionState, Vec<&SessionRow>)> {
        use SessionState::*;
        [NeedsYou, Working, Idle]
            .into_iter()
            .filter_map(|state| {
                let mut rows: Vec<_> = self
                    .rows
                    .iter()
                    .filter(|r| r.session.workspace_id == workspace && r.state() == state)
                    .collect();
                if state == NeedsYou {
                    rows.sort_by_key(|r| std::cmp::Reverse(r.updated));
                }
                (!rows.is_empty()).then_some((state, rows))
            })
            .collect()
    }

    pub fn active_workspaces(&self) -> impl Iterator<Item = &Workspace> {
        self.workspaces.iter().filter(|w| !w.archived)
    }

    pub fn workspace(&self, id: u64) -> &Workspace {
        self.workspaces
            .iter()
            .find(|w| w.id == id)
            .expect("session belongs to a workspace")
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Updated,
    Created,
    Name,
}

impl Sidebar {
    fn matches(&self, row: &SessionRow, query: &str) -> bool {
        query.is_empty()
            || row.title().to_lowercase().contains(query)
            || self
                .workspace(row.session.workspace_id)
                .name
                .to_lowercase()
                .contains(query)
            || row
                .session
                .workspace
                .to_string_lossy()
                .to_lowercase()
                .contains(query)
    }
}

impl Sidebar {
    pub fn search(&self, query: &str) -> Vec<&SessionRow> {
        let query = query.to_lowercase();
        let mut hits: Vec<_> = self
            .rows
            .iter()
            .chain(&self.archived)
            .filter(|r| self.matches(r, &query))
            .collect();
        hits.sort_by_key(|r| std::cmp::Reverse(r.updated));
        hits.truncate(30);
        hits
    }

    pub fn workspace_order(&self) -> std::collections::HashMap<u64, usize> {
        self.workspaces
            .iter()
            .enumerate()
            .map(|(i, w)| (w.id, i))
            .collect()
    }

    pub fn page(
        &self,
        archived: bool,
        query: &str,
        sort: Sort,
        workspace: Option<u64>,
    ) -> Vec<&SessionRow> {
        let rows = if archived { &self.archived } else { &self.rows };
        let query = query.to_lowercase();
        let mut hits: Vec<_> = rows
            .iter()
            .filter(|r| {
                workspace.is_none_or(|id| id == r.session.workspace_id) && self.matches(r, &query)
            })
            .collect();
        match sort {
            Sort::Updated => hits.sort_by_key(|r| std::cmp::Reverse(r.updated)),
            Sort::Created => hits.sort_by_key(|r| std::cmp::Reverse(r.session.id)),
            Sort::Name => hits.sort_by_cached_key(|r| r.title().to_lowercase()),
        }
        let order = self.workspace_order();
        hits.sort_by_key(|r| order[&r.session.workspace_id]);
        hits
    }
}

#[derive(Serialize, Deserialize)]
pub enum Organize {
    Rename(u64, String),
    Pin(u64, bool),
    RenameWorkspace(u64, String),
    SelectWorkspace(u64),
    Unarchive(u64),
    Select(u64),
    ToggleWorkspace(u64),
    MoveWorkspace(u64, Option<u64>),
    SetPlaygroundDirectory(std::path::PathBuf),
    Reveal(u64),
}

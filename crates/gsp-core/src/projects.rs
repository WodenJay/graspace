use crate::{SessionRow, Status};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub name: Option<String>,
    pub project: Option<String>,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Group {
    Pinned,
    Projects,
    Project(String),
    Unsorted,
}

impl SessionRow {
    pub fn group(&self) -> Group {
        if self.label.pinned {
            Group::Pinned
        } else if let Some(name) = &self.label.project {
            Group::Project(name.clone())
        } else {
            Group::Unsorted
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sidebar {
    pub selected: Option<u64>,
    pub rows: Vec<SessionRow>,
    pub archived: Vec<SessionRow>,
    pub projects: Vec<String>,
    pub collapsed: Vec<Group>,
}

impl Sidebar {
    pub fn collapsed_status(&self, group: &Group) -> Status {
        let Group::Project(name) = group else {
            return Status::None;
        };
        if !self.collapsed.contains(group) {
            return Status::None;
        }
        self.rows
            .iter()
            .filter(|row| !row.label.pinned && row.label.project.as_ref() == Some(name))
            .map(|row| row.status)
            .max_by_key(|status| match status {
                Status::None => 0,
                Status::Done => 1,
                Status::Working => 2,
                Status::Blocked => 3,
            })
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Updated,
    Created,
    Name,
}

impl SessionRow {
    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.title().to_lowercase().contains(query)
            || self
                .label
                .project
                .as_ref()
                .is_some_and(|p| p.to_lowercase().contains(query))
            || self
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
            .filter(|r| r.matches(&query))
            .collect();
        hits.sort_by_key(|r| std::cmp::Reverse(r.updated));
        hits.truncate(30);
        hits
    }

    pub fn page(
        &self,
        archived: bool,
        query: &str,
        sort: Sort,
        project: Option<&str>,
    ) -> Vec<&SessionRow> {
        let rows = if archived { &self.archived } else { &self.rows };
        let query = query.to_lowercase();
        let mut hits: Vec<_> = rows
            .iter()
            .filter(|r| {
                project.is_none_or(|p| p == r.label.project.as_deref().unwrap_or_default())
                    && r.matches(&query)
            })
            .collect();
        match sort {
            Sort::Updated => hits.sort_by_key(|r| std::cmp::Reverse(r.updated)),
            Sort::Created => hits.sort_by_key(|r| std::cmp::Reverse(r.session.id)),
            Sort::Name => hits.sort_by_cached_key(|r| r.title().to_lowercase()),
        }
        hits.sort_by_cached_key(|r| {
            r.label
                .project
                .as_ref()
                .and_then(|p| self.projects.iter().position(|name| name == p))
                .unwrap_or(usize::MAX)
        });
        hits
    }
}

#[derive(Serialize, Deserialize)]
pub enum Organize {
    Rename(u64, String),
    Pin(u64, bool),
    Move(u64, Option<String>),
    CreateProject(String, Option<u64>),
    RenameProject(String, String),
    RemoveProject(String),
    Toggle(Group),
    Unarchive(u64),
    Select(u64),
}

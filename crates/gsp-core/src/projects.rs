use crate::{Session, SessionRow, Status};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    pub rows: Vec<SessionRow>,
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

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Organization {
    labels: BTreeMap<u64, Label>,
    projects: Vec<String>,
    collapsed: Vec<Group>,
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
}

fn name(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err("Invalid name");
    }
    Ok(text.to_owned())
}

impl Organization {
    // A new conversation inherits only its project. A discarded provisional
    // row must not leave labels behind for a future reuse of its numeric id.
    pub fn follow_conversation(&mut self, source: u64, rows: &[Session]) {
        if !rows.iter().any(|s| s.id == source) {
            self.labels.remove(&source);
        } else if let Some(project) = self.label(source).project
            && let Some(new) = rows.last()
        {
            self.labels.entry(new.id).or_default().project = Some(project);
        }
    }

    pub fn label(&self, id: u64) -> Label {
        self.labels.get(&id).cloned().unwrap_or_default()
    }

    pub fn sidebar(&self, mut rows: Vec<SessionRow>) -> Sidebar {
        let order: BTreeMap<_, _> = self
            .projects
            .iter()
            .enumerate()
            .map(|(i, p)| (p, i + 1))
            .collect();
        rows.sort_by_cached_key(|r| {
            if r.label.pinned {
                0
            } else {
                r.label.project.as_ref().map_or(usize::MAX, |p| order[p])
            }
        });
        Sidebar {
            rows,
            projects: self.projects.clone(),
            collapsed: self.collapsed.clone(),
        }
    }

    fn replace_project(&mut self, old: String, new: Option<String>) -> Result<(), &'static str> {
        let i = self
            .projects
            .iter()
            .position(|p| p == &old)
            .ok_or("Unknown project")?;
        if let Some(p) = &new {
            if p != &old && self.projects.contains(p) {
                return Err("Project already exists");
            }
            self.projects[i] = p.clone();
        } else {
            self.projects.remove(i);
        }
        for label in self
            .labels
            .values_mut()
            .filter(|l| l.project.as_ref() == Some(&old))
        {
            label.project.clone_from(&new);
        }
        if let Some(i) = self
            .collapsed
            .iter()
            .position(|g| g == &Group::Project(old.clone()))
        {
            self.collapsed.remove(i);
            if let Some(p) = new {
                self.collapsed.push(Group::Project(p));
            }
        }
        Ok(())
    }

    pub fn apply(&mut self, change: Organize, sessions: &[Session]) -> Result<(), &'static str> {
        let session_id = |id| {
            if sessions.iter().any(|s| s.id == id) {
                Ok(id)
            } else {
                Err("Unknown session")
            }
        };
        match change {
            Organize::Rename(id, text) => {
                self.labels.entry(session_id(id)?).or_default().name = Some(name(&text)?)
            }
            Organize::Pin(id, pinned) => {
                self.labels.entry(session_id(id)?).or_default().pinned = pinned
            }
            Organize::RenameProject(old, text) => self.replace_project(old, Some(name(&text)?))?,
            Organize::RemoveProject(old) => self.replace_project(old, None)?,
            Organize::Toggle(group) => {
                if let Group::Project(p) = &group
                    && !self.projects.contains(p)
                {
                    return Err("Unknown project");
                }
                if let Some(i) = self.collapsed.iter().position(|g| *g == group) {
                    self.collapsed.remove(i);
                } else {
                    self.collapsed.push(group);
                }
            }
            Organize::Move(id, project) => {
                if let Some(p) = &project
                    && !self.projects.contains(p)
                {
                    return Err("Unknown project");
                }
                if let Some(p) = &project {
                    self.collapsed
                        .retain(|g| !matches!(g, Group::Project(q) if p == q));
                }
                self.labels.entry(session_id(id)?).or_default().project = project;
            }
            Organize::CreateProject(text, session) => {
                let project = name(&text)?;
                if let Some(id) = session {
                    self.labels.entry(session_id(id)?).or_default().project = Some(project.clone());
                }
                self.collapsed
                    .retain(|g| !matches!(g, Group::Project(q) if &project == q));
                if !self.projects.contains(&project) {
                    self.projects.push(project);
                }
            }
        }
        Ok(())
    }
}

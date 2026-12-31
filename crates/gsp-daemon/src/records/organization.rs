use gsp_core::{Failure, Group, Label, Organize, Session, SessionRow, Sidebar};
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
    projects: Vec<String>,
    collapsed: Vec<Group>,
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

impl Organization {
    /// A new conversation inherits only its project.
    pub fn inherit(&mut self, from: u64, to: u64) {
        if let Some(project) = self.label(from).project {
            self.labels.entry(to).or_default().project = Some(project);
        }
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
            selected: self.selected,
            rows,
            archived,
            projects: self.projects.clone(),
            collapsed: self.collapsed.clone(),
        }
    }

    fn replace_project(&mut self, old: String, new: Option<String>) -> Result<(), Failure> {
        let i = self
            .projects
            .iter()
            .position(|p| p == &old)
            .ok_or("Unknown project")?;
        if let Some(p) = &new {
            if p != &old && self.projects.contains(p) {
                return Err(Failure::ProjectExists);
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

    pub fn apply(&mut self, change: Organize, sessions: &[Session]) -> Result<(), Failure> {
        let session_id = |id| {
            if sessions.iter().any(|s| s.id == id) {
                Ok(id)
            } else {
                Err(Failure::from("Unknown session"))
            }
        };
        match change {
            Organize::Select(id) => self.selected = Some(session_id(id)?),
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
            Organize::RenameProject(old, text) => self.replace_project(old, Some(name(&text)?))?,
            Organize::RemoveProject(old) => self.replace_project(old, None)?,
            Organize::Toggle(group) => {
                if let Group::Project(p) = &group
                    && !self.projects.contains(p)
                {
                    return Err("Unknown project".into());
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
                    return Err("Unknown project".into());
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

mod projects;
mod settings;
pub use projects::*;
use serde::{Deserialize, Serialize};
pub use settings::{Scheme, Settings, Theme};
use std::path::PathBuf;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone)]
pub struct Session {
    pub id: u64,
    pub workspace: PathBuf,
    pub terminal: String,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone)]
pub struct SessionRow {
    pub session: Session,
    pub live: bool,
    pub command: Option<String>,
    pub label: Label,
}

impl SessionRow {
    pub fn title(&self) -> std::borrow::Cow<'_, str> {
        if let Some(name) = self.label.name.as_ref().or(self.command.as_ref()) {
            return name.as_str().into();
        }
        let path = &self.session.workspace;
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
    }
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Sessions,
    Create(PathBuf),
    QuitAll,
    // A new installer talks to the previous daemon. Keep this wire index stable.
    PrepareUpgrade,
    Activity(u64),
    Sidebar,
    Reopen(u64),
    Settings,
    SetSettings(Settings),
    Shells,
    Organize(Organize),
}

#[derive(Serialize, Deserialize)]
pub enum Reply {
    Sessions(Vec<Session>),
    Created(Session),
    Stopped,
    Updated,
    Sidebar(Sidebar),
    Settings(Settings),
    Shells(Vec<PathBuf>),
}

pub type Response = Result<Reply, String>;

use crate::{ALL, Resume};
use gsp_core::{AgentKind, Session, Status};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

#[derive(Serialize, Deserialize)]
pub struct Conversation {
    pub kind: gsp_core::AgentKind,
    pub id: String,
    pub directory: PathBuf,
    pub started: i64,
    pub last_used: i64,
    pub subagent: bool,
    pub title: String,
    pub events: Vec<Event>,
}

// Keep entry identity, not just per-file totals: forks copy (id, timestamp)
// pairs. Usage can count these once without losing abandoned branches or
// subagent costs. Turns are counted only for non-subagent conversations.
#[derive(Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub timestamp: i64,
    pub turn: bool,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub tokens: u64,
    pub cost: f64,
}

/// A confirmed report's conversation, as found on disk.
pub struct Identity {
    pub id: String,
    pub title: Option<String>,
    /// Resuming would drop options the agent was started with.
    pub restricted: bool,
    pub directory: PathBuf,
}

pub trait History: Send + Sync {
    fn start(&self) -> (Option<String>, Vec<&'static str>) {
        (None, vec![])
    }
    fn unknown(&self) -> io::Result<Vec<&'static str>> {
        Ok(vec![])
    }
    fn identify(&self, workspace: &Path, resume: &Resume) -> Option<Identity>;
    fn resume<'a>(&self, workspace: &Path, id: &'a str) -> io::Result<Vec<&'a str>>;
    fn scan(&self, directories: &[PathBuf]) -> Box<dyn Scan>;
    fn messages(&self) -> Box<dyn Messages>;
}

pub trait Scan {
    fn visit(&self, add: &mut dyn FnMut(PathBuf, SystemTime, u64, bool));
    fn read(&self, path: &Path, nested: bool) -> io::Result<Option<Conversation>>;
    fn resumable(&self, path: &Path, record: &Conversation) -> bool;
}

pub trait Messages {
    fn sent(&mut self, row: &Session) -> bool;
    fn detail(&self, status: Status, message: Option<&str>) -> Option<String>;
}

pub type HistoryRoots = HashMap<AgentKind, Box<dyn Scan>>;

#[derive(Clone)]
pub struct Conversations(Arc<HashMap<AgentKind, Box<dyn History>>>);

impl Conversations {
    pub fn from_env() -> Self {
        Self::new(None)
    }

    pub fn in_agent_directory(directory: PathBuf) -> Self {
        Self::new(Some(directory))
    }

    fn new(directory: Option<PathBuf>) -> Self {
        Self(Arc::new(
            ALL.iter()
                .map(|a| (a.kind(), a.history(directory.clone())))
                .collect(),
        ))
    }

    pub fn get(&self, kind: AgentKind) -> Option<&dyn History> {
        self.0.get(&kind).map(Box::as_ref)
    }

    pub fn arguments(&self, session: &mut Session, new: bool) -> io::Result<Vec<String>> {
        let Some(agent) = &mut session.agent else {
            return Ok(Vec::new());
        };
        let history = self
            .get(agent.kind)
            .ok_or(gsp_core::Failure::AgentNotFound)?;
        let args = if new {
            let (id, mut args) = history.start();
            agent.conversation = id;
            if let Some(id) = agent.conversation.as_deref() {
                args.push(id);
            }
            args
        } else if let Some(id) = &agent.conversation {
            history.resume(&session.workspace, id)?
        } else {
            history.unknown()?
        };
        Ok(args.into_iter().map(str::to_owned).collect())
    }

    pub fn roots(&self, directories: Vec<PathBuf>) -> HistoryRoots {
        self.0
            .iter()
            .map(|(&kind, history)| (kind, history.scan(&directories)))
            .collect()
    }
}

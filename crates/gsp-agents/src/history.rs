use crate::{ALL, Resume};
use gsp_core::{AgentKind, Session, Status};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{self, BufRead, Read},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

// Bound each entry, not the file: a rename can follow a large tool result.
// Returns the length, zero at the end. The last line may be incomplete.
pub(crate) fn next_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> std::io::Result<usize> {
    const LIMIT: u64 = 32 << 20;
    loop {
        line.clear();
        let n = reader.by_ref().take(LIMIT).read_until(b'\n', line)?;
        if n as u64 != LIMIT || line.ends_with(b"\n") {
            return Ok(n);
        }
        reader.skip_until(b'\n')?;
    }
}

pub(crate) fn prompt_text(content: &serde_json::Value) -> Option<&str> {
    content.as_str().or_else(|| {
        content
            .as_array()?
            .iter()
            .find(|part| part["type"] == "text")?["text"]
            .as_str()
    })
}

pub(crate) fn conversation_name(text: &str) -> Option<String> {
    let text: String = text
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(160)
        .collect();
    (!text.is_empty()).then_some(text)
}

pub(crate) fn local(path: &Path) -> bool {
    #[cfg(windows)]
    if let Some(std::path::Component::Prefix(prefix)) = path.components().next()
        && !matches!(
            prefix.kind(),
            std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
        )
    {
        return false;
    }
    path.is_absolute()
}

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

pub enum Attribution {
    Unknown,
    Ambiguous,
    Known(u32, Identity),
}

pub trait History: Send + Sync {
    /// Reconcile process-owned state. `changed` indicates new terminal output.
    fn foreground(&self, _: &Session, _: bool, _: &dyn Fn(u32) -> bool) -> Attribution {
        Attribution::Unknown
    }
    fn start(&self) -> (Option<String>, Vec<&'static str>) {
        (None, vec![])
    }
    fn unknown(&self) -> io::Result<Vec<&'static str>> {
        Ok(vec![])
    }
    fn identify(&self, workspace: &Path, resume: &Resume) -> Option<Identity>;
    fn resume<'a>(&self, workspace: &'a Path, id: &'a str) -> io::Result<Vec<&'a str>>;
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

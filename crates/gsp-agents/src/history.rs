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

/// Who wrote a message sent as the user.
pub(crate) enum Said<T> {
    /// Empty for a prompt without text, such as an image.
    Prompt(T),
    /// The agent itself, for example to report on a background task.
    Injected,
    /// Its content is missing or unreadable, so nothing says that it went unused.
    Unknown,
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
    /// The id and time of each record that is not a prompt, though earlier
    /// rules could have counted it as a turn.
    #[serde(skip)]
    pub injected: Vec<(String, i64)>,
    /// The time of each running total that itemized responses cover, though
    /// earlier rules could have counted it on top of them.
    #[serde(skip)]
    pub itemized: Vec<i64>,
}

// Adapters supply an agent-wide identity shared by copies and forks.
// An empty id means there is no reliable deduplication key.
#[derive(PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub timestamp: i64,
    pub turn: bool,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub tokens: u64,
    pub cost: Option<f64>,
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
    /// None if the conversation or its message history cannot be verified.
    fn has_user_message(&self, workspace: &Path, id: Option<&str>) -> Option<bool>;
    /// Some agents can hold a writer lock before they produce any output.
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
    fn resume<'a>(&self, workspace: &'a mut PathBuf, id: &'a str) -> io::Result<Vec<&'a str>>;
    fn scan(&self, directories: &[PathBuf]) -> Scan;
    fn messages(&self) -> Box<dyn Messages>;
}

#[derive(Default)]
pub struct Snapshot {
    pub current: Vec<Conversation>,
    pub usage_only: Vec<Conversation>,
}

/// How an agent's conversations are listed depends on how it stores them.
pub enum Scan {
    /// One file per conversation, read again only after a change.
    Files(Box<dyn Transcripts>),
    /// Always read whole. An error leaves the last successful snapshot in place.
    Database(Box<dyn Fn() -> io::Result<Snapshot>>),
}

pub trait Transcripts {
    /// Raise this when unchanged files would read differently, such as after a
    /// correction to what counts as a prompt. They are then read again.
    fn rules(&self) -> u8;
    /// Passes each file's path, time, fingerprint and whether a subagent wrote it.
    fn visit(&self, add: &mut dyn FnMut(PathBuf, SystemTime, u64, bool));
    fn read(&self, path: &Path, nested: bool) -> io::Result<Option<Conversation>>;
    fn resumable(&self, path: &Path, record: &Conversation) -> bool;
}

pub trait Messages {
    fn locations(&self) -> &[PathBuf];
    fn sent(&mut self, row: &Session) -> bool;
    /// Corrects the conversation's title if the agent records it on disk.
    /// `window` is the terminal's title. Call this after `sent`.
    fn name(&mut self, _row: &mut Session, _window: Option<&str>) {}
    fn activity(&self, status: Status, message: Option<&str>) -> gsp_core::Activity;
}

pub type HistoryRoots = HashMap<AgentKind, Scan>;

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

    pub fn unused(&self, row: &Session) -> bool {
        let Some(agent) = &row.agent else {
            return false;
        };
        !row.is_dormant()
            && !agent.unverified
            && agent.duplicate.is_none()
            && self.get(agent.kind).and_then(|history| {
                history.has_user_message(&row.workspace, agent.conversation.as_deref())
            }) == Some(false)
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
            history.resume(&mut session.workspace, id)?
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

/// What `kind` offers to resume from `directory`, as the daemon scans it.
#[cfg(test)]
pub(crate) fn listed(directory: &Path, kind: AgentKind) -> Vec<Conversation> {
    let roots = Conversations::in_agent_directory(directory.to_owned()).roots(Vec::new());
    let scan = match &roots[&kind] {
        Scan::Files(scan) => scan,
        Scan::Database(read) => return read().unwrap().current,
    };
    let mut found = Vec::new();
    scan.visit(&mut |path, _, _, nested| {
        found.extend(
            scan.read(&path, nested)
                .unwrap()
                .filter(|record| scan.resumable(&path, record)),
        );
    });
    found
}

/// The request a Session on this conversation shows.
#[cfg(test)]
pub(crate) fn live(directory: &Path, kind: AgentKind, id: &str) -> Option<String> {
    let conversations = Conversations::in_agent_directory(directory.to_owned());
    let mut messages = conversations.get(kind).unwrap().messages();
    messages.sent(&Session {
        id: 1,
        workspace_id: 1,
        workspace: directory.to_owned(),
        terminal: String::new(),
        agent: Some(gsp_core::Agent {
            kind,
            conversation: Some(id.into()),
            ..Default::default()
        }),
    });
    messages.activity(Status::None, None).task
}

mod failure;
mod place;
mod settings;
mod themes;
mod workspaces;
pub use failure::Failure;
pub use place::{EXTERNAL_FILE, Place};
use serde::{Deserialize, Serialize};
pub use settings::{AutoSave, ColorMode, NewButton, Settings, Theme};
use std::{ffi::OsString, path::PathBuf};
pub use themes::Palette;
pub use workspaces::*;

/// Stable wire and storage tag assigned by the adapter.
#[derive(
    Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Clone, Copy, Default,
)]
pub struct AgentKind(pub u8);

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone)]
pub struct Session {
    pub id: u64,
    pub workspace_id: u64,
    /// Directory to start or resume in, independent of workspace membership.
    pub workspace: PathBuf,
    pub terminal: String,
    pub agent: Option<Agent>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone)]
pub struct SessionRow {
    pub session: Session,
    pub live: bool,
    pub updated: u64,
    pub command: Option<String>,
    pub label: Label,
    pub activity: Activity,
    pub status: Status,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Default)]
pub struct Activity {
    pub since_ms: Option<u64>,
    pub kind: Option<String>,
    pub task: Option<String>,
    pub progress: Option<String>,
    pub action: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy, Default)]
pub enum Status {
    #[default]
    None,
    Working,
    Blocked,
    Done,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Default)]
pub struct Agent {
    pub kind: AgentKind,
    pub title: Option<String>,
    pub launch: Launch,
    pub duplicate: Option<u64>,
    pub conversation: Option<String>,
    pub restricted: bool,
    pub reporter: Option<u32>,
    /// The foreground process reported a session we could not verify.
    pub unverified: bool,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy, Default)]
pub enum Launch {
    #[default]
    Direct,
    /// Foreground process, which can be a launcher rather than the reporter.
    InShell(u32),
}

impl Agent {
    pub fn key(&self) -> Option<(AgentKind, String)> {
        Some((self.kind, self.conversation.clone()?))
    }
}

impl Session {
    /// The current server has no terminal address for this session.
    pub fn is_dormant(&self) -> bool {
        self.terminal.is_empty()
    }
}

/// Display state. Status retains the reason for attention.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SessionState {
    NeedsYou,
    Working,
    Idle,
    Ended,
}

impl SessionRow {
    pub fn state(&self) -> SessionState {
        if !self.live {
            return SessionState::Ended;
        }
        match self.status {
            Status::Blocked | Status::Done => SessionState::NeedsYou,
            Status::Working => SessionState::Working,
            Status::None => SessionState::Idle,
        }
    }

    pub fn jump_to(&self) -> Option<u64> {
        self.session.agent.as_ref()?.duplicate.filter(|_| self.live)
    }
    pub fn title(&self) -> std::borrow::Cow<'_, str> {
        if let Some(name) = &self.label.name {
            return name.as_str().into();
        }
        if let Some(agent) = &self.session.agent {
            return agent.title.as_deref().unwrap_or("New session").into();
        }
        if let Some(name) = &self.command {
            return name.as_str().into();
        }
        let path = &self.session.workspace;
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Notification {
    pub session: u64,
    pub title: String,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activation {
    Open,
    Session(u64),
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Updates {
    pub automatic: bool,
    pub status: UpdateStatus,
    // A verified package remains usable while a newer one downloads.
    pub ready: Option<String>,
    pub can_install: bool,
    pub install_failed: Option<InstallFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallFailure {
    pub version: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateStatus {
    Unchecked,
    Checking,
    Current,
    Ready,
    Failed(String),
    Downloading { version: String, percent: u8 },
    DownloadFailed { version: String, reason: String },
    Installing,
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    // An installer sends Sessions and PrepareUpgrade to the previous daemon, and an uninstaller
    // can send QuitAll to another version. Keep their wire indexes and that of Reply::Stopped stable.
    Sessions,
    Create(u64),
    QuitAll,
    PrepareUpgrade,
    Activity(u64),
    Sidebar,
    Reopen {
        id: u64,
        confirmed: bool,
    },
    Settings,
    SetSettings(Settings),
    Shells,
    CreateAgent(u64, AgentKind),
    Organize(Organize),
    Viewing(u64),
    Archive {
        id: u64,
        confirmed: bool,
    },
    TakeNotification,
    Activate(Activation),
    TakeActivation,
    RequestQuit,
    Updates,
    SetAutomaticUpdates(bool),
    CheckForUpdates,
    InstallUpdate(String),
    AddWorkspace(PathBuf),
    ArchiveWorkspace {
        id: u64,
        confirmed: bool,
    },
    Remove {
        target: ListTarget,
        confirmed: bool,
    },
    UndoRemove(u64),
    HistoryFolders,
    Conversations(u64),
    OpenConversation(u64, AgentKind, String),
    Usage,
    Graph(u64, usize),
    Details(u64, Selection),
    Diff(u64, Selection, String, String),
    Files,
    TerminalPath(u64, Vec<String>),
    /// A desktop window opened, with the login exports it could read.
    LoginEnvironment(Option<Vec<(OsString, OsString)>>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Graph {
    Ready(Repository),
    Outside,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    pub base: Option<Branch>,
    pub trees: Vec<Worktree>,
    pub commits: Vec<Commit>,
    pub more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    pub name: String,
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    pub changed_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    #[serde(default)]
    pub sessions: Vec<u64>,
    pub changes: Option<Changes>,
    pub path: PathBuf,
    pub name: String,
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub subject: String,
    pub date: u64,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Selection {
    Tree(PathBuf),
    Commit(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub previous: Option<String>,
    pub also: Vec<PathBuf>,
    pub group: String,
    pub path: String,
    pub status: char,
    pub lines: Option<(usize, usize)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub owner: Option<PathBuf>,
    pub standing: String,
    pub files: Vec<FileChange>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diff {
    pub current: Option<FileTree>,
    pub lines: Vec<String>,
    pub more: usize,
    pub binary: bool,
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
    ConfirmArchive,
    ConfirmDefaults,
    Notification(Option<Notification>),
    Activation(Option<Activation>),
    ConfirmQuit(usize),
    Updates(Updates),
    Workspace(Workspace),
    Removal(Removal),
    HistoryFolders(Option<Vec<HistoryFolder>>),
    Conversations(Option<Vec<PastConversation>>),
    Usage(Usage),
    Graph(Option<Graph>),
    Details(Option<Details>),
    Diff(Option<Diff>),
    Files,
    TerminalPath(Option<TerminalPath>),
    /// The PATH agents start with, or None without the login exports.
    LoginPath(Option<OsString>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalPath {
    pub place: Place,
    pub position: Option<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTree {
    pub path: PathBuf,
    pub directory: PathBuf,
    pub name: String,
    pub base: bool,
    pub own: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub status: Option<FileStatus>,
    pub name: String,
    pub folder: bool,
    pub ignored: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Gbk,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub encoding: Encoding,
    pub text: String,
    pub revision: Revision,
}

impl Document {
    pub fn normalized(&self) -> String {
        self.text.replace("\r\n", "\n").replace('\r', "\n")
    }
}

pub type Revision = [u8; 32];

pub enum Save {
    Saved(Document),
    Changed(Revision),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileStatus {
    New,
    Changed,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileContent {
    Text(Document),
    ReadOnly(String, Revision),
    Missing,
    Image(Vec<u8>),
    Binary,
    TooLarge,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Usage {
    Scanning(usize),
    Ready(Vec<UsageRow>),
}

/// Local hourly totals. No conversation identity, titles or directory names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageRow {
    pub kind: AgentKind,
    pub date: (i16, i8, i8),
    pub hour: i8,
    pub workspace: Option<u64>,
    pub model: String,
    pub tokens: u64,
    pub sessions: u64,
    pub turns: u64,
    pub cost: Option<f64>,
}

pub type Response = Result<Reply, Failure>;

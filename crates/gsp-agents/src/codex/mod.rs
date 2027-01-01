use crate::{Adapter, Conversation, History, Identity, Messages, Report, Resume, Scan};
use gsp_core::{AgentKind, Failure, Session, Status};
use std::{
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[cfg(windows)]
mod locks;
mod rollout;

pub struct Codex;
struct Home(Option<PathBuf>);

impl Adapter for Codex {
    fn kind(&self) -> AgentKind {
        AgentKind(2)
    }
    fn name(&self) -> &'static str {
        "Codex"
    }
    fn logo(&self) -> &'static [u8] {
        include_bytes!("logo.svg")
    }
    fn stop_keys(&self) -> &'static [&'static [u8]] {
        &[b"\x03"]
    }
    fn paste_image(&self) -> Option<&'static [u8]> {
        Some(b"\x16")
    }
    fn required_commands(&self) -> &'static [&'static str] {
        &["codex"]
    }
    fn recognizes(&self, command: &str, app: Option<&str>) -> bool {
        let program = |name: &str| {
            command.eq_ignore_ascii_case(name)
                || command.eq_ignore_ascii_case(&format!("{name}.exe"))
        };
        program("codex") || (program("node") && app == Some("codex"))
    }
    fn parse(&self, osc: &str, _: &Path) -> Option<Report> {
        #[cfg(unix)]
        if let Some(body) = osc.strip_prefix("7577;") {
            return crate::resume::parse(body, checked);
        }
        let title = osc
            .strip_prefix("0;")
            .or_else(|| osc.strip_prefix("2;"))?
            .trim();
        if title.is_empty() || title.chars().any(char::is_control) {
            return None;
        }
        Some(Report::TerminalTitle(title.chars().take(160).collect()))
    }
    fn history(&self, directory: Option<PathBuf>) -> Box<dyn History> {
        let home = directory.or_else(|| {
            std::env::var_os("CODEX_HOME")
                .filter(|s| !s.to_string_lossy().trim().is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::home_dir().map(|p| p.join(".codex")))
        });
        Box::new(Home(home))
    }
}

#[cfg(unix)]
fn checked(argv: Vec<String>, cwd: PathBuf) -> Option<Resume> {
    let [program, action, id, flags @ ..] = argv.as_slice() else {
        return None;
    };
    let executable = Path::new(program);
    if !executable.is_absolute()
        || executable.file_name()? != "codex"
        || action != "resume"
        || !(flags.is_empty() || flags == ["--no-daemon"])
        || !cwd.is_absolute()
    {
        return None;
    }
    let id = uuid::Uuid::try_parse(id).ok()?.to_string();
    Some(Resume { argv, cwd, id })
}

impl History for Home {
    #[cfg(windows)]
    fn foreground(
        &self,
        row: &Session,
        changed: bool,
        owns: &dyn Fn(u32) -> bool,
    ) -> crate::Attribution {
        let Some(root) = &self.0 else {
            return crate::Attribution::Unknown;
        };
        let result = locks::held(root, row, owns);
        if let crate::Attribution::Known(pid, identity) = result {
            if row.running_agent().is_some_and(|a| {
                a.conversation.as_ref() == Some(&identity.id)
                    && a.reporter == Some(pid)
                    && (!changed || a.title.is_some())
            }) {
                return crate::Attribution::Unknown;
            }
            return crate::Attribution::Known(
                pid,
                rollout::lookup(root, &identity.id).unwrap_or(identity),
            );
        }
        result
    }
    fn start(&self) -> (Option<String>, Vec<&'static str>) {
        (
            None,
            if cfg!(windows) {
                vec!["--no-daemon"]
            } else {
                vec![]
            },
        )
    }
    fn unknown(&self) -> io::Result<Vec<&'static str>> {
        let mut args = self.start().1;
        args.push("resume");
        Ok(args)
    }
    fn identify(&self, _: &Path, resume: &Resume) -> Option<Identity> {
        let mut identity = rollout::lookup(self.0.as_ref()?, &resume.id)?;
        identity.directory.clone_from(&resume.cwd);
        Some(identity)
    }
    fn resume<'a>(&self, workspace: &'a Path, id: &'a str) -> io::Result<Vec<&'a str>> {
        let home = self.0.as_ref().ok_or(Failure::ConversationNotFound)?;
        rollout::lookup(home, id).ok_or(Failure::ConversationNotFound)?;
        let cwd = workspace.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let mut args = self.unknown()?;
        args.extend(["--cd", cwd, id]);
        Ok(args)
    }
    fn scan(&self, _: &[PathBuf]) -> Box<dyn Scan> {
        Box::new(Codex)
    }
    fn messages(&self) -> Box<dyn Messages> {
        Box::new(Codex)
    }
}

impl Scan for Codex {
    fn visit(&self, _: &mut dyn FnMut(PathBuf, SystemTime, u64, bool)) {}
    fn read(&self, _: &Path, _: bool) -> io::Result<Option<Conversation>> {
        Ok(None)
    }
    fn resumable(&self, _: &Path, _: &Conversation) -> bool {
        false
    }
}
impl Messages for Codex {
    fn sent(&mut self, _: &Session) -> bool {
        false
    }
    fn detail(&self, _: Status, _: Option<&str>) -> Option<String> {
        None
    }
}

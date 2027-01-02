use crate::{Adapter, History, Identity, Report, Resume, Scan};
use gsp_core::{AgentKind, Failure};
use std::{
    io,
    path::{Path, PathBuf},
};

mod history;
#[cfg(windows)]
mod locks;
mod messages;
mod rollout;
mod usage;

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
    fn npm_script(&self) -> &'static str {
        "/codex/bin/codex.js"
    }
    fn one_off(&self, args: &[String]) -> bool {
        let options = &[
            "-m",
            "--model",
            "-c",
            "--config",
            "-p",
            "--profile",
            "-s",
            "--sandbox",
            "-a",
            "--ask-for-approval",
            "-C",
            "--cd",
            "-i",
            "--image",
            "--enable",
            "--disable",
            "--remote",
            "--remote-auth-token-env",
            "--local-provider",
            "--add-dir",
        ];
        let commands = &[
            "exec",
            "e",
            "review",
            "login",
            "logout",
            "mcp",
            "mcp-server",
            "app-server",
            "completion",
            "sandbox",
            "debug",
            "apply",
            "a",
            "cloud",
            "features",
            "help",
        ];
        crate::one_off(args, options, commands, &[])
    }
    fn required_commands(&self) -> &'static [&'static str] {
        &["codex"]
    }
    fn recognizes(&self, command: &str, app: Option<&str>) -> bool {
        let program = |name: &str| crate::command_matches(command, name);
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
            crate::environment::var_os("CODEX_HOME")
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
    fn messages(&self) -> Box<dyn crate::Messages> {
        Box::new(messages::Messages::new(self.0.clone()))
    }
    fn has_user_message(&self, _: &Path, id: Option<&str>) -> Option<bool> {
        rollout::has_user_message(self.0.as_ref()?, id?)
    }
    #[cfg(windows)]
    fn foreground(
        &self,
        row: &gsp_core::Session,
        changed: bool,
        owns: &dyn Fn(u32) -> bool,
    ) -> crate::Attribution {
        let Some(root) = &self.0 else {
            return crate::Attribution::Unknown;
        };
        let result = locks::held(root, row, owns);
        if let crate::Attribution::Known(pid, identity) = result {
            if row.agent.as_ref().is_some_and(|a| {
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
        let home = self.0.as_ref()?;
        let mut identity = rollout::lookup(home, &resume.id).or_else(|| {
            rollout::bare(home, &resume.id)?;
            Some(Identity {
                id: resume.id.clone(),
                directory: resume.cwd.clone(),
                restricted: false,
                title: None,
            })
        })?;
        identity.directory.clone_from(&resume.cwd);
        Some(identity)
    }
    fn resume<'a>(&self, workspace: &'a mut PathBuf, id: &'a str) -> io::Result<Vec<&'a str>> {
        let home = self.0.as_ref().ok_or(Failure::ConversationNotFound)?;
        // The writer lock can precede the rollout, leaving a provisional workspace.
        *workspace = rollout::locate(home, id)
            .ok_or(Failure::ConversationNotFound)?
            .identity
            .directory;
        let cwd = workspace.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let mut args = self.unknown()?;
        args.extend(["--cd", cwd, id]);
        Ok(args)
    }
    fn scan(&self, _: &[PathBuf]) -> Scan {
        Scan::Files(Box::new(history::Rollouts::new(self.0.as_deref())))
    }
}

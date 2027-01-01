use crate::{Adapter, History, Identity, Messages, Report, Resume, Scan};
use gsp_core::{AgentKind, Failure, Session, Status};
use std::{
    env, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub struct Claude;

impl Adapter for Claude {
    fn kind(&self) -> AgentKind {
        AgentKind(1)
    }
    fn name(&self) -> &'static str {
        "Claude Code"
    }
    fn logo(&self) -> &'static [u8] {
        include_bytes!("logo.svg")
    }
    fn stop_keys(&self) -> &'static [&'static [u8]] {
        &[b"\x03", b"\x03"]
    }
    fn paste_image(&self) -> Option<&'static [u8]> {
        // Claude binds image paste to Alt+V on Windows and Ctrl+V on Unix.
        Some(if cfg!(windows) { b"\x1bv" } else { b"\x16" })
    }
    fn required_commands(&self) -> &'static [&'static str] {
        &["claude"]
    }
    fn query(&self) -> Option<&'static [&'static str]> {
        Some(&["agents", "--json"])
    }
    fn identities(&self, bytes: &[u8]) -> Vec<(u32, Identity)> {
        let Ok(rows) = serde_json::from_slice::<Vec<serde_json::Value>>(bytes) else {
            return vec![];
        };
        rows.into_iter()
            .filter_map(|row| {
                if row["kind"] != "interactive" {
                    return None;
                }
                let pid = u32::try_from(row["pid"].as_u64()?)
                    .ok()
                    .filter(|pid| *pid != 0)?;
                let id = Uuid::try_parse(row["sessionId"].as_str()?)
                    .ok()?
                    .to_string();
                let directory = PathBuf::from(row["cwd"].as_str()?);
                let title = row["name"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
                    .map(|s| s.chars().take(160).collect());
                directory.is_absolute().then_some((
                    pid,
                    Identity {
                        id,
                        directory,
                        title,
                        restricted: false,
                    },
                ))
            })
            .collect()
    }
    fn parse(&self, _: &str, _: &Path) -> Option<Report> {
        None
    }
    fn history(&self, directory: Option<PathBuf>) -> Box<dyn History> {
        let root = directory
            .or_else(|| env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from))
            .or_else(|| env::home_dir().map(|p| p.join(".claude")));
        Box::new(Projects(root.map(|p| p.join("projects"))))
    }
}

mod history;

#[derive(Clone)]
struct Projects(Option<PathBuf>);
impl History for Projects {
    fn start(&self) -> (Option<String>, Vec<&'static str>) {
        (Some(Uuid::new_v4().to_string()), vec!["--session-id"])
    }
    fn unknown(&self) -> io::Result<Vec<&'static str>> {
        Err(Failure::ConversationNotFound.into())
    }
    fn identify(&self, _: &Path, _: &Resume) -> Option<Identity> {
        None
    }
    fn resume<'a>(&self, _: &Path, id: &'a str) -> io::Result<Vec<&'a str>> {
        if Uuid::try_parse(id).is_err() {
            return Err(Failure::ConversationNotFound.into());
        }
        let file = format!("{id}.jsonl");
        if self.directories().any(|project| {
            project
                .join(&file)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0)
        }) {
            return Ok(vec!["--resume", id]);
        }
        Err(Failure::ConversationNotFound.into())
    }
    fn scan(&self, _: &[PathBuf]) -> Box<dyn Scan> {
        Box::new(self.clone())
    }
    fn messages(&self) -> Box<dyn Messages> {
        Box::new(Claude)
    }
}

impl Messages for Claude {
    fn sent(&mut self, _: &Session) -> bool {
        false
    }
    fn detail(&self, _: Status, _: Option<&str>) -> Option<String> {
        None
    }
}

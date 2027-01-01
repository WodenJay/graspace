mod claude;
mod history;
mod launcher;
mod opencode;
mod pi;
pub use history::*;
use std::{
    io,
    path::{Path, PathBuf},
};

/// A resume command to verify against herdr-core, never to execute.
#[derive(Clone)]
pub struct Resume {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    pub id: String,
}

/// What terminal output claims about its agent. Anything running in the
/// terminal can print these bytes.
#[derive(Clone)]
pub enum Report {
    Title(Option<String>),
    ShellTitle(Option<String>),
    /// A keyed status identifies a conversation only on a single-conversation launch.
    Activity {
        id: Option<String>,
        title: Option<String>,
        working: bool,
    },
    Clear {
        pid: u32,
        time: u64,
    },
    Resume {
        pid: u32,
        time: u64,
        resume: Resume,
    },
}

#[derive(Default)]
pub struct Parser {
    bytes: Vec<u8>,
}
impl Parser {
    pub fn feed(
        &mut self,
        data: &[u8],
        workspace: &Path,
        mut report: impl FnMut((gsp_core::AgentKind, Report)),
    ) {
        for &b in data {
            if b == 7 || (b == b'\\' && self.bytes.last() == Some(&27)) {
                if b != 7 {
                    self.bytes.pop();
                }
                if let Some(osc) = self.bytes.strip_prefix(b"\x1b]")
                    && let Ok(text) = str::from_utf8(osc)
                    && let Some(event) = ALL
                        .iter()
                        .find_map(|a| a.parse(text, workspace).map(|report| (a.kind(), report)))
                {
                    report(event);
                }
                self.bytes.clear();
            } else if b == 27 && !self.bytes.starts_with(b"\x1b]") {
                self.bytes.clear();
                self.bytes.push(b);
            } else if self.bytes.len() >= 2048 || self.bytes == [27] && b != b']' {
                self.bytes.clear();
            } else if !self.bytes.is_empty() {
                self.bytes.push(b);
            }
        }
    }
}

pub fn reported(row: &gsp_core::Session, state: Option<&str>) -> gsp_core::Status {
    row.running_agent()
        .and_then(|agent| adapter(agent.kind).ok())
        .zip(state)
        .map_or(gsp_core::Status::None, |(adapter, status)| {
            adapter.status(status)
        })
}

pub trait Adapter {
    fn finishes_on_idle(&self) -> bool {
        false
    }
    fn environment(&self) -> io::Result<Vec<(&'static str, String)>> {
        Ok(Vec::new())
    }
    fn stop_keys(&self) -> &'static [&'static [u8]];
    fn paste_image(&self) -> Option<&'static [u8]>;
    /// An out-of-band listing, refreshed after terminal output.
    fn query(&self) -> Option<&'static [&'static str]> {
        None
    }
    fn identities(&self, _: &[u8]) -> Vec<(u32, Identity)> {
        Vec::new()
    }
    /// The launcher followed by any programs its shim needs from the login shell.
    fn required_commands(&self) -> &'static [&'static str];
    fn history(&self, directory: Option<PathBuf>) -> Box<dyn History>;
    fn kind(&self) -> gsp_core::AgentKind;
    fn parse(&self, osc: &str, workspace: &Path) -> Option<Report>;
    fn status(&self, state: &str) -> gsp_core::Status {
        use gsp_core::Status;
        match state {
            "working" => Status::Working,
            "blocked" | "error" | "failed" => Status::Blocked,
            "done" => Status::Done,
            _ => Status::None,
        }
    }

    fn logo(&self) -> &'static [u8];
    fn name(&self) -> &'static str;
    fn launcher(&self) -> io::Result<PathBuf> {
        launcher::find(self.required_commands()[0])
    }
}

pub const ALL: &[&dyn Adapter] = &[DEFAULT, &claude::Claude, &opencode::OpenCode];

pub fn adapter(kind: gsp_core::AgentKind) -> io::Result<&'static dyn Adapter> {
    ALL.iter()
        .copied()
        .find(|a| a.kind() == kind)
        .ok_or_else(|| gsp_core::Failure::AgentNotFound.into())
}

pub const DEFAULT: &dyn Adapter = &pi::Pi;

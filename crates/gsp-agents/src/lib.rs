mod claude;
mod codex;
pub mod environment;
mod history;
mod launcher;
mod opencode;
mod pi;
mod preview;
mod pricing;
mod resume;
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
    ShellTitle(String),
    /// A keyed status identifies a conversation only on a single-conversation launch.
    Activity {
        id: Option<String>,
        title: Option<String>,
        working: bool,
    },
    /// Generic OSC 0 or 2, meaningful only for a recognized process. Its text
    /// is not a name by itself.
    TerminalTitle(String),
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
    bracketed_paste_disabled: bool,
}
impl Parser {
    pub fn feed(
        &mut self,
        data: &[u8],
        row: &gsp_core::Session,
        mut report: impl FnMut((gsp_core::AgentKind, Report)),
    ) {
        for &b in data {
            if b == 7 || (b == b'\\' && self.bytes.last() == Some(&27)) {
                if b != 7 {
                    self.bytes.pop();
                }
                if let Some(osc) = self.bytes.strip_prefix(b"\x1b]")
                    && let Ok(text) = str::from_utf8(osc)
                {
                    // Clear reports share a wire format. Titles can also overlap
                    // until the foreground process tells us which agent sent one.
                    for adapter in ALL {
                        if row.agent.as_ref().is_none_or(|a| a.kind == adapter.kind())
                            && let Some(event) = adapter.parse(text, &row.workspace)
                        {
                            // Pi can restore its unnamed title while shutting down.
                            // Only a title from the active editor can confirm /new.
                            if self.bracketed_paste_disabled
                                && adapter.titles_after_clear()
                                && matches!(event, Report::Title(None))
                            {
                                continue;
                            }
                            report((adapter.kind(), event));
                        }
                    }
                }
                self.bytes.clear();
            } else if b == 27 && !self.bytes.starts_with(b"\x1b]") {
                self.bytes.clear();
                self.bytes.push(b);
            } else if self.bytes.len() >= 2048 {
                self.bytes.clear();
            } else if !self.bytes.is_empty() {
                self.bytes.push(b);
                match self.bytes.as_slice() {
                    b"\x1b[?2004l" => self.bracketed_paste_disabled = true,
                    b"\x1b[?2004h" => self.bracketed_paste_disabled = false,
                    seq if seq.starts_with(b"\x1b]") || b"\x1b[?2004".starts_with(seq) => continue,
                    _ => {}
                }
                self.bytes.clear();
            }
        }
    }
}

pub fn reported(row: &gsp_core::Session, state: Option<&str>) -> gsp_core::Status {
    row.agent
        .as_ref()
        .and_then(|agent| adapter(agent.kind).ok())
        .zip(state)
        .map_or(gsp_core::Status::None, |(adapter, status)| {
            adapter.status(status)
        })
}

pub fn command_matches(program: &str, name: &str) -> bool {
    program.eq_ignore_ascii_case(name)
        || program.split_once('.').is_some_and(|(stem, extension)| {
            stem.eq_ignore_ascii_case(name) && extension.eq_ignore_ascii_case("exe")
        })
}

// An option value can itself look like a subcommand. Only the first
// positional argument before "--" can name a command.
fn one_off(args: &[String], options: &[&str], commands: &[&str], flags: &[&str]) -> bool {
    let mut args = args.iter().map(String::as_str);
    let mut positional = false;
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        if arg.starts_with('-') {
            let key = arg.split_once('=').map_or(arg, |(key, _)| key);
            if matches!(key, "--version" | "-v" | "-V" | "--help" | "-h") || flags.contains(&key) {
                return true;
            }
            if options.contains(&arg) {
                args.next();
            }
        } else if !positional {
            if commands.contains(&arg) {
                return true;
            }
            positional = true;
        }
    }
    false
}

pub trait Adapter {
    fn npm_script(&self) -> &'static str;
    fn one_off(&self, args: &[String]) -> bool;
    /// Whether a new conversation confirms its clear with an unnamed title.
    fn titles_after_clear(&self) -> bool {
        false
    }
    fn finishes_on_idle(&self) -> bool {
        false
    }
    fn environment(&self) -> io::Result<Vec<(&'static str, String)>> {
        Ok(Vec::new())
    }
    fn stop_keys(&self) -> &'static [&'static [u8]];
    fn paste_image(&self) -> Option<&'static [u8]>;
    fn recognizes(&self, _command: &str, _app: Option<&str>) -> bool {
        false
    }
    /// Query on output rather than spawning a CLI on every idle tick.
    fn query(&self) -> Option<&'static [&'static str]> {
        None
    }
    fn identities(&self, _: &[u8]) -> Vec<(u32, Identity)> {
        Vec::new()
    }
    /// Desktop launches may lack PATH entries needed by a launcher or its shim.
    fn required_commands(&self) -> &'static [&'static str];
    /// The name its process and its status reports go by.
    fn command(&self) -> &'static str {
        self.required_commands()[0]
    }
    fn history(&self, directory: Option<PathBuf>) -> Box<dyn History>;
    fn kind(&self) -> gsp_core::AgentKind;
    fn parse(&self, osc: &str, workspace: &Path) -> Option<Report>;
    fn status(&self, state: &str) -> gsp_core::Status {
        use gsp_core::Status;
        match state {
            "working" => Status::Working,
            "blocked" => Status::Blocked,
            "done" | "error" | "failed" => Status::Done,
            _ => Status::None,
        }
    }

    fn logo(&self) -> &'static [u8];
    fn name(&self) -> &'static str;
    fn launcher(&self) -> io::Result<PathBuf> {
        launcher::find(self.command())
    }
}

pub const ALL: &[&dyn Adapter] = &[DEFAULT, &claude::Claude, &codex::Codex, &opencode::OpenCode];

pub fn adapter(kind: gsp_core::AgentKind) -> io::Result<&'static dyn Adapter> {
    ALL.iter()
        .copied()
        .find(|a| a.kind() == kind)
        .ok_or_else(|| gsp_core::Failure::AgentNotFound.into())
}

pub const DEFAULT: &dyn Adapter = &pi::Pi;

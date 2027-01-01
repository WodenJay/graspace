//! The one answer to what a terminal is running. The snapshot names processes
//! by rules that differ per platform and launcher, so nothing else reads them.
use crate::backend::Terminals;
use gsp_agents::{Adapter, command_matches};
use gsp_core::{AgentKind, Launch, Session};
use gsp_herdr_client::LiveTerminal;
use std::path::Path;

type Agent = &'static dyn Adapter;

/// An owner and the processes under it may speak for the terminal. Without
/// one, anything the terminal prints is only text.
#[derive(Clone, Copy)]
pub enum Foreground {
    Unknown,
    /// The shell waits for a command.
    Prompt,
    /// Runs something that cannot speak for the terminal.
    Busy,
    Command {
        owner: u32,
        /// The agent the program claims to be, which proves nothing.
        claims: Option<Agent>,
    },
    Agent {
        owner: u32,
        adapter: Agent,
    },
}

impl Foreground {
    pub fn read(terminals: &impl Terminals, row: &Session, live: &LiveTerminal) -> Self {
        let Some(owner) = live.foreground_pid else {
            return Self::Unknown;
        };
        let app = live.app.as_deref();
        let launch = row.agent.as_ref().map(|a| a.launch);
        if launch == Some(Launch::Direct) || (launch.is_some() && live.at_root == Some(false)) {
            return Self::known(row, owner);
        }
        match live.at_root {
            None => Self::Unknown,
            Some(false) => {
                // A nameless program can still report its app.
                let name = live.command.as_deref().and_then(file_name);
                let name = name.unwrap_or_default();
                classify(owner, name, &terminals.argv(owner), app)
            }
            // ConPTY names the shell even while it waits on a program. Unlike a
            // suspended Unix job, an agent that is still alive is in front.
            Some(true) => {
                if cfg!(windows)
                    && let Some(Launch::InShell(pid)) = launch
                    && terminals.alive(pid)
                {
                    return Self::known(row, pid);
                }
                match &terminals.children(owner)[..] {
                    [] => Self::Prompt,
                    [(pid, name)] => match classify(*pid, name, &terminals.argv(*pid), None) {
                        agent @ Self::Agent { .. } => agent,
                        _ => Self::Busy,
                    },
                    _ => Self::Busy,
                }
            }
        }
    }

    fn known(row: &Session, owner: u32) -> Self {
        match row.agent.as_ref().map(|a| gsp_agents::adapter(a.kind)) {
            Some(Ok(adapter)) => Self::Agent { owner, adapter },
            _ => Self::Command {
                owner,
                claims: None,
            },
        }
    }

    pub fn owner(&self) -> Option<u32> {
        match *self {
            Self::Command { owner, .. } | Self::Agent { owner, .. } => Some(owner),
            _ => None,
        }
    }

    pub fn is_agent(&self, kind: AgentKind) -> bool {
        matches!(self, Self::Agent { adapter, .. } if adapter.kind() == kind)
    }

    /// Whether stopping the terminal would interrupt something.
    pub fn busy(&self, row: &Session, live: &LiveTerminal) -> bool {
        use gsp_core::Status::{Blocked, Working};
        if row.agent.is_some() {
            return matches!(
                gsp_agents::reported(row, live.status.as_deref()),
                Working | Blocked
            );
        }
        match self {
            Self::Prompt => false,
            Self::Unknown => live.command.is_some(),
            _ => true,
        }
    }
}

fn file_name(command: &str) -> Option<&str> {
    Path::new(command).file_name()?.to_str()
}

/// npm launchers run under a runtime, which is not an agent by itself. A
/// command that prints and exits must not claim the shell.
fn classify(owner: u32, name: &str, argv: &[String], app: Option<&str>) -> Foreground {
    let mut args = argv.get(1..).unwrap_or_default();
    let runtime = command_matches(name, "node") || command_matches(name, "bun");
    let script = args.first().filter(|_| runtime);
    let packaged = script.and_then(|script| {
        let script = script.replace('\\', "/");
        let mut all = gsp_agents::ALL.iter().copied();
        all.find(|a| script.ends_with(a.npm_script()))
    });
    let adapter = packaged.or_else(|| {
        let mut all = gsp_agents::ALL.iter().copied();
        all.find(|a| command_matches(name, a.command()) || a.recognizes(name, app))
    });
    let Some(adapter) = adapter else {
        let mut all = gsp_agents::ALL.iter().copied();
        let claims = all.find(|a| app == Some(a.command()));
        return Foreground::Command { owner, claims };
    };
    if packaged.is_some() {
        args = &args[1..];
    }
    if (packaged.is_some() || !runtime) && adapter.one_off(args) {
        return Foreground::Busy;
    }
    Foreground::Agent { owner, adapter }
}

use super::tracker::Event;
use crate::backend::Terminals;
use gsp_core::{AgentKind, Session};
use gsp_herdr_client::LiveTerminal;
use std::sync::mpsc::{Receiver, TryRecvError};

/// Resolve npm launchers without treating the runtime itself as an agent.
/// A one-shot command must not claim the shell, even via terminal reports.
fn interactive(live: &mut LiveTerminal, argv: &[String]) -> bool {
    let mut args = argv.get(1..).unwrap_or_default();
    if live.command.as_deref().is_some_and(|name| {
        gsp_agents::command_matches(name, "node") || gsp_agents::command_matches(name, "bun")
    }) && let Some(script) = args.first()
    {
        let script = script.replace('\\', "/");
        let program = if script.ends_with("/pi-coding-agent/dist/cli.js") {
            Some("pi")
        } else if script.ends_with("/claude-code/cli.js") {
            Some("claude")
        } else if script.ends_with("/codex/bin/codex.js") {
            Some("codex")
        } else if script.ends_with("/opencode-ai/bin/opencode") {
            Some("opencode")
        } else {
            None
        };
        if let Some(program) = program {
            live.command = Some(program.into());
            args = &args[1..];
        }
    }
    let command = live.command.as_deref().unwrap_or_default();
    let is = |name| gsp_agents::command_matches(command, name);
    if args.iter().any(|s| {
        matches!(
            s.as_str(),
            "--version"
                | "-v"
                | "-V"
                | "--help"
                | "-h"
                | "--print"
                | "--list-models"
                | "--export"
                | "--mode"
        ) || s.starts_with("--print=")
            || s.starts_with("--mode=")
            || (s == "-p" && !is("codex") && !is("opencode"))
    }) {
        return false;
    }
    let first = args.first().map(String::as_str).unwrap_or_default();
    !(is("codex")
        && matches!(
            first,
            "exec"
                | "e"
                | "review"
                | "login"
                | "logout"
                | "mcp"
                | "mcp-server"
                | "app-server"
                | "completion"
                | "sandbox"
                | "debug"
                | "apply"
                | "cloud"
                | "features"
                | "help"
        )
        || is("opencode")
            && matches!(
                first,
                "run"
                    | "serve"
                    | "web"
                    | "models"
                    | "auth"
                    | "agent"
                    | "mcp"
                    | "export"
                    | "import"
                    | "stats"
                    | "session"
                    | "db"
                    | "acp"
                    | "upgrade"
                    | "uninstall"
            )
        || is("claude")
            && matches!(
                first,
                "agents"
                    | "auth"
                    | "doctor"
                    | "install"
                    | "mcp"
                    | "plugin"
                    | "setup-token"
                    | "update"
            )
        || is("pi") && matches!(first, "install" | "remove" | "update" | "list" | "config"))
}

#[derive(Default)]
pub(super) struct Query {
    pub changed: bool,
    pending: Option<(AgentKind, u32, Receiver<Vec<u8>>)>,
}

impl Query {
    // Also reconcile a daemon that was offline during a switch.
    pub fn attached() -> Self {
        Self {
            changed: true,
            pending: None,
        }
    }

    pub fn due(&self) -> bool {
        self.changed || self.pending.is_some()
    }

    /// Only fill a missing foreground child for an identifiable CLI.
    pub fn interactive(
        &self,
        backend: &impl Terminals,
        row: &Session,
        live: &mut LiveTerminal,
    ) -> bool {
        let Some(owner) = live.foreground_pid else {
            return true;
        };
        if row
            .agent
            .as_ref()
            .is_some_and(|a| a.launch == gsp_core::Launch::Direct)
        {
            return true;
        }
        if live.at_root == Some(false) {
            return row.agent.is_some() || interactive(live, &backend.argv(owner));
        }
        if live.at_root == Some(true)
            && self.due()
            && let Some((pid, command)) = backend.shell_child(owner)
        {
            let mut candidate = live.clone();
            candidate.command = Some(command);
            if interactive(&mut candidate, &backend.argv(pid))
                && candidate.command.as_ref().is_some_and(|name| {
                    gsp_agents::ALL
                        .iter()
                        .any(|a| gsp_agents::command_matches(name, a.required_commands()[0]))
                })
            {
                live.command = candidate.command;
                live.at_root = Some(false);
                live.foreground_pid = Some(pid);
            }
        }
        true
    }

    pub fn update(
        &mut self,
        backend: &impl Terminals,
        conversations: &gsp_agents::Conversations,
        row: &Session,
        live: &LiveTerminal,
        events: &mut Vec<(AgentKind, Event)>,
    ) {
        let Some(owner) = live.foreground_pid else {
            return;
        };
        let running = row.running_agent();
        if !running.is_some_and(|a| a.launch == gsp_core::Launch::Direct)
            && live.at_root != Some(false)
        {
            *self = Self::default();
            return;
        }
        let name = live
            .command
            .as_deref()
            .and_then(|name| std::path::Path::new(name).file_name()?.to_str());
        let matches = |command: &str| name.is_some_and(|s| gsp_agents::command_matches(s, command));
        let recognized = gsp_agents::ALL.iter().copied().find(|a| {
            matches(a.required_commands()[0])
                || name.is_some_and(|command| a.recognizes(command, live.app.as_deref()))
        });
        if running.is_none()
            && let Some(adapter) = recognized
        {
            events.push((adapter.kind(), Event::Title(None)));
        }
        if let Some(kind) = running
            .map(|a| a.kind)
            .or_else(|| recognized.map(|a| a.kind()))
            && let Some(history) = conversations.get(kind)
        {
            use gsp_agents::Attribution;
            match history.foreground(row, self.changed, &|pid| backend.runs_under(pid, owner)) {
                Attribution::Known(pid, identity) => {
                    events.push((kind, Event::Conversation { pid, identity }));
                }
                Attribution::Ambiguous => events.push((kind, Event::Ambiguous)),
                Attribution::Unknown => {}
            }
        }
        // OSC app names can suggest which listing to check, not prove ownership.
        let candidate = running
            .and_then(|a| gsp_agents::adapter(a.kind).ok())
            .or_else(|| {
                gsp_agents::ALL.iter().copied().find(|a| {
                    let command = a.required_commands()[0];
                    a.query().is_some()
                        && (matches(command) || live.app.as_deref() == Some(command))
                })
            });
        let Some(adapter) = candidate.filter(|a| a.query().is_some()) else {
            *self = Self::default();
            return;
        };
        let kind = adapter.kind();
        if self.pending.is_none() && std::mem::take(&mut self.changed) {
            self.pending = backend.query(adapter).ok().map(|rx| (kind, owner, rx));
        }
        let Some((started, pid, rx)) = self.pending.take() else {
            return;
        };
        if started != kind || pid != owner {
            return;
        }
        let bytes = match rx.try_recv() {
            Ok(bytes) => bytes,
            Err(TryRecvError::Empty) => {
                self.pending = Some((kind, owner, rx));
                return;
            }
            Err(TryRecvError::Disconnected) => return,
        };
        let mut matches = adapter
            .identities(&bytes)
            .into_iter()
            .filter(|(pid, _)| backend.runs_under(*pid, owner));
        if let Some((pid, identity)) = matches.next()
            && matches.next().is_none()
            && running
                .and_then(|a| a.reporter)
                .is_none_or(|old| old == pid)
        {
            let title = identity.title.clone();
            events.push((kind, Event::Conversation { pid, identity }));
            events.push((kind, Event::Title(title)));
        }
    }
}

use super::tracker::Event;
use crate::backend::Terminals;
use gsp_core::{AgentKind, Session};
use gsp_herdr_client::LiveTerminal;
use std::sync::mpsc::{Receiver, TryRecvError};

pub(super) fn recognized(live: &LiveTerminal) -> Option<&'static dyn gsp_agents::Adapter> {
    let name = std::path::Path::new(live.command.as_deref()?)
        .file_name()?
        .to_str()?;
    gsp_agents::ALL.iter().copied().find(|a| {
        gsp_agents::command_matches(name, a.required_commands()[0])
            || a.recognizes(name, live.app.as_deref())
    })
}

/// Resolve npm launchers without treating the runtime itself as an agent.
/// A one-shot command must not claim the shell, even via terminal reports.
fn interactive(live: &mut LiveTerminal, argv: &[String]) -> bool {
    let Some(command) = live
        .command
        .as_deref()
        .and_then(|s| std::path::Path::new(s).file_name()?.to_str())
    else {
        return true;
    };
    let mut args = argv.get(1..).unwrap_or_default();
    if gsp_agents::command_matches(command, "node") || gsp_agents::command_matches(command, "bun") {
        let Some((script, rest)) = args.split_first() else {
            return true;
        };
        let script = script.replace('\\', "/");
        let Some(adapter) = gsp_agents::ALL
            .iter()
            .find(|a| script.ends_with(a.npm_script()))
        else {
            return true;
        };
        live.command = Some(adapter.required_commands()[0].into());
        args = rest;
    }
    !recognized(live).is_some_and(|a| a.one_off(args))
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
        let running = row.agent.as_ref();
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
        let recognized = recognized(live);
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

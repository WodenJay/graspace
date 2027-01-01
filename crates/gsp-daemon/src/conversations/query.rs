use super::tracker::Event;
use crate::backend::Terminals;
use gsp_core::{AgentKind, Session};
use gsp_herdr_client::LiveTerminal;
use std::sync::mpsc::{Receiver, TryRecvError};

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
        let matches = |command: &str| {
            name.is_some_and(|s| {
                s.eq_ignore_ascii_case(command) || s.eq_ignore_ascii_case(&format!("{command}.exe"))
            })
        };
        let recognized = gsp_agents::ALL
            .iter()
            .copied()
            .find(|a| name.is_some_and(|command| a.recognizes(command, live.app.as_deref())));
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
        if running.is_none() && matches(adapter.required_commands()[0]) {
            events.push((kind, Event::Title(None)));
        }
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

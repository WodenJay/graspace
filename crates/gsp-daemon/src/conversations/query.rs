use super::tracker::Event;
use crate::{backend::Terminals, foreground::Foreground};
use gsp_core::{AgentKind, Session};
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
        foreground: Foreground,
        events: &mut Vec<(AgentKind, Event)>,
    ) {
        let (owner, candidate) = match foreground {
            Foreground::Unknown => return,
            Foreground::Prompt | Foreground::Busy => {
                *self = Self::default();
                return;
            }
            // A claim suggests which listing to check.
            Foreground::Command { owner, claims } => (owner, claims),
            Foreground::Agent { owner, adapter } => {
                let kind = adapter.kind();
                if row.agent.is_none() {
                    events.push((kind, Event::Title(None)));
                }
                if let Some(history) = conversations.get(kind) {
                    use gsp_agents::Attribution;
                    match history
                        .foreground(row, self.changed, &|pid| backend.runs_under(pid, owner))
                    {
                        Attribution::Known(pid, identity) => {
                            events.push((kind, Event::Conversation { pid, identity }));
                        }
                        Attribution::Ambiguous => events.push((kind, Event::Ambiguous)),
                        Attribution::Unknown => {}
                    }
                }
                (owner, Some(adapter))
            }
        };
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
            && row
                .agent
                .as_ref()
                .and_then(|a| a.reporter)
                .is_none_or(|old| old == pid)
        {
            let title = identity.title.clone();
            events.push((kind, Event::Conversation { pid, identity }));
            events.push((kind, Event::Title(title)));
        }
    }
}

//! Decides whether an agent's latest turn is finished and read. The terminal
//! counts turns, and the records remember the last finished one across daemons.
use crate::records::Records;
use gsp_core::{Session, Status};
use gsp_herdr_client::LiveTerminal;
use std::sync::{Arc, Weak};

/// Held while a focused window shows the session.
pub type View = Arc<()>;

#[derive(Default)]
pub struct Turn {
    status: Status,
    working: bool,
    restoring: bool,
    // Unlike the desktop read state, this survives approval and focus changes.
    stopped_at: Option<u64>,
    // The turn this terminal has shown as done since it was last seen working.
    done: Option<u64>,
    viewed: Weak<()>,
}

pub struct Change {
    /// The agent finished a turn that was not known before.
    pub finished: bool,
    pub sound: bool,
    /// Desktop notifications exclude the focused session.
    pub alert: Option<Status>,
}

impl Turn {
    // Returning to a shell keeps the same pane and its view lease.
    pub fn reset(&mut self) {
        *self = Self {
            viewed: std::mem::take(&mut self.viewed),
            ..Self::default()
        };
    }

    pub fn working(&mut self) {
        self.working = true;
        self.stopped_at = None;
        self.restoring = false;
    }

    pub fn restoring(&mut self) {
        self.restoring = true;
    }

    pub fn status(&self) -> Status {
        self.status
    }

    /// The caller marks the remembered turn as read.
    pub fn view(&mut self) -> View {
        if self.status == Status::Done {
            self.status = Status::None;
        }
        let view = self.viewed.upgrade().unwrap_or_default();
        self.viewed = Arc::downgrade(&view);
        view
    }

    fn is_viewed(&self) -> bool {
        self.viewed.strong_count() > 0
    }

    /// An agent is idle since the user read its turn, not since it finished.
    pub fn since(&self, records: &Records, row: &Session, state: &LiveTerminal) -> Option<u64> {
        let read = self.status == Status::None
            && gsp_agents::reported(row, state.status.as_deref()) == Status::Done;
        read.then(|| records.read_at(row.id, state.turn))
            .flatten()
            .or(state.since_ms)
    }

    pub fn update(
        &mut self,
        records: &mut Records,
        row: &Session,
        state: Option<&LiveTerminal>,
    ) -> Change {
        let previous = self.status;
        let finished = self.advance(records, row, state);
        let blocked = self.status == Status::Blocked && previous != Status::Blocked;
        let mut sound = false;
        if let Some(state) = state {
            if self.status == Status::Working {
                self.stopped_at = None;
            } else if finished || blocked {
                // A numbered turn can start and finish between observations.
                sound = !self.restoring && self.stopped_at.is_none_or(|last| state.turn > last);
                self.stopped_at = Some(state.turn);
            }
            self.restoring = false;
        }
        Change {
            finished,
            sound,
            alert: (!self.is_viewed() && (finished || blocked)).then_some(self.status),
        }
    }

    fn advance(
        &mut self,
        records: &mut Records,
        row: &Session,
        state: Option<&LiveTerminal>,
    ) -> bool {
        let status = gsp_agents::reported(row, state.and_then(|s| s.status.as_deref()));
        if row
            .agent
            .as_ref()
            .and_then(|a| gsp_agents::adapter(a.kind).ok())
            .is_some_and(|a| a.finishes_on_idle())
        {
            self.working |= status == Status::Working;
            if status == Status::Done || state.and_then(|s| s.status.as_deref()) == Some("idle") {
                // An explicit failure and the following idle finish the same
                // unnumbered turn. Only new work starts another one.
                let last = records.last_turn(row.id);
                if std::mem::take(&mut self.working) || (status == Status::Done && last.is_none()) {
                    let turn = last.unwrap_or_default().wrapping_add(1);
                    records.finish_turn(row.id, turn, !self.is_viewed());
                    self.status = if self.is_viewed() {
                        Status::None
                    } else {
                        Status::Done
                    };
                    return true;
                }
                self.status = if records.unread(row.id) {
                    Status::Done
                } else {
                    Status::None
                };
                return false;
            }
        } else {
            self.working = false;
        }
        let turn = state
            .filter(|_| status == Status::Done)
            .map(|state| state.turn);
        let repeated = turn.is_some() && self.done == turn;
        self.done = turn;
        self.status = Status::None;
        if row.agent.is_none() {
            return false;
        }
        self.status = status;
        let Some(turn) = turn else {
            return false;
        };
        // A reattached viewer sees the current turn, not necessarily a new one.
        // Neither does switching conversations finish it again.
        let unread = !self.is_viewed() && !repeated;
        let finished = records.finish_turn(row.id, turn, unread) && !repeated;
        if !records.unread(row.id) {
            self.status = Status::None;
        }
        finished
    }
}

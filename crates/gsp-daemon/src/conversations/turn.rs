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
    // The turn this terminal has shown as done since it was last seen working.
    done: Option<u64>,
    viewed: Weak<()>,
}

pub struct Change {
    /// The agent finished a turn that was not known before.
    pub finished: bool,
    /// What the user should hear about.
    pub alert: Option<Status>,
}

fn reported(state: &LiveTerminal) -> Status {
    let status = state.status.as_deref();
    status.map_or(Status::None, |status| gsp_agents::DEFAULT.status(status))
}

impl Turn {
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
    pub fn since(&self, records: &Records, id: u64, state: &LiveTerminal) -> Option<u64> {
        let read = self.status == Status::None && reported(state) == Status::Done;
        read.then(|| records.read_at(id, state.turn))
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
        Change {
            finished,
            alert: (!self.is_viewed() && (finished || blocked)).then_some(self.status),
        }
    }

    fn advance(
        &mut self,
        records: &mut Records,
        row: &Session,
        state: Option<&LiveTerminal>,
    ) -> bool {
        let status = state.map_or(Status::None, reported);
        let turn = state
            .filter(|_| status == Status::Done)
            .map(|state| state.turn);
        let repeated = turn.is_some() && self.done == turn;
        self.done = turn;
        self.status = Status::None;
        if row.running_agent().is_none() {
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

use super::Index;
use crate::records::directory_key;
use gsp_core::{Usage, UsageRow, Workspace};
use jiff::{Timestamp, tz::TimeZone};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Default)]
pub(super) struct Snapshot {
    scanned: AtomicUsize,
    requested: Mutex<Option<Vec<Workspace>>>,
    ready: Mutex<Option<Totals>>,
}

struct Totals {
    workspaces: Vec<Workspace>,
    rows: Vec<UsageRow>,
    stale: bool,
}

impl Snapshot {
    pub fn progress(&self, scanned: usize) {
        self.scanned.store(scanned, Ordering::Relaxed);
    }

    pub fn read(&self, workspaces: Vec<Workspace>) -> Usage {
        *self.requested.lock().unwrap() = Some(workspaces);
        if let Some(totals) = &*self.ready.lock().unwrap() {
            return Usage::Ready(totals.rows.clone());
        }
        Usage::Scanning(self.scanned.load(Ordering::Relaxed))
    }

    pub fn update(&self, index: &Index, changed: bool) {
        let request = self.requested.lock().unwrap().take();
        let mut ready = self.ready.lock().unwrap();
        if let Some(totals) = ready.as_mut() {
            totals.stale |= changed;
        }
        let Some(workspaces) = request else { return };
        if ready
            .as_ref()
            .is_some_and(|t| !t.stale && t.workspaces == workspaces)
        {
            return;
        }
        drop(ready);
        let rows = index.usage(&workspaces);
        *self.ready.lock().unwrap() = Some(Totals {
            workspaces,
            rows,
            stale: false,
        });
    }
}

impl Index {
    pub fn usage(&self, workspaces: &[Workspace]) -> Vec<UsageRow> {
        let key = |path: &std::path::Path| directory_key(path).unwrap_or_else(|_| path.to_owned());
        let ids: HashMap<_, _> = workspaces
            .iter()
            .map(|w| (key(&w.directory), w.id))
            .collect();
        let mut directories = HashMap::new();
        let mut conversations: Vec<_> = self.spending().collect();
        // Attribute shared entries to the original conversation before its forks.
        conversations.sort_by_key(|(key, c)| (c.subagent, c.started, *key));
        let mut seen = HashSet::new();
        let mut rows = BTreeMap::new();
        let zone = TimeZone::system();
        for (&(kind, _), c) in conversations {
            let workspace = *directories
                .entry(&c.directory)
                .or_insert_with(|| ids.get(&key(&c.directory)).copied());
            let mut bucket = |timestamp, model: Option<&str>, tokens, cost, session, turn| {
                let Ok(time) = Timestamp::from_millisecond(timestamp) else {
                    return;
                };
                let time = time.to_zoned(zone.clone());
                let date = (time.year(), time.month(), time.day());
                let hour = time.hour();
                let model = model.unwrap_or("Unknown model").to_owned();
                let row = rows
                    .entry((kind, date, hour, workspace, model.clone()))
                    .or_insert_with(|| UsageRow {
                        kind,
                        date,
                        hour,
                        workspace,
                        model,
                        tokens: 0,
                        sessions: 0,
                        turns: 0,
                        cost: None,
                    });
                row.tokens = row.tokens.saturating_add(tokens);
                if let Some(cost) = cost {
                    *row.cost.get_or_insert(0.) += cost;
                }
                row.sessions += u64::from(session);
                row.turns += u64::from(turn);
            };
            // A user message has no model. Attribute it to the first response,
            // and a session to its first original response (not the fork prefix).
            let mut turns = Vec::new();
            let mut first = None;
            for event in &c.events {
                if !event.id.is_empty() && !seen.insert((kind, &event.id)) {
                    continue;
                }
                if event.turn && !c.subagent {
                    turns.push(event.timestamp);
                }
                if !event.turn || event.tokens != 0 || event.cost.is_some() {
                    let model = event.model.as_deref();
                    first = first.or(model);
                    for timestamp in turns.drain(..) {
                        bucket(timestamp, model, 0, None, false, true);
                    }
                    bucket(
                        event.timestamp,
                        model,
                        event.tokens,
                        event.cost,
                        false,
                        false,
                    );
                }
            }
            for timestamp in turns {
                bucket(timestamp, None, 0, None, false, true);
            }
            if !c.subagent {
                bucket(c.started, first, 0, None, true, false);
            }
        }
        rows.into_values().collect()
    }
}

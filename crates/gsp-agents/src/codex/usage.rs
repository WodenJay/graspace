use super::rollout;
use crate::{Event, history::Said, pricing::Tokens};
use serde_json::Value;
use std::collections::HashSet;

pub(super) struct Usage<'a> {
    meta: &'a Value,
    events: Vec<Event>,
    injected: Vec<(String, i64)>,
    model: Option<String>,
    turn: Option<String>,
    previous: Option<Counts>,
    /// Whether no snapshot has confirmed the total this file started from.
    continued: bool,
    /// Every running total and its ordinal, for a file that continues this one.
    totals: Vec<(u64, Counts)>,
    itemized: Vec<i64>,
    /// Unmatched delta if the immediately preceding row was a snapshot.
    snapshot: Option<Counts>,
    /// Responses recorded since the last snapshot.
    responses: Vec<Counts>,
    seen: HashSet<String>,
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Counts {
    input: u64,
    output: u64,
    cached: u64,
    written: u64,
}

impl Counts {
    fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            input: value["input_tokens"].as_u64()?,
            output: value["output_tokens"].as_u64()?,
            cached: value["cached_input_tokens"].as_u64().unwrap_or_default(),
            written: value["cache_write_input_tokens"]
                .as_u64()
                .unwrap_or_default(),
        })
    }

    fn total(self) -> u64 {
        self.input.saturating_add(self.output)
    }

    fn minus(self, old: Self) -> Option<Self> {
        Some(Self {
            input: self.input.checked_sub(old.input)?,
            output: self.output.checked_sub(old.output)?,
            cached: self.cached.checked_sub(old.cached)?,
            written: self.written.checked_sub(old.written)?,
        })
    }

    // Cached input and reasoning are already included in the two main counters.
    fn apply(self, event: &mut Event) {
        let tokens = Tokens {
            input: self
                .input
                .saturating_sub(self.cached)
                .saturating_sub(self.written),
            output: self.output,
            read: self.cached,
            write: self.written,
            long_write: 0,
        };
        event.tokens = self.total();
        if tokens.total() == event.tokens && event.cost.is_none() {
            event.cost = tokens.cost(event.model.as_deref());
        }
    }
}

impl<'a> Usage<'a> {
    /// `base` is the running total where this file leaves the one it continues.
    pub fn new(meta: &'a Value, base: Option<Counts>) -> Self {
        let continued = !meta["history_base"].is_null();
        // Codex starts from the total in the referenced history.
        let previous = if continued {
            base
        } else {
            Some(Counts::default())
        };
        Self {
            meta,
            previous,
            continued,
            totals: previous.map(|total| (0, total)).into_iter().collect(),
            model: None,
            turn: None,
            events: Vec::new(),
            injected: Vec::new(),
            itemized: Vec::new(),
            snapshot: None,
            responses: Vec::new(),
            seen: HashSet::new(),
        }
    }

    pub fn observe(&mut self, row: &Value, timestamp: i64) {
        let preceding = self.snapshot.take();
        let p = &row["payload"];
        let inherited = rollout::inherited(self.meta, row);
        let mut event = Event {
            id: String::new(),
            timestamp,
            turn: false,
            model: None,
            provider: None,
            tokens: 0,
            cost: None,
        };
        match row["type"].as_str() {
            Some("event_msg") if p["type"] == "token_count" => {
                let Some(next) = Counts::parse(&p["info"]["total_token_usage"]) else {
                    return;
                };
                self.totals.push((rollout::ordinal(row), next));
                let unconfirmed = std::mem::take(&mut self.continued);
                let Some(mut delta) = self.previous.and_then(|old| next.minus(old)) else {
                    // Without the total it started from, only later use is known.
                    if unconfirmed {
                        self.previous = Some(next);
                        self.responses.clear();
                    }
                    return;
                };
                self.previous = Some(next);
                if !self.responses.is_empty() {
                    self.itemized.push(timestamp);
                }
                // Codex records a response before the snapshot that includes it.
                // Cumulative totals cannot pair them: some compactions are only
                // in the records' total, and older versions only write snapshots.
                for usage in self.responses.drain(..) {
                    delta = delta.minus(usage).unwrap_or_default();
                }
                if inherited || delta.total() == 0 {
                    return;
                }
                event.model = self.model.clone();
                delta.apply(&mut event);
                self.snapshot = Some(delta);
            }
            _ if inherited => return,
            Some("turn_context") => {
                self.turn = p["turn_id"].as_str().map(str::to_owned);
                self.model = p["model"].as_str().map(str::to_owned);
                return;
            }
            Some("token_usage_record") => {
                let Some(usage) = Counts::parse(&p["usage"]) else {
                    return;
                };
                let Some(id) = p["response_id"].as_str().filter(|s| !s.is_empty()) else {
                    return;
                };
                if p["thread_id"] != self.meta["id"] || !self.seen.insert(id.to_owned()) {
                    return;
                }
                event.id = format!("{}:{id}", self.meta["id"].as_str().unwrap_or_default());
                event.model = p["model"].as_str().map(str::to_owned).or_else(|| {
                    if self.turn.is_some() && self.turn.as_deref() != p["turn_id"].as_str() {
                        None
                    } else {
                        self.model.clone()
                    }
                });
                event.cost = p["cost_usd"].as_f64().filter(|v| *v >= 0.);
                usage.apply(&mut event);
                // Some logs have the pair reversed. Replace only an adjacent
                // snapshot with identical counters at the same instant.
                if preceding == Some(usage)
                    && self.events.last().is_some_and(|e| e.timestamp == timestamp)
                {
                    self.events.pop();
                    self.itemized.push(timestamp);
                } else {
                    self.responses.push(usage);
                }
            }
            _ => match rollout::said(row) {
                Some(Said::Prompt(_)) => event.turn = true,
                Some(Said::Injected) => {
                    self.injected.push((event.id, timestamp));
                    return;
                }
                _ => return,
            },
        }
        self.events.push(event);
    }

    pub fn totals(&mut self) -> Vec<(u64, Counts)> {
        std::mem::take(&mut self.totals)
    }

    /// The events, the injected messages and the snapshots that responses cover.
    pub fn finish(mut self) -> (Vec<Event>, Vec<(String, i64)>, Vec<i64>) {
        self.events
            .retain(|e| e.turn || e.tokens > 0 || e.cost.is_some());
        (self.events, self.injected, self.itemized)
    }
}

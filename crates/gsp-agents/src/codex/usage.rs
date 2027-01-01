use crate::{Event, pricing::Tokens};
use serde_json::Value;
use std::collections::HashSet;

pub(super) struct Usage<'a> {
    thread: &'a str,
    inherited: u64,
    events: Vec<Event>,
    model: Option<String>,
    turn: Option<String>,
    previous: Option<Counts>,
    snapshots: Vec<(usize, u64, Counts)>,
    responses: Vec<(u64, Counts)>,
    seen: HashSet<String>,
}

#[derive(Default, Clone, Copy)]
struct Counts {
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
    pub fn new(meta: &'a Value) -> Self {
        // Referenced history may seed the first snapshot with the parent's usage.
        let inherited = meta["forked_from_ordinal_exclusive"]
            .as_u64()
            .or_else(|| meta["subagent_history_start_ordinal"].as_u64())
            .unwrap_or_default();
        Self {
            thread: meta["id"].as_str().unwrap_or_default(),
            inherited,
            previous: meta["history_base"].is_null().then(Counts::default),
            model: None,
            turn: None,
            events: Vec::new(),
            snapshots: Vec::new(),
            responses: Vec::new(),
            seen: HashSet::new(),
        }
    }

    pub fn inherited(&self, row: &Value) -> bool {
        row["ordinal"].as_u64().is_some_and(|n| n < self.inherited)
    }

    pub fn observe(&mut self, row: &Value, timestamp: i64) {
        let p = &row["payload"];
        let inherited = self.inherited(row);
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
                let Some(old) = self.previous else {
                    self.previous = Some(next);
                    return;
                };
                let Some(delta) = next.minus(old) else { return };
                self.previous = Some(next);
                if inherited || delta.total() == 0 {
                    return;
                }
                self.snapshots
                    .push((self.events.len(), next.total(), delta));
                event.model = self.model.clone();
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
                if p["thread_id"] != self.thread || !self.seen.insert(id.to_owned()) {
                    return;
                }
                event.id = format!("{}:{id}", self.thread);
                event.model = p["model"].as_str().map(str::to_owned).or_else(|| {
                    if self.turn.is_some() && self.turn.as_deref() != p["turn_id"].as_str() {
                        None
                    } else {
                        self.model.clone()
                    }
                });
                event.cost = p["cost_usd"].as_f64().filter(|v| *v >= 0.);
                usage.apply(&mut event);
                if let Some(total) = Counts::parse(&p["thread_token_usage"]) {
                    self.responses.push((total.total(), usage));
                }
            }
            Some("event_msg") if super::rollout::prompt(row).is_some() => event.turn = true,
            _ => return,
        }
        self.events.push(event);
    }

    // A response and its cumulative snapshot can arrive in either order.
    // Charge only the portion of each interval not covered by response IDs.
    pub fn finish(mut self) -> Vec<Event> {
        self.responses.sort_by_key(|(end, _)| *end);
        let mut covered = self.responses.into_iter().peekable();
        for (index, total, mut delta) in self.snapshots {
            let start = total.saturating_sub(delta.total());
            while let Some((end, usage)) = covered.next_if(|(end, _)| *end <= total) {
                if end > start {
                    delta = delta.minus(usage).unwrap_or_default();
                }
            }
            if delta.total() > 0 {
                delta.apply(&mut self.events[index]);
            }
        }
        self.events
            .retain(|e| e.turn || e.tokens > 0 || e.cost.is_some());
        self.events
    }
}

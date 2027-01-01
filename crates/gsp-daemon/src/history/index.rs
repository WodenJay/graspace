use gsp_agents::{Conversation, Event, HistoryRoots};
use gsp_core::AgentKind;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Serialize, Deserialize)]
struct File {
    modified: SystemTime,
    size: u64,
    nested: bool,
    record: Option<Conversation>,
}

#[derive(PartialEq, Serialize, Deserialize)]
pub(super) struct UsageRecord {
    pub directory: PathBuf,
    pub started: i64,
    pub subagent: bool,
    pub events: Vec<Event>,
}

impl UsageRecord {
    fn take(c: &mut Conversation) -> Self {
        Self {
            directory: c.directory.clone(),
            started: c.started,
            subagent: c.subagent,
            events: std::mem::take(&mut c.events),
        }
    }
}

fn remember(usage: &mut HashMap<(AgentKind, String), UsageRecord>, c: &mut Conversation) -> bool {
    let key = (c.kind, c.id.clone());
    let mut current = UsageRecord::take(c);
    if let Some(old) = usage.get_mut(&key) {
        if old == &current
            || (old.events.len() > current.events.len() && old.events.starts_with(&current.events))
        {
            return false;
        }
        if !current.events.starts_with(&old.events) {
            // Anonymous counters may later be replaced by itemized responses.
            // Never add the two representations of the same spend together.
            if old
                .events
                .iter()
                .chain(&current.events)
                .any(|e| e.id.is_empty() && e.tokens > 0)
            {
                let total =
                    |events: &[Event]| events.iter().map(|e| u128::from(e.tokens)).sum::<u128>();
                if total(&old.events) > total(&current.events) {
                    return false;
                }
            } else {
                // Rewrites can correct a price or omit a previously billed response.
                let ids: HashSet<_> = current.events.iter().map(|e| e.id.as_str()).collect();
                old.events
                    .retain(|e| !e.id.is_empty() && !ids.contains(e.id.as_str()));
                if !old.events.is_empty() {
                    current.events.append(&mut old.events);
                    current.events.sort_by_key(|e| (e.timestamp, !e.turn));
                }
            }
        }
    }
    usage.insert(key, current);
    true
}

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    files: HashMap<(AgentKind, PathBuf), File>,
    usage: HashMap<(AgentKind, String), UsageRecord>,
}

const FORMAT: &[u8] = b"GSP-usage-1:";

// Both untagged indexes used v0.3.0's positional layout. Rebuild the file
// index (prompt filtering changed), but keep spending even for deleted files.
fn legacy(bytes: &[u8]) -> io::Result<Cache> {
    type Response = (
        String,
        i64,
        bool,
        Option<String>,
        Option<String>,
        u64,
        Option<f64>,
    );
    type Record = (u8, String, PathBuf, i64, i64, bool, String, Vec<Response>);
    type Files = HashMap<(u8, PathBuf), (SystemTime, u64, bool, Option<Record>)>;
    type Spending = HashMap<(u8, String), (PathBuf, i64, bool, Vec<Response>)>;
    let (_, spending): (Files, Spending) = crate::storage::decode(bytes)?;
    let usage = spending
        .into_iter()
        .map(|((kind, id), (directory, started, subagent, events))| {
            let events = events
                .into_iter()
                .map(
                    |(id, timestamp, turn, model, provider, tokens, cost)| Event {
                        id,
                        timestamp,
                        turn,
                        model,
                        provider,
                        tokens,
                        cost,
                    },
                )
                .collect();
            (
                (AgentKind(kind), id),
                UsageRecord {
                    directory,
                    started,
                    subagent,
                    events,
                },
            )
        })
        .collect();
    Ok(Cache {
        files: HashMap::new(),
        usage,
    })
}

/// Scans and answers on the caller's thread.
pub(super) struct Index {
    cache: PathBuf,
    dirty: bool,
    data: Cache,
    snapshots: HashMap<AgentKind, Vec<Conversation>>,
}

impl Index {
    pub fn load(home: &Path) -> io::Result<Self> {
        let cache = home.join("history-v7");
        let current = crate::storage::load(&cache, |bytes| match bytes.strip_prefix(FORMAT) {
            Some(payload) => Ok((crate::storage::decode(payload)?, false)),
            None => Ok((legacy(bytes)?, true)),
        })?;
        let (data, dirty) = match current {
            Some(index) => index,
            None => match crate::storage::load(&home.join("history-v6"), legacy)? {
                Some(old) => (old, true),
                None => (Cache::default(), false),
            },
        };
        Ok(Self {
            cache,
            data,
            dirty,
            snapshots: HashMap::new(),
        })
    }

    pub fn spending(&self) -> impl Iterator<Item = (&(AgentKind, String), &UsageRecord)> {
        self.data.usage.iter()
    }

    pub fn resumable(&self, roots: &HistoryRoots) -> impl Iterator<Item = &Conversation> {
        self.data
            .files
            .iter()
            .filter_map(|((kind, path), file)| {
                file.record
                    .as_ref()
                    .filter(|c| roots.get(kind).is_some_and(|scan| scan.resumable(path, c)))
            })
            .chain(self.snapshots.values().flatten().filter(|c| !c.subagent))
    }

    pub fn refresh(&mut self, roots: &HistoryRoots, mut progress: impl FnMut(usize)) -> bool {
        let Cache { files, usage } = &mut self.data;
        let mut old = std::mem::take(files);
        let mut changed = false;
        for (&kind, scan) in roots {
            if let Ok(mut snapshot) = scan.snapshot() {
                for record in snapshot.current.iter_mut().chain(&mut snapshot.usage_only) {
                    changed |= remember(usage, record);
                }
                self.snapshots.insert(kind, snapshot.current);
            }
            scan.visit(&mut |path, modified, size, nested| {
                let key = (kind, path);
                progress(files.len());
                let mut record = match old.remove(&key) {
                    Some(file)
                        if file.modified == modified
                            && file.size == size
                            && file.nested == nested =>
                    {
                        files.insert(key, file);
                        return;
                    }
                    previous => match scan.read(&key.1, nested) {
                        Ok(record) => record,
                        Err(_) => {
                            // Keep the old fingerprint so transient failures retry next pass.
                            if let Some(file) = previous {
                                files.insert(key, file);
                            }
                            return;
                        }
                    },
                };
                changed = true;
                // Usage belongs to the conversation, not its file or title.
                if let Some(c) = &mut record {
                    remember(usage, c);
                }
                files.insert(
                    key,
                    File {
                        modified,
                        size,
                        nested,
                        record,
                    },
                );
            });
        }
        changed |= !old.is_empty();
        self.dirty |= changed;
        if self.dirty
            && let Ok(bytes) = crate::storage::encode(FORMAT, &self.data)
        {
            self.dirty = crate::save(&self.cache, bytes).is_err();
        }
        changed
    }
}

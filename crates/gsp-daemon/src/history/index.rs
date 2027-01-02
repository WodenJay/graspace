use gsp_agents::{Conversation, Event, HistoryRoots, Scan};
use gsp_core::{AgentKind, Revision};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Seek, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Serialize, Deserialize)]
struct File {
    modified: SystemTime,
    fingerprint: u64,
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
    let injected: HashSet<_> = std::mem::take(&mut c.injected).into_iter().collect();
    let itemized: HashSet<_> = std::mem::take(&mut c.itemized).into_iter().collect();
    if let Some(old) = usage.get_mut(&key) {
        // Earlier rules could count these. Any other event that is gone may be
        // real, like one from a deleted transcript.
        let before = old.events.len();
        old.events.retain(|e| {
            if e.turn {
                !injected.contains(&(e.id.clone(), e.timestamp))
            } else {
                !(e.id.is_empty() && itemized.contains(&e.timestamp))
            }
        });
        let corrected = old.events.len() != before;
        if old == &current
            || (old.events.len() > current.events.len() && old.events.starts_with(&current.events))
        {
            return corrected;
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
                    return corrected;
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
    revision: Option<Revision>,
    migrate: bool,
    dirty: bool,
    data: Option<Cache>,
    snapshots: HashMap<AgentKind, Vec<Conversation>>,
}

// A damaged or inaccessible replacement must not be overwritten by a later scan.
fn revision(file: &mut std::fs::File) -> io::Result<Revision> {
    let mut digest = Sha256::new();
    io::copy(file, &mut digest)?;
    Ok(digest.finalize().into())
}

impl Index {
    pub fn load(home: &Path) -> io::Result<Self> {
        let cache = home.join("history-v7");
        let mut revision = None;
        let current = crate::storage::load(&cache, |bytes| {
            revision = Some(Sha256::digest(bytes).into());
            match bytes.strip_prefix(FORMAT) {
                Some(payload) => Ok((crate::storage::decode(payload)?, false)),
                None => Ok((legacy(bytes)?, true)),
            }
        })?;
        let (data, migrate) = match current {
            Some(index) => index,
            None => match crate::storage::load(&home.join("history-v6"), legacy)? {
                Some(old) => (old, true),
                None => (Cache::default(), false),
            },
        };
        Ok(Self {
            revision,
            cache,
            data: Some(data),
            migrate,
            dirty: false,
            snapshots: HashMap::new(),
        })
    }

    pub fn spending(&self) -> impl Iterator<Item = (&(AgentKind, String), &UsageRecord)> {
        self.data.iter().flat_map(|data| &data.usage)
    }

    pub fn resumable(&self, roots: &HistoryRoots) -> impl Iterator<Item = &Conversation> {
        self.data
            .iter()
            .flat_map(|data| &data.files)
            .filter_map(|((kind, path), file)| {
                file.record.as_ref().filter(|c| match roots.get(kind) {
                    Some(Scan::Files(scan)) => scan.resumable(path, c),
                    _ => false,
                })
            })
            .chain(self.snapshots.values().flatten().filter(|c| !c.subagent))
    }

    pub fn release(&mut self) -> io::Result<()> {
        self.save()?;
        // Database scans can fail. Keep their last resumable rows, which no longer
        // contain the usage events and aren't stored in the file.
        self.data = None;
        Ok(())
    }

    pub fn refresh(
        &mut self,
        roots: &HistoryRoots,
        mut progress: impl FnMut(usize),
    ) -> io::Result<bool> {
        let reloaded = self.data.is_none();
        if reloaded {
            let mut next = Self::load(self.cache.parent().unwrap())?;
            next.snapshots = std::mem::take(&mut self.snapshots);
            *self = next;
        }
        let Cache { files, usage } = self.data.as_mut().unwrap();
        let mut old = std::mem::take(files);
        let mut changed = false;
        for (&kind, scan) in roots {
            let scan = match scan {
                Scan::Files(scan) => scan,
                Scan::Database(read) => {
                    if let Ok(mut snapshot) = read() {
                        for record in snapshot.current.iter_mut().chain(&mut snapshot.usage_only) {
                            changed |= remember(usage, record);
                        }
                        self.snapshots.insert(kind, snapshot.current);
                    }
                    continue;
                }
            };
            let rules = u64::from(scan.rules()) << 56;
            scan.visit(&mut |path, modified, fingerprint, nested| {
                // Raising the rules changes every fingerprint, without a new format.
                let fingerprint = fingerprint ^ rules;
                let key = (kind, path);
                progress(files.len());
                let mut record = match old.remove(&key) {
                    Some(file)
                        if file.modified == modified
                            && file.fingerprint == fingerprint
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
                        fingerprint,
                        nested,
                        record,
                    },
                );
            });
        }
        changed |= !old.is_empty();
        self.dirty |= changed || self.migrate;
        Ok(changed || reloaded)
    }

    pub fn check_file(&self) -> io::Result<()> {
        let current = match std::fs::File::open(&self.cache) {
            Ok(mut file) => {
                Some(revision(&mut file).map_err(|e| crate::storage::unreadable(&self.cache, e))?)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(crate::storage::unreadable(&self.cache, e)),
        };
        if current != self.revision {
            return Err(crate::storage::unreadable(
                &self.cache,
                io::Error::other("History changed on disk"),
            ));
        }
        Ok(())
    }

    pub fn save(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let written = crate::save_with(&self.cache, |file| {
            let mut writer = io::BufWriter::new(file);
            writer.write_all(FORMAT)?;
            postcard::to_io(self.data.as_ref().unwrap(), &mut writer).map_err(io::Error::other)?;
            let file = writer.into_inner().map_err(|e| e.into_error())?;
            file.rewind()?;
            let written = revision(file)?;
            self.check_file()?;
            Ok(written)
        })?;
        self.revision = Some(written);
        self.migrate = false;
        self.dirty = false;
        Ok(())
    }
}

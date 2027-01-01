use gsp_agents::{Conversation, Event, HistoryRoots};
use gsp_core::AgentKind;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::PathBuf, time::SystemTime};

#[derive(Serialize, Deserialize)]
struct File {
    modified: SystemTime,
    size: u64,
    record: Option<Conversation>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct UsageRecord {
    pub directory: PathBuf,
    pub started: i64,
    pub subagent: bool,
    pub events: Vec<Event>,
}

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    files: HashMap<(AgentKind, PathBuf), File>,
    usage: HashMap<(AgentKind, String), UsageRecord>,
}

pub(super) struct Index {
    cache: PathBuf,
    data: Cache,
}

impl Index {
    pub fn load(cache: PathBuf) -> Self {
        let data = fs::read(&cache)
            .ok()
            .and_then(|bytes| postcard::from_bytes(&bytes).ok())
            .unwrap_or_default();
        Self { cache, data }
    }

    pub fn usage(&self) -> impl Iterator<Item = (&(AgentKind, String), &UsageRecord)> {
        self.data.usage.iter()
    }

    pub fn resumable(&self, roots: &HistoryRoots) -> impl Iterator<Item = &Conversation> {
        self.data.files.iter().filter_map(|((kind, path), file)| {
            file.record
                .as_ref()
                .filter(|c| roots.get(kind).is_some_and(|scan| scan.resumable(path, c)))
        })
    }

    pub fn refresh(&mut self, roots: &HistoryRoots, mut progress: impl FnMut(usize)) -> bool {
        let Cache { files, usage } = &mut self.data;
        let mut old = std::mem::take(files);
        let mut changed = false;
        for (&kind, scan) in roots {
            scan.visit(&mut |path, modified, size, nested| {
                let key = (kind, path);
                progress(files.len());
                let mut record = match old.remove(&key) {
                    Some(file)
                        if file.modified == modified
                            && file.size == size
                            && file.record.as_ref().is_none_or(|r| r.subagent == nested) =>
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
                    usage.insert(
                        (kind, c.id.clone()),
                        UsageRecord {
                            directory: c.directory.clone(),
                            started: c.started,
                            subagent: c.subagent,
                            events: std::mem::take(&mut c.events),
                        },
                    );
                }
                files.insert(
                    key,
                    File {
                        modified,
                        size,
                        record,
                    },
                );
            });
        }
        changed |= !old.is_empty();
        if changed && let Ok(bytes) = postcard::to_stdvec(&self.data) {
            let _ = crate::save(&self.cache, bytes);
        }
        changed
    }
}

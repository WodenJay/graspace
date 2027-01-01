use gsp_agents::{Conversation, HistoryRoots};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::PathBuf, time::SystemTime};

#[derive(Serialize, Deserialize)]
struct File {
    modified: SystemTime,
    size: u64,
    record: Option<Conversation>,
}

pub(super) struct Index {
    cache: PathBuf,
    files: HashMap<(gsp_core::AgentKind, PathBuf), File>,
}

impl Index {
    pub fn load(cache: PathBuf) -> Self {
        let files = fs::read(&cache)
            .ok()
            .and_then(|bytes| postcard::from_bytes(&bytes).ok())
            .unwrap_or_default();
        Self { cache, files }
    }

    pub fn conversations(&self) -> impl Iterator<Item = &Conversation> {
        self.files.values().filter_map(|file| file.record.as_ref())
    }

    pub fn resumable(&self, roots: &HistoryRoots) -> impl Iterator<Item = &Conversation> {
        self.files.iter().filter_map(|((kind, path), file)| {
            file.record
                .as_ref()
                .filter(|c| roots.get(kind).is_some_and(|scan| scan.resumable(path, c)))
        })
    }

    pub fn refresh(&mut self, roots: &HistoryRoots, mut progress: impl FnMut(usize)) -> bool {
        let mut old = std::mem::take(&mut self.files);
        let mut changed = false;
        for (&kind, scan) in roots {
            scan.visit(&mut |path, modified, size, nested| {
                let key = (kind, path);
                progress(self.files.len());
                let entry = match old.remove(&key) {
                    Some(file)
                        if file.modified == modified
                            && file.size == size
                            && file.record.as_ref().is_none_or(|r| r.subagent == nested) =>
                    {
                        file
                    }
                    _ => {
                        changed = true;
                        // Retry transient open/read failures on the next pass.
                        let Ok(record) = scan.read(&key.1, nested) else {
                            return;
                        };
                        File {
                            modified,
                            size,
                            record,
                        }
                    }
                };
                self.files.insert(key, entry);
            });
        }
        changed |= !old.is_empty();
        if changed && let Ok(bytes) = postcard::to_stdvec(&self.files) {
            let _ = crate::save(&self.cache, bytes);
        }
        changed
    }
}

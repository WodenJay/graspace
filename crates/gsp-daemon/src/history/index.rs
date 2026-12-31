use super::record::Conversation;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Serialize, Deserialize)]
struct File {
    modified: SystemTime,
    size: u64,
    record: Option<Conversation>,
}

pub(super) struct Index {
    cache: PathBuf,
    files: HashMap<PathBuf, File>,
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

    pub fn refresh(&mut self, mut progress: impl FnMut(usize)) -> bool {
        let mut old = std::mem::take(&mut self.files);
        let mut changed = false;
        if let Some(root) = gsp_agents::sessions_dir() {
            visit(&root, |path, modified, size, nested| {
                progress(self.files.len());
                let entry = match old.remove(&path) {
                    Some(mut file) if file.modified == modified && file.size == size => {
                        if let Some(record) = &mut file.record
                            && record.subagent != nested
                        {
                            record.subagent = nested;
                            changed = true;
                        }
                        file
                    }
                    _ => {
                        changed = true;
                        // Retry transient open/read failures on the next pass.
                        let Ok(record) = Conversation::read(&path, nested) else {
                            return;
                        };
                        File {
                            modified,
                            size,
                            record,
                        }
                    }
                };
                self.files.insert(path, entry);
            });
        }
        changed |= !old.is_empty();
        if changed && let Ok(bytes) = postcard::to_stdvec(&self.files) {
            let _ = crate::save(&self.cache, bytes);
        }
        changed
    }
}

fn visit(root: &Path, mut add: impl FnMut(PathBuf, SystemTime, u64, bool)) {
    let mut pending = vec![(root.to_owned(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        // A custom session directory can omit the per-workspace level.
        let subagent = depth > 1 || (depth == 1 && dir.ends_with("subagents"));
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            let path = entry.path();
            if meta.is_dir() {
                pending.push((path, depth + 1));
            } else if meta.is_file()
                && path.extension().is_some_and(|e| e == "jsonl")
                && let Ok(modified) = meta.modified()
            {
                add(path, modified, meta.len(), subagent);
            }
        }
    }
}

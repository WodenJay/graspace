use super::{Codex, rollout};
use crate::{Adapter, Conversation, Scan, conversation_name, next_line};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufReader},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Default)]
pub(super) struct Rollouts {
    files: HashMap<String, (SystemTime, PathBuf, u64)>,
    names: HashMap<String, String>,
}

impl Rollouts {
    pub(super) fn new(root: Option<&Path>) -> Self {
        let mut scan = Self::default();
        if let Some(root) = root {
            scan.collect(&root.join("archived_sessions"), 0);
            scan.collect(&root.join("sessions"), 3);
            if let Ok(file) = File::open(root.join("session_index.jsonl")) {
                let mut reader = BufReader::new(file);
                let mut line = Vec::new();
                while let Ok(1..) = next_line(&mut reader, &mut line) {
                    if let Ok(row) = serde_json::from_slice::<Value>(&line)
                        && let Some(id) = row["id"].as_str()
                        && let Some(name) = row["thread_name"].as_str().and_then(conversation_name)
                    {
                        scan.names.insert(id.to_owned(), name);
                    }
                }
            }
        }
        scan
    }

    fn collect(&mut self, dir: &Path, depth: usize) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if depth > 0 && meta.is_dir() {
                self.collect(&entry.path(), depth - 1);
            } else if depth == 0
                && meta.is_file()
                && let Some(id) = thread_id(&entry.path())
                && let Ok(time) = meta.modified()
            {
                let path = entry.path();
                if path.extension().is_some_and(|ext| ext == "zst")
                    && path.with_extension("").is_file()
                {
                    continue;
                }
                if self
                    .files
                    .get(&id)
                    .is_none_or(|(old, file, _)| (time, &path) > (*old, file))
                {
                    self.files.insert(id, (time, path, meta.len()));
                }
            }
        }
    }
}

fn thread_id(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?.strip_prefix("rollout-")?;
    let stem = name
        .strip_suffix(".zst")
        .unwrap_or(name)
        .strip_suffix(".jsonl")?
        .split('_')
        .next()?;
    let id = stem.get(stem.len().checked_sub(36)?..)?;
    Some(uuid::Uuid::try_parse(id).ok()?.to_string())
}

impl Scan for Rollouts {
    fn visit(&self, add: &mut dyn FnMut(PathBuf, SystemTime, u64, bool)) {
        for (id, (time, path, size)) in &self.files {
            // A rename updates the index, not the rollout. Only invalidate that thread.
            let mut fingerprint = DefaultHasher::new();
            (size, self.names.get(id)).hash(&mut fingerprint);
            add(path.clone(), *time, fingerprint.finish(), false);
        }
    }

    fn read(&self, path: &Path, _: bool) -> io::Result<Option<Conversation>> {
        let mut reader = BufReader::new(rollout::open(path)?);
        let mut line = Vec::new();
        next_line(&mut reader, &mut line)?;
        let Ok(meta) = serde_json::from_slice::<Value>(&line) else {
            return Ok(None);
        };
        let Some(mut identity) = rollout::header(&meta) else {
            return Ok(None);
        };
        if thread_id(path).as_ref() != Some(&identity.id) {
            return Ok(None);
        }
        identity.title = self.names.get(&identity.id).cloned();
        let Some(started) = timestamp(&meta) else {
            return Ok(None);
        };
        let payload = &meta["payload"];
        let subagent = payload["source"].get("subagent").is_some()
            || matches!(
                payload["thread_source"].as_str(),
                Some("subagent" | "guardian_review")
            );
        let mut usage = super::usage::Usage::new(payload);
        let mut last_used = started;
        while next_line(&mut reader, &mut line)? > 0 {
            let Ok(row) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if let Some(time) = timestamp(&row) {
                last_used = last_used.max(time);
                usage.observe(&row, time);
            }
            if identity.title.is_none() && !usage.inherited(&row) {
                identity.title = rollout::prompt(&row);
            }
        }
        Ok(Some(Conversation {
            kind: Codex.kind(),
            id: identity.id,
            directory: identity.directory,
            started,
            last_used,
            subagent,
            title: identity.title.unwrap_or_else(|| "Untitled".into()),
            events: usage.finish(),
        }))
    }

    fn resumable(&self, _: &Path, record: &Conversation) -> bool {
        !record.subagent
    }
}

fn timestamp(row: &Value) -> Option<i64> {
    Some(
        row["timestamp"]
            .as_str()?
            .parse::<jiff::Timestamp>()
            .ok()?
            .as_millisecond(),
    )
}

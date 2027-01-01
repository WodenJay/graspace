use super::{
    Codex,
    rollout::{self, Rollout},
};
use crate::{Adapter, Conversation, Scan, next_line};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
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
            scan.names.extend(rollout::names(root));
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
                && let Some(id) = rollout::thread_id(&entry.path())
                && let Ok(time) = meta.modified()
            {
                let path = entry.path();
                if rollout::superseded(&path) {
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
        let Some(Rollout {
            mut identity,
            meta,
            mut reader,
            ..
        }) = Rollout::open(path)?
        else {
            return Ok(None);
        };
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
        let mut line = Vec::new();
        while next_line(&mut reader, &mut line)? > 0 {
            let Ok(row) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if let Some(time) = timestamp(&row) {
                last_used = last_used.max(time);
                usage.observe(&row, time);
            }
            if identity.title.is_none() {
                identity.title = rollout::title(payload, &row);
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

pub(super) fn timestamp(row: &Value) -> Option<i64> {
    Some(
        row["timestamp"]
            .as_str()?
            .parse::<jiff::Timestamp>()
            .ok()?
            .as_millisecond(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Resume;
    use serde_json::json;

    const ID: &str = "01a2cfa8-21ff-76f0-b8a5-18b2aafaab5b";

    fn prompt(text: &str) -> Value {
        json!({"timestamp":"2026-12-01T11:00:00Z","type":"event_msg",
            "payload":{"type":"user_message","message":text}})
    }

    fn header() -> Value {
        json!({"type":"session_meta","timestamp":"2026-12-01T11:00:00Z",
            "payload":{"id":ID,"cwd":std::env::temp_dir()}})
    }

    struct Fixture(tempfile::TempDir);
    impl Fixture {
        fn new(rows: &[Value]) -> Self {
            let home = tempfile::tempdir().unwrap();
            let dir = home.path().join("sessions/2026/12/01");
            fs::create_dir_all(&dir).unwrap();
            let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
            fs::write(
                dir.join(format!("rollout-2026-12-01T11-00-00-{ID}.jsonl")),
                text,
            )
            .unwrap();
            Self(home)
        }

        /// The title history lists, which live lookup must also report.
        fn title(&self) -> String {
            let listed = crate::history::listed(self.0.path(), Codex.kind());
            let resume = Resume {
                argv: Vec::new(),
                cwd: std::env::temp_dir(),
                id: ID.into(),
            };
            let live = Codex
                .history(Some(self.0.path().to_owned()))
                .identify(self.0.path(), &resume)
                .unwrap();
            assert_eq!(live.title.as_ref(), Some(&listed[0].title));
            listed[0].title.clone()
        }
    }

    #[test]
    fn a_renamed_thread_has_its_latest_name_everywhere() {
        let fixture = Fixture::new(&[header(), prompt("Review code")]);
        assert_eq!(fixture.title(), "Review code");
        let names = ["First", "Audit"].map(|name| json!({"id":ID,"thread_name":name}));
        fs::write(
            fixture.0.path().join("session_index.jsonl"),
            format!("{}\n{}\n", names[0], names[1]),
        )
        .unwrap();
        assert_eq!(fixture.title(), "Audit");
    }

    #[test]
    fn a_fork_is_not_named_after_its_parents_prompt() {
        let mut meta = header();
        meta["payload"]["forked_from_ordinal_exclusive"] = json!(2);
        let mut copied = prompt("Parent");
        copied["ordinal"] = json!(1);
        let mut own = prompt("Child");
        own["ordinal"] = json!(2);
        assert_eq!(Fixture::new(&[meta, copied, own]).title(), "Child");
    }
}

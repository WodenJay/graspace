use super::{
    Codex,
    rollout::{self, Rollout},
};
use crate::{Adapter, Conversation, Transcripts, next_line};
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

impl Transcripts for Rollouts {
    fn rules(&self) -> u8 {
        2
    }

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
        let (events, injected, itemized) = usage.finish();
        Ok(Some(Conversation {
            kind: Codex.kind(),
            id: identity.id,
            directory: identity.directory,
            started,
            last_used,
            subagent,
            title: identity.title.unwrap_or_else(|| "Untitled".into()),
            events,
            injected,
            itemized,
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

    struct Fixture {
        home: tempfile::TempDir,
        turns: std::cell::Cell<usize>,
    }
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
            Self {
                home,
                turns: Default::default(),
            }
        }

        /// The title history lists, which live lookup must also report.
        fn title(&self) -> String {
            let listed = crate::history::listed(self.home.path(), Codex.kind());
            let resume = Resume {
                argv: Vec::new(),
                cwd: std::env::temp_dir(),
                id: ID.into(),
            };
            let live = Codex
                .history(Some(self.home.path().to_owned()))
                .identify(self.home.path(), &resume)
                .unwrap();
            assert_eq!(live.title.as_ref(), Some(&listed[0].title));
            self.turns.set(listed[0].events.len());
            listed[0].title.clone()
        }
    }

    #[test]
    fn a_renamed_thread_has_its_latest_name_everywhere() {
        let fixture = Fixture::new(&[header(), prompt("Review code")]);
        assert_eq!(fixture.title(), "Review code");
        let names = ["First", "Audit"].map(|name| json!({"id":ID,"thread_name":name}));
        fs::write(
            fixture.home.path().join("session_index.jsonl"),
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

    #[test]
    fn text_codex_adds_is_not_part_of_the_prompt() {
        let hook = prompt("<hook_prompt hook_run_id=\"1\">retry</hook_prompt>");
        let request = "# Context from my IDE setup:\n## My request for Codex:\nTrace the hang";
        let fixture = Fixture::new(&[header(), hook.clone(), prompt(request), prompt("")]);
        assert_eq!(fixture.title(), "Trace the hang");
        // The last prompt holds only an image.
        assert_eq!(fixture.turns.get(), 2);
        let live = crate::history::live(fixture.home.path(), Codex.kind(), ID);
        assert_eq!(live.as_deref(), Some("Trace the hang"));

        let used = |rows: &[Value]| {
            let fixture = Fixture::new(rows);
            let history = Codex.history(Some(fixture.home.path().to_owned()));
            history.has_user_message(fixture.home.path(), Some(ID))
        };
        assert_eq!(used(&[header()]), Some(false));
        assert_eq!(used(&[header(), prompt("")]), Some(true));
        // Codex answers its own prompts, so there can be work to keep.
        assert_eq!(used(&[header(), hook]), None);
    }

    fn counts(input: u64, output: u64) -> Value {
        json!({"input_tokens":input,"output_tokens":output})
    }

    /// Codex's running total, which leaves out some compaction requests.
    fn total(input: u64, output: u64) -> Value {
        json!({"timestamp":"2026-12-01T11:00:00Z","type":"event_msg","payload":{"type":"token_count",
            "info":{"total_token_usage":counts(input, output)}}})
    }

    /// With the sum of every response recorded so far.
    fn response(id: &str, input: u64, thread: Value) -> Value {
        json!({"timestamp":"2026-12-01T11:00:00Z","type":"token_usage_record","payload":{
            "thread_id":ID,"response_id":id,"usage":counts(input, 10),"thread_token_usage":thread}})
    }

    fn tokens(rows: &[Value]) -> u64 {
        let fixture = Fixture::new(rows);
        let listed = crate::history::listed(fixture.home.path(), Codex.kind());
        listed[0].events.iter().map(|event| event.tokens).sum()
    }

    #[test]
    fn a_compacted_thread_counts_each_response_once() {
        let mut rows = vec![
            header(),
            response("a", 2000, counts(2000, 10)),
            total(2000, 10),
            response("compaction", 2500, counts(4500, 20)),
            total(2000, 10),
            response("b", 300, counts(4800, 30)),
            total(2300, 20),
        ];
        assert_eq!(tokens(&rows), 4830);
        // The next total can also cover a response right after a compaction.
        rows.extend([
            response("compaction 2", 600, counts(5400, 40)),
            response("c", 500, counts(5900, 50)),
            total(2800, 30),
        ]);
        assert_eq!(tokens(&rows), 5950);
    }

    #[test]
    fn a_thread_shared_with_an_older_codex_counts_every_response() {
        let rows = [
            header(),
            total(1000, 10),
            response("a", 2000, counts(2000, 10)),
            total(3000, 20),
            total(3700, 30),
            response("b", 300, counts(2300, 20)),
            total(4000, 40),
        ];
        assert_eq!(tokens(&rows), 4040);
    }
}

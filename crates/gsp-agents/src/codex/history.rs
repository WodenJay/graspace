use super::{
    Codex,
    rollout::{self, Base, Rollout},
    usage::{Counts, Usage},
};
use crate::{Adapter, Conversation, Transcripts, next_line};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Default)]
pub(super) struct Rollouts {
    /// Each thread's files by revision, oldest first.
    threads: HashMap<String, BTreeMap<String, File>>,
    names: HashMap<String, String>,
}

struct File {
    path: PathBuf,
    modified: SystemTime,
    size: u64,
}

/// What a later file of the same thread can continue.
struct Past {
    totals: Vec<(u64, Counts)>,
    title: Option<(u64, String)>,
}

impl Rollouts {
    pub(super) fn new(root: Option<&Path>) -> Self {
        let mut scan = Self::default();
        if let Some(root) = root {
            rollout::walk(root, None, &mut |id, revision, entry| {
                if let Ok(meta) = entry.metadata()
                    && let Ok(modified) = meta.modified()
                {
                    let file = File {
                        path: entry.path(),
                        modified,
                        size: meta.len(),
                    };
                    let files = scan.threads.entry(id).or_default();
                    if files
                        .get(&revision)
                        .is_none_or(|old| (file.modified, &file.path) > (old.modified, &old.path))
                    {
                        files.insert(revision, file);
                    }
                }
            });
            scan.names.extend(rollout::names(root));
        }
        scan
    }

    /// Reads one file, and adds it to the thread's earlier ones.
    fn append(
        &self,
        file: Rollout,
        thread: Option<Conversation>,
        files: &mut HashMap<String, Past>,
    ) -> io::Result<Option<Conversation>> {
        let Rollout {
            path,
            identity,
            meta,
            mut reader,
        } = file;
        let Some(started) = timestamp(&meta) else {
            return Ok(thread);
        };
        let payload = &meta["payload"];
        let subagent = payload["source"].get("subagent").is_some()
            || matches!(
                payload["thread_source"].as_str(),
                Some("subagent" | "guardian_review")
            );
        // A fork continues another thread's file, which is not among these.
        let base = Base::of(payload).and_then(|base| Some((files.get(base.rollout)?, base.end)));
        let total = base.and_then(|(past, end)| {
            let (_, total) = past.totals.iter().rfind(|(ordinal, _)| *ordinal < end)?;
            Some(*total)
        });
        let mut title = base.and_then(|(past, end)| {
            let title = past.title.as_ref();
            title.filter(|(ordinal, _)| *ordinal < end).cloned()
        });
        let mut usage = Usage::new(payload, total);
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
            if title.is_none() {
                title = rollout::title(payload, &row).map(|text| (rollout::ordinal(&row), text));
            }
        }
        let name = self.names.get(&identity.id).cloned();
        let prompt = title.as_ref().map(|(_, text)| text.clone());
        if let Some(rollout) = rollout::rollout_id(&path) {
            let totals = usage.totals();
            files.insert(rollout, Past { totals, title });
        }
        let (events, injected, itemized) = usage.finish();
        let mut thread = thread.unwrap_or_else(|| Conversation {
            kind: Codex.kind(),
            id: identity.id,
            directory: PathBuf::new(),
            started,
            last_used,
            subagent,
            title: String::new(),
            events: Vec::new(),
            injected: Vec::new(),
            itemized: Vec::new(),
        });
        thread.directory = identity.directory;
        thread.last_used = thread.last_used.max(last_used);
        thread.title = name.or(prompt).unwrap_or_else(|| "Untitled".into());
        // The part that an edit abandoned was spent too.
        thread.events.extend(events);
        thread.injected.extend(injected);
        thread.itemized.extend(itemized);
        Ok(Some(thread))
    }
}

impl Transcripts for Rollouts {
    fn rules(&self) -> u8 {
        2
    }

    fn visit(&self, add: &mut dyn FnMut(PathBuf, SystemTime, u64, bool)) {
        for (id, files) in &self.threads {
            let Some(newest) = files.values().next_back() else {
                continue;
            };
            let mut fingerprint = DefaultHasher::new();
            for file in files.values() {
                file.size.hash(&mut fingerprint);
            }
            // A rename updates the index, not the rollout. Only invalidate that thread.
            self.names.get(id).hash(&mut fingerprint);
            let path = newest.path.clone();
            add(path, newest.modified, fingerprint.finish(), false);
        }
    }

    fn read(&self, path: &Path, _: bool) -> io::Result<Option<Conversation>> {
        let files = rollout::thread_id(path).and_then(|id| self.threads.get(&id));
        let mut thread = None;
        let mut past = HashMap::new();
        for file in files.into_iter().flat_map(BTreeMap::values) {
            if let Some(file) = Rollout::open(&file.path)? {
                thread = self.append(file, thread, &mut past)?;
            }
        }
        Ok(thread)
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
    use std::fs;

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
            let fixture = Self {
                home: tempfile::tempdir().unwrap(),
                turns: Default::default(),
            };
            fixture.write("sessions/2026/12/01", &format!("11-00-00-{ID}"), rows);
            fixture
        }

        fn write(&self, dir: &str, name: &str, rows: &[Value]) {
            let dir = self.home.path().join(dir);
            fs::create_dir_all(&dir).unwrap();
            let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
            fs::write(dir.join(format!("rollout-2026-12-01T{name}.jsonl")), text).unwrap();
        }

        fn tokens(&self) -> u64 {
            let listed = crate::history::listed(self.home.path(), Codex.kind());
            listed[0].events.iter().map(|event| event.tokens).sum()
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
            assert_eq!(listed.len(), 1);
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
        Fixture::new(rows).tokens()
    }

    #[test]
    fn a_snapshot_can_precede_its_record_even_after_compaction() {
        let rows = [
            header(),
            total(2000, 10),
            response("a", 2000, counts(2000, 10)),
            response("compaction", 2500, counts(4500, 20)),
            total(2000, 10),
            total(2300, 20),
            response("b", 300, counts(4800, 30)),
        ];
        assert_eq!(tokens(&rows), 4830);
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

    /// Numbers the rows as Codex does, from where the file leaves its base.
    fn numbered(base: Option<(&str, u64)>, rows: &[Value]) -> Vec<Value> {
        let mut rows = rows.to_vec();
        if let Some((rollout, end)) = base {
            rows[0]["payload"]["history_base"] =
                json!({"thread_id":rollout,"end_ordinal_exclusive":end,"end_byte_offset":1});
        }
        for (row, ordinal) in rows.iter_mut().zip(base.map_or(0, |(_, end)| end)..) {
            row["ordinal"] = json!(ordinal);
        }
        rows
    }

    const EDIT: &str = "01b00000-0000-7000-8000-000000000001";

    #[test]
    fn an_edited_thread_counts_every_file_and_keeps_its_name() {
        let again = "01b00000-0000-7000-8000-000000000002";
        let fixture = Fixture::new(&numbered(
            None,
            &[
                header(),
                prompt("Review code"),
                total(1000, 10),
                prompt("Abandoned"),
                response("a", 2000, counts(3000, 20)),
                total(3000, 20),
            ],
        ));
        assert_eq!(fixture.tokens(), 3020);
        // Codex continues from the total at the edited prompt.
        let rows = [
            header(),
            prompt("Edited"),
            total(1500, 20),
            response("b", 300, counts(1300, 20)),
            total(1800, 30),
        ];
        let rows = numbered(Some((ID, 3)), &rows);
        let day = "sessions/2026/12/02";
        // The clock can go back in between.
        fixture.write(day, &format!("10-00-00-{ID}_{EDIT}"), &rows);
        assert_eq!(fixture.tokens(), 3020 + 510 + 310);
        assert_eq!(fixture.title(), "Review code");
        // Another edit can go back to before the last one.
        let rows = numbered(Some((ID, 3)), &[header(), total(1100, 10)]);
        fixture.write(day, &format!("12-00-00-{ID}_{again}"), &rows);
        assert_eq!(fixture.tokens(), 3020 + 510 + 310 + 100);
        assert_eq!(fixture.title(), "Review code");
        let history = Codex.history(Some(fixture.home.path().to_owned()));
        let used = history.has_user_message(fixture.home.path(), Some(ID));
        assert_eq!(used, Some(true));
    }

    #[test]
    fn a_thread_whose_first_prompt_was_edited_is_named_after_the_new_one() {
        let fixture = Fixture::new(&numbered(
            None,
            &[header(), prompt("Typo"), total(1000, 10)],
        ));
        let rows = numbered(None, &[header(), prompt("Fixed"), total(500, 10)]);
        fixture.write("archived_sessions", &format!("12-00-00-{ID}_{EDIT}"), &rows);
        assert_eq!(fixture.title(), "Fixed");
        assert_eq!(fixture.tokens(), 1010 + 510);
    }

    #[test]
    fn a_fork_is_a_separate_conversation() {
        let parent = [header(), prompt("Parent"), total(1000, 10)];
        let fixture = Fixture::new(&numbered(None, &parent));
        let mut meta = header();
        meta["payload"]["id"] = json!(EDIT);
        meta["payload"]["forked_from_id"] = json!(ID);
        let rows = numbered(Some((ID, 3)), &[meta, prompt("Child"), total(1500, 20)]);
        fixture.write("sessions/2026/12/01", &format!("12-00-00-{EDIT}"), &rows);
        let mut listed = crate::history::listed(fixture.home.path(), Codex.kind());
        listed.sort_by(|a, b| a.title.cmp(&b.title));
        let titles: Vec<_> = listed.iter().map(|c| (&*c.id, &*c.title)).collect();
        assert_eq!(titles, [(EDIT, "Child"), (ID, "Parent")]);
    }
}

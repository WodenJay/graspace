use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    time::SystemTime,
};

mod record;
use crate::{
    Conversation,
    history::{Said, conversation_name, next_line},
    preview::{Messages, Preview, Source},
};

mod storage;
use storage::Storage;
pub use storage::{Conversations, HistoryRoots};

use crate::Identity;
impl crate::History for Conversations {
    fn has_user_message(&self, workspace: &Path, id: Option<&str>) -> Option<bool> {
        // pi creates a session only on the first prompt.
        let Some(id) = id else { return Some(false) };
        let mut injected = false;
        for line in self.open(workspace, id)?.lines() {
            let entry: Value = serde_json::from_str(&line.ok()?).ok()?;
            match said(&entry) {
                Some(Said::Prompt(_)) => return Some(true),
                Some(_) => injected = true,
                None => {}
            }
        }
        // pi answers prompts from extensions too, so there can be work to keep.
        (!injected).then_some(false)
    }
    fn scan(&self, directories: &[PathBuf]) -> crate::Scan {
        crate::Scan::Files(Box::new(self.roots(directories.to_vec())))
    }
    fn messages(&self) -> Box<dyn crate::Messages> {
        Box::new(Messages::new(self.clone()))
    }
    /// Call only once herdr-core and the foreground process confirm the report.
    /// Terminal bytes alone must never trigger project settings reads.
    fn identify(&self, workspace: &Path, resume: &super::Resume) -> Option<Identity> {
        let (cwd, id) = (&resume.cwd, resume.id.as_str());
        let (reader, directory, storage) = self.find(workspace, Some(cwd), id)?;
        Some(Identity {
            id: id.to_owned(),
            title: lookup_title(reader),
            restricted: !self.standard_args(&storage, cwd, &resume.argv[1..]),
            directory,
        })
    }

    fn resume<'a>(&self, workspace: &mut PathBuf, id: &'a str) -> std::io::Result<Vec<&'a str>> {
        if !super::resume::valid(id) || self.open(workspace, id).is_none() {
            return Err(gsp_core::Failure::ConversationNotFound.into());
        }
        Ok(vec!["--session", id])
    }
}

impl Conversations {
    // Never open a path supplied by terminal output. Confirm the exact local id
    // before allowing a resume (the CLI also accepts ambiguous id prefixes).
    fn open(&self, workspace: &Path, id: &str) -> Option<BufReader<fs::File>> {
        self.find(workspace, None, id).map(|(reader, ..)| reader)
    }

    fn find(
        &self,
        workspace: &Path,
        reported: Option<&Path>,
        id: &str,
    ) -> Option<(BufReader<fs::File>, PathBuf, Storage)> {
        // Resolve only the trusted workspace, not paths from OSC or history headers.
        // pi's process.cwd() uses ordinary drive paths, not Windows verbatim paths.
        let resolved = dunce::canonicalize(workspace).ok();
        let paths = [resolved.as_deref().unwrap_or(workspace), workspace];
        if let Some(cwd) = reported.filter(|cwd| !paths.contains(cwd)) {
            // Even a verified cross-folder report cannot select a network share.
            if !crate::history::local(cwd) {
                return None;
            }
            let storage = self.storage(Some(cwd))?;
            let reader = open_in(&storage.directory(cwd)?, &[cwd], id)?;
            return Some((reader, cwd.to_owned(), storage));
        }
        let storage = self.storage(Some(paths[0]))?;
        let dir = storage.directory(paths[0])?;
        open_in(&dir, &paths, id)
            .or_else(|| {
                let original = storage.directory(workspace)?;
                if original == dir {
                    return None;
                }
                open_in(&original, &paths, id)
            })
            .map(|reader| (reader, workspace.to_owned(), storage))
    }
}

fn open_in(dir: &Path, paths: &[&Path], id: &str) -> Option<BufReader<fs::File>> {
    let suffix = format!("_{id}.jsonl");
    let entries = fs::read_dir(dir).ok()?;
    // pi also accepts an explicit filename. Try its generated names first.
    let mut other = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !history_file(&path) || !entry.file_type().is_ok_and(|ty| ty.is_file()) {
            continue;
        }
        if entry.file_name().to_string_lossy().ends_with(&suffix) {
            if let Some(reader) = matching(&path, paths, id) {
                return Some(reader);
            }
        } else {
            other.push(path);
        }
    }
    other.iter().find_map(|path| matching(path, paths, id))
}

fn history_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "jsonl")
}

fn matching(path: &Path, paths: &[&Path], id: &str) -> Option<BufReader<fs::File>> {
    let mut reader = BufReader::new(fs::File::open(path).ok()?);
    let header = record::header(&mut reader).ok()??;
    (header.id == id && paths.contains(&header.cwd.as_path())).then_some(reader)
}

fn lookup_title(reader: impl BufRead) -> Option<String> {
    record::scan(reader, |_, _| {}).ok().flatten()
}

impl crate::Transcripts for HistoryRoots {
    fn rules(&self) -> u8 {
        1
    }

    fn read(&self, path: &Path, nested: bool) -> std::io::Result<Option<Conversation>> {
        record::read(path, nested)
    }
    fn resumable(&self, path: &Path, record: &Conversation) -> bool {
        record::resumable_at(record, path, self)
    }
    fn visit(&self, add: &mut dyn FnMut(PathBuf, SystemTime, u64, bool)) {
        self.visit(add);
    }
}

impl HistoryRoots {
    /// Calls `add` once per history file, with whether a subagent wrote it.
    pub fn visit(&self, mut add: impl FnMut(PathBuf, SystemTime, u64, bool)) {
        let roots = self.directories();
        let mut pending: Vec<_> = roots
            .iter()
            .map(|(dir, restricted)| (dir.clone(), 0, *restricted))
            .collect();
        while let Some((dir, depth, restricted)) = pending.pop() {
            // A custom session directory can omit the per-workspace level.
            let subagent = depth > 1 || (depth == 1 && dir.ends_with("subagents"));
            let Ok(entries) = fs::read_dir(dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(meta) = entry.metadata() else { continue };
                let path = entry.path();
                if meta.is_dir() && (!restricted || depth > 0 || path.ends_with("subagents")) {
                    // Each root has its own subagent boundary.
                    if !roots.contains_key(&path) {
                        pending.push((path, depth + 1, restricted));
                    }
                } else if meta.is_file()
                    && history_file(&path)
                    && let Ok(modified) = meta.modified()
                {
                    add(path, modified, meta.len(), subagent);
                }
            }
        }
    }
}

// Skip decoding large tool results; only the call id matters.
#[derive(serde::Deserialize)]
struct Entry<'a> {
    r#type: &'a str,
    #[serde(borrow)]
    message: Message<'a>,
}
#[derive(serde::Deserialize)]
struct Message<'a> {
    role: &'a str,
    timestamp: Option<u64>,
    #[serde(rename = "toolCallId")]
    tool_call_id: Option<&'a str>,
}

impl Source for Conversations {
    fn open(&self, workspace: &Path, id: &str) -> Option<BufReader<fs::File>> {
        self.open(workspace, id)
    }

    fn record(line: &[u8], _: &str, preview: &mut Preview) -> Option<u64> {
        let record = serde_json::from_slice::<Entry>(line).ok()?;
        if record.r#type != "message" {
            return None;
        }
        let message = record.message;
        match message.role {
            "user" | "assistant" => {
                let entry = serde_json::from_slice::<Value>(line).ok()?;
                match said(&entry) {
                    Some(Said::Prompt(text)) => {
                        preview.prompt(text);
                        return Some(message.timestamp.unwrap_or_default());
                    }
                    Some(_) => {}
                    None => preview.assistant(&entry["message"]["content"]),
                }
            }
            "toolResult" => preview.result(message.tool_call_id?),
            _ => {}
        }
        None
    }
}

fn prompt_text(content: &Value) -> Option<&str> {
    content.as_str().or_else(|| {
        content
            .as_array()?
            .iter()
            .find(|part| part["type"] == "text")?["text"]
            .as_str()
    })
}

/// None if the record was not sent as the user. A prompt leaves out the
/// instructions of a skill it used.
fn said(entry: &Value) -> Option<Said<&str>> {
    let message = &entry["message"];
    if entry["type"] != "message" || message["role"] != "user" {
        return None;
    }
    let text = prompt_text(&message["content"]).unwrap_or_default().trim();
    // Extensions send these as the user.
    if text.starts_with("<system-reminder>") {
        return Some(Said::Injected);
    }
    let text = text
        .strip_prefix("<skill ")
        .and_then(|s| s.split_once("</skill>"))
        .map_or(text, |(_, body)| body.trim());
    Some(Said::Prompt(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn exact_lookup_accepts_an_already_selected_network_workspace() {
        let cwd = Path::new(r"\\server\work");
        let first = serde_json::json!({"type":"session","id":"one","cwd":cwd});
        let bytes = first.to_string();
        let header = record::header(&mut bytes.as_bytes()).unwrap().unwrap();
        assert_eq!(header.cwd, cwd);
    }

    #[test]
    fn text_an_extension_adds_is_not_a_prompt() {
        let home = tempfile::tempdir().unwrap();
        let cwd = dunce::canonicalize(home.path()).unwrap();
        let pi = Conversations::in_agent_directory(cwd.clone());
        let dir = pi.storage(None).unwrap().directory(&cwd).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let header = serde_json::json!({"type":"session","id":"one","cwd":cwd,"timestamp":"2026-01-02T11:00:00Z"});
        let user = |id, content: Value| serde_json::json!({"type":"message","id":id,"timestamp":"2026-01-02T11:01:00Z","message":{"role":"user","content":content}});
        let injected = user("a", "<system-reminder>Be brief</system-reminder>".into());
        let write = |rows: &[&Value]| {
            let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
            fs::write(dir.join("one.jsonl"), text).unwrap();
        };
        let used = || crate::History::has_user_message(&pi, &cwd, Some("one"));
        write(&[&header]);
        assert_eq!(used(), Some(false));
        write(&[&header, &injected]);
        // The agent answers it, so there can be work to keep.
        assert_eq!(used(), None);
        let request = user(
            "b",
            "<skill name=\"read\">Read</skill>\n\nFind tests".into(),
        );
        let image = user("c", serde_json::json!([{"type":"image"}]));
        write(&[&header, &injected, &request, &image]);
        assert_eq!(used(), Some(true));
        let kind = crate::Adapter::kind(&crate::pi::Pi);
        let listed = crate::history::listed(&cwd, kind).pop().unwrap();
        assert_eq!(listed.title, "Find tests");
        assert_eq!(listed.events.iter().filter(|e| e.turn).count(), 2);
        let live = crate::history::live(&cwd, kind, "one");
        assert_eq!(live.as_deref(), Some("Find tests"));
    }

    #[test]
    fn lookup_uses_the_latest_rename_in_long_history() {
        let first = r#"{"type":"session_info","name":"Original"}"#;
        let response = serde_json::json!({"type":"message","message":{"role":"assistant","content":"x".repeat(1024*1024)}});
        let last = r#"{"type":"session_info","name":"Renamed"}"#;
        let lines = format!("{first}\n{response}\n{last}\n");
        assert_eq!(lookup_title(lines.as_bytes()).as_deref(), Some("Renamed"));
    }

    #[test]
    fn lookup_uses_the_first_prompt_without_skill_instructions() {
        let prompt = format!(
            "<skill name=\"read\">instructions</skill>\nFind\ntests {}",
            "界".repeat(160)
        );
        let first = serde_json::json!({"type":"message","message":{"role":"user","content":[{"type":"text","text":prompt}]}});
        let next =
            serde_json::json!({"type":"message","message":{"role":"user","content":"later"}});
        let lines = format!("{first}\n{next}\n");
        assert_eq!(
            lookup_title(lines.as_bytes()),
            Some(format!("Find tests {}", "界".repeat(149)))
        );
    }
}

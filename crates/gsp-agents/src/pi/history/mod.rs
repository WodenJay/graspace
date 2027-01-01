use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

mod record;
use crate::Conversation;

mod storage;
use storage::Storage;
pub use storage::{Conversations, HistoryRoots};

use crate::Identity;
impl crate::History for Conversations {
    fn scan(&self, directories: &[PathBuf]) -> Box<dyn crate::Scan> {
        Box::new(self.roots(directories.to_vec()))
    }
    fn messages(&self) -> Box<dyn crate::Messages> {
        Box::new(Messages {
            conversations: self.clone(),
            ..Default::default()
        })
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

    /// The arguments that resume a conversation.
    fn resume<'a>(&self, workspace: &Path, id: &'a str) -> std::io::Result<Vec<&'a str>> {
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
            if !record::local(cwd) {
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

impl crate::Scan for HistoryRoots {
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

// Bound each entry, not the file: a rename can follow a large tool result.
// Returns the length, zero at the end. The last line may be incomplete.
fn next_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> std::io::Result<usize> {
    const LIMIT: u64 = 32 << 20;
    loop {
        line.clear();
        let n = reader.by_ref().take(LIMIT).read_until(b'\n', line)?;
        if n as u64 != LIMIT || line.ends_with(b"\n") {
            return Ok(n);
        }
        reader.skip_until(b'\n')?;
    }
}

// Decode content only for assistant messages, never screenshots or tool results.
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

// The first user message is persisted *before* the first identity report.
// Later messages append to that same file, even while no GUI is attached.
struct Messages {
    conversations: Conversations,
    since: SystemTime,
    preview: super::preview::Preview,
    current: Option<(String, BufReader<fs::File>)>,
}

impl Default for Messages {
    fn default() -> Self {
        Self {
            since: SystemTime::now(),
            conversations: Conversations::default(),
            preview: Default::default(),
            current: None,
        }
    }
}

impl crate::Messages for Messages {
    fn detail(&self, status: gsp_core::Status, message: Option<&str>) -> Option<String> {
        if let Some(detail) = self.preview.detail(status) {
            return Some(detail.to_owned());
        }
        let text = super::preview::plain_tail(message?)?;
        match status {
            gsp_core::Status::None | gsp_core::Status::Working => {
                text.lines().next_back().map(str::to_owned)
            }
            _ => Some(text),
        }
    }

    fn sent(&mut self, row: &gsp_core::Session) -> bool {
        let Some(id) = row
            .running_agent()
            .filter(|a| a.duplicate.is_none())
            .and_then(|a| a.conversation.as_ref())
        else {
            if self.current.take().is_some() {
                self.since = SystemTime::now();
                self.preview = Default::default();
            }
            return false;
        };
        let initial = self.current.as_ref().is_none_or(|(key, _)| key != id);
        if initial {
            self.current = None;
            self.preview = Default::default();
            let Some(mut reader) = self.conversations.open(&row.workspace, id) else {
                return false;
            };
            // Bound the initial read when resuming, then follow only appended records.
            const TAIL: i64 = 8 * 1024 * 1024;
            if reader
                .get_ref()
                .metadata()
                .is_ok_and(|m| m.len() > TAIL as u64)
            {
                if reader.seek(SeekFrom::End(-TAIL)).is_err() {
                    return false;
                }
                let _ = reader.skip_until(b'\n');
            }
            self.current = Some((id.clone(), reader));
        }
        let since = self
            .since
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        self.since = SystemTime::now();
        let (_, reader) = self.current.as_mut().unwrap();
        let mut sent = false;
        let mut line = Vec::new();
        while let Ok(n) = next_line(reader, &mut line)
            && n != 0
        {
            if !line.ends_with(b"\n") {
                // The writer can still be completing this record.
                let _ = reader.seek_relative(-(n as i64));
                break;
            }
            if let Ok(record) = serde_json::from_slice::<Entry>(&line)
                && record.r#type == "message"
            {
                let message = record.message;
                match message.role {
                    "user" => {
                        self.preview = Default::default();
                        sent |= !initial || message.timestamp.is_some_and(|t| t as u128 >= since);
                    }
                    "assistant" => self.preview.assistant(&line),
                    "toolResult" => {
                        if let Some(id) = message.tool_call_id {
                            self.preview.result(id);
                        }
                    }
                    _ => {}
                }
            }
        }
        sent
    }
}

fn prompt_title(content: &Value) -> Option<String> {
    let text = content
        .as_str()
        .or_else(|| {
            content
                .as_array()?
                .iter()
                .find(|part| part["type"] == "text")?["text"]
                .as_str()
        })?
        .trim();
    let text = text
        .strip_prefix("<skill ")
        .and_then(|s| s.split_once("</skill>"))
        .map_or(text, |(_, body)| body);
    conversation_name(text)
}

fn conversation_name(text: &str) -> Option<String> {
    let text: String = text
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(160)
        .collect();
    (!text.is_empty()).then_some(text)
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

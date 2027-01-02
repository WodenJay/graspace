use super::{Claude, Projects};
use crate::{
    Adapter, Conversation, Event, Transcripts,
    history::{Said, conversation_name, local, next_line},
};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    time::SystemTime,
};
use uuid::Uuid;

impl Projects {
    pub(super) fn directories(&self) -> impl Iterator<Item = PathBuf> + '_ {
        self.0
            .iter()
            .filter_map(|root| fs::read_dir(root).ok())
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
            .map(|entry| entry.path())
    }
}

/// Stops at the first prompt. None if a record before it cannot be read.
pub(super) fn has_prompt(transcript: &Path) -> Option<bool> {
    for line in BufReader::new(fs::File::open(transcript).ok()?).lines() {
        let row = serde_json::from_str(&line.ok()?).ok()?;
        match said(&row) {
            Some(Said::Prompt(_)) => return Some(true),
            Some(Said::Unknown) => return None,
            Some(Said::Injected) | None => {}
        }
        // As in a listing, an answer is worth keeping whoever asked for it.
        if Response::deserialize(&row).is_ok_and(|r| r.event(0).tokens > 0) {
            return Some(true);
        }
    }
    Some(false)
}

/// None if the record was not sent as the user.
fn said(row: &Value) -> Option<Said<&str>> {
    match row["type"].as_str() {
        Some("user") => {}
        Some(_) => return None,
        None => return Some(Said::Unknown),
    }
    if row["isMeta"] == true
        || row["isCompactSummary"] == true
        || aside(row)
        || matches!(
            row["origin"]["kind"].as_str(),
            Some("agent" | "task" | "teammate")
        )
    {
        return Some(Said::Injected);
    }
    Some(match &row["message"]["content"] {
        Value::String(text) if typed(text) => Said::Prompt(text),
        Value::String(_) => Said::Injected,
        Value::Array(parts) if parts.iter().any(|p| p["type"] == "tool_result") => Said::Injected,
        Value::Array(parts) => {
            let mut texts = parts.iter().filter_map(|part| part["text"].as_str());
            match texts.find(|text| typed(text)) {
                Some(text) => Said::Prompt(text),
                None if parts.iter().any(|part| part["type"] != "text") => Said::Prompt(""),
                None => Said::Injected,
            }
        }
        _ => Said::Unknown,
    })
}

/// Whether a subagent wrote the record into its parent's transcript.
fn aside(row: &Value) -> bool {
    row["isSidechain"] == true || !row["agentId"].is_null()
}

fn typed(text: &str) -> bool {
    let text = text.trim_start();
    // Claude Code writes the name first for commands it runs itself. Skills and
    // custom commands prompt the model, and start with <command-message>.
    !text.is_empty()
        && ![
            "<command-name>",
            "<local-command-",
            "<bash-",
            "<task-notification",
            "<teammate-message",
            "<system-reminder>",
            "[Request interrupted by user",
        ]
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

impl crate::preview::Source for Projects {
    fn open(&self, _: &Path, id: &str) -> Option<BufReader<fs::File>> {
        let file = format!("{}.jsonl", Uuid::parse_str(id).ok()?);
        self.directories().find_map(|dir| {
            let path = dir.join(&file);
            if !path.symlink_metadata().ok()?.is_file() {
                return None;
            }
            Some(BufReader::new(fs::File::open(path).ok()?))
        })
    }

    fn record(line: &[u8], id: &str, preview: &mut crate::preview::Preview) -> Option<u64> {
        let row = serde_json::from_slice::<Value>(line).ok()?;
        if row["sessionId"] != id || aside(&row) {
            return None;
        }
        let content = &row["message"]["content"];
        match row["type"].as_str()? {
            "assistant" => {
                preview.location.directory(&row["cwd"]);
                preview.assistant(content);
            }
            "user" => {
                for part in content.as_array().into_iter().flatten() {
                    if part["type"] == "tool_result"
                        && let Some(key) = part["tool_use_id"].as_str()
                    {
                        preview.result(key);
                    }
                }
                let Some(Said::Prompt(text)) = said(&row) else {
                    return None;
                };
                preview.prompt(text);
                let timestamp = row["timestamp"]
                    .as_str()
                    .and_then(|t| t.parse::<Timestamp>().ok())
                    .map_or(0, |t| t.as_millisecond().max(0) as u64);
                return Some(timestamp);
            }
            _ => {}
        }
        None
    }
}

impl Transcripts for Projects {
    fn rules(&self) -> u8 {
        2
    }

    fn visit(&self, add: &mut dyn FnMut(PathBuf, SystemTime, u64, bool)) {
        for project in self.directories() {
            let Ok(files) = fs::read_dir(project) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_none_or(|s| Uuid::try_parse(s).is_err())
                {
                    continue;
                }
                if file.file_type().is_ok_and(|t| t.is_dir()) {
                    for child in entries(path.join("subagents")) {
                        if child.file_name() != "workflows" {
                            transcript(child, true, add);
                            continue;
                        }
                        for file in entries(child.path()).flat_map(|run| entries(run.path())) {
                            // A run also keeps a journal of its agents' results.
                            if file.file_name().to_string_lossy().starts_with("agent-") {
                                transcript(file, true, add);
                            }
                        }
                    }
                } else {
                    transcript(file, false, add);
                }
            }
        }
    }

    fn read(&self, path: &Path, nested: bool) -> io::Result<Option<Conversation>> {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            return Ok(None);
        };
        let id = if nested {
            // Workflow agents are saved deeper than other subagents.
            let Some(parent) = path
                .ancestors()
                .find(|dir| dir.ends_with("subagents"))
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
            else {
                return Ok(None);
            };
            parent
        } else {
            stem
        };
        let mut events = Vec::new();
        let mut injected = Vec::new();
        let mut reader = BufReader::new(fs::File::open(path)?);
        let mut line = Vec::new();
        let mut directory = None;
        let mut started = None;
        let mut last_used = None;
        let mut prompt = None;
        let mut custom = None;
        let mut generated = None;
        // Like has_prompt, only a readable file can prove there is none.
        let mut unused = !nested;
        while next_line(&mut reader, &mut line)? != 0 {
            let Ok(row) = serde_json::from_slice::<Entry>(&line) else {
                unused = false;
                continue;
            };
            let user = (row.r#type == "user" && !nested)
                .then(|| serde_json::from_slice::<Value>(&line).ok())
                .flatten();
            let said = user.as_ref().and_then(said);
            unused &= matches!(said, None | Some(Said::Injected));
            if row.session_id != Some(id) {
                continue;
            }
            if !nested && row.is_sidechain == Some(true) {
                return Ok(None);
            }
            // The CLI can change directory during a run. Resume where it began.
            if directory.is_none() {
                directory = row.cwd;
            }
            let timestamp = row
                .timestamp
                .and_then(|s| s.parse::<Timestamp>().ok())
                .map(|t| t.as_millisecond());
            if let Some(time) = timestamp {
                started.get_or_insert(time);
                last_used = last_used.max(Some(time));
                if row.r#type == "assistant"
                    && let Ok(response) = serde_json::from_slice::<Response>(&line)
                    && !response.message.id.is_empty()
                {
                    events.push(response.event(time));
                }
            }
            match row.r#type {
                "custom-title" => custom = row.custom_title.as_deref().and_then(conversation_name),
                "ai-title" => generated = row.ai_title.as_deref().and_then(conversation_name),
                _ => {}
            }
            if let Some(Said::Prompt(text)) = said
                && prompt.is_none()
            {
                prompt = conversation_name(text);
            }
            let Some(timestamp) = timestamp else { continue };
            let id = row.uuid.unwrap_or_default();
            match said {
                Some(Said::Prompt(_)) => events.push(Event {
                    id,
                    timestamp,
                    turn: true,
                    model: None,
                    provider: None,
                    tokens: 0,
                    cost: None,
                }),
                Some(Said::Injected) => injected.push((id, timestamp)),
                _ => {}
            }
        }
        // A fork can hold only copied responses, which still count as spending.
        if unused && events.iter().all(|event| event.tokens == 0) {
            return Ok(None);
        }
        let (Some(directory), Some(started), Some(last_used)) =
            (directory.filter(|p| local(p)), started, last_used)
        else {
            return Ok(None);
        };
        Ok(Some(Conversation {
            kind: Claude.kind(),
            id: if nested {
                format!("{id}/{stem}")
            } else {
                id.to_owned()
            },
            directory,
            started,
            last_used,
            subagent: nested,
            title: custom
                .or(generated)
                .or(prompt)
                .unwrap_or_else(|| "Untitled".into()),
            events,
            injected,
            itemized: Vec::new(),
        }))
    }

    fn resumable(&self, _: &Path, record: &Conversation) -> bool {
        !record.subagent
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry<'a> {
    r#type: &'a str,
    uuid: Option<String>,
    session_id: Option<&'a str>,
    timestamp: Option<&'a str>,
    cwd: Option<PathBuf>,
    is_sidechain: Option<bool>,
    custom_title: Option<String>,
    ai_title: Option<String>,
}

/// Empty for a link, which could lead outside the conversation.
fn entries(dir: PathBuf) -> impl Iterator<Item = fs::DirEntry> {
    dir.symlink_metadata()
        .is_ok_and(|m| m.is_dir())
        .then(|| fs::read_dir(dir).ok())
        .flatten()
        .into_iter()
        .flatten()
        .flatten()
}

fn transcript(
    file: fs::DirEntry,
    nested: bool,
    add: &mut dyn FnMut(PathBuf, SystemTime, u64, bool),
) {
    let path = file.path();
    if path.extension().is_some_and(|ext| ext == "jsonl")
        && let Ok(meta) = file.metadata()
        && meta.is_file()
        && let Ok(modified) = meta.modified()
    {
        add(path, modified, meta.len(), nested);
    }
}

#[derive(Deserialize)]
struct Response {
    message: Message,
    #[serde(rename = "costUSD")]
    cost: Option<f64>,
}

#[derive(Deserialize)]
struct Message {
    id: String,
    model: Option<String>,
    usage: Usage,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    input_tokens: u64,
    output_tokens: u64,
    cache_read_input_tokens: u64,
    cache_creation_input_tokens: u64,
    cache_creation: Option<Creation>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Creation {
    ephemeral_5m_input_tokens: u64,
    ephemeral_1h_input_tokens: u64,
}

impl Response {
    fn event(self, timestamp: i64) -> Event {
        let Message {
            id,
            model,
            usage: u,
        } = self.message;
        let split = u.cache_creation.unwrap_or_default();
        let long_write = split.ephemeral_1h_input_tokens;
        let tokens = crate::pricing::Tokens {
            input: u.input_tokens,
            output: u.output_tokens,
            read: u.cache_read_input_tokens,
            write: u
                .cache_creation_input_tokens
                .saturating_sub(long_write)
                .max(split.ephemeral_5m_input_tokens),
            long_write,
        };
        Event {
            id,
            timestamp,
            turn: false,
            cost: self.cost.or_else(|| tokens.cost(model.as_deref())),
            model,
            provider: None,
            tokens: tokens.total(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "8a50eeed-fadb-485a-9511-c62127e9f7ac";

    fn user(content: impl Into<Value>) -> Value {
        json!({"type":"user","sessionId":ID,"cwd":std::env::temp_dir(),
            "timestamp":"2026-12-29T08:00:00Z","message":{"content":content.into()}})
    }

    /// The listed conversation, which live lookup must also call used.
    fn list(rows: &[Value], tail: &str) -> Option<Conversation> {
        let home = tempfile::tempdir().unwrap();
        let project = home.path().join("projects/opaque");
        fs::create_dir_all(&project).unwrap();
        let mut text: String = rows.iter().map(|row| format!("{row}\n")).collect();
        text.push_str(tail);
        fs::write(project.join(format!("{ID}.jsonl")), &text).unwrap();
        let listed = crate::history::listed(home.path(), Claude.kind()).pop();
        let used = Claude
            .history(Some(home.path().to_owned()))
            .has_user_message(home.path(), Some(ID));
        assert_eq!(listed.is_some(), used != Some(false), "{used:?}: {text}");
        if let Some(task) = crate::history::live(home.path(), Claude.kind(), ID) {
            assert_eq!(listed.as_ref().unwrap().title, task);
        }
        listed
    }

    #[test]
    fn local_commands_alone_are_not_a_conversation() {
        let mut caveat = user("<local-command-caveat>Ignore</local-command-caveat>");
        caveat["isMeta"] = json!(true);
        let model = user("<command-name>/model</command-name>");
        let output = user("<local-command-stdout>Set model</local-command-stdout>");
        let local = [caveat, model, output];
        assert!(list(&local, "").is_none());
        // An unreadable line could hold a prompt.
        assert!(list(&local, "{").is_some());

        let prompted = |prompt: Value| {
            let mut rows = local.to_vec();
            rows.push(user(prompt));
            list(&rows, "").unwrap()
        };
        let record = prompted("Trace the retry".into());
        assert_eq!(record.title, "Trace the retry");
        assert_eq!(record.events.iter().filter(|e| e.turn).count(), 1);
        // Claude Code puts the message first for commands that prompt the model.
        let skill = "<command-message>plan</command-message>\n<command-name>/plan</command-name>";
        assert_eq!(prompted(skill.into()).events.len(), 1);
        let image = prompted(json!([{"type":"image"}]));
        assert_eq!(image.events.iter().filter(|e| e.turn).count(), 1);
    }

    #[test]
    fn text_claude_code_sends_itself_is_not_a_prompt() {
        let mut summary = user("This session is being continued");
        summary["isCompactSummary"] = json!(true);
        let mut background = user("Background task");
        background["origin"] = json!({"kind":"task"});
        let injected = [
            summary,
            background,
            user("<task-notification>done</task-notification>"),
            user("<teammate-message teammate_id=\"a\">done</teammate-message>"),
            user("[Request interrupted by user]"),
            user("<bash-input>echo hello</bash-input>"),
            user("<bash-stdout>hello</bash-stdout><bash-stderr></bash-stderr>"),
            user(json!([{"type":"tool_result","tool_use_id":"1"},{"type":"text","text":"Output"}])),
        ];
        for row in injected {
            assert!(list(std::slice::from_ref(&row), "").is_none(), "{row}");
            // Its work must survive even if the user's own prompt is gone.
            let answer = json!({"type":"assistant","sessionId":ID,"cwd":std::env::temp_dir(),
                "timestamp":"2026-12-29T08:01:00Z",
                "message":{"id":"m","usage":{"input_tokens":1}}});
            let record = list(&[row.clone(), answer], "").unwrap();
            assert!(record.events.iter().all(|e| !e.turn), "{row}");

            let request = user(json!([
                {"type":"text","text":"<system-reminder>Be brief</system-reminder>"},
                {"type":"text","text":"Trace the retry"}]));
            let record = list(&[row.clone(), request], "").unwrap();
            assert_eq!(record.title, "Trace the retry", "{row}");
            assert_eq!(record.events.iter().filter(|e| e.turn).count(), 1, "{row}");
        }
    }
}

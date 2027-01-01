use super::{Claude, Projects};
use crate::{
    Adapter, Conversation, Event, Scan,
    history::{conversation_name, local, next_line},
};
use jiff::Timestamp;
use serde::Deserialize;
use std::{
    fs,
    io::{self, BufReader},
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

impl Scan for Projects {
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
                    let nested = path.join("subagents");
                    if nested.symlink_metadata().is_ok_and(|m| m.is_dir())
                        && let Ok(children) = fs::read_dir(nested)
                    {
                        for child in children.flatten() {
                            transcript(child, true, add);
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
            let Some(parent) = path
                .parent()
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
        let mut reader = BufReader::new(fs::File::open(path)?);
        let mut line = Vec::new();
        let mut directory = None;
        let mut started = None;
        let mut last_used = None;
        let mut prompt = None;
        let mut custom = None;
        let mut generated = None;
        while next_line(&mut reader, &mut line)? != 0 {
            let Ok(row) = serde_json::from_slice::<Entry>(&line) else {
                continue;
            };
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
            if row.r#type == "user"
                && !nested
                && row.is_meta != Some(true)
                && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&line)
            {
                let content = &value["message"]["content"];
                if let Some(text) = crate::history::prompt_text(content) {
                    if prompt.is_none() {
                        prompt = conversation_name(text);
                    }
                    if let Some(timestamp) = timestamp {
                        events.push(Event {
                            id: row.uuid.unwrap_or_default(),
                            timestamp,
                            turn: true,
                            model: None,
                            provider: None,
                            tokens: 0,
                            cost: None,
                        });
                    }
                }
            }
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
    is_meta: Option<bool>,
    custom_title: Option<String>,
    ai_title: Option<String>,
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

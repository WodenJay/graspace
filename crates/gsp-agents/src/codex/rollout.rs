use crate::{Identity, conversation_name, history::Said, next_line};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::Path,
};

/// A thread's file, read up to the end of its header.
pub(super) struct Rollout {
    pub path: std::path::PathBuf,
    pub identity: Identity,
    pub meta: Value,
    pub reader: BufReader<Box<dyn Read>>,
}

impl Rollout {
    /// None if it does not hold the thread its name promises.
    pub fn open(path: &Path) -> io::Result<Option<Self>> {
        let file = File::open(path)?;
        let file: Box<dyn Read> = if path.extension().is_some_and(|ext| ext == "zst") {
            Box::new(zstd::Decoder::new(file)?)
        } else {
            Box::new(file)
        };
        let mut reader = BufReader::new(file);
        let mut line = Vec::new();
        next_line(&mut reader, &mut line)?;
        let Ok(meta) = serde_json::from_slice::<Value>(&line) else {
            return Ok(None);
        };
        let identity = header(&meta).filter(|found| thread_id(path).as_ref() == Some(&found.id));
        Ok(identity.map(|identity| Self {
            path: path.to_owned(),
            identity,
            meta,
            reader,
        }))
    }
}

pub(super) fn lookup(home: &Path, id: &str) -> Option<Identity> {
    let Rollout {
        mut identity,
        meta,
        reader,
        ..
    } = locate(home, id)?;
    identity.title = names(home)
        .filter(|(thread, _)| thread == id)
        .last()
        .map(|(_, name)| name)
        .or_else(|| {
            // Only need a short preview, not an entire transcript.
            reader
                .take(1024 * 1024)
                .lines()
                .map_while(Result::ok)
                .find_map(|line| title(&meta["payload"], &serde_json::from_str(&line).ok()?))
        });
    Some(identity)
}

pub(super) fn has_user_message(home: &Path, id: &str) -> Option<bool> {
    let mut injected = false;
    for line in locate(home, id)?.reader.lines() {
        let row: Value = serde_json::from_str(&line.ok()?).ok()?;
        row["type"].as_str()?;
        match said(&row) {
            Some(Said::Prompt(_)) => return Some(true),
            Some(_) => injected = true,
            None => {}
        }
    }
    // Codex answers its own prompts too, so there can be work to keep.
    (!injected).then_some(false)
}

pub(super) fn locate(home: &Path, id: &str) -> Option<Rollout> {
    search(&home.join("sessions"), 3, id).or_else(|| search(&home.join("archived_sessions"), 0, id))
}

// The first recorder wrote flat files with no cwd. Only use a directory
// supplied by an already identified session, never guess one for history.
pub(super) fn bare(home: &Path, id: &str) -> Option<std::path::PathBuf> {
    fs::read_dir(home.join("sessions"))
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            if path.extension()? != "jsonl"
                || thread_id(&path)? != id
                || !entry.file_type().ok()?.is_file()
            {
                return None;
            }
            let mut reader = BufReader::new(File::open(&path).ok()?);
            let mut line = Vec::new();
            next_line(&mut reader, &mut line).ok()?;
            let header: Value = serde_json::from_slice(&line).ok()?;
            (header["id"] == id && header["timestamp"].is_string() && header["type"].is_null())
                .then_some(path)
        })
}

fn search(dir: &Path, depth: usize, id: &str) -> Option<Rollout> {
    fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let ty = entry.file_type().ok()?;
        let path = entry.path();
        if depth > 0 {
            return ty.is_dir().then(|| search(&path, depth - 1, id))?;
        }
        if !ty.is_file() || thread_id(&path)? != id || superseded(&path) {
            return None;
        }
        Rollout::open(&path).ok()?
    })
}

pub(super) fn thread_id(path: &Path) -> Option<String> {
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

/// Whether this is the compressed copy of a rollout that is still there.
pub(super) fn superseded(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "zst") && path.with_extension("").is_file()
}

/// Each rename, oldest first. Codex records them outside the rollout.
pub(super) fn names(home: &Path) -> impl Iterator<Item = (String, String)> {
    let mut reader = File::open(home.join("session_index.jsonl"))
        .ok()
        .map(BufReader::new);
    let mut line = Vec::new();
    std::iter::from_fn(move || {
        let reader = reader.as_mut()?;
        while let Ok(1..) = next_line(reader, &mut line) {
            if let Ok(row) = serde_json::from_slice::<Value>(&line)
                && let Some(id) = row["id"].as_str()
                && let Some(name) = row["thread_name"].as_str().and_then(conversation_name)
            {
                return Some((id.to_owned(), name));
            }
        }
        None
    })
}

fn header(meta: &Value) -> Option<Identity> {
    if meta["type"] != "session_meta" {
        return None;
    }
    let cwd = Path::new(meta["payload"]["cwd"].as_str()?);
    if !crate::local(cwd) {
        return None;
    }
    let id = uuid::Uuid::try_parse(meta["payload"]["id"].as_str()?)
        .ok()?
        .to_string();
    Some(Identity {
        id,
        directory: dunce::simplified(cwd).to_owned(),
        restricted: false,
        title: None,
    })
}

/// Whether a fork or subagent copied this record from its parent.
pub(super) fn inherited(payload: &Value, row: &Value) -> bool {
    let own = payload["forked_from_ordinal_exclusive"]
        .as_u64()
        .or_else(|| payload["subagent_history_start_ordinal"].as_u64())
        .unwrap_or_default();
    row["ordinal"].as_u64().is_some_and(|n| n < own)
}

/// What an unnamed thread is called if this is its first prompt.
pub(super) fn title(payload: &Value, row: &Value) -> Option<String> {
    match said(row)? {
        Said::Prompt(text) if !inherited(payload, row) => conversation_name(&text),
        _ => None,
    }
}

/// None if the record was not sent as the user.
pub(super) fn said(row: &Value) -> Option<Said<String>> {
    if row["type"] != "event_msg" {
        return None;
    }
    let payload = &row["payload"];
    match payload["type"].as_str()? {
        "user_message" => {
            let text = payload["message"].as_str().unwrap_or_default();
            Some(typed(text).map_or(Said::Injected, |text| Said::Prompt(text.into())))
        }
        "item_completed" if payload["item"]["type"] == "UserMessage" => {
            Some(said_in(&payload["item"], "text"))
        }
        _ => None,
    }
}

/// Reads an item sent as the user, whose text is in parts of this type.
pub(super) fn said_in(item: &Value, kind: &str) -> Said<String> {
    let mut texts = Vec::new();
    let mut injected = false;
    for part in item["content"].as_array().into_iter().flatten() {
        if part["type"] == kind
            && let Some(text) = part["text"].as_str()
        {
            match typed(text) {
                Some(text) => texts.push(text),
                None => injected = true,
            }
        }
    }
    if injected && texts.is_empty() {
        return Said::Injected;
    }
    Said::Prompt(texts.join("\n"))
}

/// The user's part of the text. None if Codex wrote all of it.
fn typed(text: &str) -> Option<&str> {
    let text = text.trim();
    if text.starts_with("# Context from my IDE setup:") {
        return Some(text.split_once("## My request for Codex:")?.1.trim());
    }
    (![
        "# AGENTS.md instructions",
        "<INSTRUCTIONS>",
        "<environment_context>",
        "<subagent_notification>",
        "<turn_aborted>",
        "<user_shell_command>",
        "<agent_message_board_notification>",
        "<recommended_plugins>",
        "<additional_context>",
        "<codex_internal_context",
        "<goal_context>",
        "<hook_prompt",
        "<hook_context>",
        "<hook_additional_context>",
        "Warning: apply_patch was requested via ",
        "Warning: The maximum number of unified exec processes",
        "Warning: Your account was flagged for potentially high-risk cyber activity",
        "<permissions instructions>",
        "<collaboration_mode>",
        "<user_instructions>",
        "<skill>",
        "<app-context>",
        "<realtime_conversation>",
    ]
    .iter()
    .any(|prefix| text.starts_with(prefix)))
    .then_some(text)
}

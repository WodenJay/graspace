use crate::{Identity, conversation_name, history::Said, next_line};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

/// A thread's file, read up to the end of its header.
pub(super) struct Rollout {
    pub path: PathBuf,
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
    let files: Vec<_> = files(home, id).into_values().collect();
    let (older, mut newest) = (0..files.len())
        .rev()
        .find_map(|n| Some((&files[..n], Rollout::open(&files[n]).ok()??)))?;
    newest.identity.title = names(home)
        .filter(|(thread, _)| thread == id)
        .last()
        .map(|(_, name)| name)
        .or_else(|| first_prompt(older, &mut newest, u64::MAX));
    Some(newest.identity)
}

/// The first prompt before this ordinal, including what the file continues.
fn first_prompt(older: &[PathBuf], file: &mut Rollout, end: u64) -> Option<String> {
    let payload = &file.meta["payload"];
    let base = Base::of(payload);
    let kept = base.and_then(|base| {
        let n = older
            .iter()
            .position(|path| rollout_id(path).as_deref() == Some(base.rollout))?;
        let mut file = Rollout::open(&older[n]).ok()??;
        first_prompt(&older[..n], &mut file, base.end)
    });
    kept.or_else(|| {
        // Only need a short preview, not an entire transcript.
        let reader = file.reader.by_ref();
        reader
            .take(1024 * 1024)
            .lines()
            .map_while(Result::ok)
            .filter_map(|line| serde_json::from_str(&line).ok())
            .take_while(|row| ordinal(row) < end)
            .find_map(|row| title(payload, &row))
    })
}

/// None unless every file of the thread can be read.
pub(super) fn has_user_message(home: &Path, id: &str) -> Option<bool> {
    let files = files(home, id);
    if files.is_empty() {
        return None;
    }
    let mut injected = false;
    for path in files.values() {
        for line in Rollout::open(path).ok()??.reader.lines() {
            let row: Value = serde_json::from_str(&line.ok()?).ok()?;
            row["type"].as_str()?;
            match said(&row) {
                Some(Said::Prompt(_)) => return Some(true),
                Some(_) => injected = true,
                None => {}
            }
        }
    }
    // Codex answers its own prompts too, so there can be work to keep.
    (!injected).then_some(false)
}

/// The file the thread continues in.
pub(super) fn locate(home: &Path, id: &str) -> Option<Rollout> {
    files(home, id)
        .values()
        .rev()
        .find_map(|path| Rollout::open(path).ok()?)
}

/// A thread's files by revision, oldest first. Editing an earlier prompt
/// continues the thread in a new file, and leaves the old one as it is.
fn files(home: &Path, id: &str) -> BTreeMap<String, PathBuf> {
    revisions(home, id, None)
}

pub(super) fn revisions(home: &Path, id: &str, day: Option<&Path>) -> BTreeMap<String, PathBuf> {
    let mut found = BTreeMap::new();
    let mut add = |_, revision, entry: fs::DirEntry| {
        found.insert(revision, entry.path());
    };
    if let Some(dir) = day {
        collect(dir, 0, Some(id), &mut add);
    } else {
        walk(home, Some(id), &mut add);
    }
    found
}

/// Passes each file's thread, revision and entry, or only those of one thread.
/// An active file comes after its archived copy.
pub(super) fn walk(
    home: &Path,
    only: Option<&str>,
    add: &mut dyn FnMut(String, String, fs::DirEntry),
) {
    collect(&home.join("archived_sessions"), 0, only, add);
    collect(&home.join("sessions"), 3, only, add);
}

fn collect(
    dir: &Path,
    depth: usize,
    only: Option<&str>,
    add: &mut dyn FnMut(String, String, fs::DirEntry),
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ty) = entry.file_type() else { continue };
        let path = entry.path();
        if depth > 0 {
            if ty.is_dir() {
                collect(&path, depth - 1, only, add);
            }
        } else if ty.is_file()
            && let Some(id) = thread_id(&path)
            && only.is_none_or(|only| only == id)
            && let Some(revision) = revision(&path)
            && !superseded(&path)
        {
            add(id, revision, entry);
        }
    }
}

// The first recorder wrote flat files with no cwd. Only use a directory
// supplied by an already identified session, never guess one for history.
pub(super) fn bare(home: &Path, id: &str) -> Option<PathBuf> {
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

pub(super) fn thread_id(path: &Path) -> Option<String> {
    last_id(stem(path)?.split('_').next()?)
}

/// A thread's first file has the id of the thread.
pub(super) fn rollout_id(path: &Path) -> Option<String> {
    last_id(stem(path)?)
}

/// Sorts a thread's files by age: empty for the first, then increasing ids.
/// The local time in the name can go back.
pub(super) fn revision(path: &Path) -> Option<String> {
    let rollout = rollout_id(path)?;
    Some(if thread_id(path)? == rollout {
        String::new()
    } else {
        rollout
    })
}

fn stem(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?.strip_prefix("rollout-")?;
    name.strip_suffix(".zst")
        .unwrap_or(name)
        .strip_suffix(".jsonl")
}

fn last_id(stem: &str) -> Option<String> {
    let id = stem.get(stem.len().checked_sub(36)?..)?;
    Some(uuid::Uuid::try_parse(id).ok()?.to_string())
}

/// The start of another file, which this one continues without repeating it.
#[derive(Clone, Copy)]
pub(super) struct Base<'a> {
    /// Codex calls this a thread id, though a thread can have several files.
    pub rollout: &'a str,
    pub end: u64,
}

impl<'a> Base<'a> {
    pub fn of(payload: &'a Value) -> Option<Self> {
        let base = &payload["history_base"];
        Some(Self {
            rollout: base["thread_id"].as_str()?,
            end: base["end_ordinal_exclusive"].as_u64()?,
        })
    }
}

pub(super) fn ordinal(row: &Value) -> u64 {
    row["ordinal"].as_u64().unwrap_or_default()
}

/// Whether this is the compressed copy of a rollout that is still there.
pub(super) fn superseded(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "zst") && path.with_extension("").is_file()
}

pub(super) fn index(home: &Path) -> PathBuf {
    home.join("session_index.jsonl")
}

/// Each rename, oldest first. Codex records them outside the rollout.
pub(super) fn names(home: &Path) -> impl Iterator<Item = (String, String)> {
    let mut reader = File::open(index(home)).ok().map(BufReader::new);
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

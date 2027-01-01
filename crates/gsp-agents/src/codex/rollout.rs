use crate::Identity;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

pub(super) fn lookup(home: &Path, id: &str) -> Option<Identity> {
    locate(home, id).map(|(identity, _)| identity)
}

pub(super) fn has_user_message(home: &Path, id: &str) -> Option<bool> {
    let (_, path) = locate(home, id)?;
    for line in BufReader::new(open(&path).ok()?).lines() {
        let row: Value = serde_json::from_str(&line.ok()?).ok()?;
        let payload = &row["payload"];
        if row["type"].as_str()? == "event_msg"
            && (payload["type"] == "user_message"
                || payload["type"] == "item_completed" && payload["item"]["type"] == "UserMessage")
        {
            return Some(true);
        }
    }
    Some(false)
}

fn locate(home: &Path, id: &str) -> Option<(Identity, PathBuf)> {
    uuid::Uuid::try_parse(id).ok()?;
    search(&home.join("sessions"), 3, id).or_else(|| search(&home.join("archived_sessions"), 0, id))
}

fn search(dir: &Path, depth: usize, id: &str) -> Option<(Identity, PathBuf)> {
    fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let ty = entry.file_type().ok()?;
        if depth > 0 {
            return ty.is_dir().then(|| search(&entry.path(), depth - 1, id))?;
        }
        let name = entry.file_name();
        let name = name.to_str()?;
        if !ty.is_file() || !name.starts_with("rollout-") || !name.contains(id) {
            return None;
        }
        if !name.ends_with(".jsonl.zst") && !name.ends_with(".jsonl") {
            return None;
        }
        Some((read(open(&entry.path()).ok()?, id)?, entry.path()))
    })
}

pub(super) fn open(path: &Path) -> io::Result<Box<dyn Read>> {
    let file = File::open(path)?;
    if path.extension().is_some_and(|ext| ext == "zst") {
        Ok(Box::new(zstd::Decoder::new(file)?))
    } else {
        Ok(Box::new(file))
    }
}

fn read(file: impl Read, id: &str) -> Option<Identity> {
    // Only need the header and a short preview, not an entire transcript.
    let mut lines = BufReader::new(file.take(1024 * 1024)).lines();
    let meta: Value = serde_json::from_str(&lines.next()?.ok()?).ok()?;
    let mut identity = header(&meta)?;
    if identity.id != id {
        return None;
    }
    identity.title = lines
        .map_while(Result::ok)
        .find_map(|line| prompt(&serde_json::from_str(&line).ok()?));
    Some(identity)
}

pub(super) fn header(meta: &Value) -> Option<Identity> {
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

pub(super) fn prompt(record: &Value) -> Option<String> {
    if record["type"] != "event_msg" {
        return None;
    }
    let payload = &record["payload"];
    let text = match payload["type"].as_str()? {
        "user_message" => payload["message"].as_str()?,
        "item_completed" if payload["item"]["type"] == "UserMessage" => {
            crate::prompt_text(&payload["item"]["content"])?
        }
        _ => return None,
    };
    crate::conversation_name(text)
}

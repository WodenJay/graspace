use crate::Identity;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::Path,
};

pub(super) fn lookup(home: &Path, id: &str) -> Option<Identity> {
    uuid::Uuid::try_parse(id).ok()?;
    search(&home.join("sessions"), 3, id).or_else(|| search(&home.join("archived_sessions"), 0, id))
}

fn search(dir: &Path, depth: usize, id: &str) -> Option<Identity> {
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
        let file = File::open(entry.path()).ok()?;
        if name.ends_with(".jsonl.zst") {
            read(zstd::Decoder::new(file).ok()?, id)
        } else if name.ends_with(".jsonl") {
            read(file, id)
        } else {
            None
        }
    })
}

fn read(file: impl Read, id: &str) -> Option<Identity> {
    // Only need the header and a short preview, not an entire transcript.
    let mut lines = BufReader::new(file.take(1024 * 1024)).lines();
    let meta: Value = serde_json::from_str(&lines.next()?.ok()?).ok()?;
    if meta["type"] != "session_meta" || meta["payload"]["id"] != id {
        return None;
    }
    let cwd = Path::new(meta["payload"]["cwd"].as_str()?);
    if !crate::local(cwd) {
        return None;
    }
    let title = lines.map_while(Result::ok).find_map(|line| {
        let record: Value = serde_json::from_str(&line).ok()?;
        let payload = &record["payload"];
        if record["type"] != "event_msg" {
            return None;
        }
        let text = match payload["type"].as_str()? {
            "user_message" => payload["message"].as_str()?,
            "item_completed" if payload["item"]["type"] == "UserMessage" => {
                crate::prompt_text(&payload["item"]["content"])?
            }
            _ => return None,
        };
        crate::conversation_name(text)
    });
    Some(Identity {
        id: id.to_owned(),
        directory: dunce::simplified(cwd).to_owned(),
        restricted: false,
        title,
    })
}

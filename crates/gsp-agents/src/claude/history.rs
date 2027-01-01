use super::{Claude, Projects};
use crate::{
    Adapter, Conversation, Scan,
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
        // Only top-level transcripts are interactive. Never descend into id/subagents.
        for project in self.directories() {
            let Ok(files) = fs::read_dir(project) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path.extension().is_some_and(|ext| ext == "jsonl")
                    && path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| Uuid::try_parse(s).is_ok())
                    && let Ok(meta) = file.metadata()
                    && meta.is_file()
                    && let Ok(modified) = meta.modified()
                {
                    add(path, modified, meta.len(), false);
                }
            }
        }
    }

    fn read(&self, path: &Path, _: bool) -> io::Result<Option<Conversation>> {
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            return Ok(None);
        };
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
            if row.is_sidechain == Some(true) {
                return Ok(None);
            }
            // The CLI can change directory during a run. Resume where it began.
            if directory.is_none() {
                directory = row.cwd;
            }
            if let Ok(time) = row.timestamp.unwrap_or_default().parse::<Timestamp>() {
                let time = time.as_millisecond();
                started.get_or_insert(time);
                last_used = last_used.max(Some(time));
            }
            match row.r#type {
                "custom-title" => custom = row.custom_title.as_deref().and_then(conversation_name),
                "ai-title" => generated = row.ai_title.as_deref().and_then(conversation_name),
                _ => {}
            }
            if row.r#type == "user"
                && prompt.is_none()
                && row.is_meta != Some(true)
                && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&line)
            {
                let content = &value["message"]["content"];
                prompt = crate::history::prompt_text(content).and_then(conversation_name);
            }
        }
        let (Some(directory), Some(started), Some(last_used)) =
            (directory.filter(|p| local(p)), started, last_used)
        else {
            return Ok(None);
        };
        Ok(Some(Conversation {
            kind: Claude.kind(),
            id: id.to_owned(),
            directory,
            started,
            last_used,
            subagent: false,
            title: custom
                .or(generated)
                .or(prompt)
                .unwrap_or_else(|| "Untitled".into()),
            events: Vec::new(),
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
    session_id: Option<&'a str>,
    timestamp: Option<&'a str>,
    cwd: Option<PathBuf>,
    is_sidechain: Option<bool>,
    is_meta: Option<bool>,
    custom_title: Option<String>,
    ai_title: Option<String>,
}

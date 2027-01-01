mod location;
use crate::history::next_line;
use gsp_core::Status;
use markdown::mdast::Node;
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn conversation(row: &gsp_core::Session) -> Option<&str> {
    row.agent
        .as_ref()
        .filter(|a| a.duplicate.is_none())?
        .conversation
        .as_deref()
}

pub(crate) fn patch_paths(patch: &str) -> impl Iterator<Item = &str> {
    patch.lines().filter_map(|line| {
        [
            "*** Add File: ",
            "*** Update File: ",
            "*** Delete File: ",
            "*** Move to: ",
        ]
        .iter()
        .find_map(|prefix| line.strip_prefix(prefix))
    })
}

pub(crate) const TAIL: i64 = 8 * 1024 * 1024;

pub(crate) trait Source {
    fn open(&self, workspace: &Path, id: &str) -> Option<BufReader<fs::File>>;
    // A prompt's timestamp matters only on first attach.
    fn record(line: &[u8], id: &str, preview: &mut Preview) -> Option<u64>;
}

// The first user message is persisted *before* the first identity report.
// Later messages append to that same file, even while no GUI is attached.
pub(crate) struct Messages<S> {
    source: S,
    since: SystemTime,
    preview: Preview,
    current: Option<(String, BufReader<fs::File>)>,
}

impl<S> Messages<S> {
    pub fn new(source: S) -> Self {
        Self {
            since: SystemTime::now(),
            source,
            preview: Default::default(),
            current: None,
        }
    }
}

impl<S: Source> crate::Messages for Messages<S> {
    fn locations(&self) -> &[std::path::PathBuf] {
        &self.preview.location.paths
    }

    fn activity(&self, status: gsp_core::Status, message: Option<&str>) -> gsp_core::Activity {
        self.preview.activity(status, message)
    }

    fn sent(&mut self, row: &gsp_core::Session) -> bool {
        let Some(id) = conversation(row) else {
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
            let Some(mut reader) = self.source.open(&row.workspace, id) else {
                return false;
            };
            // Bound the initial read when resuming, then follow only appended records.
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
            self.preview.location.cwd = row.workspace.clone();
            self.current = Some((id.to_owned(), reader));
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

            if let Some(timestamp) = S::record(&line, id, &mut self.preview) {
                sent |= !initial || timestamp as u128 >= since;
            }
        }
        sent
    }
}

#[derive(Default)]
pub(crate) struct Preview {
    pub location: location::Location,
    task: Option<String>,
    last: Option<String>,
    tools: Vec<(String, String)>,
}

fn continuation(text: &str) -> bool {
    let words: String = text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(16)
        .flat_map(char::to_lowercase)
        .collect();
    matches!(
        words.as_str(),
        "continue"
            | "goon"
            | "ok"
            | "okay"
            | "yes"
            | "proceed"
            | "keepgoing"
            | "继续"
            | "好"
            | "好的"
    )
}

impl Preview {
    pub fn prompt(&mut self, content: &Value) -> bool {
        let Some(text) = crate::history::prompt_text(content) else {
            // Image-only prompts still count for session order.
            return content
                .as_array()
                .is_some_and(|parts| parts.iter().any(|p| p["type"] == "image"));
        };
        let text = text.trim();
        let text = text
            .strip_prefix("<skill ")
            .and_then(|s| s.split_once("</skill>"))
            .map_or(text, |(_, body)| body.trim());
        if text.is_empty()
            || [
                "<task-notification",
                "<teammate-message",
                "<system-reminder>",
                "[Request interrupted by user",
            ]
            .iter()
            .any(|prefix| text.starts_with(prefix))
        {
            return false;
        }
        self.tools.clear();
        if !continuation(text) || self.task.as_deref().is_none_or(continuation) {
            self.task = Some(
                text.chars()
                    .take(240)
                    .map(|c| if c.is_whitespace() { ' ' } else { c })
                    .collect(),
            );
        }
        true
    }

    pub fn assistant(&mut self, content: &Value) {
        let mut text = content.as_str().unwrap_or_default().to_owned();
        for part in content.as_array().into_iter().flatten() {
            match part["type"].as_str() {
                Some("text") => {
                    text.push('\n');
                    text.push_str(part["text"].as_str().unwrap_or_default());
                }
                Some("toolCall" | "tool_use") => {
                    if let (Some(id), Some(name)) = (part["id"].as_str(), part["name"].as_str()) {
                        let args = part.get("arguments").unwrap_or(&part["input"]);
                        self.tool(id, name, args);
                    }
                }
                _ => {}
            }
        }
        if !text.trim().is_empty() {
            self.last = plain_tail(&text);
        }
    }

    pub fn tool(&mut self, id: &str, name: &str, args: &Value) {
        let target = args["path"]
            .as_str()
            .or_else(|| args["file_path"].as_str())
            .or_else(|| args["filePath"].as_str())
            .unwrap_or_default();
        self.location.tool(name, args, target);
        let action =
            if let Some(command) = args["command"].as_str().or_else(|| args["cmd"].as_str()) {
                command.to_owned()
            } else {
                let mut name = name.to_owned();
                if let Some(first) = name.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                format!("{name} {target}")
            };
        self.tools.push((
            id.into(),
            action
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .chars()
                .take(240)
                .collect(),
        ));
    }

    pub fn finish(&mut self) {
        self.tools.clear();
    }

    pub fn result(&mut self, id: &str) {
        self.tools.retain(|(key, _)| key != id);
    }

    pub fn activity(&self, status: Status, message: Option<&str>) -> gsp_core::Activity {
        let action = self
            .tools
            .last()
            .filter(|_| status == Status::Working)
            .map(|(_, action)| action.clone());
        let lines = match status {
            Status::None => 1,
            Status::Working => 2,
            Status::Blocked | Status::Done => 3,
        };
        let progress = self
            .last
            .clone()
            .or_else(|| plain_tail(message?))
            .map(|text| {
                let start = text
                    .rmatch_indices('\n')
                    .nth(lines - 1)
                    .map_or(0, |(i, _)| i + 1);
                text[start..].to_owned()
            });
        gsp_core::Activity {
            task: self.task.clone(),
            progress,
            action,
            ..Default::default()
        }
    }
}

fn plain_tail(message: &str) -> Option<String> {
    let tree = markdown::to_mdast(message, &markdown::ParseOptions::gfm()).ok()?;
    let mut text = String::new();
    prose(&tree, &mut text);
    let mut lines: Vec<_> = text
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(3)
        .collect();
    lines.reverse();
    let tail = lines.join("\n");
    let start = tail.char_indices().rev().nth(511).map_or(0, |(i, _)| i);
    (!tail.is_empty()).then(|| tail[start..].to_owned())
}

fn prose(node: &Node, text: &mut String) {
    match node {
        Node::Text(t) => text.push_str(&t.value),
        Node::InlineCode(t) => text.push_str(&t.value),
        Node::Break(_) => text.push('\n'),
        _ => {
            for child in node.children().into_iter().flatten() {
                prose(child, text);
            }
            if matches!(
                node,
                Node::Paragraph(_) | Node::Heading(_) | Node::TableRow(_)
            ) {
                text.push('\n');
            }
        }
    }
}

use super::{history, rollout};
use crate::preview::{Preview, TAIL};
use gsp_core::{Activity, Session, Status};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::PathBuf,
};

pub(super) struct Messages {
    home: Option<PathBuf>,
    since: jiff::Timestamp,
    current: Option<Thread>,
}

struct Thread {
    id: String,
    path: PathBuf,
    offset: u64,
    meta: Value,
    preview: Preview,
    compressed_offset: u64,
    partial: Vec<u8>,
    raw_user: Option<String>,
    display_user: bool,
    display_agent: bool,
}

impl Messages {
    pub fn new(home: Option<PathBuf>) -> Self {
        Self {
            home,
            since: jiff::Timestamp::now(),
            current: None,
        }
    }
}

impl crate::Messages for Messages {
    fn locations(&self) -> &[PathBuf] {
        self.current
            .as_ref()
            .map_or(&[], |t| t.preview.location.paths.as_slice())
    }

    fn activity(&self, status: Status, message: Option<&str>) -> Activity {
        self.current
            .as_ref()
            .map(|t| &t.preview)
            .unwrap_or(&Preview::default())
            .activity(status, message)
    }

    fn sent(&mut self, row: &Session) -> bool {
        let Some(id) = row
            .agent
            .as_ref()
            .filter(|a| a.duplicate.is_none())
            .and_then(|a| a.conversation.as_deref())
        else {
            if self.current.take().is_some() {
                self.since = jiff::Timestamp::now();
            }
            return false;
        };
        if self.current.as_ref().is_some_and(|t| t.id != id) {
            self.current = None;
        }
        let initial = self.current.is_none();
        if initial {
            let Some(home) = self.home.as_ref() else {
                return false;
            };
            let (path, meta) = if let Some(mut file) = rollout::locate(home, id) {
                (file.path, file.meta["payload"].take())
            } else if let Some(path) = rollout::bare(home, id) {
                (path, Value::Null)
            } else {
                return false;
            };
            let mut preview = Preview::default();
            preview.location.directory(&meta["cwd"]);
            self.current = Some(Thread {
                id: id.into(),
                path,
                offset: 0,
                meta,
                preview,
                compressed_offset: 0,
                partial: Vec::new(),
                raw_user: None,
                display_user: false,
                display_agent: false,
            });
        }
        let thread = self.current.as_mut().unwrap();
        let since = self.since.as_millisecond();
        self.since = jiff::Timestamp::now();
        thread.refresh(initial, since).unwrap_or_else(|_| {
            self.current = None;
            false
        })
    }
}

impl Thread {
    fn refresh(&mut self, initial: bool, since: i64) -> io::Result<bool> {
        if rollout::superseded(&self.path) {
            self.path.set_extension("");
            self.partial = Vec::new();
        }
        if self.path.extension().is_some_and(|ext| ext == "zst") {
            // Each appended frame starts at a compressed offset. Keep the decoded
            // cursor too: resuming a thread may recreate its plain sibling.
            let mut file = File::open(&self.path)?;
            let end = file.metadata()?.len();
            if end <= self.compressed_offset {
                return Ok(false);
            }
            file.seek(SeekFrom::Start(self.compressed_offset))?;
            let mut decoder = zstd::Decoder::new(file.take(end - self.compressed_offset))?;
            let mut skipped = 0;
            let mut tail = std::mem::take(&mut self.partial);
            let mut buf = [0; 65536];
            loop {
                let n = decoder.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > 2 * TAIL as usize {
                    tail.drain(..TAIL as usize);
                    skipped += TAIL as u64;
                }
            }
            let mut reader = tail.as_slice();
            if skipped > 0 {
                self.offset += skipped + reader.skip_until(b'\n')? as u64;
            }
            self.compressed_offset = end;
            let complete = reader
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |n| n + 1);
            self.partial.extend_from_slice(&reader[complete..]);
            self.offset += complete as u64;
            return self.consume(io::Cursor::new(&reader[..complete]), initial, since);
        }
        let mut reader = BufReader::new(File::open(&self.path)?);
        if initial && reader.get_ref().metadata()?.len() > TAIL as u64 {
            self.offset = reader.seek(SeekFrom::End(-TAIL))?;
            self.offset += reader.skip_until(b'\n')? as u64;
        } else {
            reader.seek(SeekFrom::Start(self.offset))?;
        }
        let sent = self.consume(&mut reader, initial, since)?;
        // next_line may have skipped oversized entries without returning them.
        self.offset = reader.stream_position()?;
        Ok(sent)
    }

    fn consume(
        &mut self,
        mut reader: impl BufRead + Seek,
        initial: bool,
        since: i64,
    ) -> io::Result<bool> {
        let mut sent = false;
        let mut line = Vec::new();
        while crate::next_line(&mut reader, &mut line)? != 0 {
            if !line.ends_with(b"\n") {
                reader.seek_relative(-(line.len() as i64))?;
                break;
            }

            let Ok(row) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if !rollout::inherited(&self.meta, &row) && self.record(&row) {
                sent |= !initial || history::timestamp(&row).is_some_and(|time| time >= since);
            }
        }
        Ok(sent)
    }

    fn record(&mut self, row: &Value) -> bool {
        let payload = &row["payload"];
        match row["type"].as_str() {
            Some("turn_context" | "session_meta") => {
                self.preview.location.directory(&payload["cwd"])
            }
            Some("event_msg") => match payload["type"].as_str() {
                Some("task_started" | "turn_started") => {
                    self.raw_user = None;
                    self.display_user = false;
                    self.display_agent = false;
                    self.preview.finish();
                }
                Some("task_complete" | "turn_complete" | "turn_aborted") => self.preview.finish(),
                Some("user_message") => return self.user(&payload["message"], true),
                Some("agent_message") => {
                    self.display_agent = true;
                    self.preview.assistant(&payload["message"]);
                }
                Some("item_completed") => {
                    let item = &payload["item"];
                    match item["type"].as_str() {
                        Some("UserMessage") => return self.user(&parts(item, "text"), true),
                        Some("AgentMessage") => {
                            self.display_agent = true;
                            self.preview.assistant(&parts(item, "Text"));
                        }
                        Some("CommandExecution" | "FileChange") => {
                            if item["type"] == "CommandExecution" {
                                self.preview.location.tool("shell", item, "");
                            } else if let Some(changes) = item["changes"].as_object() {
                                for path in changes.keys() {
                                    self.preview.location.file(path);
                                }
                            }
                            self.preview.result(item["id"].as_str().unwrap_or_default())
                        }
                        _ => {}
                    }
                }
                _ => {}
            },
            Some("response_item") => return self.response(payload),
            _ => return self.response(row),
        }
        false
    }

    fn user(&mut self, text: &Value, display: bool) -> bool {
        let Some(prompt) = text.as_str().and_then(user_text) else {
            return false;
        };
        if display {
            self.display_user = true;
            if self.raw_user.take().as_deref() == Some(prompt) {
                return false;
            }
        }
        let sent = self.preview.prompt(&Value::String(prompt.into()));
        if sent && !display {
            self.raw_user = Some(prompt.into());
        }
        sent
    }

    fn response(&mut self, item: &Value) -> bool {
        match item["type"].as_str() {
            Some("message") if item["role"] == "user" && !self.display_user => {
                return self.user(&parts(item, "input_text"), false);
            }
            Some("message") if item["role"] == "assistant" && !self.display_agent => {
                self.preview.assistant(&parts(item, "output_text"));
            }
            Some("function_call" | "custom_tool_call" | "local_shell_call") => {
                let Some(id) = item["call_id"].as_str().or_else(|| item["id"].as_str()) else {
                    return false;
                };
                let name = item["name"].as_str().unwrap_or("shell");
                let mut args = if item["type"] == "local_shell_call" {
                    item["action"].clone()
                } else if name == "apply_patch" {
                    let path = item["input"].as_str().and_then(|s| {
                        s.lines().find_map(|line| {
                            ["*** Add File: ", "*** Update File: ", "*** Delete File: "]
                                .iter()
                                .find_map(|prefix| line.strip_prefix(prefix))
                        })
                    });
                    json!({"path":path,"patchText":item["input"]})
                } else {
                    item["arguments"]
                        .as_str()
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or_default()
                };
                if let Some(command) = args["command"].as_array() {
                    args["command"] = Value::String(
                        command
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(" "),
                    );
                }
                self.preview.tool(id, name, &args);
            }
            Some("function_call_output" | "custom_tool_call_output") => {
                if let Some(id) = item["call_id"].as_str() {
                    self.preview.result(id);
                }
            }
            _ => {}
        }
        false
    }
}

fn parts(item: &Value, kind: &str) -> Value {
    let text = item["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| part["type"] == kind)
        .filter_map(|part| part["text"].as_str())
        .filter_map(|text| {
            if matches!(kind, "text" | "input_text") {
                user_text(text)
            } else {
                Some(text)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    Value::String(text)
}

fn user_text(text: &str) -> Option<&str> {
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

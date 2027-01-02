use super::Database;
use crate::{history::Said, preview::Preview};
use gsp_core::{Activity, Session, Status};
use rusqlite::{Connection, Result, params};
use serde_json::Value;

pub(super) struct Messages {
    database: Database,
    connection: Option<Connection>,
    version: Option<i64>,
    session: String,
    since: i64,
    cursor: Option<(i64, String)>,
    preview: Preview,
}

impl Messages {
    pub fn new(database: Database) -> Self {
        Self {
            database,
            connection: None,
            version: None,
            session: String::new(),
            since: jiff::Timestamp::now().as_millisecond(),
            cursor: None,
            preview: Preview::default(),
        }
    }

    fn refresh(&mut self, path: &std::path::Path) -> Result<bool> {
        if self.connection.is_none() {
            self.connection = Some(Database::open(path)?);
        }
        let db = self.connection.as_mut().unwrap();
        let version = db.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))?;
        if self.version == Some(version) {
            return Ok(false);
        }
        let tx = db.transaction()?;
        let mut sent = false;
        let initial = self.version.is_none() && self.cursor.is_none();
        let current = tx.table_exists(None, "session_message")?
            && tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM session_v2 WHERE id=?)",
                [&self.session],
                |r| r.get::<_, bool>(0),
            )?;
        if initial {
            let query = if current {
                "SELECT directory FROM session_v2 WHERE id=?"
            } else {
                "SELECT directory FROM session WHERE id=?"
            };
            if let Ok(cwd) = tx.query_row(query, [&self.session], |r| r.get::<_, String>(0)) {
                self.preview.location.directory(&Value::String(cwd));
            }
        }
        let parts = tx.table_exists(None, if current { "session_part" } else { "part" })?;
        let mut stmt = tx.prepare(if current {
            "SELECT * FROM (
                SELECT seq,id,type,time_created,data FROM session_message
                WHERE session_id=?1 AND seq>=?2 AND type IN ('user','assistant')
                ORDER BY seq DESC LIMIT 256
            ) ORDER BY seq"
        } else {
            "SELECT * FROM (
                SELECT time_created,id,json_extract(data,'$.role'),time_created,data FROM message
                WHERE session_id=?1 AND time_created>=?2 AND json_valid(data)
                ORDER BY time_created DESC,id DESC LIMIT 256
            ) ORDER BY time_created,id"
        })?;
        let mut rows = stmt.query(params![
            self.session,
            self.cursor.as_ref().map_or(i64::MIN, |key| key.0)
        ])?;
        while let Some(row) = rows.next()? {
            let key = (row.get::<_, i64>(0)?, row.get::<_, String>(1)?);
            if self.cursor.as_ref().is_some_and(|old| *old > key) {
                continue;
            }
            let role = row.get_ref(2)?.as_str()?;
            let time = row.get::<_, i64>(3)?;
            let Ok(data) = serde_json::from_slice::<Value>(row.get_ref(4)?.as_bytes()?) else {
                continue;
            };
            if role == "user" {
                let parts = (!current && parts).then_some((self.session.as_str(), key.1.as_str()));
                // Legacy OpenCode can write the text part in a later transaction.
                // Don't count the message as seen until the prompt is readable.
                let Said::Prompt(text) = said(&tx, &data, parts)? else {
                    continue;
                };
                self.preview.prompt(&text);
                if self.cursor.as_ref() != Some(&key) {
                    sent |= !initial || time >= self.since;
                }
            } else if role == "assistant" && visible(&data) {
                // Tool state and streamed text can change without a new message id.
                self.preview.location.directory(&data["path"]["cwd"]);
                self.preview.finish();
                if let Some(content) = data["content"].as_array().filter(|c| !c.is_empty()) {
                    for part in content.iter().filter(|part| visible(part)) {
                        assistant(&mut self.preview, part);
                    }
                } else if parts {
                    read_parts(&tx, current, &self.session, &key.1, |part| {
                        if visible(part) {
                            assistant(&mut self.preview, part);
                        }
                    })?;
                }
            }
            self.cursor = Some(key);
        }
        self.version = Some(version);
        Ok(sent)
    }
}

/// Reads a message sent as the user. Before session_v2, `legacy` names the
/// session and message whose parts hold its content.
pub(super) fn said(
    db: &Connection,
    data: &Value,
    legacy: Option<(&str, &str)>,
) -> Result<Said<String>> {
    if !visible(data) {
        return Ok(Said::Injected);
    }
    let mut texts = Vec::new();
    let mut attached = data["files"].as_array().is_some_and(|f| !f.is_empty());
    let mut injected = false;
    let mut read = |part: &Value| match part["text"].as_str().map(str::trim) {
        _ if !visible(part) => injected = true,
        // Old versions sent these without marking them.
        Some(text) if text.starts_with("<system-reminder>") => injected = true,
        Some(text) if !text.is_empty() => texts.push(text.to_owned()),
        _ => attached |= part["type"] == "file",
    };
    match legacy {
        Some((session, message)) => read_parts(db, false, session, message, read)?,
        None => read(data),
    }
    Ok(if !texts.is_empty() || attached {
        Said::Prompt(texts.join(" "))
    } else if injected {
        Said::Injected
    } else {
        Said::Unknown
    })
}

/// Whether the user would see it as part of the conversation.
fn visible(part: &Value) -> bool {
    part["synthetic"] != true && part["ignored"] != true && part["summary"] != true
}

fn read_parts(
    db: &Connection,
    current: bool,
    session: &str,
    message: &str,
    mut visit: impl FnMut(&Value),
) -> Result<()> {
    let mut query = db.prepare_cached(if current {
        "SELECT data FROM (SELECT ordinal,data FROM session_part
         WHERE session_id=? AND message_id=? AND type IN ('text','tool')
         ORDER BY ordinal DESC LIMIT 512) ORDER BY ordinal"
    } else {
        "SELECT data FROM (SELECT id,data FROM part WHERE session_id=? AND message_id=?
         ORDER BY id DESC LIMIT 512) ORDER BY id"
    })?;
    let mut records = query.query([session, message])?;
    while let Some(record) = records.next()? {
        if let Ok(part) = serde_json::from_slice::<Value>(record.get_ref(0)?.as_bytes()?) {
            visit(&part);
        }
    }
    Ok(())
}

fn assistant(preview: &mut Preview, part: &Value) {
    match part["type"].as_str() {
        Some("text") => preview.assistant(&part["text"]),
        Some("tool") => {
            if let (Some(id), Some(name)) = (
                part["id"].as_str().or_else(|| part["callID"].as_str()),
                part["name"].as_str().or_else(|| part["tool"].as_str()),
            ) {
                preview.tool(id, name, &part["state"]["input"]);
                if !matches!(
                    part["state"]["status"].as_str(),
                    Some("pending" | "streaming" | "running")
                ) {
                    preview.result(id);
                }
            }
        }
        _ => {}
    }
}

impl crate::Messages for Messages {
    fn locations(&self) -> &[std::path::PathBuf] {
        &self.preview.location.paths
    }

    fn activity(&self, status: Status, message: Option<&str>) -> Activity {
        if self.version.is_some() {
            self.preview.activity(status, message)
        } else {
            Preview::default().activity(status, message)
        }
    }

    fn sent(&mut self, row: &Session) -> bool {
        let id = crate::preview::conversation(row).unwrap_or_default();
        if self.session != id {
            if !self.session.is_empty() {
                *self = Self::new(self.database.clone());
            }
            self.session = id.into();
        }
        if id.is_empty() {
            return false;
        }
        let Some(path) = self.database.0.clone().filter(|p| p.is_file()) else {
            self.connection = None;
            self.version = None;
            return false;
        };
        match self.refresh(&path) {
            Ok(sent) => sent,
            Err(_) => {
                self.connection = None;
                self.version = None;
                false
            }
        }
    }
}

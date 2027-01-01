use super::{Database, OpenCode};
use crate::{
    Adapter, Conversation, Event, Scan, Snapshot, conversation_name, local, pricing::Tokens,
};
use rusqlite::{Connection, Result};
use serde::Deserialize;
use std::{collections::HashMap, io, path::PathBuf};

impl Scan for Database {
    fn snapshot(&self) -> io::Result<Snapshot> {
        let Some(path) = &self.0 else {
            return Ok(Snapshot::default());
        };
        if !path.try_exists()? {
            return Ok(Snapshot::default());
        }
        let mut db = Self::open(path).map_err(io::Error::other)?;
        let tx = db.transaction().map_err(io::Error::other)?;
        let mut records = read(&tx).map_err(io::Error::other)?;
        drop(tx);
        // Sort only the small usage records, not entire message bodies in SQLite.
        for record in records.current.iter_mut().chain(&mut records.usage_only) {
            record
                .events
                .sort_by_key(|event| (event.timestamp, !event.turn));
        }
        Ok(records)
    }
}

fn read(db: &Connection) -> Result<Snapshot> {
    let mut records = HashMap::new();
    let current = db.table_exists(None, "session_v2")?;
    if current {
        sessions(db, "session_v2", &mut records)?;
        if db.table_exists(None, "session_message")? {
            // Forks give copied messages fresh ids but keep their old timestamps.
            let fork = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('session_v2')
                               WHERE name='fork_session_id')",
                [],
                |r| r.get::<_, bool>(0),
            )?;
            let mut sql = String::from(
                "SELECT m.session_id,m.id,m.time_created,m.type,
                        CASE WHEN m.type='assistant' THEN m.data ELSE '{}' END
                 FROM session_message m WHERE m.type IN ('user','assistant')",
            );
            if fork {
                sql.push_str(
                    " AND EXISTS(SELECT 1 FROM session_v2 s WHERE s.id=m.session_id
                                 AND (s.fork_session_id IS NULL OR m.time_created >= s.time_created))"
                );
            }
            messages(db, &mut records, &sql)?;
        }
        if db.table_exists(None, "event")? {
            messages(
                db,
                &mut records,
                "SELECT aggregate_id,id,created,'event',data FROM event
                 WHERE type='session.usage.recorded.1'",
            )?;
        }
    }
    // Migration keeps the old tables even after a user deletes an imported session.
    let mut legacy = HashMap::new();
    if db.table_exists(None, "session")? && !(current && migrated(db)?) {
        sessions(db, "session", &mut legacy)?;
        legacy.retain(|id, _| !records.contains_key(id));
        if !legacy.is_empty() && db.table_exists(None, "message")? {
            messages(
                db,
                &mut legacy,
                "SELECT session_id,id,time_created,'legacy',data FROM message",
            )?;
        }
    }
    // --session cannot resume a conversation that exists only in the legacy table.
    Ok(Snapshot {
        current: records.into_values().collect(),
        usage_only: legacy.into_values().collect(),
    })
}

fn messages(db: &Connection, records: &mut HashMap<String, Conversation>, sql: &str) -> Result<()> {
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let Some(record) = records.get_mut(row.get_ref(0)?.as_str()?) else {
            continue;
        };
        let kind = row.get_ref(3)?.as_str()?;
        let Ok(data) = serde_json::from_slice::<Message>(row.get_ref(4)?.as_bytes()?) else {
            continue;
        };
        let role = match kind {
            "legacy" => data.role.as_deref().unwrap_or_default(),
            "event" if data.source.as_deref() == Some("compaction") => "assistant",
            other => other,
        };
        if !matches!(role, "assistant" | "user") {
            continue;
        }
        let mut id: String = row.get(1)?;
        if kind == "event" {
            id.insert_str(0, "event:");
        }
        let turn = role == "user";
        let event = data.event(id, row.get(2)?, turn);
        record.events.push(event);
    }
    Ok(())
}

#[derive(Deserialize)]
struct Message {
    role: Option<String>,
    source: Option<String>,
    model: Option<Model>,
    #[serde(rename = "modelID")]
    legacy_model: Option<String>,
    #[serde(rename = "providerID")]
    legacy_provider: Option<String>,
    tokens: Option<Counts>,
    cost: Option<f64>,
}

#[derive(Deserialize)]
struct Model {
    id: Option<String>,
    #[serde(rename = "providerID")]
    provider: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Counts {
    input: u64,
    output: u64,
    reasoning: u64,
    cache: Cache,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Cache {
    read: u64,
    write: u64,
}

impl Message {
    fn event(self, id: String, timestamp: i64, turn: bool) -> Event {
        let mut event = Event {
            id,
            timestamp,
            turn,
            model: None,
            provider: None,
            tokens: 0,
            cost: None,
        };
        if !turn {
            let model = self.model.unwrap_or(Model {
                id: self.legacy_model,
                provider: self.legacy_provider,
            });
            event.model = model.id;
            event.provider = model.provider;
            event.cost = self.cost;
            if let Some(t) = self.tokens {
                let tokens = Tokens {
                    input: t.input,
                    output: t.output.saturating_add(t.reasoning),
                    read: t.cache.read,
                    write: t.cache.write,
                    long_write: 0,
                };
                event.tokens = tokens.total();
                event.cost = self.cost.or_else(|| tokens.cost(event.model.as_deref()));
            }
        }
        event
    }
}

fn migrated(db: &Connection) -> Result<bool> {
    if !db.table_exists(None, "kv")? {
        return Ok(false);
    }
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM kv WHERE key='migration.v1-v2'
         AND json_extract(value, '$.phase') = 'completed')",
        [],
        |row| row.get(0),
    )
}

fn sessions(
    db: &Connection,
    table: &str,
    records: &mut HashMap<String, Conversation>,
) -> Result<()> {
    let mut stmt = db.prepare(&format!(
        "SELECT id, directory, title, parent_id IS NOT NULL, time_created, time_updated FROM {table}"
    ))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        if !id.starts_with("ses_") {
            continue;
        }
        let directory = row.get::<_, String>(1)?;
        #[cfg(windows)]
        let directory = directory.replace('/', "\\");
        let directory = PathBuf::from(directory);
        if !local(&directory) {
            continue;
        }
        let title = row
            .get::<_, Option<String>>(2)?
            .as_deref()
            .and_then(conversation_name)
            .unwrap_or_else(|| "Untitled".into());
        records.insert(
            id.clone(),
            Conversation {
                kind: OpenCode.kind(),
                id,
                directory,
                title,
                subagent: row.get(3)?,
                started: row.get(4)?,
                last_used: row.get(5)?,
                events: vec![],
            },
        );
    }
    Ok(())
}

use super::{Database, OpenCode, messages::said};
use crate::{
    Adapter, Conversation, Event, Snapshot, conversation_name, history::Said, local,
    pricing::Tokens,
};
use rusqlite::{Connection, Result};
use serde::Deserialize;
use std::{collections::HashMap, io, path::PathBuf};

impl Database {
    pub(super) fn snapshot(&self) -> io::Result<Snapshot> {
        let Some(path) = &self.0 else {
            return Ok(Snapshot::default());
        };
        if !path.try_exists()? {
            return Ok(Snapshot::default());
        }
        let mut db = Self::open(path).map_err(io::Error::other)?;
        let tx = db.transaction().map_err(io::Error::other)?;
        let mut records = read(&tx, &mut self.1.lock().unwrap()).map_err(io::Error::other)?;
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

/// Whether each message was injected. Messages can embed whole files, and the
/// database is listed every few seconds while a window shows history.
pub(super) type Seen = HashMap<String, bool>;

fn read(db: &Connection, seen: &mut Seen) -> Result<Snapshot> {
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
            messages(db, &mut records, seen, &sql)?;
        }
        if db.table_exists(None, "event")? {
            messages(
                db,
                &mut records,
                seen,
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
                seen,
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

fn messages(
    db: &Connection,
    records: &mut HashMap<String, Conversation>,
    seen: &mut Seen,
    sql: &str,
) -> Result<()> {
    let parts = db.table_exists(None, "part")?;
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
        if turn {
            let injected = match seen.get(&id) {
                Some(injected) => *injected,
                None => {
                    let said = if kind == "legacy" {
                        let data = serde_json::from_slice(row.get_ref(4)?.as_bytes()?);
                        let session = row.get_ref(0)?.as_str()?;
                        let parts = parts.then_some((session, id.as_str()));
                        said(db, &data.unwrap_or_default(), parts)?
                    } else {
                        let data: Vec<u8> = db
                            .prepare_cached(
                                "SELECT CAST(data AS BLOB) FROM session_message WHERE id=?",
                            )?
                            .query_row([&id], |row| row.get(0))?;
                        said(db, &serde_json::from_slice(&data).unwrap_or_default(), None)?
                    };
                    let injected = matches!(said, Said::Injected);
                    // OpenCode may still be writing the rest of an unknown one.
                    if !matches!(said, Said::Unknown) {
                        seen.insert(id.clone(), injected);
                    }
                    injected
                }
            };
            if injected {
                record.injected.push((id, row.get(2)?));
                continue;
            }
        }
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
                injected: vec![],
                itemized: vec![],
            },
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_opencode_adds_is_not_a_prompt() {
        let home = tempfile::tempdir().unwrap();
        let db = Connection::open(home.path().join("opencode.db")).unwrap();
        let columns = "id TEXT PRIMARY KEY, directory TEXT, title TEXT, parent_id TEXT,
             time_created INTEGER, time_updated INTEGER";
        db.execute_batch(&format!(
            r#"CREATE TABLE session_v2({columns});
            CREATE TABLE session({columns});
            CREATE TABLE session_message(id TEXT,session_id TEXT,seq INTEGER,type TEXT,time_created INTEGER,data TEXT);
            CREATE TABLE message(id TEXT,session_id TEXT,time_created INTEGER,data TEXT);
            CREATE TABLE part(id TEXT,session_id TEXT,message_id TEXT,data TEXT);
            INSERT INTO session_message VALUES
                ('a','ses_new',1,'user',1,'{{"text":"Trace the hang"}}'),
                ('b','ses_new',2,'user',2,'{{"text":"Continue","synthetic":true}}'),
                ('c','ses_only',1,'user',1,'{{"text":"Continue","synthetic":true}}');
            INSERT INTO message VALUES
                ('d','ses_old',1,'{{"role":"user","summary":{{"diffs":[]}}}}'),
                ('e','ses_old',2,'{{"role":"user"}}'),
                ('f','ses_old',3,'{{"role":"user"}}');
            INSERT INTO part VALUES
                ('1','ses_old','d','{{"type":"text","text":"Trace the hang"}}'),
                ('2','ses_old','e','{{"type":"text","text":"Continue","synthetic":true}}'),
                ('3','ses_old','f','{{"type":"file","url":"data:"}}');"#
        ))
        .unwrap();
        for (table, id) in [
            ("session_v2", "ses_new"),
            ("session_v2", "ses_only"),
            ("session", "ses_old"),
        ] {
            db.execute(
                &format!("INSERT INTO {table} VALUES (?,?,NULL,NULL,1,1)"),
                [id, std::env::temp_dir().to_str().unwrap()],
            )
            .unwrap();
        }
        let history = OpenCode.history(Some(home.path().to_owned()));
        let crate::Scan::Database(snapshot) = history.scan(&[]) else {
            panic!("expected a database");
        };
        // A message is read only once, so the second listing must agree.
        for _ in 0..2 {
            let found = snapshot().unwrap();
            let turns = |id: &str| {
                let mut records = found.current.iter().chain(&found.usage_only);
                let record = records.find(|record| record.id == id).unwrap();
                let turns = record.events.iter().filter(|event| event.turn);
                turns.map(|event| event.id.as_str()).collect::<Vec<_>>()
            };
            assert_eq!(turns("ses_new"), ["a"]);
            assert!(turns("ses_only").is_empty());
            assert_eq!(turns("ses_old"), ["d", "f"]);
        }
        for id in ["ses_new", "ses_old"] {
            let live = crate::history::live(home.path(), OpenCode.kind(), id);
            assert_eq!(live.as_deref(), Some("Trace the hang"));
        }
        let used = |id| history.has_user_message(home.path(), Some(id));
        assert_eq!(used("ses_new"), Some(true));
        // OpenCode answers its own prompts, so there can be work to keep.
        assert_eq!(used("ses_only"), None);
        assert_eq!(used("ses_empty"), Some(false));
    }
}

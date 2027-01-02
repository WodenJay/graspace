mod history;
mod messages;

use crate::{Adapter, History, Identity, Report, Resume, Scan, history::Said};
use gsp_core::{AgentKind, Failure};
use rusqlite::{Connection, OpenFlags};
use std::{
    env, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use uuid::Uuid;

pub struct OpenCode;

impl Adapter for OpenCode {
    fn environment(&self) -> io::Result<Vec<(&'static str, String)>> {
        const KEY: &str = "OPENCODE_CLI_CONFIG_CONTENT";
        let value = crate::environment::var_os(KEY).unwrap_or_default();
        let settings = config(value.to_str().ok_or(io::ErrorKind::InvalidData)?)?;
        Ok(vec![(KEY, settings.to_string())])
    }
    fn kind(&self) -> AgentKind {
        AgentKind(3)
    }
    fn name(&self) -> &'static str {
        "OpenCode"
    }
    fn logo(&self) -> &'static [u8] {
        include_bytes!("logo.svg")
    }
    fn stop_keys(&self) -> &'static [&'static [u8]] {
        &[b"\x03"]
    }
    fn paste_image(&self) -> Option<&'static [u8]> {
        Some(b"\x16")
    }
    fn npm_script(&self) -> &'static str {
        "/opencode-ai/bin/opencode"
    }
    fn one_off(&self, args: &[String]) -> bool {
        let options = &[
            "--log-level",
            "--port",
            "--hostname",
            "--mdns-domain",
            "--cors",
            "-m",
            "--model",
            "-s",
            "--session",
            "--agent",
            "--prompt",
        ];
        let commands = &[
            "run",
            "serve",
            "web",
            "models",
            "auth",
            "agent",
            "mcp",
            "export",
            "import",
            "stats",
            "session",
            "db",
            "acp",
            "upgrade",
            "uninstall",
            "debug",
            "providers",
            "github",
            "pr",
            "completion",
            "help",
        ];
        crate::one_off(args, options, commands, &[])
    }
    fn required_commands(&self) -> &'static [&'static str] {
        &["opencode"]
    }
    fn recognizes(&self, command: &str, app: Option<&str>) -> bool {
        crate::command_matches(command, "opencode") || app == Some("opencode")
    }
    fn finishes_on_idle(&self) -> bool {
        true
    }
    fn parse(&self, osc: &str, _: &Path) -> Option<Report> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let (code, body) = osc.split_once(';')?;
        if matches!(code, "0" | "2") {
            let title = body.strip_prefix("OC | ")?.trim();
            return (!title.is_empty() && !title.chars().any(char::is_control))
                .then(|| Report::ShellTitle(title.chars().take(160).collect()));
        }
        if code != "7501" {
            return None;
        }
        let field = |key: &str| body.split(':').find_map(|part| part.strip_prefix(key));
        if field("app=")? != "opencode" {
            return None;
        }
        let state = field("state=")?;
        let working = state == "working";
        if !working && state != "blocked" {
            return None;
        }
        let id = field("id=").filter(|s| valid_id(s)).map(String::from);
        let title = field("title=")
            .and_then(|s| STANDARD.decode(s).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .as_deref()
            .and_then(crate::conversation_name);
        Some(Report::Activity { id, title, working })
    }
    fn history(&self, directory: Option<PathBuf>) -> Box<dyn History> {
        Box::new(Database(
            directory
                .map(|dir| dir.join("opencode.db"))
                .or_else(database_path),
            Default::default(),
        ))
    }
}

fn valid_id(id: &str) -> bool {
    let Some(suffix) = id.strip_prefix("ses_") else {
        return false;
    };
    // Out-of-range ids are represented by a digest, not a resumable id.
    !(suffix.is_empty() || suffix.len() == 16 && suffix.bytes().all(|b| b.is_ascii_hexdigit()))
        && id.len() <= 32
        && suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
}

fn database_path() -> Option<PathBuf> {
    let file = crate::environment::var_os("OPENCODE_DB")
        .map_or_else(|| PathBuf::from("opencode.db"), PathBuf::from);
    if file == Path::new(":memory:") || file.as_os_str().is_empty() {
        return None;
    }
    if file.is_absolute() {
        return Some(file);
    }
    let data = crate::environment::var_os("XDG_DATA_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".local/share")))?;
    Some(data.join("opencode").join(file))
}

fn config(input: &str) -> io::Result<serde_json::Value> {
    use serde_json::json;
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid OPENCODE_CLI_CONFIG_CONTENT",
        )
    };
    let mut settings =
        jsonc_parser::parse_to_serde_value::<Option<serde_json::Value>>(input, &Default::default())
            .map_err(|_| invalid())?
            .unwrap_or_else(|| json!({}));
    let tabs = settings
        .as_object_mut()
        .ok_or_else(invalid)?
        .entry("tabs")
        .or_insert_with(|| json!({}));
    tabs.as_object_mut()
        .ok_or_else(invalid)?
        .insert("mode".into(), json!("off"));
    Ok(settings)
}

#[derive(Clone)]
struct Database(Option<PathBuf>, Arc<Mutex<history::Seen>>);

impl Database {
    fn open(path: &Path) -> rusqlite::Result<Connection> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(std::time::Duration::from_millis(100))?;
        Ok(db)
    }

    // --session creates a missing conversation. Only the current store can
    // confirm it; a stale pre-migration row is not enough.
    fn exists(&self, id: &str) -> io::Result<bool> {
        let Some(path) = &self.0 else {
            return Ok(false);
        };
        if !path.try_exists()? {
            return Ok(false);
        }
        let db = Self::open(path).map_err(io::Error::other)?;
        if !db
            .table_exists(None, "session_v2")
            .map_err(io::Error::other)?
        {
            return Ok(false);
        }
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM session_v2 WHERE id = ? COLLATE BINARY)",
            [id],
            |row| row.get(0),
        )
        .map_err(io::Error::other)
    }
}

impl History for Database {
    fn messages(&self) -> Box<dyn crate::Messages> {
        Box::new(messages::Messages::new(self.clone()))
    }
    fn has_user_message(&self, _: &Path, id: Option<&str>) -> Option<bool> {
        // Shell launches can have several tabs. An activity id is not a selection.
        let id = id?;
        let path = self.0.as_ref()?;
        if !path.try_exists().ok()? {
            return Some(false);
        }
        let db = Self::open(path).ok()?;
        let mut query = db
            .prepare("SELECT data FROM session_message WHERE session_id = ? AND type='user'")
            .ok()?;
        let mut rows = query.query([id]).ok()?;
        let mut used = Some(false);
        while let Some(row) = rows.next().ok()? {
            let data = serde_json::from_slice(row.get_ref(0).ok()?.as_bytes().ok()?).ok()?;
            match messages::said(&db, &data, None).ok()? {
                Said::Prompt(_) => return Some(true),
                // OpenCode answers its own prompts too, so there can be work to keep.
                Said::Injected | Said::Unknown => used = None,
            }
        }
        used
    }
    fn start(&self) -> (Option<String>, Vec<&'static str>) {
        // OSC 7501 record ids have a 32-byte limit.
        let id = format!("ses_{:.26}", Uuid::new_v4().simple().to_string());
        (Some(id), vec!["--session"])
    }
    fn unknown(&self) -> io::Result<Vec<&'static str>> {
        Err(Failure::ConversationNotFound.into())
    }
    fn identify(&self, _: &Path, _: &Resume) -> Option<Identity> {
        None
    }
    fn resume<'a>(&self, _: &mut PathBuf, id: &'a str) -> io::Result<Vec<&'a str>> {
        if !id.starts_with("ses_") || !self.exists(id)? {
            return Err(Failure::ConversationNotFound.into());
        }
        Ok(vec!["--session", id])
    }
    fn scan(&self, _: &[PathBuf]) -> Scan {
        let database = self.clone();
        Scan::Database(Box::new(move || database.snapshot()))
    }
}

#[test]
fn merges_tabs_into_jsonc() {
    let input = r#"{// user
        "model":"a/b", "tabs":{"other":true,"mode":"on",},
    }"#;
    assert_eq!(
        config(input).unwrap(),
        serde_json::json!({"model":"a/b","tabs":{"other":true,"mode":"off"}})
    );
    assert!(config("not JSON").is_err());
}

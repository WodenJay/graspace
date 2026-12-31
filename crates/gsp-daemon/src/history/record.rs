use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub(super) struct Conversation {
    pub id: String,
    pub directory: PathBuf,
    pub started: i64,
    pub last_used: i64,
    pub subagent: bool,
    pub title: String,
    pub events: Vec<Event>,
}

// Keep entry identity, not just per-file totals: forks copy (id, timestamp)
// pairs. Usage can count these once without losing abandoned branches or
// subagent costs. Turns are counted only for non-subagent conversations.
#[derive(Serialize, Deserialize)]
pub(super) struct Event {
    pub id: String,
    pub timestamp: i64,
    pub turn: bool,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub tokens: u64,
    pub cost: f64,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Usage {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    cost: Option<Cost>,
}

#[derive(Deserialize)]
struct Cost {
    total: f64,
}

#[derive(Default, Deserialize)]
struct Message {
    role: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Entry<'a> {
    r#type: &'a str,
    timestamp: &'a str,
    id: Option<String>,
    message: Option<Message>,
    name: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    usage: Option<Usage>,
}

fn title(text: &str) -> Option<String> {
    let text: String = text
        .trim()
        .chars()
        .take(160)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    (!text.is_empty()).then_some(text)
}

fn first_user(line: &[u8]) -> Option<String> {
    let entry: serde_json::Value = serde_json::from_slice(line).ok()?;
    let content = &entry["message"]["content"];
    let text = content
        .as_str()
        .or_else(|| {
            content
                .as_array()?
                .iter()
                .find(|part| part["type"] == "text")?["text"]
                .as_str()
        })?
        .trim();
    let text = text
        .strip_prefix("<skill ")
        .and_then(|s| s.split_once("</skill>"))
        .map_or(text, |(_, body)| body);
    title(text)
}

#[derive(Deserialize)]
struct Header {
    r#type: String,
    id: String,
    cwd: PathBuf,
    timestamp: String,
}

impl Conversation {
    pub fn read(path: &Path, subagent: bool) -> io::Result<Option<Self>> {
        let mut reader = BufReader::with_capacity(128 * 1024, File::open(path)?);
        let mut line = Vec::new();
        reader.by_ref().take(65536).read_until(b'\n', &mut line)?;
        let Ok(header) = serde_json::from_slice::<Header>(&line) else {
            return Ok(None);
        };
        if header.r#type != "session" || header.id.is_empty() || !header.cwd.is_absolute() {
            return Ok(None);
        }
        // A damaged header must not make the background scan contact a UNC share.
        #[cfg(windows)]
        if let Some(std::path::Component::Prefix(prefix)) = header.cwd.components().next()
            && !matches!(
                prefix.kind(),
                std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
            )
        {
            return Ok(None);
        }
        let Ok(start) = header.timestamp.parse::<Timestamp>() else {
            return Ok(None);
        };
        let mut record = Self {
            id: header.id,
            directory: header.cwd,
            started: start.as_millisecond(),
            last_used: start.as_millisecond(),
            subagent,
            title: String::new(),
            events: Vec::new(),
        };
        let mut name = None;
        let mut first = None;
        // Don't materialize tool output or base64 attachments. Skip damaged or
        // oversized entries individually, including an unfinished final line.
        const LIMIT: u64 = 32 << 20;
        loop {
            line.clear();
            let n = reader.by_ref().take(LIMIT).read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            if n as u64 == LIMIT && !line.ends_with(b"\n") {
                reader.skip_until(b'\n')?;
                continue;
            }
            let Ok(entry) = serde_json::from_slice::<Entry>(&line) else {
                continue;
            };
            if entry.r#type == "session_info" {
                name = entry.name.as_deref().and_then(title);
            }
            let message = entry.message.unwrap_or_default();
            let turn = entry.r#type == "message" && message.role.as_deref() == Some("user");
            if turn && first.is_none() {
                first = first_user(&line);
            }
            let Ok(time) = entry.timestamp.parse::<Timestamp>() else {
                continue;
            };
            let timestamp = time.as_millisecond();
            record.last_used = record.last_used.max(timestamp);
            let usage = message.usage.or(entry.usage);
            if !turn && usage.is_none() {
                continue;
            }
            let usage = usage.unwrap_or_default();
            // pi already includes reasoning in output.
            let tokens = usage
                .input
                .saturating_add(usage.output)
                .saturating_add(usage.cache_read)
                .saturating_add(usage.cache_write);
            record.events.push(Event {
                id: entry.id.unwrap_or_default(),
                timestamp,
                turn,
                model: message.model.or(entry.model),
                provider: message.provider.or(entry.provider),
                tokens,
                cost: usage.cost.map_or(0., |c| c.total),
            });
        }
        record.title = name.or(first).unwrap_or_else(|| "Untitled".into());
        Ok(Some(record))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn index_keeps_fork_identity_and_spending_even_for_subagents() -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let header = serde_json::json!({"type":"session","id":"child","cwd":file.path().parent(),"timestamp":"2026-01-02T00:00:00Z"});
        writeln!(file, "{header}")?;
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"message","id":"q","timestamp":"2026-01-02T00:01:00Z","message":{"role":"user","content":[{"type":"text","text":"<skill name=\"read\">description</skill>\n\nFind tests"}]}})
        )?;
        writeln!(
            file,
            "{}",
            serde_json::json!({"type":"message","id":"a","timestamp":"2026-01-02T00:02:00Z","message":{"role":"assistant","model":"test","usage":{"input":1,"output":10,"reasoning":8,"cacheRead":20,"cacheWrite":30,"cost":{"total":0}}}})
        )?;
        let entry = Conversation::read(file.path(), true)?.unwrap();
        assert_eq!(entry.title, "Find tests");
        assert_eq!(entry.events.len(), 2);
        assert_eq!(entry.events[0].id, "q");
        assert!(entry.events[0].turn);
        assert_eq!(entry.events[1].tokens, 61);
        assert_eq!(entry.events[1].cost, 0.);
        assert_eq!(entry.events[1].model.as_deref(), Some("test"));
        assert!(entry.subagent);
        Ok(())
    }
}

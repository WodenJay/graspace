use jiff::Timestamp;
use serde::Deserialize;
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

use crate::{Conversation, Event, history::Said};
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
pub(super) struct Entry<'a> {
    r#type: &'a str,
    timestamp: Option<&'a str>,
    id: Option<String>,
    message: Option<Message>,
    name: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
pub(super) struct Header {
    r#type: String,
    pub id: String,
    pub cwd: PathBuf,
    timestamp: Option<String>,
}

pub(super) fn header(reader: &mut impl BufRead) -> io::Result<Option<Header>> {
    let mut line = Vec::new();
    reader.by_ref().take(65536).read_until(b'\n', &mut line)?;
    let Ok(header) = serde_json::from_slice::<Header>(&line) else {
        return Ok(None);
    };
    if header.r#type != "session" || header.id.is_empty() || !header.cwd.is_absolute() {
        return Ok(None);
    }
    Ok(Some(header))
}

pub(super) fn scan(
    mut reader: impl BufRead,
    mut visit: impl FnMut(Entry<'_>, Option<Said<&str>>),
) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    let mut name = None;
    let mut first = None;
    while super::next_line(&mut reader, &mut line)? != 0 {
        let Ok(entry) = serde_json::from_slice::<Entry>(&line) else {
            continue;
        };
        if entry.r#type == "session_info" {
            name = entry.name.as_deref().and_then(super::conversation_name);
        }
        // Only parse what was sent as the user in full.
        let user = entry
            .message
            .as_ref()
            .is_some_and(|m| m.role.as_deref() == Some("user"));
        let row = user.then(|| serde_json::from_slice(&line).ok()).flatten();
        let said = row.as_ref().and_then(super::said);
        if let Some(Said::Prompt(text)) = said {
            first = first.or_else(|| super::conversation_name(text));
        }
        visit(entry, said);
    }
    Ok(name.or(first))
}

// pi names the folder and writes the header from the same cwd, so its
// spelling must match here. Opening a known workspace also resolves links.
pub fn resumable_at(record: &Conversation, path: &Path, roots: &super::HistoryRoots) -> bool {
    !record.subagent
        && super::super::resume::valid(&record.id)
        && roots
            .directory(&record.directory)
            .is_some_and(|dir| path.parent() == Some(&dir))
}

pub fn read(path: &Path, subagent: bool) -> io::Result<Option<Conversation>> {
    let reader = BufReader::with_capacity(128 * 1024, File::open(path)?);
    parse(reader, subagent)
}

fn parse(mut reader: impl BufRead, subagent: bool) -> io::Result<Option<Conversation>> {
    let Some(header) = header(&mut reader)? else {
        return Ok(None);
    };
    // A damaged header must not make the background scan contact a UNC share.
    if !crate::history::local(&header.cwd) {
        return Ok(None);
    }

    let Ok(start) = header.timestamp.unwrap_or_default().parse::<Timestamp>() else {
        return Ok(None);
    };
    let mut record = Conversation {
        kind: crate::Adapter::kind(&crate::pi::Pi),
        id: header.id,
        directory: header.cwd,
        started: start.as_millisecond(),
        last_used: start.as_millisecond(),
        subagent,
        title: String::new(),
        events: Vec::new(),
        injected: Vec::new(),
        itemized: Vec::new(),
    };
    record.title = scan(reader, |entry, said| {
        let Ok(time) = entry.timestamp.unwrap_or_default().parse::<Timestamp>() else {
            return;
        };
        let timestamp = time.as_millisecond();
        record.last_used = record.last_used.max(timestamp);
        let message = entry.message.unwrap_or_default();
        let usage = message.usage.or(entry.usage);
        // Short entry IDs are only unique together with their original time.
        let id = entry
            .id
            .filter(|id| !id.is_empty())
            .map(|id| format!("{timestamp}:{id}"))
            .unwrap_or_default();
        let turn = matches!(said, Some(Said::Prompt(_)));
        if let Some(Said::Injected) = said {
            record.injected.push((id.clone(), timestamp));
        }
        if !turn && usage.is_none() {
            return;
        }
        let usage = usage.unwrap_or_default();
        // pi already includes reasoning in output.
        let model = message.model.or(entry.model);
        let tokens = crate::pricing::Tokens {
            input: usage.input,
            output: usage.output,
            read: usage.cache_read,
            write: usage.cache_write,
            long_write: 0,
        };
        record.events.push(Event {
            id,
            timestamp,
            turn,
            cost: usage
                .cost
                .map(|c| c.total)
                .or_else(|| tokens.cost(model.as_deref())),
            model,
            provider: message.provider.or(entry.provider),
            tokens: tokens.total(),
        });
    })?
    .unwrap_or_else(|| "Untitled".into());
    Ok(Some(record))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[cfg(windows)]
    #[test]
    fn discovery_skips_network_workspaces() {
        let header = serde_json::json!({"type":"session","id":"one","cwd":r"\\server\work","timestamp":"2026-01-01T00:00:00Z"});
        assert!(
            parse(header.to_string().as_bytes(), false)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn index_keeps_fork_identity_and_spending_even_for_subagents() -> io::Result<()> {
        let mut file = Vec::new();
        let header = serde_json::json!({"type":"session","id":"child","cwd":std::env::temp_dir(),"timestamp":"2026-01-02T00:00:00Z"});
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
        let entry = parse(file.as_slice(), true)?.unwrap();
        assert_eq!(entry.title, "Find tests");
        assert_eq!(entry.events.len(), 2);
        assert!(!entry.events[0].id.is_empty());
        assert!(entry.events[0].turn);
        assert_eq!(entry.events[1].tokens, 61);
        assert_eq!(entry.events[1].cost, Some(0.));
        assert_eq!(entry.events[1].model.as_deref(), Some("test"));
        assert!(entry.subagent);
        Ok(())
    }
}

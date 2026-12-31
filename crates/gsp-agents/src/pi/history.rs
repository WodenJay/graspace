use serde_json::Value;
use std::{
    env, fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

fn directory(workspace: &Path) -> Option<PathBuf> {
    if let Some(dir) = env::var_os("PI_CODING_AGENT_SESSION_DIR") {
        return Some(dir.into());
    }
    let base = env::var_os("PI_CODING_AGENT_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(env::home_dir()?.join(".pi/agent")))?;
    let key = workspace
        .to_str()?
        .strip_prefix(['/', '\\'])
        .unwrap_or(workspace.to_str()?)
        .replace(['/', '\\', ':'], "-");
    Some(base.join("sessions").join(format!("--{key}--")))
}

// Never open a path supplied by terminal output. Confirm the exact local id
// before allowing a resume (the CLI also accepts ambiguous id prefixes).
pub fn lookup(workspace: &Path, id: &str) -> Option<Option<String>> {
    let suffix = format!("_{id}.jsonl");
    let entries = fs::read_dir(directory(workspace)?).ok()?;
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().ends_with(&suffix)
            || !entry.file_type().ok()?.is_file()
        {
            continue;
        }
        let file = fs::File::open(entry.path()).ok()?;
        let mut lines = BufReader::new(file.take(1024 * 1024)).lines();
        let header: Value = serde_json::from_str(&lines.next()?.ok()?).ok()?;
        if header["type"] != "session"
            || header["id"] != id
            || Path::new(header["cwd"].as_str()?) != workspace
        {
            continue;
        }
        let mut name = None;
        let mut first = None;
        for line in lines.map_while(Result::ok) {
            let Ok(entry) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if entry["type"] == "session_info" {
                name = entry["name"].as_str().and_then(label);
            }
            let message = &entry["message"];
            if first.is_none() && entry["type"] == "message" && message["role"] == "user" {
                let content = &message["content"];
                let text = content.as_str().or_else(|| {
                    content
                        .as_array()?
                        .iter()
                        .find(|part| part["type"] == "text")?["text"]
                        .as_str()
                });
                first = text.and_then(label);
            }
        }
        return Some(name.or(first));
    }
    None
}
fn label(text: &str) -> Option<String> {
    let text: String = text
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect();
    (!text.is_empty()).then_some(text)
}

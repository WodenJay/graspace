use super::{Report, history};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn valid(id: &str) -> bool {
    let edge = |b: &u8| b.is_ascii_alphanumeric();
    id.as_bytes().first().is_some_and(edge)
        && id.as_bytes().last().is_some_and(edge)
        && !id.to_ascii_lowercase().ends_with(".jsonl")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
fn decode(value: &str) -> Option<String> {
    let value = String::from_utf8(STANDARD.decode(value).ok()?).ok()?;
    (!value.chars().any(char::is_control)).then_some(value)
}

pub fn parse(payload: &str) -> Option<Report> {
    let (pid, rest) = payload.strip_prefix("pid=")?.split_once(":time=")?;
    let pid = pid.parse::<u32>().ok()?;
    let (time, rest) = rest.split_once(':')?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let time = time.parse().ok()?;
    if pid == 0 || now.abs_diff(time) > 60 {
        return None;
    }
    // An observer gets bytes, not herdr-core's MAC verdict. Treat them as
    // untrusted hints, even with correctly shaped framing and timestamp.
    let (body, mac) = rest.split_once(":mac=")?;
    if mac.len() != 64
        || !mac
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    if body == "clear=1" {
        return Some(Report::Clear { pid, time });
    }
    let (argv, cwd) = body.strip_prefix("argv=")?.split_once(":cwd=")?;
    let cwd = std::path::PathBuf::from(decode(cwd)?);
    let args = argv.split(',').map(decode).collect::<Option<Vec<_>>>()?;
    if args.len() > 64
        || args.first()? != "pi"
        || args.iter().filter(|a| *a == "--session").count() != 1
    {
        return None;
    }
    let pos = args.iter().position(|a| a == "--session")?;
    let id = args.get(pos + 1)?;
    if !valid(id) {
        return None;
    }
    Some(Report::Identity {
        id: id.clone(),
        title: None,
        restricted: true,
        argv: args,
        reported_cwd: cwd,
        resume_directory: Default::default(),
        pid,
        time,
    })
}

impl Report {
    // Called only after the registry and foreground process confirm the report.
    // Parsing terminal bytes alone must never trigger project settings reads.
    pub fn validate(&mut self, workspace: &Path) -> bool {
        let Self::Identity {
            id,
            title,
            restricted,
            argv,
            reported_cwd,
            resume_directory,
            ..
        } = self
        else {
            return true;
        };
        let Some((name, folder, limited)) =
            history::lookup(workspace, reported_cwd, id, &argv[1..])
        else {
            return false;
        };
        *restricted = limited;
        *resume_directory = folder;
        *title = name;
        true
    }
}

use crate::{Report, Resume};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

fn decode(value: &str) -> Option<String> {
    let value = String::from_utf8(STANDARD.decode(value).ok()?).ok()?;
    (!value.chars().any(char::is_control)).then_some(value)
}

pub fn parse(payload: &str, checked: fn(Vec<String>, PathBuf) -> Option<Resume>) -> Option<Report> {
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
    let argv = argv.split(',').map(decode).collect::<Option<_>>()?;
    let resume = checked(argv, decode(cwd)?.into())?;
    Some(Report::Resume { pid, time, resume })
}

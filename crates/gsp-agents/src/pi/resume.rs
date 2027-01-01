use super::Report;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

/// How pi says its conversation can be resumed.
#[derive(Clone)]
pub struct Resume {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
}

impl Resume {
    fn checked(argv: Vec<String>, cwd: PathBuf) -> Option<Self> {
        let mut flags = argv.iter().enumerate().filter(|(_, a)| *a == "--session");
        let (flag, _) = flags.next()?;
        if flags.next().is_some() || argv.len() > 64 || argv[0] != "pi" {
            return None;
        }
        valid(argv.get(flag + 1)?).then_some(Self { argv, cwd })
    }

    pub fn id(&self) -> &str {
        let flag = self.argv.iter().position(|a| a == "--session").unwrap();
        &self.argv[flag + 1]
    }
}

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
    let argv = argv.split(',').map(decode).collect::<Option<_>>()?;
    let resume = Resume::checked(argv, decode(cwd)?.into())?;
    Some(Report::Resume { pid, time, resume })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_recent_reports_are_read() {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let (now, mac) = (now.as_secs(), "af".repeat(32));
        let wire = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(|a| STANDARD.encode(a)).collect();
            let (args, cwd) = (args.join(","), STANDARD.encode("/w"));
            format!("pid=3:time={now}:argv={args}:cwd={cwd}:mac={mac}")
        };
        let good = wire(&["pi", "--session", "abc"]);
        let Some(Report::Resume { pid: 3, resume, .. }) = parse(&good) else {
            panic!("rejected {good}");
        };
        assert_eq!(resume.id(), "abc");
        for bad in [
            wire(&["sh", "--session", "abc"]),
            wire(&["pi", "--session"]),
            wire(&["pi", "--session", "../abc"]),
            wire(&["pi", "--session", "abc", "--session", "def"]),
            wire(&["pi", "--session", "abc", "a\nb"]),
            good.replace("pid=3", "pid=0"),
            good.replace("mac=", "mac=bad-"),
            good.replace(&now.to_string(), &(now - 61).to_string()),
        ] {
            assert!(parse(&bad).is_none(), "{bad}");
        }
    }
}

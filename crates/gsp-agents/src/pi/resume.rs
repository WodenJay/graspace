use super::Report;
use std::path::PathBuf;

use crate::Resume;

fn checked(argv: Vec<String>, cwd: PathBuf) -> Option<Resume> {
    let mut flags = argv.iter().enumerate().filter(|(_, a)| *a == "--session");
    let (flag, _) = flags.next()?;
    if flags.next().is_some() || argv.len() > 64 || argv[0] != "pi" {
        return None;
    }
    let id = argv.get(flag + 1)?;
    valid(id).then(|| Resume {
        id: argv[flag + 1].clone(),
        argv,
        cwd,
    })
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

pub fn parse(payload: &str) -> Option<Report> {
    crate::resume::parse(payload, checked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::time::{SystemTime, UNIX_EPOCH};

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
        assert_eq!(resume.id, "abc");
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

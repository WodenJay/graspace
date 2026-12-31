use serde::Deserialize;
use std::{
    collections::HashMap,
    env, fs,
    io::{BufReader, Read},
    path::{Path, PathBuf},
};

// 0.1.23 omits the accepted OSC 7577 state from terminal.list. Only read
// our server's atomic snapshot. Unknown fields (notably the token) are
// skipped by the streaming decoder, never materialized or logged.
#[derive(Default, Deserialize)]
pub struct Accepted {
    terminals: HashMap<u32, Terminal>,
}
#[derive(Deserialize)]
struct Terminal {
    address: String,
    state: String,
    resume: Option<Resume>,
}
#[derive(Deserialize)]
struct Resume {
    words: HashMap<u32, Word>,
}
#[derive(Deserialize)]
struct Word {
    time: u64,
    offset: u64,
    record: Action,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Action {
    Set {
        owner: Owner,
        argv: Vec<String>,
        reported_cwd: Option<PathBuf>,
    },
    Clear(()),
}
#[derive(Deserialize)]
struct Owner {
    pid: u32,
}

impl Accepted {
    pub fn directory(instance: &str) -> Option<PathBuf> {
        if !instance.starts_with("graspace-") || Path::new(instance).file_name()? != instance {
            return None;
        }
        let root = env::var_os("XDG_STATE_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(state_home)?;
        Some(root.join("herdr-core").join(instance))
    }

    pub fn read(instance: &str) -> Option<Self> {
        let path = Self::directory(instance)?.join("terminals.json");
        let file = fs::File::open(path).ok()?;
        serde_json::from_reader(BufReader::new(file.take(32 * 1024 * 1024))).ok()
    }

    /// The stream offset advances even for multiple switches in one second.
    pub fn offset(
        &self,
        terminal: &str,
        pid: u32,
        time: u64,
        command: Option<(&[String], &Path)>,
    ) -> Option<u64> {
        let terminal = self
            .terminals
            .values()
            .find(|t| t.address == terminal && t.state == "live")?;
        let word = terminal.resume.as_ref()?.words.get(&pid)?;
        if word.time != time {
            return None;
        }
        match (&word.record, command) {
            (
                Action::Set {
                    owner,
                    argv,
                    reported_cwd,
                },
                Some((args, cwd)),
            ) if owner.pid == pid && argv == args && reported_cwd.as_deref() == Some(cwd) => {
                Some(word.offset)
            }
            (Action::Clear(()), None) => Some(word.offset),
            _ => None,
        }
    }
}

#[cfg(windows)]
fn state_home() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("USERPROFILE")?).join("AppData/Local")))
}
#[cfg(unix)]
fn state_home() -> Option<PathBuf> {
    Some(env::home_dir()?.join(".local/state"))
}

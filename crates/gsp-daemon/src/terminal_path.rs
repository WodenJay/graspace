use crate::{Client, places::Places};
use gsp_core::{Reply, Request, Session, TerminalPath, Workspace};
use std::{
    io,
    path::{Path, PathBuf},
};

impl Client {
    pub fn terminal_path(&self, session: u64, word: &str) -> io::Result<Option<TerminalPath>> {
        match self.request(Request::TerminalPath(session, word.to_owned()))? {
            Reply::TerminalPath(link) => Ok(link),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

fn suffix(s: &str) -> Option<(&str, usize)> {
    let (path, n) = s.rsplit_once(':')?;
    Some((path, n.parse::<usize>().ok()?.max(1)))
}

pub(super) fn resolve(
    session: &Session,
    used: &[PathBuf],
    workspaces: Vec<Workspace>,
    word: &str,
) -> Option<TerminalPath> {
    let (name, position) = match suffix(word) {
        Some((path, n)) => match suffix(path) {
            Some((path, line)) => (path, Some((line, n))),
            None => (path, Some((n, 1))),
        },
        None => (word, None),
    };
    // A hover over untrusted terminal output must not initiate a network connection.
    #[cfg(windows)]
    if name.starts_with(['/', '\\']) || name.get(2..).is_some_and(|s| s.contains(':')) {
        return None;
    }
    let place = Places::new(workspaces).mentioned(session, used, Path::new(name))?;
    Some(TerminalPath { place, position })
}

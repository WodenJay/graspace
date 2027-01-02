use crate::{Client, places::Places};
use gsp_core::{Reply, Request, Session, TerminalPath, Workspace};
use std::{
    io,
    path::{Path, PathBuf},
};

impl Client {
    /// The first of these paths that is a file.
    pub fn terminal_path(
        &self,
        session: u64,
        paths: Vec<String>,
    ) -> io::Result<Option<TerminalPath>> {
        match self.request(Request::TerminalPath(session, paths))? {
            Reply::TerminalPath(link) => Ok(link),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

fn suffix(s: &str) -> Option<(&str, usize)> {
    let (path, n) = s.rsplit_once(':')?;
    // A range of lines opens at its first.
    let (n, last) = n.split_once(['-', '–']).unwrap_or((n, n));
    last.parse::<usize>().ok()?;
    Some((path, n.parse::<usize>().ok()?.max(1)))
}

pub(super) fn resolve(
    session: &Session,
    used: &[PathBuf],
    workspaces: Vec<Workspace>,
    paths: &[String],
) -> Option<TerminalPath> {
    let mut places = Places::new(workspaces);
    paths
        .iter()
        .find_map(|path| locate(&mut places, session, used, path))
}

fn locate(
    places: &mut Places,
    session: &Session,
    used: &[PathBuf],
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
    let place = places.mentioned(session, used, Path::new(name))?;
    Some(TerminalPath { place, position })
}

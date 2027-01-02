use crate::{
    Client,
    git::Git,
    sessions::{normalized, placement},
};
use gsp_core::{EXTERNAL_FILE, Reply, Request, Session, TerminalPath, Workspace};
use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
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
    session: Session,
    paths: Vec<PathBuf>,
    roots: Vec<Workspace>,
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
    let path = Path::new(name);
    let git = Git(Instant::now() + Duration::from_secs(3));
    let workspace = roots.iter().find(|r| r.id == session.workspace_id)?;
    let own = git.file_trees(&workspace.directory).unwrap_or_default();
    let file = if path.is_absolute() {
        path.to_owned()
    } else {
        let checkouts: Vec<_> = own.iter().map(|tree| normalized(&tree.path)).collect();
        // Git resolves directory links (e.g. /tmp on macOS); the session
        // may still spell its launch path through the link.
        placement(&session, &paths, &checkouts)
            .or_else(|| own.iter().position(|tree| tree.own))
            .map(|i| own[i].path.join(path))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| session.workspace.join(path))
    };
    if !file.is_file() {
        return None;
    }
    let file = dunce::canonicalize(file).ok()?;
    let mut link = TerminalPath {
        workspace: EXTERNAL_FILE,
        tree: None,
        path: file.clone(),
        position,
    };
    // Prefer the most specific enclosing list, including other workspaces' checkouts.
    let mut depth = 0;
    for root in roots.iter().filter(|r| !r.archived) {
        let others;
        let trees = if root.id == session.workspace_id {
            &own
        } else {
            others = git.file_trees(&root.directory).unwrap_or_default();
            &others
        };
        let plain = if trees.is_empty() {
            dunce::canonicalize(&root.directory).ok()
        } else {
            None
        };
        for (directory, tree) in trees
            .iter()
            .map(|t| (&t.directory, Some(t)))
            .chain(plain.iter().map(|dir| (dir, None)))
        {
            if let Ok(relative) = file.strip_prefix(directory)
                && directory.components().count() > depth
                && !relative.iter().any(|name| name == ".git")
            {
                depth = directory.components().count();
                link.workspace = root.id;
                link.tree = tree.cloned();
                link.path = relative.to_owned();
            }
        }
    }
    Some(link)
}

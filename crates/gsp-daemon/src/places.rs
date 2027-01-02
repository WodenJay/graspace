//! Knows where a file is: which Workspace and Worktree hold it, however its path is spelled.
use crate::git::Git;
use gsp_core::{EXTERNAL_FILE, FileTree, Place, Session, Workspace};
use std::{
    cmp::Reverse,
    collections::{HashMap, hash_map::Entry},
    io,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

pub type Location = (u64, PathBuf);

/// Workspaces and their Worktrees. A Workspace's Worktrees are read when a path first needs them.
pub struct Places {
    workspaces: Vec<Workspace>,
    /// A failed read is not repeated for each path that needs it.
    trees: HashMap<u64, Result<Vec<FileTree>, io::ErrorKind>>,
}

impl Places {
    pub fn new(workspaces: Vec<Workspace>) -> Self {
        Self {
            workspaces,
            trees: HashMap::new(),
        }
    }

    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    fn directory(&self, id: u64) -> io::Result<&Path> {
        self.workspaces
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.directory.as_path())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    /// Reads the Worktrees again.
    pub fn reload(&mut self, id: u64) -> io::Result<&[FileTree]> {
        self.trees.remove(&id);
        self.load(id, &Git(Instant::now() + Duration::from_secs(3)))
    }

    fn load(&mut self, id: u64, git: &Git) -> io::Result<&[FileTree]> {
        let directory = self.directory(id)?.to_owned();
        match self.trees.entry(id) {
            Entry::Occupied(known) => known.into_mut().as_deref().map_err(|kind| (*kind).into()),
            Entry::Vacant(empty) => match git.file_trees(&directory) {
                Ok(trees) => Ok(empty.insert(Ok(trees)).as_deref().unwrap()),
                Err(error) => {
                    empty.insert(Err(error.kind()));
                    Err(error)
                }
            },
        }
    }

    /// Folders last seen outside every Worktree need no watching for new ones.
    pub fn has_worktrees(&self) -> bool {
        self.trees.values().flatten().any(|trees| !trees.is_empty())
    }

    /// Relative paths belong to the Workspace's own folder. An absolute path must be in one of
    /// its Worktrees.
    pub fn resolve(&mut self, location: Location) -> io::Result<PathBuf> {
        self.resolve_rooted(location).map(|(path, _)| path)
    }

    fn resolve_rooted(&mut self, (id, path): Location) -> io::Result<(PathBuf, &Path)> {
        let (base, path) = if path.is_absolute() {
            self.load(id, &Git(Instant::now() + Duration::from_secs(3)))?;
            let base = self
                .worktree(id, &path)
                .ok_or(io::ErrorKind::InvalidInput)?
                .directory
                .as_path();
            (base, path.strip_prefix(base).unwrap())
        } else {
            (self.directory(id)?, path.as_path())
        };
        if path
            .components()
            .any(|c| !matches!(c, Component::Normal(name) if name != ".git"))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok((base.join(path), base))
    }

    /// Like `resolve`, but also accepts a file outside every Workspace.
    pub fn file(&mut self, location: Location) -> io::Result<PathBuf> {
        self.file_with_root(location).map(|(path, _)| path)
    }

    pub(crate) fn file_with_root(
        &mut self,
        location: Location,
    ) -> io::Result<(PathBuf, Option<&Path>)> {
        if location.0 == EXTERNAL_FILE && location.1.is_absolute() {
            return Ok((location.1, None));
        }
        self.resolve_rooted(location)
            .map(|(path, root)| (path, Some(root)))
    }

    /// The loaded Worktree that holds a physical path, or None outside them all.
    pub fn worktree(&self, id: u64, path: &Path) -> Option<&FileTree> {
        let trees = self.trees.get(&id)?.as_deref().ok()?;
        innermost(path, trees.iter().map(|t| &t.directory)).map(|i| &trees[i])
    }

    pub fn is_loaded(&self, id: u64) -> bool {
        self.trees.get(&id).is_some_and(Result::is_ok)
    }

    /// Finds the file a Session means by this text, in any Workspace or outside them all.
    pub fn mentioned(&mut self, session: &Session, used: &[PathBuf], path: &Path) -> Option<Place> {
        let git = Git(Instant::now() + Duration::from_secs(3));
        self.directory(session.workspace_id).ok()?;
        let file = if path.is_absolute() {
            path.to_owned()
        } else {
            let own = self.load(session.workspace_id, &git).unwrap_or_default();
            placement(session, used, own.iter().map(|t| &t.path))
                .map(|i| own[i].path.join(path))
                .filter(|p| p.is_file())
                .unwrap_or_else(|| session.workspace.join(path))
        };
        if !file.is_file() {
            return None;
        }
        let file = dunce::canonicalize(file).ok()?;
        // Prefer the most specific folder, including other Workspaces' Worktrees.
        let mut folders = Vec::new();
        for (id, directory) in self
            .workspaces
            .iter()
            .filter(|w| !w.archived)
            .map(|w| (w.id, w.directory.clone()))
            .collect::<Vec<_>>()
        {
            let trees = self.load(id, &git).unwrap_or_default();
            if trees.is_empty() {
                folders.extend(dunce::canonicalize(directory).map(|dir| (id, dir, None)));
            }
            folders.extend(
                trees
                    .iter()
                    .map(|t| (id, t.directory.clone(), Some(t.clone()))),
            );
        }
        folders.retain(|(_, dir, _)| {
            file.strip_prefix(dir)
                .is_ok_and(|rest| rest.iter().all(|name| name != ".git"))
        });
        let Some(i) = innermost(&file, folders.iter().map(|f| &f.1)) else {
            return Some(Place::external(file));
        };
        let (workspace, directory, tree) = folders.swap_remove(i);
        Some(Place {
            workspace,
            tree,
            path: file.strip_prefix(directory).unwrap().to_owned(),
        })
    }
}

/// The deepest folder that holds the path; the first one among equals.
pub fn innermost<P: AsRef<Path>>(
    path: &Path,
    folders: impl IntoIterator<Item = P>,
) -> Option<usize> {
    folders
        .into_iter()
        .enumerate()
        .filter(|(_, folder)| path.starts_with(folder))
        .max_by_key(|(i, folder)| (folder.as_ref().components().count(), Reverse(*i)))
        .map(|(i, _)| i)
}

/// The Worktree a Session last worked in, from the paths it used, oldest first.
pub fn placement<P: AsRef<Path>>(
    session: &Session,
    used: &[PathBuf],
    worktrees: impl IntoIterator<Item = P>,
) -> Option<usize> {
    let worktrees: Vec<_> = worktrees
        .into_iter()
        .map(|dir| normalized(dir.as_ref()))
        .collect();
    let launch = normalized(&session.workspace);
    // Git reports physical paths, but a Session keeps the directory link it was launched through.
    // Placing every Session must not wait for a slow disk unless that is the only way.
    let physical = match innermost(&launch, &worktrees) {
        Some(_) => launch.clone(),
        None => dunce::canonicalize(&session.workspace)
            .map_or_else(|_| launch.clone(), |path| normalized(&path)),
    };
    used.iter()
        .rev()
        .chain([&session.workspace])
        .find_map(|path| {
            let path = normalized(&physical.join(path));
            let path = match path.strip_prefix(&launch) {
                Ok(rest) => physical.join(rest),
                Err(_) => path,
            };
            innermost(&path, &worktrees)
        })
}

// A path an agent used may be deleted since, so compare the text alone.
fn normalized(path: &Path) -> PathBuf {
    #[cfg(windows)]
    let windows = path
        .to_string_lossy()
        .replace('/', "\\")
        .trim_start_matches(r"\\?\")
        .to_lowercase();
    #[cfg(windows)]
    let path = Path::new(&windows);
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            _ => result.push(part),
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn link(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        {
            use std::{os::windows::process::CommandExt, process::Command};
            let made = Command::new("cmd")
                .args(["/d", "/c", "mklink", "/J"])
                .args([link, target])
                .creation_flags(0x08000000)
                .output()
                .unwrap();
            assert!(made.status.success());
        }
    }

    fn session(workspace: PathBuf) -> Session {
        Session {
            id: 1,
            workspace_id: 1,
            workspace,
            terminal: String::new(),
            agent: None,
        }
    }

    #[test]
    fn a_session_launched_through_a_directory_link_keeps_its_worktree() {
        let home = tempfile::tempdir().unwrap();
        let physical = dunce::canonicalize(home.path()).unwrap();
        let (main, peer) = (physical.join("main"), physical.join("peer"));
        let alias = physical.join("alias");
        fs::create_dir_all(main.join("nested")).unwrap();
        link(&main, &alias);
        let worktrees = [&peer, &main];
        let place = |used: &[PathBuf]| placement(&session(alias.join("nested")), used, worktrees);
        assert_eq!(place(&[]), Some(1));
        assert_eq!(place(&[alias.join("nested/deleted.rs")]), Some(1));
        assert_eq!(place(&[peer.join("deleted.rs")]), Some(0));
        assert_eq!(place(&["../../peer/deleted.rs".into()]), Some(0));
        assert_eq!(
            placement(&session(physical.join("gone")), &[], worktrees),
            None
        );
    }

    #[test]
    fn nested_folders_prefer_the_innermost_and_never_match_half_a_name() {
        let folders = ["/repo", "/repo/wt", "/repo/wt", "/repo/w"].map(Path::new);
        assert_eq!(innermost(Path::new("/repo/wt/a"), folders), Some(1));
        assert_eq!(innermost(Path::new("/repo/wtx"), folders), Some(0));
        assert_eq!(innermost(Path::new("/other"), folders), None);
    }
}

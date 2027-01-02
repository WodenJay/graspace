use crate::FileTree;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Absolute editor locations outside the workspace list have no workspace id.
pub const EXTERNAL_FILE: u64 = u64::MAX;

/// Where a file is: a path below the Workspace's folder in one Worktree, or an absolute path
/// outside them all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub workspace: u64,
    /// None in a folder without Git.
    pub tree: Option<FileTree>,
    pub path: PathBuf,
}

impl Place {
    pub fn external(path: PathBuf) -> Self {
        Self {
            workspace: EXTERNAL_FILE,
            tree: None,
            path,
        }
    }

    /// Places an absolute path in a Worktree. `root` is where the Workspace is now: a saved
    /// Worktree of its own may still name the folder it has moved away from.
    pub fn new(workspace: u64, root: &Path, tree: Option<FileTree>, path: PathBuf) -> Self {
        let directory = match &tree {
            Some(tree) if !tree.own => &tree.directory,
            _ => root,
        };
        let relative = path
            .strip_prefix(directory)
            .ok()
            .filter(|path| path.file_name().is_some())
            .map(Path::to_owned);
        match relative {
            Some(path) => Self {
                workspace,
                tree,
                path,
            },
            None => Self::external(path),
        }
    }

    pub fn is_external(&self) -> bool {
        self.workspace == EXTERNAL_FILE
    }

    /// How to ask the daemon for the file.
    pub fn request(&self) -> (u64, PathBuf) {
        (
            self.workspace,
            FileTree::request(self.tree.as_ref(), &self.path),
        )
    }

    /// The same file, even if its Worktree's branch has changed.
    pub fn is(&self, other: &Self) -> bool {
        fn path(place: &Place) -> Option<&Path> {
            place.tree.as_ref().map(|t| t.path.as_path())
        }
        (self.workspace, &self.path, path(self)) == (other.workspace, &other.path, path(other))
    }

    /// Whether the file is this folder or inside it, given as for `request`.
    pub fn is_under(&self, (workspace, folder): &(u64, PathBuf)) -> bool {
        self.workspace == *workspace && self.request().1.starts_with(folder)
    }

    /// Keeps the file's absolute path when its Workspace, last at `root`, moves away.
    pub fn detach(&mut self, root: &Path) {
        *self = Self::external(root.join(self.request().1));
    }

    /// Takes the Worktree's latest state from the Workspace at `root`.
    pub fn follow(&mut self, trees: &[FileTree], root: &Path) {
        let Some(next) = trees.iter().find(|t| match &self.tree {
            Some(old) => t.path == old.path,
            None => t.own,
        }) else {
            return;
        };
        match &self.tree {
            // The Worktree may have gained or lost the workspace subfolder.
            Some(old) if old.directory != next.directory => self.detach(root),
            _ => self.tree = Some(next.clone()),
        }
    }
}

impl FileTree {
    /// The chosen Worktree, or the Workspace's own.
    pub fn choose<'a>(trees: &'a [Self], choice: Option<&PathBuf>) -> Option<&'a Self> {
        trees
            .iter()
            .find(|t| Some(&t.path) == choice)
            .or_else(|| trees.iter().find(|t| t.own))
    }

    /// The Workspace's own Worktree is asked for by relative path.
    pub fn request(tree: Option<&Self>, path: &Path) -> PathBuf {
        match tree {
            Some(t) if !t.own => t.directory.join(path),
            _ => path.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PathBuf {
        PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" })
    }

    fn tree(name: &str, own: bool) -> FileTree {
        FileTree {
            path: base().join(name),
            directory: base().join(name).join("sub"),
            name: name.into(),
            base: own,
            own,
        }
    }

    #[test]
    fn a_path_is_found_in_the_worktree_that_holds_it() {
        let link = base().join("link");
        let place = |tree: FileTree, path: PathBuf| Place::new(1, &link, Some(tree), path);
        let own = tree("main", true);
        let found = place(own.clone(), link.join("a"));
        assert_eq!(found.request(), (1, "a".into()));
        // The Playground moved since this was saved.
        let old = own.directory.join("a");
        assert_eq!(place(own.clone(), old.clone()), Place::external(old));
        // The Worktree's branch changed.
        let renamed = FileTree {
            name: "other".into(),
            ..own
        };
        assert!(found.is(&place(renamed, link.join("a"))));

        let peer = tree("peer", false);
        let file = peer.directory.join("a");
        let found = place(peer.clone(), file.clone());
        assert_eq!(found.request(), (1, file));
        assert!(found.is_under(&(1, peer.directory.clone())));
        assert!(!found.is_under(&(1, "a".into())));
        let outside = place(peer.clone(), link.join("a"));
        assert_eq!(outside, Place::external(link.join("a")));
        assert!(place(peer.clone(), peer.directory).is_external());
    }

    #[test]
    fn a_file_keeps_its_path_when_its_folder_moves() {
        let root = base().join("main/sub");
        let file = |tree, path: &str| Place {
            workspace: 1,
            tree,
            path: path.into(),
        };
        let mut place = file(None, "a");
        let trees = [tree("main", true), tree("peer", false)];
        place.follow(&trees, &root);
        assert_eq!(place.tree.as_ref(), Some(&trees[0]), "git init");

        let mut place = file(Some(trees[1].clone()), "a");
        place.follow(&trees[..1], &root);
        assert_eq!(place.tree.as_ref(), Some(&trees[1]), "a missing Worktree");
        let mut moved = trees.clone();
        moved[1].directory = moved[1].path.clone();
        place.follow(&moved, &root);
        assert_eq!(place, Place::external(trees[1].directory.join("a")));

        let mut place = file(None, "a");
        place.detach(&root);
        assert_eq!(place, Place::external(root.join("a")));
    }
}

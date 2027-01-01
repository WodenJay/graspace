use super::command::Git;
use gsp_core::{Branch, Commit, Graph, Repository, Worktree};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
};

type Checkouts = (Vec<Worktree>, Option<Branch>, HashMap<String, Vec<String>>);

impl Git {
    pub(super) fn check_tree(&self, dir: &Path, root: &Path) -> io::Result<()> {
        let list = self.run(dir, &["worktree", "list", "--porcelain", "-z"])?;
        if !list
            .split('\0')
            .filter_map(|s| s.strip_prefix("worktree "))
            .any(|p| Path::new(p) == root)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(())
    }

    pub fn graph(&self, dir: &Path, limit: usize) -> Graph {
        match self.run(dir, &["worktree", "list", "--porcelain", "-z"]) {
            Ok(list) => match self.repository(dir, limit, &list) {
                Ok(repo) => Graph::Ready(repo),
                Err(e) => Graph::Failed(e.to_string()),
            },
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    || e.to_string().contains("not a git repository") =>
            {
                Graph::Outside
            }
            Err(e) => Graph::Failed(e.to_string()),
        }
    }

    pub fn file_trees(&self, dir: &Path) -> io::Result<Vec<gsp_core::FileTree>> {
        let list = match self.run(dir, &["worktree", "list", "--porcelain", "-z"]) {
            Ok(list) => list,
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    || e.to_string().contains("not a git repository") =>
            {
                return Ok(Vec::new());
            }
            Err(e) => return Err(e),
        };
        let (trees, base, _) = self.checkouts(dir, &list)?;
        Self::editor_trees(dir, &trees, base.as_ref())
    }

    pub(super) fn editor_trees(
        dir: &Path,
        trees: &[Worktree],
        base: Option<&Branch>,
    ) -> io::Result<Vec<gsp_core::FileTree>> {
        let dir = dunce::canonicalize(dir)?;
        let Some(own) = trees
            .iter()
            .filter(|t| dir.starts_with(&t.path))
            .max_by_key(|t| t.path.components().count())
        else {
            return Ok(Vec::new());
        };
        let suffix = dir.strip_prefix(&own.path).unwrap();
        Ok(trees
            .iter()
            .map(|tree| {
                let directory = tree.path.join(suffix);
                gsp_core::FileTree {
                    own: directory == dir,
                    directory: if directory.is_dir() {
                        directory
                    } else {
                        tree.path.clone()
                    },
                    base: base.is_some_and(|b| b.name == tree.name),
                    path: tree.path.clone(),
                    name: tree.name.clone(),
                }
            })
            .collect())
    }

    fn checkouts(&self, dir: &Path, list: &str) -> io::Result<Checkouts> {
        let mut trees = Vec::new();
        let mut main = None;
        for (index, record) in list.split("\0\0").enumerate() {
            let field = |prefix: &str| record.split('\0').find_map(|s| s.strip_prefix(prefix));
            let (Some(path), Some(head)) = (field("worktree "), field("HEAD ")) else {
                continue;
            };
            let branch = field("branch refs/heads/");
            if index == 0 {
                main = branch;
            }
            let path = PathBuf::from(path);
            if !path.is_dir() || field("prunable ").is_some() {
                continue;
            }
            trees.push(Worktree {
                sessions: Vec::new(),
                changes: None,
                path,
                name: branch.unwrap_or(&head[..7]).to_owned(),
                head: if head.bytes().all(|b| b == b'0') {
                    String::new()
                } else {
                    head.to_owned()
                },
            });
        }
        let refs = self.run(
            dir,
            &[
                "for-each-ref",
                "--format=%(refname)%00%(objectname)%00%(*objectname)%00%(symref)",
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ],
        )?;
        let mut branches = HashMap::new();
        let mut tags: HashMap<String, Vec<String>> = HashMap::new();
        let mut remote = None;
        for line in refs.lines() {
            let mut fields = line.split('\0');
            let (Some(name), Some(id), Some(peeled), Some(target)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if let Some(name) = name.strip_prefix("refs/heads/") {
                branches.insert(name, id);
            } else if let Some(tag) = name.strip_prefix("refs/tags/") {
                tags.entry(if peeled.is_empty() { id } else { peeled }.to_owned())
                    .or_default()
                    .push(tag.to_owned());
            } else if name.ends_with("/HEAD")
                && (remote.is_none() || name == "refs/remotes/origin/HEAD")
            {
                remote = target
                    .strip_prefix("refs/remotes/")
                    .and_then(|s| s.split_once('/'))
                    .map(|(_, branch)| branch);
            }
        }
        // Before the first commit the main checkout's branch has no ref yet.
        if let Some(name) = main
            && trees.iter().all(|tree| tree.head.is_empty())
        {
            branches.entry(name).or_insert("");
        }
        let base = [remote, Some("main"), Some("master"), main]
            .into_iter()
            .flatten()
            .find_map(|name| {
                branches.get(name).map(|head| Branch {
                    name: name.into(),
                    head: (*head).into(),
                })
            });
        Ok((trees, base, tags))
    }

    fn repository(&self, dir: &Path, limit: usize, list: &str) -> io::Result<Repository> {
        let (mut trees, base, mut tags) = self.checkouts(dir, list)?;
        for tree in &mut trees {
            tree.changes = self.changes(&tree.path, tree.head.is_empty())?;
        }
        let count = format!("--max-count={}", limit.saturating_add(1));
        let mut args = vec![
            "log",
            "--date-order",
            "--no-decorate",
            "--format=%H%x00%P%x00%ct%x00%s",
            &count,
        ];
        let mut commits = Vec::new();
        let mut more = false;
        let heads = base
            .iter()
            .map(|b| &b.head)
            .chain(trees.iter().map(|t| &t.head))
            .filter(|h| !h.is_empty());
        if heads.clone().next().is_some() {
            args.extend(heads.map(String::as_str));
            args.push("--");
            let history = self.run(dir, &args)?;
            for line in history.lines() {
                if commits.len() == limit {
                    more = true;
                    break;
                }
                let mut fields = line.split('\0');
                let (Some(id), Some(parents), Some(date), Some(subject)) =
                    (fields.next(), fields.next(), fields.next(), fields.next())
                else {
                    continue;
                };
                commits.push(Commit {
                    id: id.into(),
                    parents: parents.split_whitespace().map(String::from).collect(),
                    date: date.parse().unwrap_or_default(),
                    subject: subject.into(),
                    tags: tags.remove(id).unwrap_or_default(),
                });
            }
        }
        Ok(Repository {
            base,
            trees,
            commits,
            more,
        })
    }
}

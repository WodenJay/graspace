use super::{Duration, FileTree, Git, Instant, Path, PathBuf, Workspace, fs};

pub type Scope = (u64, Option<PathBuf>);
pub type Hit = (u64, Option<FileTree>, PathBuf);

#[derive(Default)]
pub(super) struct Index {
    scope: Vec<Scope>,
    roots: Vec<(u64, Option<FileTree>, PathBuf)>,
    paths: Vec<(usize, String, String)>,
}

impl Index {
    fn load(&mut self, roots: &[Workspace], scope: Vec<Scope>) {
        self.scope = scope;
        self.paths.clear();
        self.roots.clear();
        for (id, choice) in &self.scope {
            let Some(root) = roots.iter().find(|w| w.id == *id) else {
                continue;
            };
            let git = Git(Instant::now() + Duration::from_secs(5));
            let Ok(trees) = git.file_trees(&root.directory) else {
                continue;
            };
            let tree = trees
                .iter()
                .find(|t| Some(&t.path) == choice.as_ref())
                .or_else(|| trees.iter().find(|t| t.own));
            let dir = tree.map_or(&root.directory, |t| &t.directory);
            let index = self.roots.len();
            self.roots.push((*id, tree.cloned(), dir.clone()));
            let mut add = |path: &str| {
                self.paths
                    .push((index, path.to_owned(), path.to_lowercase()))
            };
            if tree.is_some() {
                if let Ok(list) = git.run(
                    dir,
                    &[
                        "ls-files",
                        "-z",
                        "--cached",
                        "--others",
                        "--exclude-standard",
                        "--deduplicate",
                    ],
                ) {
                    for path in list.split_terminator('\0') {
                        add(path);
                    }
                }
            } else {
                walk(dir, add);
            }
        }
    }

    pub(super) fn find(&mut self, roots: &[Workspace], scope: Vec<Scope>, query: &str) -> Vec<Hit> {
        if self.scope != scope {
            self.load(roots, scope);
        }
        let query = query.to_lowercase().replace('\\', "/");
        let mut matches = self
            .paths
            .iter()
            .filter_map(|(index, path, lower)| {
                let name = lower.rsplit('/').next()?;
                let rank = if name.starts_with(&query) {
                    0
                } else if name.contains(&query) {
                    1
                } else if lower.contains(&query) {
                    2
                } else {
                    return None;
                };
                Some((rank, lower.len(), lower, index, path))
            })
            .collect::<Vec<_>>();
        matches.sort_unstable();
        matches
            .into_iter()
            .filter_map(|(_, _, _, index, path)| {
                let (id, tree, dir) = &self.roots[*index];
                // The index also lists deleted files and submodules.
                dir.join(path)
                    .is_file()
                    .then(|| (*id, tree.clone(), path.into()))
            })
            .take(50)
            .collect()
    }
}

fn walk(root: &Path, mut add: impl FnMut(&str)) {
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_name() == ".git" {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                stack.push(path);
            } else if (kind.is_file() || kind.is_symlink())
                && let Some(path) = path.strip_prefix(root).unwrap().to_str()
            {
                add(&path.replace(std::path::MAIN_SEPARATOR, "/"));
            }
        }
    }
}

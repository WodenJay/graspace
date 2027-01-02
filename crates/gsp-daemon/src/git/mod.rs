mod changes;
mod command;
mod conflicts;
pub(crate) use command::Git;
mod details;
mod history;
mod patch;

use gsp_core::{Details, Diff, FileChange, Graph, Selection};
use std::{
    io,
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

struct Entry<K, V> {
    key: K,
    value: V,
    started: Instant,
}

struct Worker<K, V> {
    current: Option<Entry<K, V>>,
    worker: Option<thread::JoinHandle<Entry<K, V>>>,
}

impl<K, V> Default for Worker<K, V> {
    fn default() -> Self {
        Self {
            current: None,
            worker: None,
        }
    }
}

impl<K: PartialEq + Send + 'static, V: Send + 'static> Worker<K, V> {
    fn poll(
        &mut self,
        key: K,
        read: impl FnOnce(command::Git, &K) -> V + Send + 'static,
    ) -> Option<&V> {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            self.current = self.worker.take()?.join().ok();
        }
        let entry = self.current.as_ref().filter(|e| e.key == key);
        if self.worker.is_none()
            && entry.is_none_or(|e| e.started.elapsed() >= Duration::from_secs(2))
        {
            self.worker = Some(thread::spawn(move || {
                let started = Instant::now();
                let value = read(command::Git(started + Duration::from_secs(12)), &key);
                Entry {
                    key,
                    value,
                    started,
                }
            }));
        }
        entry.map(|e| &e.value)
    }
}

type DetailKey = (PathBuf, Selection, Arc<Graph>);

#[derive(Default)]
pub struct Cache {
    graph: Worker<(PathBuf, usize), Arc<Graph>>,
    displayed: Option<(PathBuf, Arc<Graph>)>,
    files: Worker<DetailKey, io::Result<Details>>,
    patch: Worker<(DetailKey, Option<PathBuf>, FileChange), io::Result<Diff>>,
}

impl Cache {
    pub fn get(&mut self, directory: PathBuf, limit: usize) -> Option<Graph> {
        let graph = self
            .graph
            .poll((directory.clone(), limit), |git, (directory, limit)| {
                Arc::new(git.graph(directory, *limit))
            })?;
        // The window retains its rows on a transient failure. They must still
        // identify a valid selection when the user moves to another row.
        match graph.as_ref() {
            Graph::Ready(_) => self.displayed = Some((directory, graph.clone())),
            Graph::Outside => self.displayed = None,
            Graph::Failed(_) => {}
        }
        Some(graph.as_ref().clone())
    }

    pub fn diff(
        &mut self,
        directory: PathBuf,
        key: Selection,
        group: String,
        path: String,
    ) -> io::Result<Option<Diff>> {
        let entry = self
            .files
            .current
            .as_ref()
            .filter(|e| e.key.0 == directory && e.key.1 == key)
            .ok_or(io::ErrorKind::InvalidInput)?;
        let details = entry
            .value
            .as_ref()
            .map_err(|_| io::ErrorKind::InvalidInput)?;
        let owner = match &key {
            Selection::Tree(path) => Some(path.clone()),
            Selection::Commit(_) => details.owner.clone(),
        };
        let file = details
            .files
            .iter()
            .find(|f| f.group == group && f.path == path)
            .ok_or(io::ErrorKind::InvalidInput)?;
        self.patch
            .poll(
                (entry.key.clone(), owner, file.clone()),
                |git, ((dir, key, graph), owner, file)| {
                    let Graph::Ready(repo) = graph.as_ref() else {
                        unreachable!()
                    };
                    let mut patch = git.patch(dir, repo, key, file)?;
                    patch.current = Git::editor_trees(dir, &repo.trees, repo.base.as_ref())
                        .ok()
                        .and_then(|trees| {
                            trees
                                .into_iter()
                                .find(|t| owner.as_ref().map_or(t.own, |path| path == &t.path))
                                .filter(|t| t.path.join(&file.path).is_file())
                        });
                    Ok(patch)
                },
            )
            .map(|v| {
                v.as_ref()
                    .cloned()
                    .map_err(|e| io::Error::new(e.kind(), e.to_string()))
            })
            .transpose()
    }

    pub fn details(&mut self, directory: PathBuf, key: Selection) -> io::Result<Option<Details>> {
        let Some((_, graph)) = self.displayed.as_ref().filter(|(dir, _)| *dir == directory) else {
            return Ok(None);
        };
        let Graph::Ready(repo) = graph.as_ref() else {
            return Ok(None);
        };
        let valid = match &key {
            Selection::Tree(path) => repo
                .trees
                .iter()
                .any(|t| t.path == *path && (t.changes.is_some() || t.head.is_empty())),
            Selection::Commit(id) => repo.commits.iter().any(|c| c.id == *id),
        };
        if !valid {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // Key by snapshot, not its timestamp: a slow result survives identical refreshes.
        self.files
            .poll(
                (directory, key, graph.clone()),
                |git, (path, key, graph)| {
                    let Graph::Ready(repo) = graph.as_ref() else {
                        unreachable!()
                    };
                    git.details(path, repo, key)
                },
            )
            .map(|v| {
                v.as_ref()
                    .cloned()
                    .map_err(|e| io::Error::new(e.kind(), e.to_string()))
            })
            .transpose()
    }
}

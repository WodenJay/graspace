mod changes;
mod command;
mod history;

use gsp_core::Graph;
use std::{
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Cache {
    current: Option<(PathBuf, usize, Instant, Graph)>,
    worker: Option<thread::JoinHandle<(PathBuf, usize, Instant, Graph)>>,
}

impl Cache {
    pub fn get(&mut self, directory: PathBuf, limit: usize) -> Option<Graph> {
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.is_finished())
        {
            let (path, count, started, graph) = self.worker.take()?.join().ok()?;
            self.current = Some((path, count, started, graph));
        }
        let entry = self
            .current
            .as_ref()
            .filter(|(path, count, ..)| path == &directory && *count == limit);
        if self.worker.is_none()
            && entry.is_none_or(|(_, _, start, _)| start.elapsed() >= Duration::from_secs(2))
        {
            self.worker = Some(thread::spawn(move || {
                let start = Instant::now();
                let git = command::Git(start + Duration::from_secs(12));
                let graph = match git.repository(&directory, limit) {
                    Ok(repo) => Graph::Ready(repo),
                    Err(e)
                        if e.kind() == std::io::ErrorKind::NotFound
                            || e.to_string().contains("not a git repository") =>
                    {
                        Graph::Outside
                    }
                    Err(e) => Graph::Failed(e.to_string()),
                };
                (directory, limit, start, graph)
            }));
        }
        entry.map(|(_, _, _, graph)| graph.clone())
    }
}

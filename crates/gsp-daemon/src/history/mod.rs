mod index;
mod past;
mod summary;
#[cfg(test)]
mod tests;
mod usage;

use gsp_core::HistoryFolder;
use index::Index;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};
use summary::Snapshot;

// The daemon loop only reads complete snapshots. Coalesce requests during a
// scan, and don't keep walking the disk when no window is using history.
pub(super) struct History {
    usage: Arc<usage::Snapshot>,
    refresh: mpsc::SyncSender<Vec<PathBuf>>,
    snapshot: Arc<Mutex<Option<Snapshot>>>,
}

impl History {
    pub fn start(home: &Path, conversations: gsp_agents::Conversations) -> Self {
        let (refresh, requests) = mpsc::sync_channel(1);
        let snapshot = Arc::new(Mutex::new(None));
        let published = snapshot.clone();
        let cache = home.join("history-v7");
        let usage = Arc::new(usage::Snapshot::default());
        let worker = usage.clone();
        thread::spawn(move || {
            let mut index = None;
            while let Ok(directories) = requests.recv() {
                let roots = conversations.roots(directories);
                let index = index.get_or_insert_with(|| Index::load(cache.clone()));
                let changed = index.refresh(&roots, |n| worker.progress(n));
                let summary = index.summary(&roots);
                *published.lock().unwrap() = Some(summary);
                worker.update(index, changed);
                thread::sleep(Duration::from_secs(2));
            }
        });
        Self {
            refresh,
            snapshot,
            usage,
        }
    }

    pub fn usage(
        &self,
        directories: Vec<PathBuf>,
        workspaces: Vec<gsp_core::Workspace>,
    ) -> gsp_core::Usage {
        let data = self.usage.read(workspaces);
        let _ = self.refresh.try_send(directories);
        data
    }

    pub fn folders(&self, directories: Vec<PathBuf>) -> Option<Vec<HistoryFolder>> {
        let _ = self.refresh.try_send(directories);
        self.snapshot
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.folders.clone())
    }
}

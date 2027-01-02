mod index;
mod past;
mod summary;
#[cfg(test)]
mod tests;
mod usage;

use gsp_core::HistoryFolder;
use index::Index;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use summary::Snapshot;

pub(super) enum Shutdown {
    Quit,
    Upgrade,
}

enum Request {
    Refresh(Vec<PathBuf>),
    Flush {
        shutdown: Shutdown,
        reply: mpsc::Sender<io::Result<()>>,
    },
}

// The daemon loop only reads complete snapshots. Coalesce requests during a
// scan, and don't keep walking the disk when no window is using history.
pub(super) struct History {
    conversations: Arc<Mutex<gsp_agents::Conversations>>,
    usage: Arc<usage::Snapshot>,
    requests: mpsc::SyncSender<Request>,
    snapshot: Arc<Mutex<Option<Snapshot>>>,
}

impl History {
    pub fn start(home: &Path, conversations: gsp_agents::Conversations) -> io::Result<Self> {
        Self::with_intervals(
            home,
            conversations,
            Duration::from_secs(2),
            Duration::from_secs(300),
            Duration::from_secs(120),
        )
    }

    fn with_intervals(
        home: &Path,
        conversations: gsp_agents::Conversations,
        scan: Duration,
        save: Duration,
        idle: Duration,
    ) -> io::Result<Self> {
        // Startup must fail before announcing the daemon if history is unreadable.
        let mut index = Index::load(home)?;
        let (requests, rx) = mpsc::sync_channel(1);
        let snapshot = Arc::new(Mutex::new(None));
        let published = snapshot.clone();
        let usage = Arc::new(usage::Snapshot::default());
        let conversations = Arc::new(Mutex::new(conversations));
        let followed = conversations.clone();
        let worker = usage.clone();
        thread::spawn(move || {
            let mut next_scan = Instant::now();
            let mut next_save = next_scan;
            let mut pending = None;
            loop {
                let delay = if pending.is_some() {
                    next_scan.saturating_duration_since(Instant::now())
                } else {
                    idle
                };
                match rx.recv_timeout(delay) {
                    Ok(Request::Refresh(directories)) => {
                        pending = Some(directories);
                        if Instant::now() < next_scan {
                            continue;
                        }
                    }
                    Ok(Request::Flush { shutdown, reply }) => {
                        // No deferred scan may run after the handover acknowledgement.
                        pending = None;
                        let result = match shutdown {
                            Shutdown::Upgrade => index.save().and_then(|()| index.check_file()),
                            Shutdown::Quit => index.save(),
                        };
                        let _ = reply.send(result);
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                let Some(directories) = pending.take() else {
                    let _ = index.release();
                    continue;
                };
                let current = followed.lock().unwrap().clone();
                let roots = current.roots(directories);
                let Ok(changed) = index.refresh(&roots, |n| worker.progress(n)) else {
                    next_scan = Instant::now() + scan;
                    continue;
                };
                if Instant::now() >= next_save {
                    let _ = index.save();
                    next_save = Instant::now() + save;
                }
                let summary = index.summary(&roots);
                *published.lock().unwrap() = Some(summary);
                worker.update(&index, changed);
                next_scan = Instant::now() + scan;
            }
        });
        Ok(Self {
            conversations,
            requests,
            snapshot,
            usage,
        })
    }

    pub fn follow(&self, conversations: gsp_agents::Conversations) {
        *self.conversations.lock().unwrap() = conversations;
    }

    fn refresh(&self, directories: Vec<PathBuf>) {
        let _ = self.requests.try_send(Request::Refresh(directories));
    }

    pub fn flush(&self, shutdown: Shutdown) -> io::Result<()> {
        let (reply, result) = mpsc::channel();
        self.requests
            .send(Request::Flush { shutdown, reply })
            .map_err(io::Error::other)?;
        result.recv().map_err(io::Error::other)?
    }

    pub fn usage(
        &self,
        directories: Vec<PathBuf>,
        workspaces: Vec<gsp_core::Workspace>,
    ) -> gsp_core::Usage {
        let data = self.usage.read(workspaces);
        self.refresh(directories);
        data
    }

    pub fn folders(&self, directories: Vec<PathBuf>) -> Option<Vec<HistoryFolder>> {
        self.refresh(directories);
        self.snapshot
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.folders.clone())
    }
}

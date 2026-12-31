mod index;
mod past;
mod record;

use gsp_core::HistoryFolder;
use index::Index;
use jiff::{Timestamp, Zoned};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

// The daemon loop only reads complete snapshots. Coalesce requests during a
// scan, and don't keep walking the disk when no window is using history.
pub(super) struct History {
    refresh: mpsc::SyncSender<()>,
    snapshot: Arc<Mutex<Option<Snapshot>>>,
}

impl History {
    pub fn start(home: &Path) -> Self {
        let (refresh, requests) = mpsc::sync_channel(1);
        let snapshot = Arc::new(Mutex::new(None));
        let worker = snapshot.clone();
        let cache = home.join("history-v1");
        thread::spawn(move || {
            let mut index = None;
            while requests.recv().is_ok() {
                let index = index.get_or_insert_with(|| Index::load(cache.clone()));
                index.refresh();
                let result = summarize(index);
                *worker.lock().unwrap() = Some(result);
                thread::sleep(Duration::from_secs(2));
            }
        });
        Self { refresh, snapshot }
    }

    pub fn folders(&self) -> Option<Vec<HistoryFolder>> {
        let _ = self.refresh.try_send(());
        self.snapshot
            .lock()
            .unwrap()
            .as_ref()
            .map(|s| s.folders.clone())
    }
}

struct Snapshot {
    folders: Vec<HistoryFolder>,
    past: past::Past,
}

fn summarize(index: &Index) -> Snapshot {
    let mut past = past::Past::default();
    let today = Zoned::now();
    let mut folders = HashMap::new();
    let mut directories = HashMap::new();
    for record in index.conversations().filter(|c| !c.subagent) {
        let key = directories
            .entry(&record.directory)
            .or_insert_with(|| crate::records::directory_key(&record.directory).ok());
        let Some(key) = key else { continue };
        past.add(key, record);
        let folder = folders.entry(key.clone()).or_insert_with(|| HistoryFolder {
            directory: record.directory.clone(),
            last_used: record.last_used,
            count: 0,
            activity: vec![0; 84],
        });
        folder.count += 1;
        if record.last_used > folder.last_used {
            folder.last_used = record.last_used;
            folder.directory.clone_from(&record.directory);
        }
        let Ok(start) = Timestamp::from_millisecond(record.started) else {
            continue;
        };
        let day = start.to_zoned(today.time_zone().clone()).date();
        let ago = day.until(today.date()).unwrap().get_days();
        if (0..84).contains(&ago) {
            folder.activity[83 - ago as usize] += 1;
        }
    }
    let mut folders: Vec<_> = folders.into_values().collect();
    folders.sort_by(|a, b| {
        b.last_used
            .cmp(&a.last_used)
            .then(a.directory.cmp(&b.directory))
    });
    past.sort();
    Snapshot { folders, past }
}

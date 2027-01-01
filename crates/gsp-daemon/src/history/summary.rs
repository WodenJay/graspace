use super::{index::Index, past::Past};
use gsp_core::HistoryFolder;
use jiff::{Timestamp, Zoned};
use std::collections::HashMap;

pub(super) struct Snapshot {
    pub folders: Vec<HistoryFolder>,
    pub past: Past,
}

impl Index {
    pub fn summary(&self, roots: &gsp_agents::HistoryRoots) -> Snapshot {
        let mut past = Past::default();
        let today = Zoned::now();
        let mut folders = HashMap::new();
        let mut directories = HashMap::new();
        for record in self.resumable(roots) {
            let key = directories
                .entry(&record.directory)
                .or_insert_with(|| crate::records::directory_key(&record.directory).ok());
            let Some(key) = key else { continue };
            past.add(key, record);
            let folder = folders.entry(key.clone()).or_insert_with(|| HistoryFolder {
                directory: record.directory.clone(),
                last_used: record.last_used,
                count: 0,
                activity: vec![0; HistoryFolder::ACTIVITY_DAYS],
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
            if let Ok(days) = usize::try_from(ago)
                && let Some(count) = folder.activity.iter_mut().rev().nth(days)
            {
                *count += 1;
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
}

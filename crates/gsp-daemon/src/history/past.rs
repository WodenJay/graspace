use super::History;
use gsp_agents::Conversation;
use gsp_core::PastConversation;
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct Past(HashMap<PathBuf, Vec<(PathBuf, PastConversation)>>);

impl Past {
    pub fn add(&mut self, key: &Path, record: &Conversation) {
        self.0.entry(key.to_owned()).or_default().push((
            record.directory.clone(),
            PastConversation {
                kind: record.kind,
                id: record.id.clone(),
                title: record.title.clone(),
                last_used: record.last_used,
            },
        ));
    }

    pub fn sort(&mut self) {
        for rows in self.0.values_mut() {
            rows.sort_by(|(_, a), (_, b)| b.last_used.cmp(&a.last_used).then(a.id.cmp(&b.id)));
        }
    }
}

impl History {
    pub fn find(
        &self,
        key: &Path,
        kind: gsp_core::AgentKind,
        id: &str,
    ) -> Option<(PathBuf, PastConversation)> {
        let snapshot = self.snapshot.lock().unwrap();
        snapshot
            .as_ref()?
            .past
            .0
            .get(key)?
            .iter()
            .find(|(_, row)| row.kind == kind && row.id == id)
            .cloned()
    }

    pub fn conversations(
        &self,
        directories: Vec<PathBuf>,
        directory: &Path,
        removed: &BTreeSet<(gsp_core::AgentKind, String)>,
    ) -> Option<Vec<PastConversation>> {
        let _ = self.refresh.try_send(directories);
        let Ok(key) = crate::records::directory_key(directory) else {
            return Some(Vec::new());
        };
        let snapshot = self.snapshot.lock().unwrap();
        let rows = snapshot.as_ref()?.past.0.get(&key);
        Some(
            rows.into_iter()
                .flatten()
                .filter(|(_, row)| !removed.contains(&(row.kind, row.id.clone())))
                .map(|(_, row)| row.clone())
                .collect(),
        )
    }
}

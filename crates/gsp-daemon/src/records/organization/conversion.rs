//! GSP11 kept Playground outside the list, and archived IDs beside it.
//! Postcard records fields by position, including the nested workspace fields.
use super::*;
use std::path::PathBuf;

#[derive(Deserialize)]
struct Legacy {
    removed: BTreeSet<(gsp_core::AgentKind, String)>,
    pending: Option<Pending>,
    last_workspace: u64,
    last_session: u64,
    labels: BTreeMap<u64, Label>,
    workspaces: Vec<(u64, PathBuf, String)>,
    selected_workspace: Option<u64>,
    archived_workspaces: BTreeSet<u64>,
    playground_folded: bool,
    playground_directory: Option<PathBuf>,
    archived: BTreeSet<u64>,
    updated: BTreeMap<u64, u64>,
    selected: Option<u64>,
    completed: BTreeMap<u64, Completion>,
}

impl Organization {
    pub(in crate::records) fn convert(payload: &[u8]) -> std::io::Result<(Vec<Session>, Self)> {
        let (rows, old): (_, Legacy) = crate::storage::decode(payload)?;
        let mut workspaces = Self::new().workspaces;
        let temporary_playground = old.playground_directory.is_none();
        if let Some(directory) = old.playground_directory {
            workspaces[0].directory = directory;
        }
        workspaces[0].folded = old.playground_folded;
        workspaces.extend(
            old.workspaces
                .into_iter()
                .map(|(id, directory, name)| Workspace {
                    id,
                    directory,
                    name,
                    folded: false,
                    archived: old.archived_workspaces.contains(&id),
                }),
        );
        Ok((
            rows,
            Self {
                removed: old.removed,
                pending: old.pending,
                last_workspace: old.last_workspace,
                last_session: old.last_session,
                labels: old.labels,
                workspaces,
                selected_workspace: old.selected_workspace,
                temporary_playground,
                archived: old.archived,
                updated: old.updated,
                selected: old.selected,
                completed: old.completed,
            },
        ))
    }
}

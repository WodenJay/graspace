//! GSP11 kept Playground outside the list, and archived IDs beside it.
//! Postcard records fields by position, so none of these layouts may change.
use super::*;
use gsp_core::{Agent, AgentKind, Launch};
use std::path::PathBuf;

#[derive(Deserialize)]
struct OldSession {
    id: u64,
    workspace_id: u64,
    workspace: PathBuf,
    terminal: String,
    agent: Option<OldAgent>,
}

#[derive(Deserialize)]
struct OldAgent {
    kind: u8,
    title: Option<String>,
    launch: OldLaunch,
    duplicate: Option<u64>,
    conversation: Option<String>,
    restricted: bool,
    reporter: Option<u32>,
    unverified: bool,
}

#[derive(Deserialize)]
enum OldLaunch {
    Direct,
    InShell(u32),
}

#[derive(Deserialize)]
struct OldLabel {
    name: Option<String>,
    pinned: bool,
}

#[derive(Deserialize)]
struct OldCompletion {
    turn: u64,
    read_at: Option<u64>,
}

#[derive(Deserialize)]
struct Legacy {
    removed: BTreeSet<(u8, String)>,
    pending: Option<OldSession>,
    last_workspace: u64,
    last_session: u64,
    labels: BTreeMap<u64, OldLabel>,
    workspaces: Vec<(u64, PathBuf, String)>,
    selected_workspace: Option<u64>,
    archived_workspaces: BTreeSet<u64>,
    playground_folded: bool,
    playground_directory: Option<PathBuf>,
    archived: BTreeSet<u64>,
    updated: BTreeMap<u64, u64>,
    selected: Option<u64>,
    completed: BTreeMap<u64, OldCompletion>,
}

impl From<OldSession> for Session {
    fn from(old: OldSession) -> Self {
        Self {
            id: old.id,
            workspace_id: old.workspace_id,
            workspace: old.workspace,
            terminal: old.terminal,
            agent: old.agent.map(|agent| Agent {
                kind: AgentKind(agent.kind),
                title: agent.title,
                launch: match agent.launch {
                    OldLaunch::Direct => Launch::Direct,
                    OldLaunch::InShell(pid) => Launch::InShell(pid),
                },
                duplicate: agent.duplicate,
                conversation: agent.conversation,
                restricted: agent.restricted,
                reporter: agent.reporter,
                unverified: agent.unverified,
            }),
        }
    }
}

impl Organization {
    pub(in crate::records) fn convert(payload: &[u8]) -> std::io::Result<(Vec<Session>, Self)> {
        let (rows, old): (Vec<OldSession>, Legacy) = crate::storage::decode(payload)?;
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
            rows.into_iter().map(Session::from).collect(),
            Self {
                removed: old
                    .removed
                    .into_iter()
                    .map(|(kind, id)| (AgentKind(kind), id))
                    .collect(),
                pending: old.pending.map(|row| Pending {
                    row: row.into(),
                    until: Instant::now(),
                }),
                last_workspace: old.last_workspace,
                last_session: old.last_session,
                labels: old
                    .labels
                    .into_iter()
                    .map(|(id, OldLabel { name, pinned })| (id, Label { name, pinned }))
                    .collect(),
                workspaces,
                selected_workspace: old.selected_workspace,
                temporary_playground,
                archived: old.archived,
                updated: old.updated,
                selected: old.selected,
                completed: old
                    .completed
                    .into_iter()
                    .map(|(id, OldCompletion { turn, read_at })| (id, Completion { turn, read_at }))
                    .collect(),
            },
        ))
    }
}

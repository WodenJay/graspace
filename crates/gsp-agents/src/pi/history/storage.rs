use std::{
    collections::HashMap,
    env, fs,
    path::{Component, Path, PathBuf},
};

/// pi's conversations on this computer. Listing never leaves known folders;
/// opening a conversation by id may follow a confirmed report further.
#[derive(Clone, Default)]
pub struct Conversations {
    /// Overrides every settings file.
    sessions: Option<PathBuf>,
    agent: Option<PathBuf>,
    home: Option<PathBuf>,
}

fn setting(dir: &Path) -> Option<PathBuf> {
    let bytes = fs::read(dir.join("settings.json")).ok()?;
    let settings: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some(settings["sessionDir"].as_str()?.into())
}

impl Conversations {
    pub fn from_env() -> Self {
        let variable = |name| {
            crate::environment::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        Self {
            sessions: variable("PI_CODING_AGENT_SESSION_DIR"),
            agent: variable("PI_CODING_AGENT_DIR"),
            home: env::home_dir(),
        }
    }

    /// Ignores the environment, for tests.
    pub fn in_agent_directory(agent: PathBuf) -> Self {
        Self {
            agent: Some(agent),
            ..Default::default()
        }
    }

    // pi resolves relative settings against its launch cwd, not settings.json.
    fn resolve(&self, path: &Path, cwd: Option<&Path>) -> Option<PathBuf> {
        let path = if let Ok(rest) = path.strip_prefix("~") {
            self.home.as_ref()?.join(rest)
        } else if path.is_absolute() {
            path.to_owned()
        } else {
            cwd?.join(path)
        };
        let mut normalized = PathBuf::new();
        for component in path.components() {
            if component == Component::ParentDir {
                normalized.pop();
            } else {
                normalized.push(component);
            }
        }
        normalized.is_absolute().then_some(normalized)
    }

    fn agent(&self, cwd: Option<&Path>) -> Option<PathBuf> {
        match &self.agent {
            Some(path) => self.resolve(path, cwd),
            None => Some(self.home.as_ref()?.join(".pi/agent")),
        }
    }

    pub(super) fn storage(&self, cwd: Option<&Path>) -> Option<Storage> {
        let custom = self
            .sessions
            .clone()
            .or_else(|| setting(&cwd?.join(".pi")))
            .or_else(|| setting(&self.agent(cwd)?));
        if let Some(path) = custom.filter(|p| !p.as_os_str().is_empty()) {
            return Some(Storage::Flat(self.resolve(&path, cwd)?));
        }
        Some(Storage::Buckets(self.agent(cwd)?.join("sessions")))
    }

    // pi echoes configured storage flags before --session. Never use a reported
    // path for I/O or silently drop unrelated launch restrictions.
    pub(super) fn standard_args(&self, storage: &Storage, cwd: &Path, mut args: &[String]) -> bool {
        if let [flag, path, rest @ ..] = args
            && flag == "--agent-dir"
            && self.agent(Some(cwd)).as_deref() == Some(Path::new(path))
        {
            args = rest;
        }
        if let [flag, path, rest @ ..] = args
            && flag == "--session-dir"
            && let Storage::Flat(dir) = storage
            && self.resolve(Path::new(path), Some(cwd)).as_ref() == Some(dir)
        {
            args = rest;
        }
        matches!(args, [flag, _] if flag == "--session")
    }

    /// Only inspects project settings in `directories`, which must be known
    /// workspaces and sessions. Headers found while indexing must not direct a
    /// scan to another filesystem.
    pub fn roots(&self, directories: Vec<PathBuf>) -> HistoryRoots {
        let mut projects = HashMap::<PathBuf, Storage>::new();
        for cwd in directories {
            if projects.contains_key(&cwd) {
                continue;
            }
            let resolved = dunce::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone());
            if let Some(storage) = projects
                .get(&resolved)
                .cloned()
                .or_else(|| self.storage(Some(&resolved)))
            {
                projects.insert(resolved, storage.clone());
                projects.insert(cwd, storage);
            }
        }
        HistoryRoots {
            global: self.storage(None),
            projects,
            // Preserve nested history under the environment override. A project
            // setting may point at a whole workspace, not just pi files.
            restrict_flat: self.sessions.is_none(),
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Storage {
    Flat(PathBuf),
    Buckets(PathBuf),
}

impl Storage {
    pub(super) fn directory(&self, cwd: &Path) -> Option<PathBuf> {
        match self {
            Self::Flat(dir) => Some(dir.clone()),
            Self::Buckets(root) => {
                let cwd = cwd.to_str()?;
                let key = cwd
                    .strip_prefix(['/', '\\'])
                    .unwrap_or(cwd)
                    .replace(['/', '\\', ':'], "-");
                Some(root.join(format!("--{key}--")))
            }
        }
    }
}

pub struct HistoryRoots {
    global: Option<Storage>,
    projects: HashMap<PathBuf, Storage>,
    restrict_flat: bool,
}

impl HistoryRoots {
    /// Each directory to scan, and whether to skip folders that are not pi's.
    pub(super) fn directories(&self) -> HashMap<PathBuf, bool> {
        let mut roots = HashMap::new();
        for storage in self.global.iter().chain(self.projects.values()) {
            let (dir, restricted) = match storage {
                Storage::Flat(dir) => (dir, self.restrict_flat),
                Storage::Buckets(dir) => (dir, false),
            };
            *roots.entry(dir.clone()).or_insert(true) &= restricted;
        }
        roots
    }

    pub(super) fn directory(&self, cwd: &Path) -> Option<PathBuf> {
        self.projects
            .get(cwd)
            .or(self.global.as_ref())?
            .directory(cwd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::History;
    use crate::Transcripts;
    use serde_json::json;
    use std::collections::BTreeMap;

    fn write(dir: &Path, id: &str, cwd: &Path) {
        fs::create_dir_all(dir).unwrap();
        let header = json!({"type":"session","id":id,"cwd":cwd,"timestamp":"2026-01-02T11:00:00Z"});
        fs::write(dir.join(format!("{id}.jsonl")), header.to_string()).unwrap();
    }

    fn configure(dir: &Path, sessions: &str) {
        fs::create_dir_all(dir).unwrap();
        let settings = json!({"sessionDir":sessions}).to_string();
        fs::write(dir.join("settings.json"), settings).unwrap();
    }

    /// Each listed conversation, with whether a user can resume it.
    fn list(pi: &Conversations, cwd: &Path) -> BTreeMap<String, bool> {
        let roots = pi.roots(vec![cwd.to_owned()]);
        let mut found = BTreeMap::new();
        roots.visit(|path, _, _, subagent| {
            let record = roots.read(&path, subagent).unwrap().unwrap();
            let resumable = roots.resumable(&path, &record);
            assert!(found.insert(record.id, resumable).is_none(), "{path:?}");
        });
        found
    }

    #[test]
    fn every_listed_conversation_opens_wherever_pi_keeps_them() {
        for setting in ["default", "environment", "global", "project"] {
            let home = tempfile::tempdir().unwrap();
            // pi names its folders after the resolved path.
            let home = dunce::canonicalize(home.path()).unwrap();
            let cwd = home.join("work");
            fs::create_dir(&cwd).unwrap();
            let mut pi = Conversations {
                sessions: None,
                agent: Some(home.join("agent")),
                home: Some(home.clone()),
            };
            let root = match setting {
                "environment" => {
                    configure(&home.join("agent"), "ignored");
                    configure(&cwd.join(".pi"), "ignored");
                    pi.sessions = Some("custom".into());
                    cwd.join("custom")
                }
                "global" => {
                    pi.agent = None;
                    configure(&home.join(".pi/agent"), "~/custom");
                    home.join("custom")
                }
                "project" => {
                    configure(&home.join("agent"), "~/ignored");
                    // The global scan must not mistake the project for a subagent.
                    configure(&cwd.join(".pi"), "../ignored/subagents/project");
                    home.join("ignored/subagents/project")
                }
                _ => pi.storage(None).unwrap().directory(&cwd).unwrap(),
            };
            write(&root, "one", &cwd);
            write(&root.join("subagents"), "child", &cwd);
            write(&root.join("old"), "nested", &cwd);
            write(&home.join("agent/sessions"), "misplaced", &cwd);

            let found = list(&pi, &cwd);
            assert!(found["one"], "{setting}");
            assert!(!found["child"], "{setting}");
            // Only folders that hold nothing but conversations are searched.
            let searched = matches!(setting, "default" | "environment");
            assert_eq!(found.contains_key("nested"), searched, "{setting}");
            assert_ne!(found.get("misplaced"), Some(&true), "{setting}");
            for id in ["one", "child", "nested", "misplaced"] {
                assert_eq!(
                    pi.resume(&mut cwd.clone(), id).is_ok(),
                    id == "one",
                    "{setting} {id}"
                );
            }
        }
    }

    #[test]
    fn a_folder_reached_by_two_settings_is_listed_once() {
        let home = tempfile::tempdir().unwrap();
        let cwd = home.path().join("work");
        let pi = Conversations::in_agent_directory(home.path().join("agent"));
        let sessions = home.path().join("agent/sessions");
        configure(&cwd.join(".pi"), sessions.to_str().unwrap());
        write(&sessions, "flat", &cwd);
        write(
            &sessions.join("--other--"),
            "bucket",
            &home.path().join("other"),
        );
        assert_eq!(list(&pi, &cwd).len(), 2);
    }
}

use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Component, Path, PathBuf},
};

fn variable(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

// pi resolves relative settings against its launch cwd, not settings.json.
fn resolve(path: &Path, cwd: Option<&Path>) -> Option<PathBuf> {
    let path = if let Ok(rest) = path.strip_prefix("~") {
        env::home_dir()?.join(rest)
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

fn setting(dir: &Path) -> Option<PathBuf> {
    let bytes = fs::read(dir.join("settings.json")).ok()?;
    let settings: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some(settings["sessionDir"].as_str()?.into())
}

fn agent(cwd: Option<&Path>) -> Option<PathBuf> {
    match variable("PI_CODING_AGENT_DIR") {
        Some(path) => resolve(&path, cwd),
        None => Some(env::home_dir()?.join(".pi/agent")),
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
pub(super) enum Storage {
    Flat(PathBuf),
    Buckets(PathBuf),
}

impl Storage {
    fn load(cwd: Option<&Path>) -> Option<Self> {
        let custom = variable("PI_CODING_AGENT_SESSION_DIR")
            .or_else(|| setting(&cwd?.join(".pi")))
            .or_else(|| setting(&agent(cwd)?));
        if let Some(path) = custom.filter(|p| !p.as_os_str().is_empty()) {
            return Some(Self::Flat(resolve(&path, cwd)?));
        }
        Some(Self::Buckets(agent(cwd)?.join("sessions")))
    }

    fn directory(&self, cwd: &Path) -> Option<PathBuf> {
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

pub(super) fn directory(cwd: &Path) -> Option<PathBuf> {
    Storage::load(Some(cwd))?.directory(cwd)
}

// pi echoes configured storage flags before --session. Never use a reported
// path for I/O or silently drop unrelated launch restrictions.
pub(in crate::pi) fn standard_args(cwd: &Path, mut args: &[String]) -> bool {
    if let [flag, path, rest @ ..] = args
        && flag == "--agent-dir"
        && agent(Some(cwd)).as_deref() == Some(Path::new(path))
    {
        args = rest;
    }
    if let [flag, path, rest @ ..] = args
        && flag == "--session-dir"
        && let Some(Storage::Flat(dir)) = Storage::load(Some(cwd))
        && resolve(Path::new(path), Some(cwd)).as_ref() == Some(&dir)
    {
        args = rest;
    }
    matches!(args, [flag, _] if flag == "--session")
}

// Only inspect project settings for known workspaces and sessions. Headers
// found while indexing must not direct a scan to another filesystem.
pub struct HistoryRoots {
    global: Option<Storage>,
    projects: HashMap<PathBuf, Storage>,
}

impl HistoryRoots {
    pub fn new(directories: Vec<PathBuf>) -> Self {
        let mut projects = HashMap::<PathBuf, Storage>::new();
        for cwd in directories {
            if projects.contains_key(&cwd) {
                continue;
            }
            let resolved = dunce::canonicalize(&cwd).unwrap_or_else(|_| cwd.clone());
            if let Some(storage) = projects
                .get(&resolved)
                .cloned()
                .or_else(|| Storage::load(Some(&resolved)))
            {
                projects.insert(resolved, storage.clone());
                projects.insert(cwd, storage);
            }
        }
        Self {
            global: Storage::load(None),
            projects,
        }
    }

    pub(super) fn roots(&self) -> HashSet<&Storage> {
        self.global.iter().chain(self.projects.values()).collect()
    }

    pub(super) fn directory(&self, cwd: &Path) -> Option<PathBuf> {
        self.projects
            .get(cwd)
            .or(self.global.as_ref())?
            .directory(cwd)
    }
}

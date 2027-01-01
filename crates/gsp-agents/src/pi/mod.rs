mod history;
mod preview;
pub use history::{Conversation, Event, Messages, visit_history};
mod resume;
use super::{Adapter, Report};
use gsp_core::Failure;
use std::{env, io, path::PathBuf};

pub struct Pi;
impl Adapter for Pi {
    fn parse(&self, osc: &str, workspace: &std::path::Path) -> Option<super::Report> {
        if let Some(body) = osc.strip_prefix("7577;") {
            return resume::parse(body, workspace);
        }
        let title = osc.strip_prefix("0;π - ")?;
        if title.trim().is_empty() || title.chars().any(char::is_control) {
            return None;
        }
        // A title may follow cd or /resume. Its folder is display text only.
        let known = workspace.file_name().and_then(|dir| dir.to_str());
        let parts = known
            .and_then(|dir| Some((title.strip_suffix(dir)?.strip_suffix(" - ")?, dir)))
            .or_else(|| title.rsplit_once(" - "));
        let name = if known == Some(title) {
            None
        } else if let Some((name, dir)) = parts {
            let name = name.trim();
            if name.is_empty() || dir.is_empty() {
                return None;
            }
            Some(name.chars().take(160).collect())
        } else {
            None
        };
        Some(super::Report::Title(name))
    }
    fn status(&self, state: &str) -> gsp_core::Status {
        use gsp_core::Status;
        match state {
            "working" => Status::Working,
            "blocked" | "error" | "failed" => Status::Blocked,
            "done" => Status::Done,
            _ => Status::None,
        }
    }
    fn logo(&self) -> &'static [u8] {
        include_bytes!("logo.svg")
    }
    fn name(&self) -> &'static str {
        "pi"
    }
    fn resume<'a>(&self, workspace: &std::path::Path, id: &'a str) -> io::Result<[&'a str; 2]> {
        if !resume::valid(id) || history::open(workspace, id).is_none() {
            return Err(Failure::ConversationNotFound.into());
        }
        Ok(["--session", id])
    }
    fn launcher(&self) -> io::Result<PathBuf> {
        #[cfg(windows)]
        let suffixes = env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .map(str::to_ascii_lowercase)
            .filter(|s| matches!(s.as_str(), ".exe" | ".cmd" | ".bat" | ".com"))
            .collect::<Vec<_>>();
        #[cfg(unix)]
        let suffixes = [""];
        for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|dir| dir.is_absolute())
        {
            for suffix in &suffixes {
                let path = dir.join(format!("pi{suffix}"));
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if !path
                        .metadata()
                        .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
                    {
                        continue;
                    }
                }
                if path.is_file() {
                    return Ok(path);
                }
            }
        }
        Err(Failure::AgentNotFound.into())
    }
}

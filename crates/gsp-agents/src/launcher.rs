use gsp_core::Failure;
use std::{env, io, path::PathBuf};

pub(super) fn find(command: &str) -> io::Result<PathBuf> {
    #[cfg(windows)]
    let suffixes = env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
        .split(';')
        .map(str::to_ascii_lowercase)
        .filter(|s| matches!(s.as_str(), ".exe" | ".cmd" | ".bat" | ".com"))
        .collect::<Vec<_>>();
    #[cfg(unix)]
    let suffixes = [""];
    for dir in env::split_paths(&crate::environment::var_os("PATH").unwrap_or_default())
        .filter(|dir| dir.is_absolute())
    {
        for suffix in &suffixes {
            let path = dir.join(format!("{command}{suffix}"));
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

mod legacy;

use super::{Client, save};
use gsp_core::{Reply, Request, Settings};
use std::{
    env, io,
    path::{Path, PathBuf},
};

pub fn shells() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(windows)]
    {
        let path = env::var_os("PATH").unwrap_or_default();
        for name in [
            "pwsh.exe",
            "powershell.exe",
            "cmd.exe",
            "wsl.exe",
            "nu.exe",
            "bash.exe",
        ] {
            if let Some(program) = env::split_paths(&path)
                .map(|dir| dir.join(name))
                .find(|p| p.is_absolute() && p.is_file())
            {
                paths.push(program);
            }
        }
        for (base, suffix) in [
            ("ProgramFiles", "Git/bin/bash.exe"),
            ("LOCALAPPDATA", "Programs/Git/bin/bash.exe"),
        ] {
            if let Some(root) = env::var_os(base) {
                let path = PathBuf::from(root).join(suffix);
                if path.is_absolute() && path.is_file() && !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
    }
    #[cfg(unix)]
    {
        let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
        for path in env::var_os("SHELL")
            .map(PathBuf::from)
            .into_iter()
            .chain(listed.lines().map(PathBuf::from))
            .chain([PathBuf::from("/bin/sh")])
        {
            if executable(&path) && !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths
}

impl Client {
    pub fn shells(&self) -> io::Result<Vec<PathBuf>> {
        match self.request(Request::Shells)? {
            Reply::Shells(paths) => Ok(paths),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn settings(&self) -> io::Result<Settings> {
        match self.request(Request::Settings)? {
            Reply::Settings(value) => Ok(value),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    pub fn set_settings(&self, value: &Settings) -> io::Result<()> {
        match self.request(Request::SetSettings(value.clone()))? {
            Reply::Updated => Ok(()),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

/// Settings are JSON objects with fields by name, so adding one needs no new format.
/// Increase this only when earlier values must be converted, and keep their reader.
const FORMAT: &[u8] = b"GSP-settings-5:";

pub fn load(home: &Path) -> io::Result<Settings> {
    Ok(crate::storage::load(&home.join("settings"), |bytes| {
        // The manual rollback fixture models a replacement missing a reader.
        #[cfg(feature = "upgrade-fixture")]
        if env::var("GSP_TEST_UPGRADE").as_deref() == Ok("manual") && bytes.starts_with(FORMAT) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let value = match bytes.strip_prefix(FORMAT) {
            Some(fields) if fields.starts_with(b"{") => serde_json::from_slice(fields)?,
            // Serde would also take a list of values by position.
            Some(_) => return Err(io::ErrorKind::InvalidData.into()),
            None => legacy::read(bytes)?,
        };
        // A configured shell can have been uninstalled since the last run.
        if !valid(&value) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(value)
    })?
    .unwrap_or_default())
}

/// Whether this can be chosen as the shell.
pub fn executable(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
}

fn valid(value: &Settings) -> bool {
    (8..=32).contains(&value.font_size)
        && !value.font.trim().is_empty()
        && (8..=32).contains(&value.editor_font_size)
        && !value.editor_font.trim().is_empty()
        && !value.dark_theme.light()
        && value.light_theme.light()
}

pub fn store(home: &Path, saved: &Settings, value: &Settings) -> io::Result<()> {
    // Every change sends all settings, so a shell uninstalled since it was chosen comes along.
    let unusable =
        value.shell != saved.shell && value.shell.as_ref().is_some_and(|p| !executable(p));
    if unusable || !valid(value) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let bytes = [FORMAT, &serde_json::to_vec(value)?].concat();
    save(&home.join("settings"), bytes)
}

#[cfg(test)]
mod tests;

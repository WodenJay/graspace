use super::{Client, save};
use gsp_core::{Reply, Request, Settings};
use std::{
    env, fs, io,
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
        let listed = fs::read_to_string("/etc/shells").unwrap_or_default();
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

pub fn load(home: &Path) -> io::Result<Settings> {
    match fs::read(home.join("settings")) {
        Ok(bytes) => match postcard::from_bytes(&bytes) {
            Err(postcard::Error::DeserializeUnexpectedEnd) => {
                // Older settings end after theme or the New button preference.
                let ((shell, font, font_size, scheme, theme), tail) =
                    postcard::take_from_bytes(&bytes).map_err(io::Error::other)?;
                let new_button = if tail.is_empty() {
                    Settings::default().new_button
                } else {
                    postcard::from_bytes(tail).map_err(io::Error::other)?
                };
                Ok(Settings {
                    shell,
                    font,
                    font_size,
                    scheme,
                    theme,
                    new_button,
                    ..Settings::default()
                })
            }
            value => value.map_err(io::Error::other),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(e),
    }
}

fn executable(path: &Path) -> bool {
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

pub fn store(home: &Path, value: &Settings) -> io::Result<()> {
    if value.shell.as_ref().is_some_and(|p| !executable(p))
        || !(8..=32).contains(&value.font_size)
        || value.font.trim().is_empty()
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    save(
        &home.join("settings"),
        postcard::to_stdvec(value).map_err(io::Error::other)?,
    )
}

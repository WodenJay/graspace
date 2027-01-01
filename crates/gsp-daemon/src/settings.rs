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

const FORMAT: &[u8] = b"GSP-settings-4:";

pub fn load(home: &Path) -> io::Result<Settings> {
    Ok(crate::storage::load(&home.join("settings"), |bytes| {
        // The manual rollback fixture models a replacement missing a reader.
        #[cfg(feature = "upgrade-fixture")]
        if env::var("GSP_TEST_UPGRADE").as_deref() == Ok("manual") && bytes.starts_with(FORMAT) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let value = match bytes.strip_prefix(FORMAT) {
            Some(payload) => crate::storage::decode(payload)?,
            None => legacy(bytes)?,
        };
        // A configured shell can have been uninstalled since the last run.
        if !valid(&value) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(value)
    })?
    .unwrap_or_default())
}

fn legacy(bytes: &[u8]) -> io::Result<Settings> {
    use gsp_core::{AgentKind, ColorMode, NewButton, Theme};
    // Format 1 tagged the v0.3.0 payload. Each subsequent version appended a bool.
    let (bytes, notification_sounds, copy_on_select) =
        if let Some(payload) = bytes.strip_prefix(b"GSP-settings-3:") {
            let (rest, flags) = payload
                .split_last_chunk::<2>()
                .ok_or(io::ErrorKind::InvalidData)?;
            let [sounds, copy] = crate::storage::decode(flags)?;
            (rest, sounds, copy)
        } else if let Some(payload) = bytes.strip_prefix(b"GSP-settings-2:") {
            let (rest, sound) = payload
                .split_last_chunk::<1>()
                .ok_or(io::ErrorKind::InvalidData)?;
            (rest, crate::storage::decode(sound)?, true)
        } else {
            (
                bytes.strip_prefix(b"GSP-settings-1:").unwrap_or(bytes),
                true,
                true,
            )
        };
    #[derive(serde::Deserialize)]
    enum Button {
        Unset,
        Agent(u8),
        Terminal,
    }
    let (shell, font, font_size, mode, dark, light, button, notifications): (
        Option<PathBuf>,
        String,
        u8,
        u32,
        u32,
        u32,
        Button,
        bool,
    ) = crate::storage::decode(bytes)?;
    let theme = |index: u32| {
        [
            Theme::Dark,
            Theme::Light,
            Theme::CodeDark,
            Theme::CodeLight,
            Theme::OneDark,
            Theme::Dracula,
            Theme::TokyoNight,
            Theme::Catppuccin,
            Theme::Gruvbox,
            Theme::Nord,
            Theme::GithubDark,
            Theme::GithubLight,
        ]
        .get(index as usize)
        .copied()
        .ok_or(io::ErrorKind::InvalidData)
    };
    Ok(Settings {
        shell,
        font,
        font_size,
        notifications,
        notification_sounds,
        copy_on_select,
        color_mode: match mode {
            0 => ColorMode::System,
            1 => ColorMode::Dark,
            2 => ColorMode::Light,
            _ => return Err(io::ErrorKind::InvalidData.into()),
        },
        dark_theme: theme(dark)?,
        light_theme: theme(light)?,
        new_buttons: [
            match button {
                Button::Unset => NewButton::Unset,
                Button::Agent(kind) => NewButton::Agent(AgentKind(kind)),
                Button::Terminal => NewButton::Terminal,
            },
            NewButton::Unset,
        ],
    })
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

fn valid(value: &Settings) -> bool {
    (8..=32).contains(&value.font_size)
        && !value.font.trim().is_empty()
        && !value.dark_theme.light()
        && value.light_theme.light()
}

pub fn store(home: &Path, value: &Settings) -> io::Result<()> {
    if value.shell.as_ref().is_some_and(|p| !executable(p)) || !valid(value) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    save(
        &home.join("settings"),
        crate::storage::encode(FORMAT, value)?,
    )
}

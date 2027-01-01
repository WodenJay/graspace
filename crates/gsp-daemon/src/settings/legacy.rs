//! Formats up to 4 saved values by position. Their layouts must never change.
use gsp_core::{AgentKind, ColorMode, NewButton, Settings, Theme};
use serde::{Deserialize, de::DeserializeOwned};
use std::{io, path::PathBuf};

#[derive(Deserialize)]
enum Button {
    Unset,
    Agent(u8),
    Terminal,
}

pub fn read(bytes: &[u8]) -> io::Result<Settings> {
    // v0.3.0 wrote no prefix. Format 1 only added one.
    let (version, mut bytes) = [
        (4, b"GSP-settings-4:"),
        (3, b"GSP-settings-3:"),
        (2, b"GSP-settings-2:"),
        (1, b"GSP-settings-1:"),
    ]
    .into_iter()
    .find_map(|(version, tag)| Some((version, bytes.strip_prefix(tag)?)))
    .unwrap_or((1, bytes));
    let from = &mut bytes;
    // A setting added later has no value here and takes its default.
    #[allow(clippy::needless_update)]
    let settings = Settings {
        shell: take::<Option<PathBuf>>(from)?,
        font: take(from)?,
        font_size: take(from)?,
        color_mode: match take::<u32>(from)? {
            0 => ColorMode::System,
            1 => ColorMode::Dark,
            2 => ColorMode::Light,
            _ => return Err(io::ErrorKind::InvalidData.into()),
        },
        dark_theme: theme(take(from)?)?,
        light_theme: theme(take(from)?)?,
        new_buttons: [
            button(take(from)?),
            if version >= 4 {
                button(take(from)?)
            } else {
                NewButton::Unset
            },
        ],
        notifications: take(from)?,
        notification_sounds: version < 2 || take(from)?,
        copy_on_select: version < 3 || take(from)?,
        ..Settings::default()
    };
    if !bytes.is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(settings)
}

fn take<T: DeserializeOwned>(bytes: &mut &[u8]) -> io::Result<T> {
    let (value, rest) = postcard::take_from_bytes(bytes).map_err(io::Error::other)?;
    *bytes = rest;
    Ok(value)
}

fn button(saved: Button) -> NewButton {
    match saved {
        Button::Unset => NewButton::Unset,
        Button::Agent(kind) => NewButton::Agent(AgentKind(kind)),
        Button::Terminal => NewButton::Terminal,
    }
}

fn theme(index: u32) -> io::Result<Theme> {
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
    .ok_or_else(|| io::ErrorKind::InvalidData.into())
}

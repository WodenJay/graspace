use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NewButton {
    Agent,
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scheme {
    FollowTheme,
    Dark,
    Light,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub shell: Option<std::path::PathBuf>,
    pub font: String,
    pub font_size: u8,
    pub scheme: Scheme,
    pub theme: Theme,
    pub new_button: NewButton,
    pub notifications: bool,
}

impl Settings {
    pub const BUNDLED_FONT: &str = "JetBrainsMono Nerd Font Mono";

    pub fn light_terminal(&self) -> bool {
        match self.scheme {
            Scheme::FollowTheme => self.theme == Theme::Light,
            Scheme::Dark => false,
            Scheme::Light => true,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shell: None,
            font: Self::BUNDLED_FONT.into(),
            font_size: 13,
            scheme: Scheme::FollowTheme,
            theme: Theme::Dark,
            new_button: NewButton::Agent,
            notifications: true,
        }
    }
}

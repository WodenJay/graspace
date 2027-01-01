use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NewButton {
    Unset,
    Agent(crate::AgentKind),
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    Light,
    CodeDark,
    CodeLight,
    OneDark,
    Dracula,
    TokyoNight,
    Catppuccin,
    Gruvbox,
    Nord,
    GithubDark,
    GithubLight,
}
impl Theme {
    pub const ALL: [Self; 12] = [
        Self::Dark,
        Self::Light,
        Self::CodeDark,
        Self::CodeLight,
        Self::OneDark,
        Self::Dracula,
        Self::TokyoNight,
        Self::Catppuccin,
        Self::Gruvbox,
        Self::Nord,
        Self::GithubDark,
        Self::GithubLight,
    ];
    pub fn light(self) -> bool {
        matches!(self, Self::Light | Self::CodeLight | Self::GithubLight)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "Graspace Dark",
            Self::Light => "Graspace Light",
            Self::CodeDark => "VS Code Dark Modern",
            Self::CodeLight => "VS Code Light Modern",
            Self::OneDark => "One Dark",
            Self::Dracula => "Dracula",
            Self::TokyoNight => "Tokyo Night",
            Self::Catppuccin => "Catppuccin",
            Self::Gruvbox => "Gruvbox",
            Self::Nord => "Nord",
            Self::GithubDark => "GitHub Dark",
            Self::GithubLight => "GitHub Light",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorMode {
    System,
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoSave {
    Off,
    OnFocusChange,
    AfterDelay,
}

// The daemon saves these by name: a file from before a setting existed takes its
// default, and one from a later version is refused so that saving cannot drop a value.
// Renaming a field, theme or other choice therefore needs a conversion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub shell: Option<std::path::PathBuf>,
    pub font: String,
    pub font_size: u8,
    pub color_mode: ColorMode,
    pub dark_theme: Theme,
    pub light_theme: Theme,
    pub new_buttons: [NewButton; 2],
    pub notifications: bool,
    pub notification_sounds: bool,
    pub copy_on_select: bool,
    pub editor_font: String,
    pub editor_font_size: u8,
    pub word_wrap: bool,
    pub auto_save: AutoSave,
}

impl Settings {
    pub const BUNDLED_FONT: &str = "JetBrainsMono Nerd Font Mono";

    pub fn active_theme(&self, system_light: bool) -> Theme {
        match self.color_mode {
            ColorMode::Light => self.light_theme,
            ColorMode::System if system_light => self.light_theme,
            _ => self.dark_theme,
        }
    }
}

#[test]
fn system_switches_between_independent_choices() {
    let mut settings = Settings {
        dark_theme: Theme::Nord,
        light_theme: Theme::GithubLight,
        ..Settings::default()
    };
    assert_eq!(settings.active_theme(false), Theme::Nord);
    assert_eq!(settings.active_theme(true), Theme::GithubLight);
    settings.color_mode = ColorMode::Light;
    assert_eq!(settings.active_theme(false), Theme::GithubLight);
    settings.color_mode = ColorMode::Dark;
    assert_eq!(settings.active_theme(true), Theme::Nord);
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            shell: None,
            font: Self::BUNDLED_FONT.into(),
            font_size: 13,
            color_mode: ColorMode::System,
            dark_theme: Theme::Dark,
            light_theme: Theme::Light,
            new_buttons: [NewButton::Unset; 2],
            notifications: true,
            notification_sounds: true,
            copy_on_select: true,
            editor_font: Self::BUNDLED_FONT.into(),
            editor_font_size: 13,
            word_wrap: false,
            auto_save: AutoSave::Off,
        }
    }
}

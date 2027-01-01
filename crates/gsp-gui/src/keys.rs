//! Decides what keys and pasted content mean to a pane.
use gpui_kit::{App, ClipboardEntry, ClipboardItem, KeyDownEvent, Keystroke, Modifiers};
use gsp_terminal::KeyPress;

pub(crate) fn command(mods: Modifiers) -> bool {
    command_for(mods, cfg!(target_os = "macos"))
}

pub(crate) fn shortcut_modifiers(key: &Keystroke, macos: bool) -> bool {
    // macOS reserves Command+Tab for switching apps.
    let use_command = macos && !key.key.eq_ignore_ascii_case("tab");
    command_for(key.modifiers, use_command) && !key.modifiers.alt
}

fn command_for(mods: Modifiers, use_command: bool) -> bool {
    if use_command {
        mods.platform && !mods.control
    } else {
        mods.control && !mods.platform
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Platform<'a> {
    /// Carries the keyboard layout.
    Mac(&'a str),
    Other,
}

impl<'a> Platform<'a> {
    pub fn current(layout: &'a str) -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac(layout)
        } else {
            Self::Other
        }
    }

    /// Printable text has one owner: native text input, including dead keys and AltGr.
    fn types(self, key: &Keystroke) -> bool {
        if key.modifiers.control || key.modifiers.platform {
            return false;
        }
        if key.modifiers.alt {
            // US layouts conventionally use Option as Alt (e.g. Alt+B, not ∫).
            // Other layouts need native Option translations, including dead keys.
            return !matches!(
                self,
                Self::Other
                    | Self::Mac(
                        "com.apple.keylayout.US"
                            | "com.apple.keylayout.USInternational"
                            | "com.apple.keylayout.ABC"
                    )
            ) && key.key_char.as_deref().is_some_and(|text| {
                text != key.key && !text.is_empty() && !text.contains(char::is_control)
            });
        }
        key.key_char.is_some() || key.key == "space" || key.key.chars().count() == 1
    }
}

pub(crate) fn layout(cx: &App) -> String {
    cx.keyboard_layout().id().to_owned()
}

/// What decides where input goes.
#[derive(Clone, Copy, Default)]
pub(crate) struct State {
    pub live: bool,
    pub finding: bool,
    /// An input method holds unfinished text.
    pub composing: bool,
    pub running_agent: bool,
}

impl State {
    /// Find works on ended output too.
    pub fn accepts_text(self) -> bool {
        (self.live || self.finding) && !self.composing
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Act {
    /// Left to the window and to native text input.
    Pass,
    /// Kept from the terminal, without any effect.
    Ignore,
    Copy,
    Paste,
    Zoom(f32),
    OpenFind,
    CloseFind,
    EraseFind,
    StepFind {
        back: bool,
    },
    Send(KeyPress),
}

pub(crate) fn key(event: &KeyDownEvent, state: State, platform: Platform) -> Act {
    if event.prefer_character_input || state.composing {
        return Act::Pass;
    }
    let key = &event.keystroke;
    let (name, mods) = (key.key.as_str(), key.modifiers);
    let macos = matches!(platform, Platform::Mac(_));
    let shortcut = command_for(mods, macos) && !mods.alt;
    if shortcut {
        match name {
            "c" if !mods.shift => return Act::Copy,
            "f" | "F" if mods.shift => return Act::OpenFind,
            "=" | "+" => return Act::Zoom(1.),
            "-" => return Act::Zoom(-1.),
            "v" if !mods.shift && state.accepts_text() => return Act::Paste,
            _ => (),
        }
    }
    if state.finding {
        return match name {
            "escape" => Act::CloseFind,
            "enter" => Act::StepFind { back: mods.shift },
            "backspace" => Act::EraseFind,
            // No terminal shortcut competes for Option here.
            _ if platform.types(key)
                || macos && key.key_char.is_some() && !mods.control && !mods.platform =>
            {
                Act::Pass
            }
            _ => Act::Ignore,
        };
    }
    if !state.live
        || mods.platform
        || platform.types(key)
        || shortcut_modifiers(key, macos)
            && (name == "tab" || mods.shift && matches!(name, "n" | "p" | "b"))
    {
        return Act::Pass;
    }
    Act::Send(KeyPress {
        key: name.into(),
        shift: mods.shift,
        control: mods.control,
        alt: mods.alt,
    })
}

#[derive(Debug, PartialEq)]
pub(crate) enum Pasted {
    Find(String),
    Text(String),
    /// Ask the agent to read the image from the clipboard itself.
    Image,
    Nothing,
}

pub(crate) fn paste(item: &ClipboardItem, state: State) -> Pasted {
    if !state.accepts_text() {
        return Pasted::Nothing;
    }
    // Spreadsheets can include a bitmap alongside the copied cells.
    match item.text().filter(|text| !text.is_empty()) {
        Some(text) if state.finding => Pasted::Find(text),
        Some(text) => Pasted::Text(text),
        None if state.running_agent
            && !state.finding
            && item
                .entries()
                .iter()
                .any(|entry| matches!(entry, ClipboardEntry::Image(_))) =>
        {
            Pasted::Image
        }
        None => Pasted::Nothing,
    }
}

/// Counts unsent characters without retaining them. Empty returns and selection
/// keys should not move a session in the activity list.
#[derive(Default)]
pub(crate) struct Draft(usize);

impl Draft {
    pub fn text(&mut self, text: &str) {
        self.0 += text.trim().chars().count();
    }

    pub fn image(&mut self) {
        self.0 += 1;
    }

    /// True if the key submits a line.
    pub fn key(&mut self, key: &KeyPress) -> bool {
        match key.key.as_str() {
            "enter" if !key.shift && !key.control && !key.alt => {
                return std::mem::take(&mut self.0) > 0;
            }
            "escape" => self.0 = 0,
            "c" | "u" if key.control => self.0 = 0,
            "backspace" | "delete" => self.0 = self.0.saturating_sub(1),
            _ => (),
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const US: Platform = Platform::Mac("com.apple.keylayout.US");
    const GERMAN: Platform = Platform::Mac("com.apple.keylayout.German");
    const LIVE: State = State {
        live: true,
        finding: false,
        composing: false,
        running_agent: false,
    };
    const FINDING: State = State {
        finding: true,
        ..LIVE
    };
    const ENDED: State = State {
        live: false,
        ..LIVE
    };

    fn press(keys: &'static str, state: State, platform: Platform) -> Act {
        let event = KeyDownEvent {
            keystroke: Keystroke::parse(keys).unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        key(&event, state, platform)
    }

    fn sent(key: &str, mods: &str) -> Act {
        Act::Send(KeyPress {
            key: key.into(),
            shift: mods.contains('s'),
            control: mods.contains('c'),
            alt: mods.contains('a'),
        })
    }

    #[test]
    fn find_pastes_even_after_the_session_ended() {
        let ended = State {
            live: false,
            ..FINDING
        };
        for (platform, keys) in [(Platform::Other, "ctrl-v"), (US, "cmd-v")] {
            for state in [LIVE, FINDING, ended] {
                assert_eq!(press(keys, state, platform), Act::Paste);
            }
            assert_eq!(press(keys, ENDED, platform), Act::Pass);
        }
        let text = ClipboardItem::new_string("row".into());
        assert_eq!(paste(&text, ended), Pasted::Find("row".into()));
        assert_eq!(paste(&text, LIVE), Pasted::Text("row".into()));
        assert_eq!(paste(&text, ENDED), Pasted::Nothing);
    }

    #[test]
    fn find_keeps_every_key_from_the_terminal() {
        for (keys, act) in [
            ("escape", Act::CloseFind),
            ("enter", Act::StepFind { back: false }),
            ("shift-enter", Act::StepFind { back: true }),
            ("backspace", Act::EraseFind),
            ("a", Act::Pass),
            ("space", Act::Pass),
            ("up", Act::Ignore),
            ("alt-b", Act::Ignore),
            ("ctrl-d", Act::Ignore),
            ("ctrl-shift-v", Act::Ignore),
        ] {
            assert_eq!(press(keys, FINDING, Platform::Other), act, "{keys}");
        }
        let option = "alt-b->∫";
        assert_eq!(press(option, FINDING, US), Act::Pass);
        assert_eq!(press(option, LIVE, US), sent("b", "a"));
    }

    #[test]
    fn the_terminal_gets_keys_the_window_does_not_use() {
        for (keys, platform, act) in [
            ("ctrl-c", Platform::Other, Act::Copy),
            ("cmd-c", US, Act::Copy),
            ("ctrl-c", US, sent("c", "c")),
            ("ctrl-v", US, sent("v", "c")),
            ("ctrl-d", Platform::Other, sent("d", "c")),
            ("shift-tab", Platform::Other, sent("tab", "s")),
            ("ctrl-tab", Platform::Other, Act::Pass),
            ("ctrl-tab", US, Act::Pass),
            ("ctrl-shift-n", Platform::Other, Act::Pass),
            ("cmd-w", US, Act::Pass),
            ("a", US, Act::Pass),
            ("up", Platform::Other, sent("up", "")),
            ("ctrl-=", Platform::Other, Act::Zoom(1.)),
            ("cmd--", US, Act::Zoom(-1.)),
            ("ctrl-shift-f", Platform::Other, Act::OpenFind),
        ] {
            assert_eq!(press(keys, LIVE, platform), act, "{keys}");
        }
        for (keys, act) in [("up", Act::Pass), ("ctrl-c", Act::Copy)] {
            assert_eq!(press(keys, ENDED, Platform::Other), act, "{keys}");
        }
        let composing = State {
            composing: true,
            ..LIVE
        };
        assert_eq!(press("enter", composing, Platform::Other), Act::Pass);
    }

    #[test]
    fn the_command_key_never_mixes_with_control() {
        let (ctrl, cmd) = (Modifiers::control(), Modifiers::command());
        for macos in [true, false] {
            assert_eq!(command_for(ctrl, macos), !macos);
            assert_eq!(command_for(cmd, macos), macos);
            assert!(!command_for(ctrl | cmd, macos));
        }
    }

    #[test]
    fn session_switching_uses_control_even_on_macos() {
        let shortcut = |keys, macos| shortcut_modifiers(&Keystroke::parse(keys).unwrap(), macos);
        for macos in [true, false] {
            assert!(shortcut("ctrl-tab", macos));
            assert!(shortcut("ctrl-shift-tab", macos));
            for keys in [
                "tab",
                "shift-tab",
                "cmd-tab",
                "cmd-shift-tab",
                "ctrl-alt-tab",
                "ctrl-cmd-tab",
            ] {
                assert!(!shortcut(keys, macos), "{keys}");
            }
            assert_eq!(shortcut("cmd-shift-n", macos), macos);
            assert_eq!(shortcut("ctrl-shift-n", macos), !macos);
        }
    }

    #[test]
    fn option_types_layout_characters_without_losing_alt_shortcuts() {
        let alt = |name: &str, text: Option<&str>| Keystroke {
            modifiers: Modifiers::alt(),
            key: name.into(),
            key_char: text.map(Into::into),
        };
        // GPUI folds Shift+7 into "/" on German keyboards.
        for (name, text) in [
            ("l", "@"),
            ("5", "["),
            ("8", "{"),
            ("7", "|"),
            ("/", "\\"),
            ("e", "€"),
        ] {
            assert!(GERMAN.types(&alt(name, Some(text))));
            assert!(!Platform::Other.types(&alt(name, Some(text))));
        }
        let b = alt("b", Some("∫"));
        assert!(!US.types(&b));
        assert!(!Platform::Mac("com.apple.keylayout.ABC").types(&b));
        assert!(!GERMAN.types(&alt("left", None)));
    }

    #[test]
    fn only_a_line_with_text_counts_as_submitted() {
        let key = |name: &str, mods: &str| match sent(name, mods) {
            Act::Send(key) => key,
            _ => unreachable!(),
        };
        let mut draft = Draft::default();
        assert!(!draft.key(&key("enter", "")));
        draft.text("  \n");
        assert!(!draft.key(&key("enter", "")));
        draft.text("ls");
        assert!(!draft.key(&key("enter", "s")));
        assert!(draft.key(&key("enter", "")));
        assert!(!draft.key(&key("enter", "")), "already sent");
        for (name, mods) in [("escape", ""), ("c", "c"), ("u", "c"), ("backspace", "")] {
            draft.text("x");
            draft.key(&key(name, mods));
            assert!(!draft.key(&key("enter", "")), "{name}");
        }
        draft.image();
        assert!(draft.key(&key("enter", "")));
    }
}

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
        // On macOS, Return and Tab carry control characters that native input never delivers.
        key.key_char
            .as_deref()
            .is_some_and(|text| !text.contains(char::is_control))
            || key.key == "space"
            || key.key.chars().count() == 1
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

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Quoting {
    Unix,
    PowerShell,
    Cmd,
}

impl Quoting {
    pub fn configured(settings: &gsp_core::Settings) -> Self {
        if !cfg!(windows) {
            Self::Unix
        } else if settings
            .shell
            .as_deref()
            .and_then(|p| p.file_name())
            .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
        {
            Self::Cmd
        } else {
            Self::PowerShell
        }
    }
}

pub(crate) fn paste(item: &ClipboardItem, state: State, shell: Quoting) -> Pasted {
    if !state.accepts_text() {
        return Pasted::Nothing;
    }
    // Finder adds the bare file names as text, so the paths come first.
    if !state.finding
        && let Some(paths) = file_paths(item, shell)
    {
        return Pasted::Text(paths);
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

/// Copied files as shell words, which agents also read as paths.
fn file_paths(item: &ClipboardItem, shell: Quoting) -> Option<String> {
    let words: Vec<_> = item
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(files) => Some(files.paths()),
            _ => None,
        })
        .flatten()
        .map(|path| quote(&path.to_string_lossy(), shell))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

fn quote(path: &str, shell: Quoting) -> String {
    let windows = shell != Quoting::Unix;
    let plain = |c: char| c.is_alphanumeric() || "/._-+:".contains(c) || windows && c == '\\';
    if path.chars().all(plain) {
        return path.into();
    }
    if !windows {
        return format!("'{}'", path.replace('\'', r"'\''"));
    }
    // cmd only understands double quotes, but PowerShell expands `$` and backticks
    // inside them. It also treats curly quotes as straight ones.
    if shell == Quoting::Cmd || !path.contains(['$', '`', '“', '”', '„']) {
        return format!("\"{path}\"");
    }
    let mut word = String::from("'");
    for c in path.chars() {
        word.push(c);
        if matches!(c, '\'' | '‘' | '’' | '‚' | '‛') {
            word.push(c);
        }
    }
    word + "'"
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::ExternalPaths;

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
        assert_eq!(
            paste(&text, ended, Quoting::Unix),
            Pasted::Find("row".into())
        );
        assert_eq!(
            paste(&text, LIVE, Quoting::Unix),
            Pasted::Text("row".into())
        );
        assert_eq!(paste(&text, ENDED, Quoting::Unix), Pasted::Nothing);
    }

    #[test]
    fn copied_files_paste_as_full_paths_a_shell_can_read() {
        let pasted = |files: &[&str], names: Option<&str>, shell| {
            let files = files.iter().map(Into::into).collect();
            let mut entries = vec![ClipboardEntry::ExternalPaths(ExternalPaths(files))];
            entries.extend(names.map(|text| ClipboardEntry::from(text.to_owned())));
            match paste(&ClipboardItem { entries }, LIVE, shell) {
                Pasted::Text(text) => text,
                other => panic!("{other:?}"),
            }
        };
        for (files, expected) in [
            (
                &[r"C:\docs\My Spec.pdf", r"C:\docs\b.png"][..],
                r#""C:\docs\My Spec.pdf" C:\docs\b.png"#,
            ),
            (&[r"\\nas\文档\b.png"], r"\\nas\文档\b.png"),
            (&[r"C:\it's.txt"], r#""C:\it's.txt""#),
            // PowerShell expands `$` and ends a string at a curly quote.
            (&[r"C:\$it's.txt"], r"'C:\$it''s.txt'"),
            (&[r"C:\“it’s”.txt"], r"'C:\“it’’s”.txt'"),
        ] {
            assert_eq!(pasted(files, None, Quoting::PowerShell), expected);
        }
        assert_eq!(
            pasted(&[r"C:\My $Project\a.txt"], None, Quoting::Cmd),
            r#""C:\My $Project\a.txt""#
        );
        // Finder adds the bare file names as text.
        assert_eq!(
            pasted(
                &["/docs/My Spec.pdf", "/docs/b.png"],
                Some("My Spec.pdf\nb.png"),
                Quoting::Unix
            ),
            "'/docs/My Spec.pdf' /docs/b.png"
        );
        assert_eq!(
            pasted(&[r"/it's $5\.txt"], None, Quoting::Unix),
            r"'/it'\''s $5\.txt'"
        );
        // Nothing in Find needs quotes.
        let file =
            ClipboardEntry::ExternalPaths(ExternalPaths(vec![r"C:\My Spec.pdf".into()].into()));
        assert_eq!(
            paste(&file.into(), FINDING, Quoting::PowerShell),
            Pasted::Find(r"C:\My Spec.pdf".into())
        );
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
            // GPUI macOS reports these keys with control characters as text.
            ("enter->\n", US, sent("enter", "")),
            ("shift-enter->\n", GERMAN, sent("enter", "s")),
            ("tab->\t", US, sent("tab", "")),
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
}

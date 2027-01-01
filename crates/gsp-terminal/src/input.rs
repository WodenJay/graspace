use crate::{Mode, Result, Screen};
use libghostty_vt::key::{Action, Encoder, Event, Key, Mods, OptionAsAlt};

#[derive(Debug, Default, PartialEq)]
pub struct KeyPress {
    pub key: String,
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
}

impl Screen {
    pub fn paste(&self, text: String) -> Result<Vec<u8>> {
        let bracketed = self.terminal.mode(Mode::BRACKETED_PASTE)?;
        // Ghostty translates LF to CR without collapsing Windows line endings.
        let mut data = text.replace("\r\n", "\n").into_bytes();
        let mut bytes = vec![0; data.len() + b"\x1b[200~\x1b[201~".len()];
        let written = libghostty_vt::paste::encode(&mut data, bracketed, &mut bytes)?;
        bytes.truncate(written);
        Ok(bytes)
    }

    pub fn key(&self, press: KeyPress) -> Result<Vec<u8>> {
        let mut mods = Mods::empty();
        mods.set(Mods::CTRL, press.control);
        mods.set(Mods::ALT, press.alt);
        mods.set(Mods::SHIFT, press.shift);
        // Ghostty omits Tab, CR and Escape from its legacy Ctrl table.
        // Only disambiguate these keys when the program requests it.
        if press.control
            && !press.shift
            && matches!(press.key.as_str(), "i" | "m" | "[")
            && self.terminal.kitty_keyboard_flags()?.is_empty()
        {
            let byte = press.key.as_bytes()[0] & 0x1f;
            return Ok(if press.alt {
                vec![0x1b, byte]
            } else {
                vec![byte]
            });
        }
        let mut event = Event::new()?;
        let key = match press.key.as_str() {
            "enter" if mods == Mods::SHIFT => return Ok(b"\x1b[13;2u".to_vec()),
            "enter" => Key::Enter,
            "tab" => Key::Tab,
            "backspace" => Key::Backspace,
            "escape" => Key::Escape,
            "up" => Key::ArrowUp,
            "down" => Key::ArrowDown,
            "left" => Key::ArrowLeft,
            "right" => Key::ArrowRight,
            "home" => Key::Home,
            "end" => Key::End,
            "delete" => Key::Delete,
            "insert" => Key::Insert,
            "pageup" => Key::PageUp,
            "pagedown" => Key::PageDown,
            "f1" => Key::F1,
            "f2" => Key::F2,
            "f3" => Key::F3,
            "f4" => Key::F4,
            "f5" => Key::F5,
            "f6" => Key::F6,
            "f7" => Key::F7,
            "f8" => Key::F8,
            "f9" => Key::F9,
            "f10" => Key::F10,
            "f11" => Key::F11,
            "f12" => Key::F12,
            name => {
                let text = if name == "space" { " " } else { name };
                let mut chars = text.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    return Ok(Vec::new());
                };
                event.set_unshifted_codepoint(c);
                event.set_utf8(Some(if press.shift {
                    text.to_uppercase()
                } else {
                    text.to_owned()
                }));
                Key::Unidentified
            }
        };
        event.set_key(key).set_action(Action::Press).set_mods(mods);
        let mut bytes = Vec::new();
        Encoder::new()?
            .set_options_from_terminal(&self.terminal)
            // Loading terminal modes resets Option to text input on macOS.
            .set_macos_option_as_alt(OptionAsAlt::True)
            .set_alt_esc_prefix(true)
            .encode_to_vec(&event, &mut bytes)?;
        Ok(bytes)
    }
}

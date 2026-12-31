use gsp_terminal::{KeyPress, Screen};

#[test]
fn programs_receive_modified_keys_and_application_cursor_sequences() {
    let mut screen = Screen::new(12, 3).unwrap();
    for (key, shift, control, alt, expected) in [
        ("enter", true, false, false, "\x1b[13;2u"),
        ("tab", true, false, false, "\x1b[Z"),
        ("tab", false, false, false, "\t"),
        ("escape", false, false, false, "\x1b"),
        ("c", false, true, false, "\x03"),
        ("v", false, true, false, "\x16"),
        ("[", false, true, false, "\x1b"),
        ("\\", false, true, false, "\x1c"),
        ("]", false, true, false, "\x1d"),
        ("^", false, true, false, "\x1e"),
        ("_", false, true, false, "\x1f"),
        ("space", false, true, false, "\0"),
        ("?", false, true, false, "\x7f"),
        ("b", true, false, true, "\x1bB"),
        ("b", false, true, true, "\x1b\x02"),
        ("b", false, false, true, "\x1bb"),
        ("left", false, true, false, "\x1b[1;5D"),
        ("up", false, false, false, "\x1b[A"),
        ("i", false, true, false, "\t"),
        ("m", false, true, false, "\r"),
        ("[", false, true, true, "\x1b\x1b"),
    ] {
        let press = KeyPress {
            key: key.into(),
            shift,
            control,
            alt,
        };
        assert_eq!(screen.key(press).unwrap(), expected.as_bytes(), "{key}");
    }
    screen.write(b"\x1b[?1h");
    assert_eq!(
        screen
            .key(KeyPress {
                key: "up".into(),
                ..Default::default()
            })
            .unwrap(),
        b"\x1bOA"
    );
}

#[test]
fn kitty_mode_disambiguates_ctrl_keys_from_escape_tab_and_enter() {
    let mut screen = Screen::new(12, 3).unwrap();
    screen.write(b"\x1b[>1u");
    for (key, expected) in [
        ("[", "\x1b[91;5u"),
        ("i", "\x1b[105;5u"),
        ("m", "\x1b[109;5u"),
    ] {
        let press = KeyPress {
            key: key.into(),
            control: true,
            ..Default::default()
        };
        assert_eq!(screen.key(press).unwrap(), expected.as_bytes(), "{key}");
    }
}

#[test]
fn hidden_cursor_still_anchors_text_input() {
    let mut screen = Screen::new(12, 3).unwrap();
    screen.write(b"\x1b[?25l\x1b[2;5H");
    let frame = screen.frame().unwrap().unwrap();
    assert!(frame.cursor.is_none());
    assert_eq!(frame.input_position, Some((4, 1)));
}

#[test]
fn paste_follows_the_programs_mode_even_between_frames() {
    let mut screen = Screen::new(12, 3).unwrap();
    screen.write(b"\x1b[?2004h");
    assert_eq!(
        screen.paste("你好\nworld".into()).unwrap(),
        "\x1b[200~你好\nworld\x1b[201~".as_bytes()
    );
    screen.write(b"\x1b[?2004l");
    assert_eq!(screen.paste("one\r\ntwo".into()).unwrap(), b"one\rtwo");
}

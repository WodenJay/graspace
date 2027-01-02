use gsp_terminal::{MouseAction, MouseButton, MouseMods, Screen};

#[test]
fn pi_png_survives_chunking_and_replacement_without_reupload() {
    let mut screen = Screen::new(20, 5).unwrap();
    screen.resize(20, 5, 8, 21).unwrap();
    for byte in b"\x1b_Ga=T,f=100,q=2,C=1,c=4,r=1,i=7,m=1;iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAA\x1b\\\x1b_Gm=0;DklEQVR4nGP4z8DwHwQBEPgD/U6VwW8AAAAASUVORK5CYII=\x1b\\" {
        screen.write(&[*byte]);
    }
    let frame = screen.frame().unwrap().unwrap();
    let image = &frame.images[0];
    assert_eq!(image.width, 32);
    let pixels = [0, 0, 255, 255, 0, 255, 0, 255];
    assert_eq!(image.take_bgra().unwrap(), pixels);
    assert!(image.clone().take_bgra().is_none());
    screen.write(b"\x1b_Ga=d,d=a,q=2\x1b\\");
    assert!(screen.frame().unwrap().unwrap().images.is_empty());
    screen.write(b"\x1b_Ga=p,i=7,c=4,r=1,q=2\x1b\\");
    let frame = screen.frame().unwrap().unwrap();
    assert_eq!(frame.images.len(), 1);
    assert_eq!(frame.images[0].take_bgra().unwrap(), pixels);
}

#[test]
fn applications_get_the_requested_tracking_protocol() {
    let mut screen = Screen::new(20, 5).unwrap();
    screen.resize(20, 5, 8, 21).unwrap();
    let click = |screen: &mut Screen| {
        screen
            .mouse(
                MouseAction::Press,
                Some(MouseButton::Left),
                MouseMods::empty(),
                16.,
                21.,
            )
            .unwrap()
    };
    assert!(click(&mut screen).is_none());
    screen.write(b"\x1b[?1003h\x1b[?1006h");
    assert_eq!(click(&mut screen).unwrap(), b"\x1b[<0;3;2M");
    assert_eq!(
        screen
            .mouse(MouseAction::Motion, None, MouseMods::empty(), 24., 21.)
            .unwrap()
            .unwrap(),
        b"\x1b[<35;4;2M"
    );
    screen.write(b"\x1b[?1003l");
    assert!(click(&mut screen).is_none());
}

#[test]
fn file_paths_follow_wraps_and_keep_quoted_spaces() {
    let mut screen = Screen::new(16, 6).unwrap();
    screen.write(b"'a b':9:3");
    assert_eq!(screen.file_word(3, 0).unwrap().as_deref(), Some("a b:9:3"));
    screen.write(b"\x1b[2J\x1b[H");
    screen.write("Update(src/main.rs:48:3)\r\nat \"C:\\my project\\文.rs:5\".".as_bytes());
    assert_eq!(
        screen.file_word(1, 1).unwrap().as_deref(),
        Some("src/main.rs:48:3")
    );
    assert_eq!(
        screen.file_word(2, 3).unwrap().as_deref(),
        Some("C:\\my project\\文.rs:5")
    );
}

#[test]
fn links_prefer_explicit_targets_and_follow_soft_wraps() {
    let mut screen = Screen::new(11, 5).unwrap();
    screen.write("界 (https://example.org/a).\r\n\x1b]8;;https://hidden.example\x07label\x1b]8;;\x07\r\n\x1b]8;;file:///bad\x07bad".as_bytes());
    assert_eq!(
        screen.link(3, 1).unwrap().as_deref(),
        Some("https://example.org/a")
    );
    assert_eq!(
        screen.link(1, 3).unwrap().as_deref(),
        Some("https://hidden.example")
    );
    assert!(screen.link(1, 4).unwrap().is_none());
}

#[test]
fn find_steps_through_history_in_both_directions() {
    let mut screen = Screen::new(9, 2).unwrap();
    screen.write(b"ONE\r\n2\r\n3\r\none");
    assert_eq!(screen.find("one", false).unwrap(), Some((1, 2)));
    assert_eq!(screen.copy().unwrap().as_deref(), Some("one"));
    screen.find("one", false).unwrap();
    assert_eq!(screen.copy().unwrap().as_deref(), Some("ONE"));
    assert!(screen.frame().unwrap().unwrap().rows[0][0].selected);
    screen.find("one", true).unwrap();
    assert_eq!(screen.copy().unwrap().as_deref(), Some("one"));
    screen.find("missing", false).unwrap();
    assert!(screen.copy().unwrap().is_none());
}

#[test]
fn copy_joins_soft_wraps_and_preserves_wide_glyphs() {
    let mut screen = Screen::new(6, 3).unwrap();
    screen.write("a 界abcd z\r\nlast".as_bytes());
    screen.press(3, 0, 1).unwrap();
    assert!(screen.copy().unwrap().is_none());
    screen.drag(1, 1).unwrap();
    assert_eq!(screen.copy().unwrap().as_deref(), Some("界abcd"));
    assert!(screen.frame().unwrap().unwrap().rows[0][2].selected);
    screen.press(0, 1, 2).unwrap();
    assert_eq!(screen.copy().unwrap().as_deref(), Some("界abcd"));
    screen.press(0, 1, 3).unwrap();
    assert_eq!(screen.copy().unwrap().as_deref(), Some("a 界abcd z"));
    assert!(screen.frame().unwrap().unwrap().rows[0][0].selected);
    screen.press(1, 1, 1).unwrap();
    screen.drag(3, 0).unwrap();
    assert_eq!(screen.copy().unwrap().as_deref(), Some("界abcd"));
    screen.follow_input().unwrap();
    assert!(!screen.frame().unwrap().unwrap().rows[0][2].selected);
}

#[test]
fn output_keeps_the_readers_place_until_typing() {
    let mut screen = Screen::new(10, 2).unwrap();
    screen.write(b"a\r\nb\r\nc\r\nd");
    screen.scroll(-1).unwrap();
    assert_eq!(screen.frame().unwrap().unwrap().rows[0][0].text, "b");
    screen.write(b"\r\ne");
    assert_eq!(screen.frame().unwrap().unwrap().rows[0][0].text, "b");
    screen.follow_input().unwrap();
    assert_eq!(screen.frame().unwrap().unwrap().rows[1][0].text, "e");
}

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
    assert_eq!(screen.file_paths(3, 0).unwrap()[0], "a b:9:3");
    screen.write(b"\x1b[2J\x1b[H");
    screen.write("Update(src/main.rs:48:3)\r\nat \"C:\\my project\\文.rs:5\".".as_bytes());
    assert_eq!(screen.file_paths(1, 1).unwrap(), ["src/main.rs:48:3"]);
    assert_eq!(
        screen.file_paths(2, 3).unwrap()[0],
        "C:\\my project\\文.rs:5"
    );
}

#[test]
fn file_paths_fall_back_to_the_word_under_the_pointer() {
    // The caret marks the pointer.
    for (line, paths) in [
        (
            "src/^main.rs:12:fn main() {",
            &["src/main.rs:12:fn", "src/main.rs:12"][..],
        ),
        (
            "src/main.rs:^12:fn",
            &["src/main.rs:12:fn", "src/main.rs:12"],
        ),
        ("src/main.rs:12:^fn", &["src/main.rs:12:fn", "fn"]),
        (
            "C:\\^a\\b.rs:12:3:fn",
            &["C:\\a\\b.rs:12:3:fn", "C:\\a\\b.rs:12:3"],
        ),
        ("log:3:src/^a.rs:7", &["log:3:src/a.rs:7", "src/a.rs:7"]),
        (
            "The handler (see src/^main.rs for details)",
            &["see src/main.rs for details", "src/main.rs"],
        ),
        (
            "(src/main.rs, src/^lib.rs)",
            &["src/main.rs, src/lib.rs", "src/lib.rs"],
        ),
        (
            "I've updated src/^main.rs, and it's ready.",
            &["ve updated src/main.rs, and it", "src/main.rs"],
        ),
        ("I've read 'my ^file.rs'.", &["my file.rs", "file.rs"]),
        ("The bug is in src/^main.rs:10-20.", &["src/main.rs:10-20"]),
        ("see `src/^main.rs:5`", &["src/main.rs:5"]),
        (
            "修改了src/^main.rs:5，然后",
            &[
                "修改了src/main.rs:5，然后",
                "修改了src/main.rs:5",
                "src/main.rs:5",
            ],
        ),
        ("文件：src/^文.rs。", &["文件：src/文.rs。", "src/文.rs"]),
        ("a ^ b", &[]),
    ] {
        let (before, after) = line.split_once('^').unwrap();
        let mut screen = Screen::new(80, 2).unwrap();
        screen.write(format!("{before}{after}").as_bytes());
        let x = before
            .chars()
            .map(|c| if c.is_ascii() { 1 } else { 2 })
            .sum();
        assert_eq!(screen.file_paths(x, 0).unwrap(), paths, "{line}");
    }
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
fn only_the_cells_of_a_web_address_open_it() {
    let a = "https://example.com/a";
    let wiki = "https://en.wikipedia.org/wiki/Rust_(programming_language)";
    for (line, addresses) in [
        (format!("打开：{a}"), vec![(6, a)]),
        (format!("请访问{a}。"), vec![(6, a)]),
        (format!("{a}，然后登录"), vec![(0, a)]),
        (format!("“{a}”"), vec![(1, a)]),
        (
            "`http://localhost:3000`".into(),
            vec![(1, "http://localhost:3000")],
        ),
        (format!("url={a}"), vec![(4, a)]),
        (wiki.into(), vec![(0, wiki)]),
        (format!("(见{wiki})."), vec![(3, wiki)]),
        (format!("{a}(未完"), vec![(0, a)]),
        (format!("{a} b"), vec![(0, a)]),
        (
            format!("{a}、http://b.test"),
            vec![(0, a), (23, "http://b.test")],
        ),
        (
            format!("{a},http://b.test"),
            vec![(0, a), (22, "http://b.test")],
        ),
        (
            "https://a.test/?to=https://b.test".into(),
            vec![(0, "https://a.test/?to=https://b.test")],
        ),
        ("http://".into(), vec![]),
    ] {
        let mut screen = Screen::new(80, 2).unwrap();
        screen.write(line.as_bytes());
        for x in 0..80 {
            let expected = addresses
                .iter()
                .find(|(start, url)| (*start..start + url.len()).contains(&usize::from(x)))
                .map(|(_, url)| *url);
            assert_eq!(
                screen.link(x, 0).unwrap().as_deref(),
                expected,
                "column {x} of {line}"
            );
        }
    }
}

#[test]
fn web_addresses_wrap_next_to_wide_characters() {
    let mut screen = Screen::new(9, 4).unwrap();
    // The full stop needs two cells, so the last column of the third row stays blank.
    screen.write("打开：https://a.test/bcdef。完".as_bytes());
    for (x, y) in [(6, 0), (0, 1), (7, 2)] {
        assert_eq!(
            screen.link(x, y).unwrap().as_deref(),
            Some("https://a.test/bcdef"),
            "cell {x},{y}"
        );
    }
    for (x, y) in [(5, 0), (8, 2), (0, 3), (2, 3)] {
        assert!(screen.link(x, y).unwrap().is_none(), "cell {x},{y}");
    }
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

use gsp_terminal::{Screen, ScrollTarget};
use libghostty_vt::terminal::Terminal;

fn snapshot(output: &[u8]) -> Vec<u8> {
    let mut terminal = Terminal::new(20, 4).unwrap();
    terminal.set_scrollback_max_bytes(Some(20 << 20)).unwrap();
    terminal.vt_write(output);
    let mut bytes = Vec::new();
    terminal.encode_snapshot(&mut bytes).unwrap();
    bytes
}

#[test]
fn new_shell_starts_below_output_even_if_the_saved_cursor_was_homed() {
    let bytes = snapshot(b"first\r\nlast\x1b[H");
    let mut screen = Screen::from_snapshot(&bytes).unwrap();
    screen.begin_shell().unwrap();
    screen.write(b"\x1b[2J\x1b[4;1H    \x1b[Hprompt");
    let frame = screen.frame().unwrap().unwrap();
    assert_eq!(frame.input_position, Some((6, 2)));
    assert_eq!(frame.rows[0][0].text, "f");
    assert_eq!(frame.rows[1][0].text, "l");
    assert_eq!(frame.rows[2][0].text, "p");
    screen.write(b"\x1b[3J\x1b[2J\x1b[Hnew");
    screen.scroll(-10).unwrap();
    assert_eq!(screen.frame().unwrap().unwrap().rows[0][0].text, "n");
}

fn rows(screen: &mut Screen) -> Vec<String> {
    screen
        .frame()
        .unwrap()
        .unwrap()
        .rows
        .iter()
        .map(|row| row.iter().map(|cell| cell.text.as_str()).collect())
        .collect()
}

#[test]
fn scrollbar_ends_at_the_continued_prompt() {
    let mut screen = Screen::from_snapshot(&snapshot(b"a\r\nb\r\nc\r\nd\r\ne")).unwrap();
    screen.begin_shell().unwrap();
    screen.write(b">");
    let bar = screen.frame().unwrap().unwrap().scrollbar;
    assert_eq!(bar.offset, 2);
    assert_eq!(bar.max, 2);
    screen.write(b"\r\nnext\x1b[?2026h");
    let held = screen.frame().unwrap().unwrap().scrollbar;
    assert_eq!(held.max, 3);
    assert_eq!(held.offset, held.max);
    screen.write(b"\x1b[?2026l");
    screen.scroll_to(ScrollTarget::Row(1)).unwrap();
    screen.write(b"one\r\ntwo");
    assert_eq!(rows(&mut screen), ["b", "c", "d", "e"]);
    screen.scroll_to(ScrollTarget::Bottom).unwrap();
    screen.write(b"\r\nthree");
    assert_eq!(rows(&mut screen), [">", "nextone", "two", "three"]);
}

#[test]
fn scrolling_back_and_typing_follow_the_continued_prompt() {
    let mut screen = Screen::from_snapshot(&snapshot(b"a\r\nb\r\nc\r\nd\r\ne")).unwrap();
    screen.begin_shell().unwrap();
    screen.write(b">");
    assert_eq!(rows(&mut screen), ["c", "d", "e", ">"]);
    screen.scroll(-1).unwrap();
    assert_eq!(rows(&mut screen), ["b", "c", "d", "e"]);
    screen.scroll(100).unwrap();
    assert_eq!(rows(&mut screen), ["c", "d", "e", ">"]);
    screen.scroll(-100).unwrap();
    assert_eq!(rows(&mut screen), ["a", "b", "c", "d"]);
    screen.follow_input().unwrap();
    screen.write(b"\x1b[1;2H1+1\r\n2\r\n>");
    assert_eq!(rows(&mut screen), ["e", ">1+1", "2", ">"]);
}

#[test]
fn continued_output_reflows_without_losing_rows_below_the_cursor() {
    let mut screen = Screen::from_snapshot(&snapshot(b"old\r\nfirst\r\nlast\x1b[H")).unwrap();
    screen.begin_shell().unwrap();
    screen.resize(8, 6, 8, 16).unwrap();
    screen.write(b"\x1b[2J\x1b[H>ls\r\nfile\r\n>");
    assert_eq!(
        rows(&mut screen),
        ["old", "first", "last", ">ls", "file", ">"]
    );
    screen.resize(20, 3, 8, 16).unwrap();
    assert_eq!(rows(&mut screen), [">ls", "file", ">"]);
    screen.resize(20, 5, 8, 16).unwrap();
    screen.write(b"\x1b[3;2Habc\x1b[1;1H");
    assert_eq!(rows(&mut screen), ["first", "last", ">ls", "file", ">abc"]);
}

#[test]
fn narrow_and_wide_continuations_keep_wrapped_lines_in_order() {
    let mut screen = Screen::from_snapshot(&snapshot(b"0123456789\r\nlast")).unwrap();
    screen.begin_shell().unwrap();
    screen.write(b">echo\r\nabcde\r\n>");
    screen.resize(5, 6, 8, 16).unwrap();
    assert_eq!(
        rows(&mut screen),
        ["01234", "56789", "last", ">echo", "abcde", ">"]
    );
    screen.resize(30, 5, 8, 16).unwrap();
    assert_eq!(
        rows(&mut screen),
        ["0123456789", "last", ">echo", "abcde", ">"]
    );
}

#[test]
fn successive_shells_keep_colors_and_order_after_both_exit() {
    let mut screen = Screen::join_shells(
        &snapshot(b"\x1b[38;2;10;20;30mnew"),
        [snapshot(b"old\x1b[H")],
    )
    .unwrap();
    let frame = screen.frame().unwrap().unwrap();
    assert_eq!(frame.rows[0][0].text, "o");
    assert_eq!(frame.rows[1][0].text, "n");
    assert_eq!(frame.rows[1][0].foreground, 0x0a141e);
}

#[test]
fn find_reaches_the_first_shell_while_the_third_is_running() {
    let mut screen = Screen::join_shells(
        &snapshot(b"four\r\nfive\r\nsix\r\nseven\r\neight"),
        [snapshot(b"one\r\ntwo\r\nthree\x1b[H")],
    )
    .unwrap();
    screen.begin_shell().unwrap();
    screen.write(b"\x1b[2J\x1b[H>");
    assert_eq!(rows(&mut screen), ["six", "seven", "eight", ">"]);
    assert!(screen.find("one", false).unwrap().is_some());
    assert_eq!(rows(&mut screen), ["one", "two", "three", "four"]);
    screen.scroll(4).unwrap();
    assert_eq!(rows(&mut screen), ["five", "six", "seven", "eight"]);
}

#[test]
fn joined_shells_keep_the_newest_output_before_reflow() {
    let full = snapshot(&b"old\r\n".repeat(180_000));
    let newest = snapshot(format!("latest\r\n{}end", "line\r\n".repeat(80_000)).as_bytes());
    let mut screen = Screen::join_shells(
        &newest,
        [
            snapshot(b"prior"),
            snapshot(&b"other\r\n".repeat(180_000)),
            full,
        ],
    )
    .unwrap();
    screen.scroll(-300_000).unwrap();
    assert_eq!(rows(&mut screen)[0], "other");
    screen.scroll(300_000).unwrap();
    assert!(rows(&mut screen).iter().any(|row| row == "end"));
    screen.scroll(-80_000).unwrap();
    let near = rows(&mut screen);
    assert!(near.iter().any(|row| row == "latest"), "{near:?}");
    assert!(near.iter().any(|row| row == "prior"), "{near:?}");
}

#[test]
fn saved_output_reflows_in_color_without_losing_scrollback() {
    let bytes = snapshot(
        format!(
            "\x1b[38;2;1;2;3mBEGIN\r\n{}END",
            "abcdefghij\r\n".repeat(1000)
        )
        .as_bytes(),
    );
    let mut screen = Screen::from_snapshot(&bytes).unwrap();
    for cols in [200, 8, 20] {
        screen.resize(cols, 4, 8, 16).unwrap();
        screen.scroll(-20000).unwrap();
        let frame = screen.frame().unwrap().unwrap();
        assert_eq!(frame.rows[0][0].text, "B");
        assert_eq!(frame.rows[0][0].foreground, 0x010203);
        screen.scroll(20000).unwrap();
        let frame = screen.frame().unwrap().unwrap();
        let bottom = frame
            .rows
            .iter()
            .flat_map(|r| r.iter())
            .map(|c| c.text.as_str())
            .collect::<String>();
        assert!(bottom.ends_with("END"), "{cols}: {bottom}");
    }
    assert!(Screen::from_snapshot(b"unreadable").is_err());
}

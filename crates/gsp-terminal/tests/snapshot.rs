use gsp_terminal::Screen;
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
    screen.write(b"\x1b[2J\x1b[Hprompt");
    screen.scroll(-2).unwrap();
    let frame = screen.frame().unwrap().unwrap();
    assert_eq!(frame.rows[0][0].text, "f");
    assert_eq!(frame.rows[1][0].text, "l");
    assert_eq!(frame.rows[2][0].text, "p");
    screen.write(b"\x1b[3J\x1b[2J\x1b[Hnew");
    screen.scroll(-10).unwrap();
    assert_eq!(screen.frame().unwrap().unwrap().rows[0][0].text, "n");
}

#[test]
fn successive_shells_keep_colors_and_order_after_both_exit() {
    let mut screen = Screen::from_snapshot(&snapshot(b"old\x1b[H")).unwrap();
    screen
        .append_snapshot(&snapshot(b"\x1b[38;2;10;20;30mnew"))
        .unwrap();
    let frame = screen.frame().unwrap().unwrap();
    assert_eq!(frame.rows[0][0].text, "o");
    assert_eq!(frame.rows[1][0].text, "n");
    assert_eq!(frame.rows[1][0].foreground, 0x0a141e);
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

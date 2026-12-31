use gsp_terminal::Screen;

#[test]
fn resizing_reflows_without_resetting_the_shell_screen() {
    let mut screen = Screen::new(12, 3).unwrap();
    screen.write(b"hello world");
    screen.resize(6, 4, 8, 21).unwrap();
    let frame = screen.frame().unwrap().unwrap();
    assert_eq!(frame.rows[1][0].text, "w");
    assert_eq!(frame.cursor.unwrap().y, 1);
}

#[test]
fn synchronized_output_publishes_only_complete_updates() {
    let mut screen = Screen::new(12, 3).unwrap();
    screen.write(b"A\x1b[?2026hB");
    let before = screen.frame().unwrap().unwrap();
    assert_eq!(before.rows[0][0].text, "A");
    assert!(before.rows[0][1].text.is_empty());
    assert!(screen.frame().unwrap().is_none());
    screen.write(b"C\x1b[?2026l");
    assert_eq!(screen.frame().unwrap().unwrap().rows[0][2].text, "C");
}

#[test]
fn split_utf8_and_styles_preserve_cell_positions() {
    let mut screen = Screen::new(12, 3).unwrap();
    for byte in "界\x1b[1;38;2;10;20;30mA\x1b[0m".bytes() {
        screen.write(&[byte]);
    }
    let frame = screen.frame().unwrap().unwrap();
    let row = &frame.rows[0];
    assert_eq!(row[0].text, "界");
    assert_eq!(row[0].width, 2);
    assert_eq!(row[2].text, "A");
    assert_eq!(row[2].foreground, 0x0a141e);
    assert!(row[2].bold);
    assert_eq!(frame.cursor.unwrap().x, 3);
}

use gsp_terminal::Screen;

#[test]
fn switching_scheme_recolors_existing_text_but_keeps_truecolor() {
    let mut screen = Screen::new(12, 3).unwrap();
    screen.write(b"A\x1b[31mB\x1b[38;2;1;2;3mC");
    let dark = screen.frame().unwrap().unwrap();
    screen.set_light(true).unwrap();
    let light = screen.frame().unwrap().unwrap();
    assert_eq!(light.background, 0xffffff);
    assert_eq!(light.rows[0][0].foreground, 0x1b1c1f);
    assert_ne!(light.rows[0][1].foreground, dark.rows[0][1].foreground);
    assert_eq!(light.rows[0][2].foreground, 0x010203);
    screen.set_light(false).unwrap();
    assert_eq!(
        screen.frame().unwrap().unwrap().rows[0][1].foreground,
        dark.rows[0][1].foreground
    );
}

#[test]
fn light_ansi_text_has_at_least_4_5_contrast_on_white() {
    let mut screen = Screen::new(20, 2).unwrap();
    screen.set_light(true).unwrap();
    for code in (30..38).chain(90..98) {
        screen.write(format!("\x1b[{code}mX").as_bytes());
    }
    for cell in &screen.frame().unwrap().unwrap().rows[0][..16] {
        let linear = |shift: u32| {
            let c = ((cell.foreground >> shift) & 255) as f64 / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let l = 0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0);
        assert!(1.05 / (l + 0.05) >= 4.5, "#{:06x}", cell.foreground);
    }
}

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

use gsp_core::Theme;
use gsp_terminal::Screen;

#[test]
fn switching_scheme_recolors_existing_text_but_keeps_truecolor() {
    let mut screen = Screen::new(12, 3).unwrap();
    screen.write(b"A\x1b[31mB\x1b[38;2;1;2;3mC");
    let dark = screen.frame().unwrap().unwrap();
    screen.set_theme(Theme::Nord).unwrap();
    let nord = screen.frame().unwrap().unwrap();
    assert_eq!(nord.background, 0x2e3440);
    assert_eq!(nord.rows[0][1].foreground, 0xbf616a);
    assert_eq!(nord.rows[0][2].foreground, 0x010203);
    screen.write(b"\x1b[91mD");
    for (theme, red) in [
        (Theme::CodeLight, 0xf14c4c),
        (Theme::TokyoNight, 0xff899d),
        (Theme::Catppuccin, 0xf37799),
    ] {
        screen.set_theme(theme).unwrap();
        assert_eq!(screen.frame().unwrap().unwrap().rows[0][3].foreground, red);
    }
    screen.set_theme(Theme::Light).unwrap();
    let light = screen.frame().unwrap().unwrap();
    assert_eq!(light.background, 0xffffff);
    assert_eq!(light.rows[0][0].foreground, 0x1b1c1f);
    assert_ne!(light.rows[0][1].foreground, dark.rows[0][1].foreground);
    assert_eq!(light.rows[0][2].foreground, 0x010203);
    screen.set_theme(Theme::Dark).unwrap();
    assert_eq!(
        screen.frame().unwrap().unwrap().rows[0][1].foreground,
        dark.rows[0][1].foreground
    );
}

#[test]
fn default_and_ansi_text_meet_contrast_in_both_schemes() {
    fn luminance(rgb: u32) -> f64 {
        let linear = |shift: u32| {
            let c = ((rgb >> shift) & 255) as f64 / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
    }

    let mut screen = Screen::new(20, 2).unwrap();
    screen.write(b"X");
    for code in (30..38).chain(90..98) {
        screen.write(format!("\x1b[{code}mX").as_bytes());
    }
    for theme in [Theme::Light, Theme::Dark] {
        screen.set_theme(theme).unwrap();
        let frame = screen.frame().unwrap().unwrap();
        let bg = luminance(frame.background);
        for cell in &frame.rows[0][..17] {
            let fg = luminance(cell.foreground);
            let ratio = (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05);
            assert!(
                ratio >= 4.5,
                "#{:06x} on #{:06x}: {ratio}",
                cell.foreground,
                frame.background
            );
        }
    }
}

#[test]
fn contrast_adjustment_preserves_program_color_pairs_and_truecolor() {
    let mut screen = Screen::new(12, 2).unwrap();
    screen.write(b"\x1b[30;47mX\x1b[0;38;2;29;31;33mY\x1b[40mZ");
    let frame = screen.frame().unwrap().unwrap();
    assert_eq!(frame.rows[0][0].foreground, 0x1d1f21);
    assert_eq!(frame.rows[0][1].foreground, 0x1d1f21);
    assert_eq!(frame.rows[0][2].background, 0x1d1f21);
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
fn resizing_a_redrawing_program_skips_the_reflowed_screen() {
    let mut screen = Screen::new(12, 3).unwrap();
    screen.write(b"------------");
    screen.expect_redraws();
    screen.frame().unwrap();

    screen.resize(6, 3, 8, 21).unwrap();
    assert!(screen.frame().unwrap().is_none());
    screen.write(b"\x1b[?2026h\x1b[2J\x1b[H---");
    assert!(screen.frame().unwrap().is_none());
    screen.write(b"---\x1b[?2026l");
    let frame = screen.frame().unwrap().unwrap();
    assert_eq!(frame.rows[0][5].text, "-");
    assert!(frame.rows[1][0].text.is_empty());

    // A program that stops redrawing must not keep a stale frame on screen.
    screen.resize(3, 3, 8, 21).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1050));
    assert_eq!(screen.frame().unwrap().unwrap().rows[1][0].text, "-");
    screen.resize(2, 3, 8, 21).unwrap();
    assert!(screen.frame().unwrap().is_some());

    screen.write(b"\x1b[?2026h-\x1b[?2026l");
    screen.frame().unwrap();
    screen.resize(4, 3, 8, 21).unwrap();
    assert!(screen.frame().unwrap().is_none());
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

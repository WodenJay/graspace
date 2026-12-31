use gpui_kit::*;
use gsp_terminal::{Frame, Line, Shape};
use std::{collections::HashMap, sync::Arc};

pub const WIDTH: f32 = 8.;
pub const HEIGHT: f32 = 21.;

pub fn fonts(cx: &mut App) -> anyhow::Result<()> {
    macro_rules! fonts {
        ($($path:literal),*) => {
            vec![$(std::borrow::Cow::Borrowed(&include_bytes!(concat!("../fonts/", $path, ".ttf"))[..])),*]
        };
    }
    cx.text_system().add_fonts(fonts!(
        "geist/Geist-Regular",
        "geist/Geist-Medium",
        "geist/Geist-SemiBold",
        "jetbrains/JetBrainsMonoNerdFontMono-Regular",
        "jetbrains/JetBrainsMonoNerdFontMono-Italic",
        "jetbrains/JetBrainsMonoNerdFontMono-Bold",
        "jetbrains/JetBrainsMonoNerdFontMono-BoldItalic"
    ))
}

pub fn terminal(frame: Arc<Frame>, blink_on: bool) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let mut glyphs = HashMap::new();
            let cursor = frame.cursor.filter(|c| blink_on || !c.blink);
            for (y, row) in frame.rows.iter().enumerate() {
                for (x, cell) in row.iter().enumerate() {
                    if cell.width == 0 {
                        continue;
                    }
                    let pos = bounds.origin + point(px(x as f32 * WIDTH), px(y as f32 * HEIGHT));
                    let width = WIDTH * cell.width as f32;
                    let mut rect = |dx, dy, w, h, c| {
                        window.paint_quad(fill(
                            Bounds::new(pos + point(px(dx), px(dy)), size(px(w), px(h))),
                            rgb(c),
                        ))
                    };
                    let mut fg = cell.foreground;
                    if cell.background != frame.background {
                        rect(0., 0., width, HEIGHT, cell.background);
                    }
                    if let Some(c) = cursor.filter(|c| x == c.x as usize && y == c.y as usize) {
                        match c.shape {
                            Shape::Block => {
                                rect(0., 0., width, HEIGHT, c.color);
                                fg = cell.background;
                            }
                            Shape::Hollow => {
                                rect(0., 0., width, HEIGHT, c.color);
                                rect(1., 1., width - 2., HEIGHT - 2., cell.background);
                            }
                            Shape::Bar => rect(0., 0., 2., HEIGHT, c.color),
                            Shape::Underline => rect(0., HEIGHT - 2., width, 2., c.color),
                        }
                    }
                    if cell.blink && !blink_on {
                        continue;
                    }
                    if cell.overline {
                        rect(0., 1., width, 1., fg);
                    }
                    if cell.strike {
                        rect(0., 10., width, 1., fg);
                    }
                    if let Some((line, color)) = cell.underline {
                        match line {
                            Line::Single => rect(0., 18., width, 1., color),
                            Line::Double => {
                                rect(0., 17., width, 1., color);
                                rect(0., 19., width, 1., color);
                            }
                            Line::Curly | Line::Dotted | Line::Dashed => {
                                for i in 0..width as usize {
                                    let dy = match line {
                                        Line::Dotted if i % 2 != 0 => continue,
                                        Line::Dashed if i % 4 == 3 => continue,
                                        Line::Curly => [0., 1., 0., -1.][i % 4],
                                        _ => 0.,
                                    };
                                    rect(i as f32, 18. + dy, 1., 1., color);
                                }
                            }
                        }
                    }
                    if cell.text.is_empty() || cell.text == " " {
                        continue;
                    }
                    let key = (cell.text.as_str(), fg, cell.bold, cell.italic, cell.faint);
                    let glyph = glyphs.entry(key).or_insert_with(|| {
                        let mut font = font("JetBrainsMono Nerd Font Mono");
                        if cell.bold {
                            font.weight = FontWeight::BOLD;
                        }
                        if cell.italic {
                            font.style = FontStyle::Italic;
                        }
                        let mut color: Hsla = rgb(fg).into();
                        if cell.faint {
                            color.a = 0.55;
                        }
                        let run = TextRun {
                            len: cell.text.len(),
                            font,
                            color,
                            ..Default::default()
                        };
                        window.text_system().shape_line(
                            cell.text.clone().into(),
                            px(13.),
                            &[run],
                            None,
                        )
                    });
                    let _ = glyph.paint(pos, px(HEIGHT), TextAlign::Left, None, window, cx);
                }
            }
        },
    )
    .flex_1()
    .w_full()
}

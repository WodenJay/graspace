use gpui_kit::*;
use gsp_terminal::{Frame, Line, Shape};
use std::{collections::HashMap, sync::Arc};

pub use crate::images::Textures;
use crate::reading::Metrics;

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

fn border(text: &str) -> Option<(bool, bool, bool, bool)> {
    let ch = text.chars().next()?;
    if ch.len_utf8() != text.len() || !"─│┌┐└┘├┤┬┴┼".contains(ch) {
        return None;
    }
    Some((
        "─┐┘┤┬┴┼".contains(ch),
        "─┌└├┬┴┼".contains(ch),
        "│└┘├┤┴┼".contains(ch),
        "│┌┐├┤┬┼".contains(ch),
    ))
}

pub fn terminal(
    frame: Arc<Frame>,
    blink_on: bool,
    family: SharedString,
    metrics: Metrics,
    origin: std::rc::Rc<std::cell::Cell<Point<Pixels>>>,
    textures: Vec<Arc<RenderImage>>,
) -> impl IntoElement {
    let Metrics {
        width: cell_width,
        height,
        font: font_size,
    } = metrics;
    canvas(
        move |bounds, _, _| origin.set(bounds.origin),
        move |bounds, _, window, cx| {
            let ui = component::Theme::global(cx);
            let selection = u32::from(Rgba::from(ui.primary)) >> 8;
            let selected_text = u32::from(Rgba::from(ui.primary_foreground)) >> 8;
            let paint_images = |window: &mut Window, above: bool| {
                for (image, texture) in frame.images.iter().zip(&textures) {
                    if (image.z >= 0) == above {
                        crate::images::paint(window, bounds, metrics, image, texture.clone());
                    }
                }
            };
            paint_images(window, false);
            let mut glyphs = HashMap::new();
            let cursor = frame.cursor.filter(|c| blink_on || !c.blink);
            for (y, row) in frame.rows.iter().enumerate() {
                for (x, cell) in row.iter().enumerate() {
                    if cell.width == 0 {
                        continue;
                    }
                    let pos =
                        bounds.origin + point(px(x as f32 * cell_width), px(y as f32 * height));
                    let width = cell_width * cell.width as f32;
                    let mut rect = |dx, dy, w, h, c| {
                        window.paint_quad(fill(
                            Bounds::new(pos + point(px(dx), px(dy)), size(px(w), px(h))),
                            rgb(c),
                        ))
                    };
                    let mut fg = cell.foreground;
                    if cell.selected {
                        rect(0., 0., width, height, selection);
                        fg = selected_text;
                    } else if cell.background != frame.background {
                        rect(0., 0., width, height, cell.background);
                    }
                    if let Some(c) = cursor.filter(|c| x == c.x as usize && y == c.y as usize) {
                        match c.shape {
                            Shape::Block => {
                                rect(0., 0., width, height, c.color);
                                fg = cell.background;
                            }
                            Shape::Hollow => {
                                rect(0., 0., width, height, c.color);
                                rect(1., 1., width - 2., height - 2., cell.background);
                            }
                            Shape::Bar => rect(0., 0., 2., height, c.color),
                            Shape::Underline => rect(0., height - 2., width, 2., c.color),
                        }
                    }
                    if cell.blink && !blink_on {
                        continue;
                    }
                    if cell.overline {
                        rect(0., 1., width, 1., fg);
                    }
                    if cell.strike {
                        rect(0., (height / 2.).floor(), width, 1., fg);
                    }
                    if let Some((line, color)) = cell.underline {
                        match line {
                            Line::Single => rect(0., height - 3., width, 1., color),
                            Line::Double => {
                                rect(0., height - 4., width, 1., color);
                                rect(0., height - 2., width, 1., color);
                            }
                            Line::Curly | Line::Dotted | Line::Dashed => {
                                for i in 0..width as usize {
                                    let dy = match line {
                                        Line::Dotted if i % 2 != 0 => continue,
                                        Line::Dashed if i % 4 == 3 => continue,
                                        Line::Curly => [0., 1., 0., -1.][i % 4],
                                        _ => 0.,
                                    };
                                    rect(i as f32, height - 3. + dy, 1., 1., color);
                                }
                            }
                        }
                    }
                    if cell.text.is_empty() || cell.text == " " {
                        continue;
                    }
                    // Font ink doesn't span the terminal's extra line spacing.
                    if let Some((left, right, up, down)) = border(&cell.text) {
                        let x = (width / 2.).floor();
                        let y = (height / 2.).floor();
                        if left || right {
                            let start = if left { 0. } else { x };
                            let end = if right { width } else { x + 1. };
                            rect(start, y, end - start, 1., fg);
                        }
                        if up || down {
                            let start = if up { 0. } else { y };
                            let end = if down { height } else { y + 1. };
                            rect(x, start, 1., end - start, fg);
                        }
                        continue;
                    }
                    let key = (cell.text.as_str(), fg, cell.bold, cell.italic, cell.faint);
                    let glyph = glyphs.entry(key).or_insert_with(|| {
                        let mut font = font(family.clone());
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
                        crate::fonts::shape_cell(
                            cell.text.clone().into(),
                            px(font_size),
                            run,
                            window,
                        )
                    });
                    let _ = glyph.paint(pos, px(height), TextAlign::Left, None, window, cx);
                }
            }
            paint_images(window, true);
        },
    )
    .flex_1()
    .w_full()
}

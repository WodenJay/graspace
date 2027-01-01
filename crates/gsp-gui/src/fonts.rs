use gpui_kit::*;
use gsp_core::Settings;

pub fn families(window: &Window, cx: &App) -> Vec<String> {
    let bundled = Settings::BUNDLED_FONT;
    let mut names = vec![bundled.to_owned()];
    names.extend(
        cx.text_system()
            .all_font_names()
            .into_iter()
            .filter(|name| {
                name != bundled && !name.starts_with(['.', '@']) && usable(name, window, cx)
            }),
    );
    names
}

pub fn resolve_saved(settings: &mut Settings, window: &Window, cx: &App) {
    for name in [&mut settings.font, &mut settings.editor_font] {
        if name != Settings::BUNDLED_FONT
            && (!cx.text_system().all_font_names().contains(name) || !usable(name, window, cx))
        {
            *name = Settings::BUNDLED_FONT.into();
        }
    }
}

fn usable(name: &str, window: &Window, cx: &App) -> bool {
    let system = cx.text_system();
    let face = font(name.to_owned());
    let id = system.resolve_font(&face);
    let size = px(16.);
    let Ok(width) = system.ch_advance(id, size) else {
        return false;
    };
    if width <= px(0.)
        || !(' '..='~').all(|ch| {
            system
                .advance(id, size, ch)
                .is_ok_and(|advance| advance.width == width)
        })
    {
        return false;
    }
    // Missing glyphs can have the same advance as real ones (notably on DirectWrite).
    let sample: String = ('!'..='~').collect();
    let run = TextRun {
        len: sample.len(),
        font: face,
        ..Default::default()
    };
    let line = window
        .text_system()
        .shape_line(sample.into(), size, &[run], None);
    covered(&line, id)
}

fn covered(line: &ShapedLine, id: FontId) -> bool {
    !line.runs.is_empty()
        && line
            .runs
            .iter()
            .all(|run| run.font_id == id && run.glyphs.iter().all(|glyph| glyph.id.0 != 0))
}

pub fn shape_cell(
    text: SharedString,
    size: Pixels,
    mut run: TextRun,
    window: &Window,
) -> ShapedLine {
    let system = window.text_system();
    let shape =
        |run: &TextRun| system.shape_line(text.clone(), size, std::slice::from_ref(run), None);
    let line = shape(&run);
    if text.is_ascii()
        || run.font.family == Settings::BUNDLED_FONT
        || covered(&line, system.resolve_font(&run.font))
    {
        return line;
    }
    // Shape explicitly: the Linux backend doesn't support custom fallback lists.
    run.font.family = Settings::BUNDLED_FONT.into();
    let bundled = shape(&run);
    if covered(&bundled, system.resolve_font(&run.font)) {
        bundled
    } else {
        line
    }
}

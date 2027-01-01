use super::{Browser, Desktop, EditorState, FileContent, Preview};
use crate::tokens::Colors;
use gpui_kit::{
    component::{self, input::Editor},
    *,
};
use std::{io, sync::Arc};

impl Browser {
    pub(super) fn display(
        &mut self,
        content: io::Result<FileContent>,
        w: &mut Window,
        cx: &mut Context<Desktop>,
    ) {
        let Some((_, path)) = &self.open else { return };
        self.preview = Some(match content {
            Ok(FileContent::Text(text)) => {
                let text = text.replace("\r\n", "\n");
                if let Some(Preview::Text(state)) = &self.preview {
                    state.update(cx, |s, cx| {
                        if s.value().as_str() != text {
                            let scroll = s.scroll_offset();
                            let selections = s.selections();
                            s.set_value(text, w, cx);
                            s.set_selections(selections, cx);
                            s.set_scroll_offset(scroll, cx);
                        }
                    });
                    return;
                }
                let language = path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                Preview::Text(cx.new(|cx| {
                    EditorState::new(w, cx)
                        .language(language)
                        .line_number(true)
                        .soft_wrap(false)
                        .default_value(text)
                }))
            }
            Ok(FileContent::Image(bytes)) => {
                match image::guess_format(&bytes)
                    .ok()
                    .and_then(|f| ImageFormat::from_mime_type(f.to_mime_type()))
                {
                    Some(format) => Preview::Image(Arc::new(Image::from_bytes(format, bytes))),
                    None => Preview::Message("Binary file"),
                }
            }
            Ok(FileContent::Binary) => Preview::Message("Binary file"),
            Ok(FileContent::TooLarge) => Preview::Message("File too large"),
            Err(_) => Preview::Message("Cannot open file"),
        });
    }
}

impl Desktop {
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    pub(crate) fn editor_position(&self, cx: &App) -> Option<(SharedString, Pixels)> {
        let Preview::Text(state) = self.editor.preview.as_ref()? else {
            return None;
        };
        let state = state.read(cx);
        Some((state.value(), state.scroll_offset().y))
    }

    pub(in crate::sidebar) fn file_page(&self) -> Div {
        let colors = self.colors();
        let page = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .text_color(rgb(colors.muted));
        match &self.editor.preview {
            Some(Preview::Text(state)) => page.child(
                div().id("editor-text").test_support().size_full().child(
                    Editor::new(state)
                        .readonly(true)
                        .appearance(false)
                        .bordered(false)
                        .h(relative(1.))
                        .font_family(self.settings.font.clone())
                        .text_size(px(self.settings.font_size as f32))
                        .text_color(rgb(colors.ink)),
                ),
            ),
            Some(Preview::Image(data)) => page.child(
                div()
                    .id("editor-image")
                    .test_support()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .p(px(crate::tokens::space::MD))
                    .child(
                        img(data.clone())
                            .size_full()
                            .max_h(relative(1.))
                            .max_w(relative(1.))
                            .object_fit(ObjectFit::Contain),
                    ),
            ),
            Some(Preview::Message(text)) => page.child(div().id(*text).test_support().child(*text)),
            None => page,
        }
    }
}

pub(in crate::sidebar) fn syntax(ui: &mut component::Theme, colors: Colors) {
    let style = &mut Arc::make_mut(&mut ui.highlight_theme).style;
    style.editor_background = Some(rgb(colors.pane).into());
    style.editor_gutter_background = style.editor_background;
    style.editor_foreground = Some(rgb(colors.ink).into());
    style.editor_active_line = Some(rgb(colors.pane).into());
    style.editor_line_number = Some(rgb(colors.ended).into());
    style.editor_active_line_number = style.editor_foreground;
    let Some(mut base) = style.syntax.keyword else {
        return;
    };
    let mut color = |value| {
        base.color = Some(rgb(value).into());
        base.font_style = None;
        base.font_weight = None;
        Some(base)
    };
    let [blue, green, yellow, purple, pink, cyan] = colors.syntax();
    let s = &mut style.syntax;
    *s = Default::default();
    s.keyword = color(purple);
    s.boolean = color(purple);
    s.preproc = color(purple);
    s.attribute = color(yellow);
    s.function = color(blue);
    s.constructor = color(cyan);
    s.type_ = color(cyan);
    s.constant = color(yellow);
    s.number = color(yellow);
    s.string = color(green);
    s.string_escape = color(pink);
    s.tag = color(pink);
    s.property = color(blue);
    s.comment = color(colors.muted);
}

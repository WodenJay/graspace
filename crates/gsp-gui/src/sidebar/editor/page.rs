use super::{Desktop, EditorState, FileContent, Preview, Tab, edits::Shown};
use crate::tokens::{Colors, space, type_size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    component::{self, input::Editor},
    *,
};
use std::{io, sync::Arc};

impl Tab {
    pub(super) fn read(
        &mut self,
        content: io::Result<FileContent>,
        wrap: bool,
        w: &mut Window,
        cx: &mut Context<Desktop>,
    ) {
        let composing =
            matches!(&self.content, Some(Preview::Text(s)) if s.read(cx).is_composing());
        if let Some(shown) = self.edits.read(content, composing, self.content.is_some()) {
            self.show(shown, wrap, w, cx);
        }
    }

    pub(super) fn show(
        &mut self,
        shown: Shown,
        wrap: bool,
        w: &mut Window,
        cx: &mut Context<Desktop>,
    ) {
        self.content = Some(match shown {
            Shown::Text(text) => {
                if let Some(Preview::Text(state)) = &self.content {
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
                let id = self.id;
                let language = self
                    .place
                    .path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                let state = cx.new(|cx| {
                    EditorState::new(w, cx)
                        .language(language)
                        .line_number(true)
                        .soft_wrap(wrap)
                        .default_value(text)
                });
                cx.subscribe_in(
                    &state,
                    w,
                    move |this, state, event: &component::input::InputEvent, w, cx| {
                        let Some(i) = this.editor.tabs.position(id) else {
                            return;
                        };
                        if matches!(event, component::input::InputEvent::Blur) {
                            this.blur_editor(i, w, cx);
                        }
                        if matches!(event, component::input::InputEvent::Change) {
                            let tab = &mut this.editor.tabs[i];
                            tab.preview = false;
                            let editor = state.read(cx);
                            if tab.edits.typed(editor.text().len(), || editor.value()) {
                                this.refresh_files(w, cx);
                            }
                            this.keep_tabs(cx);
                            if this.settings.auto_save == gsp_core::AutoSave::AfterDelay {
                                this.delay_save(i, w, cx);
                            }
                            cx.notify();
                        }
                    },
                )
                .detach();
                Preview::Text(state)
            }
            Shown::Image(bytes) => {
                match image::guess_format(&bytes)
                    .ok()
                    .and_then(|f| ImageFormat::from_mime_type(f.to_mime_type()))
                {
                    Some(format) => Preview::Image(Arc::new(Image::from_bytes(format, bytes))),
                    None => Preview::Message("Binary file"),
                }
            }
            Shown::Message(text) => Preview::Message(text),
        });
    }
}

impl Desktop {
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    pub(crate) fn active_editor(&self) -> Option<&Entity<EditorState>> {
        let Preview::Text(state) = self.editor.content()? else {
            return None;
        };
        Some(state)
    }

    pub(in crate::sidebar) fn file_page(&self) -> Div {
        let colors = self.colors();
        let tab = &self.editor.tabs[self.editor.tabs.index()];
        let caption = tab.caption();
        let read_only =
            matches!(self.editor.content(), Some(Preview::Text(_))) && !tab.edits.editable();
        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .text_color(rgb(colors.muted));
        let page = match self.editor.content() {
            Some(Preview::Text(state)) => body.mt(px(-space::SM)).child(
                div().id("editor-text").test_support().size_full().child(
                    Editor::new(state)
                        .readonly(!tab.edits.editable())
                        .appearance(false)
                        .bordered(false)
                        .h(relative(1.))
                        .line_height(relative(1.6))
                        .pl(px(space::XL))
                        .gutter_style(
                            component::input::GutterStyle::default()
                                .with_line_number_font_size(px(self.settings.editor_font_size
                                    as f32
                                    * 0.85))
                                .with_gap(px(space::XS))
                                .with_line_number_color(rgb(colors.ended).into())
                                .with_active_line_number_color(rgb(colors.ended).into()),
                        )
                        .font_family(self.settings.editor_font.clone())
                        .text_size(px(self.settings.editor_font_size as f32))
                        .text_color(rgb(colors.ink)),
                ),
            ),
            Some(Preview::Image(data)) => body.child(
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
            Some(Preview::Message(text)) => body.child(div().id(*text).test_support().child(*text)),
            None => body,
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(30.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(space::COMPACT_PAGE))
                    .text_size(px(type_size::LABEL))
                    .text_color(rgb(colors.muted))
                    .child(
                        div()
                            .id(SharedString::from(format!("path-{caption}")))
                            .test_support()
                            .truncate()
                            .child(caption),
                    )
                    .gap(px(space::SM))
                    .when_some(tab.place.tree.as_ref(), |el, tree| {
                        el.child(self.branch_icon(tree)).child(
                            div()
                                .id(SharedString::from(format!("branch-{}", tree.name)))
                                .test_support()
                                .truncate()
                                .child(tree.name.clone()),
                        )
                    })
                    .when(read_only, |el| {
                        el.child(
                            div()
                                .id("read-only")
                                .test_support()
                                .flex_none()
                                .child("Read-only"),
                        )
                    }),
            )
            .child(page)
    }
}

pub(in crate::sidebar) fn syntax(ui: &mut component::Theme, colors: Colors) {
    let style = &mut Arc::make_mut(&mut ui.highlight_theme).style;
    style.editor_background = Some(rgb(colors.pane).into());
    style.editor_gutter_background = style.editor_background;
    style.editor_foreground = Some(rgb(colors.ink).into());
    style.editor_active_line = Some(rgb(colors.pane).into());
    style.editor_line_number = Some(rgb(colors.ended).into());
    style.editor_active_line_number = style.editor_line_number;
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

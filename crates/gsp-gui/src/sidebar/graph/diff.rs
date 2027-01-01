use super::{Desktop, Keyboard, Page, WIDTH};
use crate::tokens::{radius, space};
use gpui_kit::{base::A11yDisabledExt, prelude::FluentBuilder, *};
use gsp_core::{Diff, FileChange, Selection};

#[derive(Default)]
pub(super) struct Preview {
    pub(super) scroll: ScrollHandle,
    data: Option<Result<Diff, ()>>,
}

impl Preview {
    pub(super) fn update(&mut self, data: Option<Diff>) -> bool {
        let result = data.ok_or(());
        if (result.is_err() && self.data.is_some()) || self.data.as_ref() == Some(&result) {
            return false;
        }
        self.data = Some(result);
        true
    }
}

impl Page {
    pub(super) fn diff_file(&self) -> Option<&FileChange> {
        self.details.as_ref()?.files.get(self.file?)
    }

    pub(super) fn diff_target(&self) -> Option<(Selection, String, String)> {
        self.diff.as_ref()?;
        let file = self.diff_file()?;
        Some((
            self.rows.get(self.selected)?.key.clone(),
            file.group.clone(),
            file.path.clone(),
        ))
    }
}

impl Desktop {
    pub(in crate::sidebar) fn overview_back(
        &mut self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.graphs.pages.get_mut(&id) else {
            return false;
        };
        if page.diff.take().is_some() {
            if let Some(index) = page.file {
                page.file_focus[index].focus(w, cx);
            }
        } else if page.active && page.drill_down {
            page.drill_down = false;
            page.focus.focus(w, cx);
        } else {
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn diff_page(
        &self,
        id: u64,
        page: &Page,
        diff: &Preview,
        file: &FileChange,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = self.colors();
        let scroll = diff.scroll.clone();
        let size = px(self.settings.editor_font_size as f32);
        let line_height = size * 1.5;
        let back = div()
            .id("diff-back")
            .keyboard(c)
            .test_support()
            .track_focus(&page.back)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(space::SM))
            .px(px(space::SM))
            .h(px(30.))
            .text_color(rgb(c.secondary))
            .hover(move |el| el.text_color(rgb(c.ink)))
            .on_key_down(move |event, w, cx| {
                if event.keystroke.modifiers != Modifiers::default() {
                    return;
                }
                let step = scroll.bounds().size.height - line_height;
                let mut offset = scroll.offset();
                offset.y = match event.keystroke.key.as_str() {
                    "up" => offset.y + line_height,
                    "down" => offset.y - line_height,
                    "pageup" => offset.y + step,
                    "pagedown" => offset.y - step,
                    "home" => px(0.),
                    "end" => -scroll.max_offset().y,
                    _ => return,
                };
                scroll.set_offset(offset);
                w.refresh();
                w.prevent_default();
                cx.stop_propagation();
            })
            .child("←")
            .child("Worktrees")
            .on_click(cx.listener(move |this, _, w, cx| {
                this.overview_back(id, w, cx);
            }))
            .a11y_disabled(false);
        let title = div()
            .flex()
            .items_center()
            .gap(px(space::SM))
            .p(px(space::SM))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(file.path.clone()),
            )
            .when_some(file.lines, |el, (added, removed)| {
                el.child(
                    div()
                        .flex_none()
                        .text_color(rgb(c.ready))
                        .child(format!("+{added}")),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(c.danger))
                        .child(format!("−{removed}")),
                )
            });
        let mut code = div()
            .id("diff-code")
            .test_support()
            .border_1()
            .border_color(rgb(c.edge))
            .rounded(px(radius::ROW))
            .py(px(space::SM))
            .font_family(self.settings.editor_font.clone())
            .text_size(size)
            .line_height(line_height);
        let note = |s: String| div().px(px(space::MD)).text_color(rgb(c.muted)).child(s);
        if let Some(Ok(data)) = &diff.data {
            if data.binary {
                code = code.child(note("Binary file".into()));
            }
            for (i, line) in data.lines.iter().enumerate() {
                let row = div().px(px(space::MD)).min_h(line_height);
                let row = match line.as_bytes().first() {
                    Some(b'+') => row.bg(rgb(c.ready).opacity(0.10)),
                    Some(b'-') => row.bg(rgb(c.danger).opacity(0.10)),
                    Some(b'@') => row
                        .text_color(rgb(c.muted))
                        .mb(px(space::XS))
                        .when(i != 0, |el| el.mt(px(space::COMPACT))),
                    _ => row,
                };
                code = code.child(row.child(line.clone()));
            }
            if data.more > 0 {
                code = code.child(note(format!("{} more lines", data.more)));
            }
        } else {
            code = code.child(note(
                if diff.data.is_some() {
                    "Could not read diff"
                } else {
                    "Loading…"
                }
                .into(),
            ));
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(px(WIDTH))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("diff-scroll")
                    .overflow_y_scroll()
                    .track_scroll(&diff.scroll)
                    .min_h_0()
                    .flex_1()
                    .py(px(space::INDENT))
                    .child(div().flex().child(back))
                    .child(title.mb(px(space::XS)))
                    .child(code),
            )
    }
}

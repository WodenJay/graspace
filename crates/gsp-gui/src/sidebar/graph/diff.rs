use super::{Desktop, Keyboard, Page, WIDTH};
use crate::tokens::{radius, space};
use gpui_kit::component::{
    button::Button,
    diff::{DiffFile, DiffParseOptions, DiffSide, DiffState},
};
use gpui_kit::{base::A11yDisabledExt, prelude::FluentBuilder, *};
use gsp_core::{Diff, FileChange, Selection};

fn source(line: &str) -> bool {
    line.starts_with("@@") || line.starts_with('+')
}

fn document(path: &str, data: &Diff) -> Option<DiffFile> {
    let lines = &data.lines;
    let first = lines.iter().position(|s| source(s))?;
    // The daemon omits file headers and sends untracked files as bare additions.
    let mut patch = String::from("--- a/file\n+++ b/file\n");
    if lines[first].starts_with('+') {
        patch.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
    }
    patch.push_str(&lines[first..].join("\n"));
    patch.push('\n');
    let options = DiffParseOptions::new().truncated_hunks(data.more > 0);
    let file = DiffFile::parse_with(&patch, options).ok()?.pop()?;
    let ext = std::path::Path::new(path).extension().unwrap_or_default();
    Some(file.with_language(ext.to_string_lossy().to_lowercase()))
}

#[derive(Default)]
pub(super) struct Preview {
    scroll: ScrollHandle,
    state: Option<Entity<DiffState>>,
    data: Option<Result<Diff, ()>>,
}

impl Preview {
    pub(super) fn update(&mut self, path: &str, data: Option<Diff>, cx: &mut App) -> bool {
        let result = data.ok_or(());
        if (result.is_err() && self.data.is_some()) || self.data.as_ref() == Some(&result) {
            return false;
        }
        self.state = result
            .as_ref()
            .ok()
            .and_then(|data| document(path, data))
            .map(|file| {
                let top = self
                    .state
                    .as_ref()
                    .and_then(|state| state.read(cx).top_visible_line(DiffSide::Modified));
                cx.new(|cx| {
                    let mut state = DiffState::new([file], cx)
                        .with_context_lines(None)
                        .with_inline_unit(None);
                    if let Some(top) = top {
                        state.scroll_to_line(top, cx);
                    }
                    state
                })
            });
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
        let state = diff.state.clone();
        let focus = page.back.clone();
        let back_height = px(30.);
        // Wheel deltas can exceed the scroll range until GPUI lays out the container.
        let offset = scroll.offset().y.clamp(-scroll.max_offset().y, px(0.));
        let back = div()
            .id("diff-back")
            .keyboard(c)
            .test_support()
            .track_focus(&page.back)
            .cursor_pointer()
            .flex()
            .items_center()
            .gap(px(space::SM))
            .relative()
            .top(offset)
            .h(back_height)
            .text_color(rgb(c.secondary))
            .hover(move |el| el.text_color(rgb(c.ink)))
            .on_key_down(move |event, w, cx| {
                if event.keystroke.modifiers != Modifiers::default() {
                    return;
                }
                let Some(state) = &state else { return };
                let key = event.keystroke.clone();
                match key.key.as_str() {
                    "home" => scroll.set_offset(point(px(0.), px(0.))),
                    "end" => scroll.set_offset(-scroll.max_offset()),
                    "up" | "down" | "pageup" | "pagedown" | "left" | "right" => (),
                    _ => return,
                }
                let body = state.focus_handle(cx);
                let back = focus.clone();
                w.defer(cx, move |w, cx| {
                    body.focus(w, cx);
                    w.dispatch_keystroke(key, cx);
                    back.focus(w, cx);
                });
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
        let mut title = div()
            .flex()
            .items_center()
            .gap(px(space::SM))
            .py(px(space::SM))
            .flex_none()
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
        if let Some(Ok(data)) = &diff.data
            && let Some(tree) = data.current.clone()
        {
            let state = diff.state.clone();
            let path = tree.path.join(&file.path);
            title = title.child(div().flex_1()).child(
                Button::new("diff-open")
                    .outline()
                    .icon(component::Icon::default().path("icons/square-pen.svg"))
                    .label("Open File")
                    .rounded(px(radius::CONTROL))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let line = state
                            .as_ref()
                            .and_then(|s| s.read(cx).top_visible_line(DiffSide::Modified))
                            .map_or(1, |pos| pos.line());
                        let place = gsp_core::Place::new(
                            id,
                            &tree.directory,
                            Some(tree.clone()),
                            path.clone(),
                        );
                        this.jump_to_file(place, Some((line, 1)), w, cx);
                    })),
            );
        }
        let mut code = div()
            .id("diff-code")
            .test_support()
            .border_1()
            .border_color(rgb(c.edge))
            .rounded(px(radius::ROW))
            .pt(px(space::LG + space::TIGHT))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden();
        let note = |s: String| div().px(px(space::MD)).text_color(rgb(c.muted)).child(s);
        if let Some(Ok(data)) = &diff.data {
            if data.binary {
                code = code.child(note("Binary file".into()));
            }
            for line in &data.lines {
                if diff.state.is_some() && source(line) {
                    break;
                }
                code = code.child(note(line.clone()));
            }
            if let Some(state) = &diff.state {
                code = code.child(
                    component::diff::Diff::new(state)
                        .header_visible(false)
                        .border_0()
                        .font_family(self.settings.editor_font.clone())
                        .text_size(size)
                        .line_height(relative(1.6))
                        .soft_wrap(self.settings.word_wrap)
                        .flex_1()
                        .min_h_0(),
                );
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
            .px(px(space::MD))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("diff-scroll")
                    .overflow_y_scroll()
                    .track_scroll(&diff.scroll)
                    .min_h_0()
                    .flex_1()
                    .child(div().pt(px(space::XL)).flex().child(back))
                    // Keep the file action and the bottom of the code viewport
                    // visible while the Worktrees link scrolls away.
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .flex_col()
                            .pb((px(space::XL) + back_height + offset).max(px(0.)))
                            .child(title.mb(px(space::TIGHT)))
                            .child(code),
                    ),
            )
    }
}

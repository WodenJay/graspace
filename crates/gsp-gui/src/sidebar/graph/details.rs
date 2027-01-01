use super::{super::view::focus_scroll, Desktop, Graph, Keyboard, Page, rows};
use crate::tokens::{space, type_size};
use gpui_kit::{base::A11yDisabledExt, prelude::FluentBuilder, *};
use gsp_core::{FileChange, Selection};
use std::path::Path;

impl Desktop {
    pub(super) fn detail_panel(
        &self,
        id: u64,
        page: &Page,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = self.colors();
        let mut panel = div()
            .flex()
            .flex_col()
            .min_h_0()
            .pt(px(if narrow {
                space::INDENT
            } else {
                space::COMPACT_PAGE
            }))
            .when(narrow, |el| el.flex_1())
            .when(!narrow, |el| el.w(px(330.)).flex_none());
        let Some(row) = page.rows.get(page.selected) else {
            return panel;
        };
        if narrow {
            panel = panel.child(
                div().flex().mb(px(space::XL)).child(
                    div()
                        .id("graph-back")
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
                        .child("←")
                        .child("Worktrees")
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.overview_back(id, w, cx);
                        }))
                        .a11y_disabled(false),
                ),
            );
        }
        let mut body = div()
            .id("graph-details")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&page.files)
            .pl(px(space::SM))
            .pr(px(if !narrow && page.files.max_offset().y > px(0.) {
                space::XL
            } else {
                space::SM
            }))
            .pb(px(space::LG));
        let muted = || {
            div()
                .text_color(rgb(c.secondary))
                .text_size(px(type_size::DETAIL))
        };
        let owner = match &row.key {
            Selection::Tree(path) => Some(path),
            Selection::Commit(_) => page.details.as_ref().and_then(|d| d.owner.as_ref()),
        };
        if let Some((name, lane)) = owner.and_then(|path| self.tree_label(page, path)) {
            body = body.child(
                div()
                    .flex()
                    .mb(px(space::XS))
                    .text_size(px(type_size::LABEL))
                    .child(rows::badge(name, true, c.lanes[lane])),
            );
        }
        match &row.key {
            Selection::Tree(_) => {
                if let Some(details) = &page.details {
                    body = body.child(
                        muted()
                            .mb(px(space::COMPACT))
                            .child(details.standing.clone()),
                    );
                }
                for session in page.sessions(id, row, &self.sidebar) {
                    body = body.child(self.overview_row(session, true, cx));
                }
            }
            Selection::Commit(hash) => {
                let mut age = rows::age(row.date);
                if age != "just now" {
                    age.push_str(" ago");
                }
                body = body
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(row.subject.clone()),
                    )
                    .child(
                        muted()
                            .mt(px(space::TIGHT))
                            .mb(px(space::SM))
                            .flex()
                            .gap(px(space::MD))
                            .child(
                                div()
                                    .font_family(self.settings.font.clone())
                                    .child(hash[..7].to_string()),
                            )
                            .child(age),
                    );
            }
        }
        if let Some(details) = &page.details {
            let mut files = details.files.iter().enumerate().peekable();
            while let Some((_, first)) = files.peek() {
                let group = &first.group;
                let n = files.clone().take_while(|(_, f)| f.group == *group).count();
                if !group.is_empty() {
                    body = body.child(
                        muted()
                            .font_weight(FontWeight::MEDIUM)
                            .mt(px(space::MD))
                            .mb(px(space::XS))
                            .child(format!("{group} {n}")),
                    );
                }
                for (index, file) in files.by_ref().take(n) {
                    body = body.child(self.file_row(id, page, index, file, cx));
                }
            }
        }
        panel
            .child(focus_scroll("detail-scroll", &page.files, body))
            .when(!narrow, |el| {
                el.child(crate::scrollbar::page(
                    "detail-scrollbar",
                    page.files.clone(),
                    cx,
                ))
            })
    }

    pub(in crate::sidebar) fn session_branch(
        &self,
        row: &gsp_core::SessionRow,
    ) -> Option<(String, usize)> {
        let page = self.graphs.pages.get(&row.session.workspace_id)?;
        let Graph::Ready(repo) = &page.data else {
            return None;
        };
        let tree = repo
            .trees
            .iter()
            .find(|t| t.sessions.contains(&row.session.id))?;
        self.tree_label(page, &tree.path)
    }

    fn tree_label(&self, page: &Page, path: &Path) -> Option<(String, usize)> {
        let Graph::Ready(repo) = &page.data else {
            return None;
        };
        let tree = repo.trees.iter().find(|t| t.path == path)?;
        let lane = if repo.base.as_ref().is_some_and(|b| b.name == tree.name) {
            0
        } else {
            *self.graphs.colors.get(path)?
        };
        Some((tree.name.clone(), lane))
    }

    fn file_row(
        &self,
        id: u64,
        page: &Page,
        index: usize,
        file: &FileChange,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let c = self.colors();
        let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
        let color = match file.status {
            'A' => c.ready,
            'D' => c.danger,
            _ => c.lanes[2],
        };
        let also = file
            .also
            .iter()
            .filter_map(|path| self.tree_label(page, path))
            .collect::<Vec<_>>();
        let mut tip = file.path.clone();
        for (name, _) in &also {
            tip.push('\n');
            tip.push_str(name);
        }
        let selected = page.file == Some(index);
        let mut row = div()
            .id(SharedString::from(format!("graph-file-{index}")))
            .keyboard(c)
            .test_support()
            .track_focus(&page.file_focus[index])
            .cursor_pointer()
            .rounded(px(5.))
            .hover(move |s| s.bg(rgba(c.hover)))
            .tooltip(move |w, cx| component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
            .on_click(cx.listener(move |this, _, w, cx| {
                if let Some(page) = this.graphs.pages.get_mut(&id) {
                    page.file = Some(index);
                    page.diff = Some(Default::default());
                    page.back.focus(w, cx);
                    cx.notify();
                }
            }))
            .when(selected, |el| el.bg(rgb(c.selected)))
            .flex()
            .items_center()
            .gap(px(space::XS))
            .h(px(28.))
            .px(px(space::TIGHT))
            .child(
                div()
                    .flex_none()
                    .w(px(14.))
                    .text_size(px(type_size::LABEL))
                    .text_color(rgb(color))
                    .child(file.status.to_string()),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(space::XS))
                    .child(
                        div()
                            .min_w_0()
                            .flex_none()
                            .max_w(relative(0.84))
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(c.secondary))
                            .text_size(px(type_size::DETAIL))
                            .child(folder.to_owned()),
                    ),
            );
        if !also.is_empty() {
            let (label, color) = if also.len() == 1 {
                (also[0].0.clone(), c.lanes[also[0].1])
            } else {
                (format!("{} worktrees", also.len()), c.secondary)
            };
            row = row.child(
                div()
                    .flex()
                    .min_w_0()
                    .max_w(relative(0.44))
                    .items_center()
                    .gap(px(space::XS))
                    .child(
                        svg()
                            .path("icons/copy.svg")
                            .size(px(12.))
                            .flex_none()
                            .text_color(rgb(color)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(rgb(c.secondary))
                            .text_size(px(type_size::LABEL))
                            .child(label),
                    ),
            );
        }
        if let Some((added, removed)) = file.lines {
            row = row
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(c.ready))
                        .text_size(px(type_size::DETAIL))
                        .child(format!("+{added}")),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(c.danger))
                        .text_size(px(type_size::DETAIL))
                        .child(format!("−{removed}")),
                );
        }
        row.a11y_disabled(false)
    }
}

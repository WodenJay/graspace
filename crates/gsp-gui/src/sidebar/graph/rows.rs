use super::super::view::{Keyboard, marker, session_icon};
use super::{Desktop, Graph, HEIGHT, PAGE, Page, WIDTH, layout::Row, paint};
use crate::tokens::{Colors, radius, space, type_size};
use gpui_kit::{base::A11yDisabledExt, prelude::FluentBuilder, *};
use std::time::{SystemTime, UNIX_EPOCH};

const BRANCH: f32 = 170.;

pub(super) fn age(date: u64) -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .saturating_sub(date);
    match seconds {
        0..60 => "just now".into(),
        60..5400 => format!("{} min", seconds / 60),
        5400..86400 => format!("{} hr", (seconds + 1800) / 3600),
        _ => format!("{} d", seconds / 86400),
    }
}

pub(super) fn badge(name: String, branch: bool, color: u32) -> Div {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(space::INSET))
        .px(px(space::CONTROL_Y))
        .h(px(20.))
        .rounded(px(5.))
        .bg(rgb(color).opacity(0.16))
        .border_1()
        .border_color(rgb(color).opacity(0.3))
        .when(branch, |el| {
            el.child(
                svg()
                    .path("icons/git-branch.svg")
                    .size(px(12.))
                    .flex_none()
                    .text_color(rgb(color)),
            )
        })
        .child(div().min_w_0().truncate().child(name))
}

fn branch(row: &Row, c: Colors) -> Div {
    let mut col = div()
        .w(px(BRANCH))
        .flex_none()
        .flex()
        .items_center()
        .h_full()
        .text_size(px(type_size::LABEL));
    if let Some((name, n)) = &row.label {
        let color = n.map_or(c.muted, |n| c.lanes[n]);
        col = col
            .child(badge(name.clone(), true, color))
            .child(paint::connector(color));
    } else if !row.tags.is_empty() {
        col = col
            .child(badge(row.tags.join(", "), false, c.muted))
            .child(paint::connector(c.muted));
    }
    col
}

impl Desktop {
    pub(super) fn graph_list(&self, id: u64, page: &Page, cx: &mut Context<Self>) -> Div {
        let c = self.colors();
        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .max_w(px(WIDTH))
            .pt(px(space::ICON_GAP));
        if let Graph::Failed(message) = &page.data {
            return body.child("Can't read this repository").child(
                div()
                    .text_color(rgb(c.secondary))
                    .child(message.lines().next().unwrap_or_default().to_owned()),
            );
        }
        let width = paint::width(page.lanes);
        body = body.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .h(px(HEIGHT))
                .px(px(space::SM))
                .text_color(rgb(c.secondary))
                .text_size(px(type_size::LABEL))
                .child(div().w(px(BRANCH)).flex_none().child("Branch"))
                .child(div().w(px(width)).flex_none().child("Graph"))
                .child(div().flex_1().min_w_0().truncate().child("Description"))
                .child("Date"),
        );
        let rows = list(
            page.list.clone(),
            cx.processor(move |this, index: usize, _, cx| {
                let Some(page) = this.graphs.pages.get_mut(&id) else {
                    return div().into_any_element();
                };
                if index + 15 >= page.rows.len()
                    && let Graph::Ready(repo) = &page.data
                    && repo.more
                {
                    page.limit = repo.commits.len() + PAGE;
                }
                let Some(row) = page.rows.get(index) else {
                    return div().into_any_element();
                };
                let selected = page.selected == index;
                let mut item = div()
                    .id(SharedString::from(format!("graph-row-{index}")))
                    .keyboard(c)
                    .test_support()
                    .flex()
                    .items_center()
                    .px(px(space::SM))
                    .h(px(HEIGHT))
                    .w_full()
                    .rounded(px(radius::ROW))
                    .when(!selected, |el| el.hover(move |el| el.bg(rgba(c.hover))))
                    .when(selected, |el| el.bg(rgb(c.selected)))
                    .when(selected, |el| el.track_focus(&page.focus))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let narrow = this.narrow_graph(w);
                        if let Some(page) = this.graphs.pages.get_mut(&id) {
                            page.select(index);
                            page.drill_down = narrow;
                            if narrow {
                                page.back.focus(w, cx);
                            } else {
                                page.focus.focus(w, cx);
                            }
                            cx.notify();
                        }
                    }))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, cx| {
                        let Some(page) = this.graphs.pages.get_mut(&id) else {
                            return;
                        };
                        let last = page.rows.len().saturating_sub(1);
                        let step = (f32::from(page.list.viewport_bounds().size.height) / HEIGHT)
                            .floor()
                            .max(1.) as usize;
                        let next = match event.keystroke.key.as_str() {
                            "pageup" => index.saturating_sub(step),
                            "pagedown" => (index + step).min(last),
                            "up" => index.saturating_sub(1),
                            "down" => (index + 1).min(last),
                            "home" => 0,
                            "end" => last,
                            _ => return,
                        };
                        page.select(next);
                        if next == last || next == 0 {
                            page.list.scroll_to(ListOffset {
                                item_ix: next,
                                offset_in_item: px(0.),
                            });
                        } else {
                            page.list.scroll_to_reveal_item(next);
                        }
                        page.focus.focus(w, cx);
                        w.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .child(branch(row, c))
                    .child(paint::graph(row, c, width))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .when(row.changes.is_some(), |el| {
                                el.font_weight(FontWeight::MEDIUM)
                            })
                            .when(row.base, |el| el.text_color(rgb(c.secondary)))
                            .child(row.subject.clone()),
                    );
                if let Some(changes) = &row.changes {
                    item = item
                        .child(
                            div()
                                .ml(px(space::SM))
                                .flex_none()
                                .text_size(px(type_size::DETAIL))
                                .text_color(rgb(c.ready))
                                .child(format!("+{}", changes.added)),
                        )
                        .child(
                            div()
                                .ml(px(space::XS))
                                .flex_none()
                                .text_size(px(type_size::DETAIL))
                                .text_color(rgb(c.danger))
                                .child(format!("−{}", changes.removed)),
                        );
                }
                if row.label.is_some() && !row.tags.is_empty() {
                    item = item.child(badge(row.tags.join(", "), false, c.muted));
                }
                for session in page.sessions(id, row, &this.sidebar) {
                    item = item.child(
                        div()
                            .id(SharedString::from(format!(
                                "graph-session-{}",
                                session.session.id
                            )))
                            .test_support()
                            .flex()
                            .flex_none()
                            .items_center()
                            .ml(px(space::SM))
                            .gap(px(space::TIGHT))
                            .child(session_icon(session, c))
                            .children(marker(session.state(), c)),
                    );
                }
                item.child(div().flex_1())
                    .child(
                        div()
                            .flex_none()
                            .ml(px(space::SM))
                            .text_color(rgb(c.secondary))
                            .text_size(px(type_size::DETAIL))
                            .when(row.date != 0, |el| el.child(age(row.date))),
                    )
                    .a11y_disabled(false)
                    .into_any_element()
            }),
        )
        .flex_1()
        .min_h_0()
        .w_full();
        body.child(rows)
    }
}

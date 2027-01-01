use super::{
    Desktop,
    menus::Target,
    view::{Keyboard, icon},
    workspace_label,
};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    base::A11yDisabledExt,
    component::{
        Disableable,
        button::{Button, ButtonGroup, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};
use gsp_core::{PLAYGROUND, SessionRow, Status};
use std::time::{SystemTime, UNIX_EPOCH};

fn age(row: &SessionRow, now: u64) -> String {
    let seconds = now.saturating_sub(row.activity.since_ms.unwrap_or(row.updated)) / 1000;
    let duration = match seconds {
        0..60 => format!("{seconds} sec"),
        60..3600 => format!("{} min", seconds / 60),
        3600..86400 => format!("{} hr", seconds / 3600),
        _ => format!("{} d", seconds / 86400),
    };
    match row.status {
        Status::Blocked => format!("Waiting for {duration}"),
        Status::Done => format!("Finished {duration} ago"),
        Status::Working => format!("Working for {duration}"),
        Status::None if row.session.agent.is_none() => format!("Open for {duration}"),
        Status::None => format!("Idle for {duration}"),
    }
}

impl Desktop {
    pub(super) fn overview_header(&self, id: u64, compact: bool, cx: &mut Context<Self>) -> Div {
        let colors = self.colors();
        let workspace = self.sidebar.workspace(id);
        let path = workspace_label(&workspace.directory);
        let groups = self.sidebar.overview(id);
        let history = self.past.as_ref().filter(|past| !past.rows.is_empty());
        let empty = (groups.is_empty() && history.is_none()) || id == PLAYGROUND;
        let mut content = div().w_full().max_w(px(780.)).flex_none();
        if id != PLAYGROUND {
            let header = div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(space::SM))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .when(compact && !empty, |el| el.flex_none().w_full())
                        .child(
                            div()
                                .truncate()
                                .text_size(px(type_size::TITLE))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(workspace.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_color(rgb(colors.secondary))
                                .child(path.clone()),
                        ),
                )
                .when(!empty, |el| el.child(self.start_button(id, cx)))
                .child(
                    Button::new("overview-more")
                        .ghost()
                        .icon(component::Icon::default().path("icons/ellipsis.svg"))
                        .tooltip("Workspace options")
                        .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                            this.open_menu(
                                Target::Workspace(id),
                                e.position() + point(px(0.), px(18.)),
                                w,
                                cx,
                            )
                        })),
                );
            content = content.child(header);
        }
        if empty {
            let playground = id == PLAYGROUND;
            content = content.child(
                div()
                    .mt(px(if compact {
                        space::PAGE_Y
                    } else {
                        space::SEARCH_TOP
                    }))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(space::SM))
                    .child(icon(
                        if playground {
                            "flask-conical"
                        } else {
                            "folder"
                        },
                        colors.muted,
                    ))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if playground {
                                "Playground"
                            } else {
                                "No sessions yet"
                            }),
                    )
                    .when(!playground, |el| {
                        el.child(
                            div()
                                .w_full()
                                .text_center()
                                .truncate()
                                .text_color(rgb(colors.secondary))
                                .child(format!("Sessions you start here work in {path}")),
                        )
                    })
                    .child(div().mt(px(space::LG)).child(self.start_button(id, cx))),
            );
        } else if !groups.is_empty() {
            if groups[0].0 == Status::None {
                content = content.child(
                    div()
                        .mt(px(space::XL))
                        .text_color(rgb(colors.secondary))
                        .child("Nothing needs you"),
                );
            }
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            for (status, rows) in groups {
                let (label, color) = match status {
                    Status::Blocked => ("Needs you", colors.blocked),
                    Status::Done => ("Finished", colors.done),
                    Status::Working => ("Working", colors.ink),
                    Status::None => ("Idle", colors.muted),
                };
                let dot = div()
                    .size(px(7.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(color))
                    .when(status != Status::None, |dot| dot.bg(rgb(color)));
                content = content
                    .child(
                        div()
                            .mt(px(space::XL))
                            .mb(px(space::SM))
                            .flex()
                            .items_center()
                            .gap(px(space::SM))
                            .child(dot)
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                            .child(
                                div()
                                    .text_color(rgb(colors.secondary))
                                    .child(rows.len().to_string()),
                            ),
                    )
                    .children(rows.into_iter().map(|row| self.overview_row(row, now, cx)));
            }
        }
        content
            .pt(px(if compact { space::LG } else { space::INDENT }))
            .when_some(history, |el, past| el.child(self.past_filter(past, cx)))
    }

    fn start_button(&self, id: u64, cx: &mut Context<Self>) -> ButtonGroup {
        ButtonGroup::new("overview-new")
            .flex_none()
            .primary()
            .disabled(self.pending())
            .child(
                Button::new("overview-start")
                    .rounded(px(radius::CONTROL))
                    .icon(component::Icon::default().path("icons/plus.svg"))
                    .label(match self.new_button() {
                        super::Kind::Agent => "New session",
                        super::Kind::Terminal => "New terminal",
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.new_session(cx))),
            )
            .child(
                Button::new("overview-kinds")
                    .rounded(px(radius::CONTROL))
                    .icon(component::Icon::default().path("icons/chevron-down.svg"))
                    .tooltip("Choose session type")
                    .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                        this.open_menu(
                            Target::Kinds(id),
                            e.position() + point(px(0.), px(18.)),
                            w,
                            cx,
                        )
                    })),
            )
    }

    fn overview_row(
        &self,
        row: &SessionRow,
        now: u64,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = self.colors();
        let id = row.session.id;
        let blocked = row.status == Status::Blocked;
        let conclusion = blocked || row.status == Status::Done;
        let line_height = space::COMPACT_PAGE;
        let tint = move |alpha: u32| rgba(colors.blocked << 8 | alpha);
        div()
            .id(SharedString::from(format!("overview-session-{id}")))
            .keyboard(colors)
            .test_support()
            .cursor_pointer()
            .rounded(px(radius::ROW))
            .py(px(space::SM))
            .when(blocked, |el| {
                el.p(px(space::ACTION_GAP))
                    .mb(px(space::XS))
                    .bg(tint(24))
                    .border_1()
                    .border_color(tint(64))
            })
            .hover(move |el| {
                el.bg(if blocked {
                    tint(40)
                } else {
                    rgba(colors.hover)
                })
            })
            .on_click(cx.listener(move |this, _, w, cx| {
                this.open(id, w, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(space::ICON_GAP))
                    .child(icon(
                        if row.session.agent.is_some() {
                            "agent"
                        } else {
                            "terminal"
                        },
                        colors.muted,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(row.title().into_owned()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(type_size::DETAIL))
                            .text_color(rgb(if blocked {
                                colors.ink
                            } else {
                                colors.secondary
                            }))
                            .child(age(row, now)),
                    ),
            )
            .when_some(row.activity.detail.clone(), |el, detail| {
                // Clip from the top after wrapping so the conclusion survives narrow windows.
                el.child(
                    div()
                        .ml(px(space::LG + space::ICON_GAP))
                        .mt(px(space::TIGHT))
                        .text_color(rgb(if conclusion {
                            colors.ink
                        } else {
                            colors.secondary
                        }))
                        .line_height(px(line_height))
                        .max_h(px(line_height * if conclusion { 3. } else { 1. }))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .child(div().flex_none().w_full().child(detail)),
                )
            })
            .a11y_disabled(false)
    }
}

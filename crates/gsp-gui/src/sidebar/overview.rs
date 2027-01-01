use super::{
    Desktop,
    menus::Target,
    view::{Keyboard, icon, marker, session_icon, session_name},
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
use gsp_core::{SessionRow, SessionState, Status};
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
    pub(super) fn title(&self, id: u64, compact: bool, empty: bool, cx: &mut Context<Self>) -> Div {
        let colors = self.colors();
        let workspace = self.sidebar.workspace(id);
        let path = workspace_label(&workspace.directory);
        div()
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
                            .id("overview-title")
                            .test_support()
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
                            Target::Overview(id),
                            e.position() + point(px(0.), px(18.)),
                            w,
                            cx,
                        )
                    })),
            )
            .pt(px(if compact { space::LG } else { space::INDENT }))
    }

    pub(super) fn overview_header(&self, id: u64, compact: bool, cx: &mut Context<Self>) -> Div {
        let colors = self.colors();
        let path = workspace_label(&self.sidebar.workspace(id).directory);
        let groups = self.sidebar.overview(id);
        let history = self.past.as_ref().filter(|past| !past.rows.is_empty());
        let empty = groups.is_empty() && history.is_none();
        let mut content = div().w_full().max_w(px(self.page_width(id))).flex_none();
        if !self.has_tabs(id) {
            content = content.child(self.title(id, compact, empty, cx));
        }
        if empty {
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
                    .child(icon(super::view::workspace_icon(id), colors.muted))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("No sessions yet"),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .truncate()
                            .text_color(rgb(colors.secondary))
                            .child(format!("Sessions you start here work in {path}")),
                    )
                    .when(!self.has_tabs(id), |el| {
                        el.child(div().mt(px(space::LG)).child(self.start_button(id, cx)))
                    }),
            );
        } else if !groups.is_empty() {
            if groups[0].0 == SessionState::Idle {
                content = content.child(
                    div()
                        .mt(px(space::XL))
                        .text_color(rgb(colors.secondary))
                        .child("Nothing needs you"),
                );
            }
            for (state, rows) in groups {
                let label = match state {
                    SessionState::NeedsYou => "Needs you",
                    SessionState::Working => "Working",
                    SessionState::Idle => "Idle",
                    SessionState::Ended => continue,
                };
                content = content
                    .child(
                        div()
                            .mt(px(space::XL))
                            .mb(px(space::SM))
                            .flex()
                            .items_center()
                            .gap(px(space::SM))
                            .children(marker(state, colors))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                            .child(
                                div()
                                    .text_color(rgb(colors.secondary))
                                    .child(rows.len().to_string()),
                            ),
                    )
                    .children(
                        rows.into_iter()
                            .map(|row| self.overview_row(row, false, cx)),
                    );
            }
        }
        content.when_some(history, |el, past| el.child(self.past_filter(past, cx)))
    }

    fn start_button(&self, id: u64, cx: &mut Context<Self>) -> ButtonGroup {
        let buttons = self.launch_buttons();
        let group = ButtonGroup::new("overview-new")
            .flex_none()
            .primary()
            .disabled(self.pending())
            .children(buttons.into_iter().enumerate().map(|(slot, choice)| {
                Button::new(if slot == 0 {
                    "overview-start"
                } else {
                    "overview-second"
                })
                .rounded(px(radius::CONTROL))
                .icon(component::Icon::default().path(format!("icons/{}.svg", choice.icon())))
                .accessibility_label(choice.label)
                .tooltip(choice.label)
                .on_click(cx.listener(move |this, _, _, cx| this.start_in(id, slot, choice, cx)))
            }));
        if self.other_types().is_empty() {
            return group;
        }
        group.child(
            self.more_types(
                Button::new("overview-kinds")
                    .rounded(px(radius::CONTROL))
                    .icon(component::Icon::default().path("icons/chevron-down.svg")),
                super::launch::Site::Overview(id),
                cx,
            ),
        )
    }

    pub(super) fn overview_row(
        &self,
        row: &SessionRow,
        in_details: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = self.colors();
        let id = row.session.id;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let conclusion = row.state() == SessionState::NeedsYou;
        let lines = match row.state() {
            SessionState::NeedsYou => 3.,
            SessionState::Working => 2.,
            _ => 1.,
        };
        let line_height = space::COMPACT_PAGE;
        let detail = || {
            div()
                .ml(px(space::LG + space::ICON_GAP))
                .mt(px(space::TIGHT))
                .max_w(px(72. * type_size::BODY * 0.68))
                .line_height(px(line_height))
        };
        div()
            .id(SharedString::from(format!("overview-session-{id}")))
            .keyboard(colors)
            .test_support()
            .rounded(px(radius::ROW))
            .py(px(space::SM))
            .hover(move |el| el.bg(rgba(colors.hover)))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.open(id, w, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(space::ICON_GAP))
                    .child(session_icon(row, colors))
                    .child(session_name(row, colors).flex_1().min_w_0())
                    .when(in_details, |el| el.children(marker(row.state(), colors)))
                    .when(!in_details, |el| {
                        el.when_some(self.session_branch(row), |el, (name, lane)| {
                            el.child(
                                div()
                                    .id(SharedString::from(format!("session-branch-{id}-{name}")))
                                    .test_support()
                                    .flex()
                                    .items_center()
                                    .gap(px(space::TIGHT))
                                    .max_w(relative(0.35))
                                    .min_w_0()
                                    .text_size(px(type_size::DETAIL))
                                    .text_color(rgb(colors.secondary))
                                    .child(
                                        svg()
                                            .path("icons/git-branch.svg")
                                            .size(px(12.))
                                            .flex_none()
                                            .text_color(rgb(colors.lanes[lane])),
                                    )
                                    .child(div().truncate().child(name)),
                            )
                        })
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(type_size::DETAIL))
                            .text_color(rgb(if conclusion {
                                colors.ink
                            } else {
                                colors.secondary
                            }))
                            .child(age(row, now)),
                    ),
            )
            .when_some(row.activity.task.clone(), |el, task| {
                el.child(
                    detail()
                        .truncate()
                        .text_color(rgb(colors.secondary))
                        .child(task),
                )
            })
            .when_some(row.activity.progress.clone(), |el, progress| {
                // Clip from the top after wrapping so the conclusion survives narrow windows.
                el.child(
                    detail()
                        .text_color(rgb(if lines > 1. {
                            colors.ink
                        } else {
                            colors.secondary
                        }))
                        .max_h(px(line_height * lines))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .child(div().flex_none().w_full().child(progress)),
                )
            })
            .when_some(row.activity.action.clone(), |el, action| {
                el.child(
                    detail()
                        .truncate()
                        .font_family(self.settings.font.clone())
                        .text_size(px(type_size::DETAIL))
                        .text_color(rgb(colors.muted))
                        .child(action),
                )
            })
            .a11y_disabled(false)
    }
}

use super::{Command, Desktop, view::*};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    component::{
        Icon, WindowExt,
        button::Button,
        input::{Input, InputEvent, InputState},
        menu::PopupMenuItem,
    },
    prelude::FluentBuilder,
    *,
};
use gsp_core::{Organize, SessionRow, Sort};

pub(super) struct Page {
    pub input: Entity<InputState>,
    scroll: ScrollHandle,
    archived: bool,
    sort: Sort,
    project: Option<String>,
}

pub(super) struct Quick {
    restore: FocusHandle,
    input: Entity<InputState>,
    index: usize,
    scroll: ScrollHandle,
}

fn symbol(row: &SessionRow) -> &'static str {
    if row.session.agent.is_some() {
        "agent"
    } else {
        "terminal"
    }
}

fn subtitle(row: &SessionRow) -> String {
    let path = super::workspace_label(&row.session.workspace);
    if row.updated == 0 {
        return path;
    }
    let time = jiff::Timestamp::from_millisecond(row.updated as i64)
        .unwrap()
        .to_zoned(jiff::tz::TimeZone::system());
    format!("{}, {path}", time.strftime("%b %-d, %-I:%M %p"))
}

impl Desktop {
    pub(super) fn archive(&mut self, id: u64, confirmed: bool) {
        self.error = None;
        let _ = self.commands.send(Command::Archive(id, confirmed));
    }

    pub(super) fn confirm_action(
        &self,
        id: u64,
        resume: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.sidebar.rows.iter().find(|r| r.session.id == id) else {
            return;
        };
        let (title, text, action) = if resume {
            (
                "Resume with default settings?",
                format!(
                    "“{}” used custom options. Resuming without them may give the agent access to more tools.",
                    row.title()
                ),
                "Resume with defaults",
            )
        } else {
            (
                "Archive this session?",
                format!(
                    "“{}” is still running. Archiving stops it. You can restore it from Sessions.",
                    row.title()
                ),
                "Stop and archive",
            )
        };
        let view = cx.weak_entity();
        w.open_alert_dialog(cx, move |dialog, _, cx| {
            let view = view.clone();
            dialog
                .bg(component::Theme::global(cx).popover)
                .rounded(px(radius::DIALOG))
                .confirm()
                .entrance(component::dialog::DialogEntrance::FadeSlide)
                .centered()
                .width(px(402.))
                .title(title)
                .close_button(false)
                .child(text.clone())
                // A primary action would give Enter to Stop or Resume on open.
                .ok_variant(component::button::ButtonVariant::Secondary)
                .ok_text(action)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if resume {
                            this.start(Command::Reopen(id, true), cx);
                        } else {
                            this.archive(id, true);
                        }
                    });
                    true
                })
        });
    }

    fn search_input(
        &self,
        hint: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| InputState::new(w, cx).placeholder(hint));
        input.update(cx, |input, cx| input.focus(w, cx));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(q) = &mut this.quick {
                    q.index = 0;
                    q.scroll.scroll_to_item(0);
                }
                cx.notify();
            }
        })
        .detach();
        input
    }

    pub(super) fn open_page(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.page = Some(Page {
            input: self.search_input("Search active sessions", w, cx),
            scroll: ScrollHandle::new(),
            archived: false,
            sort: Sort::Updated,
            project: None,
        });
        self.update_viewing(w);
        cx.notify();
    }

    fn open_row(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        self.leaving_quick = self.quick.take();
        if !self.open(id, w, cx) {
            self.start(Command::Reopen(id, false), cx);
        }
    }

    pub(super) fn open_quick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.quick = Some(Quick {
            restore: self.return_focus(w, cx),
            input: self.search_input("Search sessions, projects and workspaces", w, cx),
            index: 0,
            scroll: Default::default(),
        });
        cx.notify();
    }

    fn close_quick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(quick) = self.quick.take() {
            quick.restore.focus(w, cx);
            self.leaving_quick = Some(quick);
        }
        cx.notify();
    }

    pub(super) fn quick_key(&mut self, key: &Keystroke, w: &mut Window, cx: &mut Context<Self>) {
        let q = self.quick.as_mut().unwrap();
        let hits = self.sidebar.search(&q.input.read(cx).value());
        let last = hits.len().saturating_sub(1);
        q.index = q.index.min(last);
        match key.key.as_str() {
            "escape" => self.close_quick(w, cx),
            "tab" => (),
            "enter" => {
                if let Some(row) = hits.get(q.index) {
                    self.open_row(row.session.id, w, cx);
                }
            }
            "up" | "down" => {
                q.index = if key.key == "up" {
                    q.index.saturating_sub(1)
                } else {
                    (q.index + 1).min(last)
                };
                q.scroll.scroll_to_item(q.index);
            }
            _ => return,
        }
        cx.notify();
        cx.stop_propagation();
        w.prevent_default();
    }

    pub(super) fn quick_layer(
        &self,
        q: &Quick,
        opacity: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = self.colors();
        let hits = self.sidebar.search(&q.input.read(cx).value());
        let selected = q.index.min(hits.len().saturating_sub(1));
        let mut results = div()
            .id("results")
            .track_scroll(&q.scroll)
            .overflow_y_scroll()
            .max_h(px(340.));
        if hits.is_empty() {
            results = results.child(
                div()
                    .p(px(space::MD))
                    .text_color(rgb(colors.muted))
                    .child("No matches"),
            );
        }
        for (i, row) in hits.into_iter().enumerate() {
            let id = row.session.id;
            let project = row.label.project.clone().unwrap_or_else(|| {
                row.session
                    .workspace
                    .file_name()
                    .unwrap_or(row.session.workspace.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            });
            let hint = if self.sidebar.archived.iter().any(|r| r.session.id == id) {
                format!("Archived, {project}")
            } else {
                project
            };
            results = results.child(
                line(symbol(row), row.title().into_owned(), colors.secondary)
                    .id(("hit", id))
                    .cursor_pointer()
                    .when(i == selected, |el| el.bg(rgb(colors.selected)))
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .child(div().flex_1())
                    .child(
                        div()
                            .truncate()
                            .text_color(rgb(colors.muted))
                            .text_size(px(type_size::LABEL))
                            .child(hint),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| this.open_row(id, w, cx))),
            );
        }
        div()
            .key_context("QuickSearch")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .opacity(opacity)
            .pt(px(space::SEARCH_TOP))
            .bg(rgba(crate::tokens::SCRIM))
            .child(
                div()
                    .w(px(560.))
                    .h_auto()
                    .flex()
                    .flex_col()
                    .gap(px(space::SM))
                    .rounded(px(radius::POPOVER))
                    .bg(rgb(colors.surface))
                    .border_1()
                    .border_color(rgb(colors.selected))
                    .shadow_lg()
                    .p(px(space::SM))
                    .on_mouse_down_out(cx.listener(|this, _, w, cx| this.close_quick(w, cx)))
                    .child(Input::new(&q.input).prefix(Icon::default().path("icons/search.svg")))
                    .child(results),
            )
            .when(self.quick.is_none(), |el| {
                el.child(div().absolute().inset_0().occlude())
            })
    }

    fn filters(&self, page: &Page, cx: &Context<Self>) -> impl IntoElement + use<> {
        let colors = self.colors();
        let mut tabs = div()
            .flex()
            .flex_none()
            .rounded(px(radius::ROW))
            .p(px(space::INSET))
            .bg(rgb(colors.side));
        for (archived, text, id) in [(false, "Active", "active"), (true, "Archived", "archived")] {
            tabs = tabs.child(
                div()
                    .child(text)
                    .id(id)
                    .keyboard(colors)
                    .test_support()
                    .cursor_pointer()
                    .px(px(space::MD))
                    .py(px(space::CONTROL_Y))
                    .rounded(px(radius::CONTROL))
                    .when(page.archived == archived, |el| el.bg(rgb(colors.selected)))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let page = this.page.as_mut().unwrap();
                        page.archived = archived;
                        page.input.update(cx, |input, cx| {
                            input.set_placeholder(
                                if archived {
                                    "Search archived sessions"
                                } else {
                                    "Search active sessions"
                                },
                                w,
                                cx,
                            );
                            input.focus(w, cx);
                        });
                        cx.notify();
                    })),
            );
        }
        let sorts = [
            (Sort::Updated, "Updated"),
            (Sort::Created, "Created"),
            (Sort::Name, "Name"),
        ];
        let current = page.sort;
        let view = cx.weak_entity();
        let sort = super::dropdown::dropdown(
            "sort-menu",
            Button::new("sort")
                .label(sorts.iter().find(|(s, _)| *s == current).unwrap().1)
                .icon(Icon::default().path("icons/arrow-down-wide-narrow.svg")),
            move |mut menu, _, _| {
                for (sort, label) in sorts {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(label).checked(current == sort).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                if let Some(page) = &mut this.page {
                                    page.sort = sort;
                                    cx.notify();
                                }
                            });
                        },
                    ));
                }
                menu
            },
        );
        let label = |p: Option<&str>| match p {
            None => "All projects".to_owned(),
            Some("") => "No project".to_owned(),
            Some(s) => s.to_owned(),
        };
        let current = page.project.clone();
        let projects = self.sidebar.projects.clone();
        let view = cx.weak_entity();
        let filter = super::dropdown::dropdown(
            "filter-menu",
            Button::new("filter")
                .max_w(px(180.))
                .label(label(current.as_deref()))
                .icon(Icon::default().path("icons/folder.svg")),
            move |mut menu, _, _| {
                for project in [None, Some(String::new())]
                    .into_iter()
                    .chain(projects.iter().cloned().map(Some))
                {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(project.as_deref()))
                            .checked(current == project)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    if let Some(page) = &mut this.page {
                                        page.project = project.clone();
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                menu.scrollable(true)
            },
        );
        div()
            .flex()
            .items_center()
            .gap(px(space::SM))
            .flex_none()
            .child(tabs)
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&page.input).prefix(Icon::default().path("icons/search.svg")),
                ),
            )
            .child(sort)
            .child(filter)
    }

    pub(super) fn sessions_page(
        &self,
        page: &Page,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = self.colors();
        let archived = page.archived;
        let rows = self.sidebar.page(
            archived,
            &page.input.read(cx).value(),
            page.sort,
            page.project.as_deref(),
        );
        let mut list = div()
            .id("page-rows")
            .track_scroll(&page.scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if rows.is_empty() {
            let msg = if archived && self.sidebar.archived.is_empty() {
                "No archived sessions"
            } else if !archived && self.sidebar.rows.is_empty() {
                "No active sessions"
            } else {
                "No sessions match"
            };
            list = list.child(
                div()
                    .text_color(rgb(colors.muted))
                    .pt(px(space::SECTION))
                    .text_center()
                    .child(msg),
            );
        }
        for group in rows.chunk_by(|a, b| a.label.project == b.label.project) {
            let name = group[0].label.project.as_deref().unwrap_or("No project");
            let count = group.len();
            list = list.child(
                line("folder", name.to_owned(), colors.muted)
                    .mt(px(space::LG))
                    .text_color(rgb(colors.secondary))
                    .font_weight(FontWeight::MEDIUM)
                    .child(
                        div()
                            .text_size(px(type_size::LABEL))
                            .text_color(rgb(colors.muted))
                            .child(format!(
                                "{count} session{}",
                                if count == 1 { "" } else { "s" }
                            )),
                    ),
            );
            for row in group {
                let id = row.session.id;
                list = list.child(
                    div()
                        .id(("result", id))
                        .keyboard(colors)
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(space::MD))
                        .h(px(60.))
                        .px(px(space::MD))
                        .rounded(px(radius::ROW))
                        .hover(move |el| el.bg(rgba(colors.hover)))
                        .child(icon(symbol(row), colors.secondary))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(row.title().into_owned()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(type_size::DETAIL))
                                        .text_color(rgb(colors.muted))
                                        .child(subtitle(row)),
                                ),
                        )
                        .children(super::projects::marker(row.status, colors))
                        .child(
                            Button::new(SharedString::from(format!("archive-{id}")))
                                .label(if archived { "Unarchive" } else { "Archive" })
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    // Archiving or restoring removes the focused row.
                                    this.pane_focus(cx).focus(w, cx);
                                    if archived {
                                        this.organize(Organize::Unarchive(id));
                                    } else {
                                        this.archive(id, false);
                                    }
                                })),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| this.open_row(id, w, cx))),
                );
            }
        }
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .px(px(space::PAGE_X))
            .pt(px(space::PAGE_Y))
            .items_center()
            .gap(px(space::LG))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(space::SM))
                    .when(self.hidden, |el| el.child(self.toggle_button(colors, cx)))
                    .w_full()
                    .max_w(px(756.))
                    .text_size(px(type_size::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Sessions"),
            )
            .child(div().w_full().max_w(px(756.)).child(self.filters(page, cx)))
            .when_some(self.error.clone(), |el, message| el.child(message))
            .child(list.w_full().max_w(px(756.)))
    }
}

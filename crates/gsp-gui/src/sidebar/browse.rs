use super::{Action, Command, Desktop, ListTarget, view::*};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    base::A11yDisabledExt,
    component::{
        Icon, WindowExt,
        button::Button,
        input::{InputEvent, InputState},
        menu::PopupMenuItem,
    },
    prelude::FluentBuilder,
    *,
};
use gsp_core::{Organize, SessionRow, Sort};

const TABS: [(bool, &str, &str); 2] = [(false, "Active", "active"), (true, "Archived", "archived")];

pub(super) struct Page {
    pub input: Entity<InputState>,
    scroll: ScrollHandle,
    archived: bool,
    sort: Sort,
    tabs: [FocusHandle; TABS.len()],
}

pub(super) struct Quick {
    restore: Option<FocusHandle>,
    input: Entity<InputState>,
    files: Option<FileSearch>,
    highlight: Highlight,
    scroll: ScrollHandle,
}

#[derive(Default)]
struct FileSearch {
    reader: Option<gsp_daemon::Files>,
    task: Option<Task<()>>,
    hits: Vec<gsp_core::Place>,
    selected: usize,
    failed: bool,
}

/// The result that Enter opens. Results re-sort while sessions work, so it
/// stays with its session instead of its position.
#[derive(Default)]
struct Highlight(Option<u64>);

impl Highlight {
    fn first(hits: &[&SessionRow]) -> Self {
        Self(hits.first().map(|row| row.session.id))
    }

    fn index(&self, hits: &[&SessionRow]) -> usize {
        hits.iter()
            .position(|row| Some(row.session.id) == self.0)
            .unwrap_or_default()
    }

    /// Returns the new position.
    fn step(&mut self, hits: &[&SessionRow], up: bool) -> usize {
        let index = self.index(hits);
        let next = if up {
            index.saturating_sub(1)
        } else {
            (index + 1).min(hits.len().saturating_sub(1))
        };
        self.0 = hits.get(next).map(|row| row.session.id);
        next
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
    pub(super) fn manage(&mut self, action: Action, cx: &mut Context<Self>) {
        self.send(Command::Manage(action, false), cx);
    }

    pub(super) fn confirm_action(&self, pending: Action, w: &mut Window, cx: &mut Context<Self>) {
        let (title, text, action) = match pending {
            Action::Archive(ListTarget::Workspace(id))
            | Action::Remove(ListTarget::Workspace(id)) => {
                let Some(workspace) = self.sidebar.workspaces.iter().find(|w| w.id == id) else {
                    return;
                };
                let name = &workspace.name;
                if matches!(pending, Action::Archive(_)) {
                    (
                        "Archive this workspace?",
                        format!(
                            "All running sessions in “{name}” will stop. Restore a session from Sessions to bring the workspace back."
                        ),
                        "Stop and archive",
                    )
                } else {
                    (
                        "Remove this workspace?",
                        format!(
                            "This stops any running sessions in “{name}” and removes all sessions, including archived ones, and their saved output. Your files and agent conversations stay on disk."
                        ),
                        "Remove workspace",
                    )
                }
            }
            Action::Resume(id)
            | Action::Archive(ListTarget::Session(id))
            | Action::Remove(ListTarget::Session(id)) => {
                let Some(row) = self
                    .sidebar
                    .rows
                    .iter()
                    .chain(&self.sidebar.archived)
                    .find(|r| r.session.id == id)
                else {
                    return;
                };
                let name = row.title();
                match pending {
                    Action::Resume(_) => (
                        "Resume with default settings?",
                        format!(
                            "“{name}” used custom options. Resuming without them may give the agent access to more tools."
                        ),
                        "Resume with defaults",
                    ),
                    Action::Archive(_) => (
                        "Archive this session?",
                        format!(
                            "“{name}” is still running. Archiving stops it. You can restore it from Sessions."
                        ),
                        "Stop and archive",
                    ),
                    Action::Remove(_) if row.live => (
                        "Remove this session?",
                        format!(
                            "“{name}” will stop and its saved output will be deleted. Your files and agent conversations stay on disk."
                        ),
                        "Stop and remove",
                    ),
                    Action::Remove(_) => (
                        "Remove this terminal?",
                        format!(
                            "Saved output for “{name}” will be deleted. Your files stay on disk."
                        ),
                        "Remove terminal",
                    ),
                }
            }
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
                        this.send(Command::Manage(pending, true), cx);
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
                if this.sidebar.quick().is_some_and(|q| q.files.is_some()) {
                    this.find_files(cx);
                } else if let Some(q) = this.sidebar.quick() {
                    let hits = this.sidebar.search(&q.input.read(cx).value());
                    let highlight = Highlight::first(&hits);
                    q.scroll.scroll_to_item(0);
                    this.sidebar.quick_mut().unwrap().highlight = highlight;
                }
                cx.notify();
            }
        })
        .detach();
        input
    }

    pub(super) fn open_page(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let page = Page {
            input: self.search_input("Search active sessions", w, cx),
            scroll: ScrollHandle::new(),
            archived: false,
            sort: Sort::Updated,
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
        };
        self.sidebar.browse(page);
        self.sync_page(w, cx);
        cx.notify();
    }

    fn open_row(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        // The daemon can refuse, so the keyboard must not wait for the session.
        self.close_quick(w, cx);
        self.open(id, w, cx);
    }

    pub(super) fn open_quick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let quick = Quick {
            restore: self.return_focus(w, cx),
            input: self.search_input(
                if self.editor.active {
                    "Search files"
                } else {
                    "Search sessions and workspaces"
                },
                w,
                cx,
            ),
            files: self.editor.active.then(FileSearch::default),
            highlight: Highlight::first(&self.sidebar.search("")),
            scroll: Default::default(),
        };
        self.sidebar.open_quick(quick);
        if self.editor.active {
            self.find_files(cx);
        }
        cx.notify();
    }

    fn find_files(&mut self, cx: &mut Context<Self>) {
        let quick = self.sidebar.quick_mut().unwrap();
        let files = quick.files.as_mut().unwrap();
        files.hits.clear();
        files.selected = 0;
        quick.scroll.scroll_to_item(0);
        // Keep at most one request in flight; skip intermediate keystrokes.
        if files.task.is_some() {
            return;
        }
        let query = quick.input.read(cx).value().to_string();
        let reader = files.reader.take();
        let client = self.client.clone();
        let scope = self.editor.search_scope();
        files.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut reader = match reader {
                        Some(reader) => reader,
                        None => client.files()?,
                    };
                    let hits = reader.find(&scope, &query)?;
                    std::io::Result::Ok((reader, query, hits))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(q) = this.sidebar.quick_mut() else {
                    return;
                };
                let Some(files) = q.files.as_mut() else {
                    return;
                };
                files.task = None;
                files.failed = result.is_err();
                if let Ok((reader, query, hits)) = result {
                    files.reader = Some(reader);
                    if q.input.read(cx).value() == query {
                        files.hits = hits;
                    } else {
                        this.find_files(cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn open_hit(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self
            .sidebar
            .quick()
            .and_then(|q| q.files.as_ref())
            .and_then(|files| files.hits.get(i))
            .cloned()
        else {
            return;
        };
        self.close_quick(w, cx);
        if self
            .sidebar
            .active_workspaces()
            .any(|ws| ws.id == place.workspace)
        {
            self.open_editor_file(place, w, cx);
        }
    }

    fn close_quick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut quick) = self.sidebar.close_quick() {
            if let Some(files) = &mut quick.files {
                files.task = None;
                files.reader = None;
            }
            self.restore_focus(&quick.restore, w, cx);
            self.leaving_quick = Some(quick);
        }
        cx.notify();
    }

    pub(super) fn quick_key(&mut self, key: &Keystroke, w: &mut Window, cx: &mut Context<Self>) {
        let q = self.sidebar.quick().unwrap();
        let hits = if q.files.is_none() {
            self.sidebar.search(&q.input.read(cx).value())
        } else {
            Vec::new()
        };
        match key.key.as_str() {
            "escape" => self.close_quick(w, cx),
            "tab" => (),
            "enter" if q.files.is_some() => {
                self.open_hit(q.files.as_ref().unwrap().selected, w, cx)
            }
            "up" | "down" if q.files.is_some() => {
                let q = self.sidebar.quick_mut().unwrap();
                let files = q.files.as_mut().unwrap();
                files.selected = if key.key == "up" {
                    files.selected.saturating_sub(1)
                } else {
                    (files.selected + 1).min(files.hits.len().saturating_sub(1))
                };
                q.scroll.scroll_to_item(files.selected);
            }
            "enter" => {
                if let Some(row) = hits.get(q.highlight.index(&hits)) {
                    self.open_row(row.session.id, w, cx);
                }
            }
            "up" | "down" => {
                let mut highlight = Highlight(q.highlight.0);
                q.scroll
                    .scroll_to_item(highlight.step(&hits, key.key == "up"));
                self.sidebar.quick_mut().unwrap().highlight = highlight;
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
        height: f32,
        opacity: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = self.colors();
        let top = if height < 600. {
            space::XL
        } else {
            space::SEARCH_TOP
                - if q.files.is_some() {
                    space::SECTION
                } else {
                    0.
                }
        };

        let mut results = div()
            .id("results")
            .track_scroll(&q.scroll)
            .overflow_y_scroll()
            .max_h(px((height
                - top
                - space::HEADER
                - space::PAGE_Y
                - space::LG)
                .clamp(34., if q.files.is_some() { 320. } else { 340. })));
        if let Some(files) = &q.files {
            if files.hits.is_empty() {
                let message = if files.task.is_some() {
                    "Searching…"
                } else if files.failed {
                    "Could not search files"
                } else {
                    "No matches"
                };
                results = results.child(
                    div()
                        .p(px(space::MD))
                        .text_color(rgb(colors.muted))
                        .child(message),
                );
            }
            for (i, place) in files.hits.iter().enumerate() {
                let (id, path) = (&place.workspace, &place.path);
                let Some(workspace) = self.sidebar.active_workspaces().find(|ws| ws.id == *id)
                else {
                    continue;
                };
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let folder = path
                    .parent()
                    .unwrap()
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/");
                let detail = |text: String| {
                    div()
                        .truncate()
                        .text_color(rgb(colors.muted))
                        .text_size(px(type_size::LABEL))
                        .child(text)
                };
                results = results.child(
                    div()
                        .id(SharedString::from(format!("file-hit-{i}")))
                        .test_support()
                        .flex()
                        .items_center()
                        .h(px(32.))
                        .flex_none()
                        .px(px(space::MD))
                        .gap(px(space::SM))
                        .rounded(px(radius::ROW))
                        .when(i == files.selected, |el| el.bg(rgb(colors.selected)))
                        .hover(move |el| el.bg(rgba(colors.hover)))
                        .child(self.entry_icon(&name, false, false))
                        .child(div().max_w(relative(0.5)).truncate().child(name))
                        .child(detail(folder).flex_1().min_w_0())
                        .child(detail(workspace.name.clone()).max_w(relative(0.4)))
                        .on_click(cx.listener(move |this, _, w, cx| this.open_hit(i, w, cx))),
                );
            }
        } else {
            let hits = self.sidebar.search(&q.input.read(cx).value());
            let selected = q.highlight.index(&hits);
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
                let workspace = self
                    .sidebar
                    .workspace(row.session.workspace_id)
                    .name
                    .clone();
                let hint = if self.sidebar.archived.iter().any(|r| r.session.id == id) {
                    format!("Archived, {workspace}")
                } else {
                    workspace
                };
                results = results.child(
                    line(symbol(row), row.title().into_owned(), colors.secondary)
                        .id(("hit", id))
                        .active(move |el| el.bg(rgb(colors.selected)))
                        .when(i == selected, |el| el.bg(rgb(colors.selected)))
                        .hover(move |el| el.bg(rgba(colors.hover)))
                        .child(
                            div()
                                .max_w(relative(0.4))
                                .truncate()
                                .text_color(rgb(colors.muted))
                                .text_size(px(type_size::LABEL))
                                .child(hint),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| this.open_row(id, w, cx))),
                );
            }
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
            .pt(px(top))
            .bg(rgba(crate::tokens::SCRIM))
            .child(
                div()
                    .w(px(560.))
                    .h_auto()
                    .flex()
                    .flex_col()
                    .gap(px(if q.files.is_some() {
                        space::TIGHT
                    } else {
                        space::SM
                    }))
                    .rounded(px(radius::POPOVER))
                    .bg(rgb(colors.surface))
                    .border_1()
                    .border_color(rgb(colors.selected))
                    .shadow_lg()
                    .p(px(space::SM))
                    .on_mouse_down_out(cx.listener(|this, _, w, cx| this.close_quick(w, cx)))
                    .child(if q.files.is_some() {
                        text_field(&q.input).appearance(false).bordered(false)
                    } else {
                        search_field(&q.input)
                    })
                    .child(results)
                    .child(crate::scrollbar::bar(
                        "results-scrollbar",
                        &q.scroll,
                        crate::scrollbar::Style::Compact,
                        cx,
                    )),
            )
            .when(self.sidebar.quick().is_none(), |el| {
                el.child(div().absolute().inset_0().occlude())
            })
    }

    fn filters(&self, page: &Page, compact: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let colors = self.colors();
        let mut tabs = div()
            .flex()
            .flex_none()
            .rounded(px(radius::ROW))
            .p(px(space::INSET))
            .bg(rgb(colors.side));
        for ((archived, text, id), focus) in TABS.into_iter().zip(&page.tabs) {
            tabs = tabs.child(
                div()
                    .child(text)
                    .id(id)
                    .keyboard(colors)
                    .test_support()
                    .track_focus(focus)
                    .px(px(space::MD))
                    .py(px(space::CONTROL_Y))
                    .rounded(px(radius::CONTROL))
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .when(page.archived == archived, |el| el.bg(rgb(colors.selected)))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let page = this.sidebar.browser_mut().unwrap();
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
                                if let Some(page) = this.sidebar.browser_mut() {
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
        let current = self.sidebar.filter();
        let workspaces = self.sidebar.workspaces.clone();
        let label = current.map_or_else(
            || "All workspaces".to_owned(),
            |id| self.sidebar.workspace(id).name.clone(),
        );
        let view = cx.weak_entity();
        let filter = super::dropdown::dropdown(
            "filter-menu",
            Button::new("filter")
                .max_w(px(180.))
                .label(label)
                .icon(Icon::default().path("icons/folder.svg")),
            move |mut menu, _, _| {
                for (workspace, name) in std::iter::once((None, "All workspaces".to_owned()))
                    .chain(workspaces.iter().map(|w| (Some(w.id), w.name.clone())))
                {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .checked(current == workspace)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.sidebar.set_filter(workspace);
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu.scrollable(true)
            },
        );
        let line = || div().flex().items_center().gap(px(space::SM));
        let search = div()
            .id("session-search")
            .test_support()
            .flex_1()
            .min_w_0()
            .child(search_field(&page.input));
        let fields = line().child(tabs).child(search);
        if compact {
            div()
                .flex()
                .flex_col()
                .gap(px(space::SM))
                .child(fields)
                .child(line().justify_between().child(sort).child(filter))
        } else {
            fields.child(sort).child(filter)
        }
    }

    pub(super) fn sessions_page(
        &self,
        page: &Page,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = self.colors();
        let compact = f32::from(window.viewport_size().width) - self.width(window) < 740.;
        let archived = page.archived;
        let rows = self.sidebar.page(
            archived,
            &page.input.read(cx).value(),
            page.sort,
            self.sidebar.filter(),
        );
        let padding = px(if compact { space::MD } else { space::PAGE_X });
        let column = || {
            div()
                .w_full()
                .max_w(px(756.) + padding * 2.)
                .px(padding)
                .flex_none()
        };
        let mut list = column();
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
        for group in rows.chunk_by(|a, b| a.session.workspace_id == b.session.workspace_id) {
            let name = &self.sidebar.workspace(group[0].session.workspace_id).name;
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
                        .flex()
                        .items_center()
                        .gap(px(space::MD))
                        .h(px(60.))
                        .px(px(space::MD))
                        .rounded(px(radius::ROW))
                        .hover(move |el| el.bg(rgba(colors.hover)))
                        .child(session_icon(row, colors))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(session_name(row, colors))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(type_size::DETAIL))
                                        .text_color(rgb(colors.muted))
                                        .child(subtitle(row)),
                                ),
                        )
                        .children(marker(row.state(), colors))
                        .child(
                            Button::new(SharedString::from(format!("archive-{id}")))
                                .label(if archived { "Unarchive" } else { "Archive" })
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    // Archiving or restoring removes the focused row.
                                    this.pane_focus(cx).focus(w, cx);
                                    if archived {
                                        this.organize(Organize::Unarchive(id), cx);
                                    } else {
                                        this.manage(Action::Archive(ListTarget::Session(id)), cx);
                                    }
                                })),
                        )
                        .when(archived, |el| {
                            el.child(
                                Button::new(SharedString::from(format!("remove-{id}")))
                                    .label("Remove")
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        cx.stop_propagation();
                                        this.pane_focus(cx).focus(w, cx);
                                        this.manage(Action::Remove(ListTarget::Session(id)), cx);
                                    })),
                            )
                        })
                        .on_click(cx.listener(move |this, _, w, cx| this.open_row(id, w, cx)))
                        .a11y_disabled(false),
                );
            }
        }
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .pt(px(if compact {
                space::SM
            } else {
                space::PAGE_Y - space::HEADER
            }))
            .items_center()
            .gap(px(space::LG))
            .child(
                column()
                    .flex()
                    .items_center()
                    .gap(px(space::SM))
                    .text_size(px(type_size::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Sessions"),
            )
            .child(column().child(self.filters(page, compact, cx)))
            .when_some(self.error(), |el, message| el.child(message))
            .child(focus_scroll(
                "browse-scroll",
                &page.scroll,
                div()
                    .id("page-rows")
                    .track_scroll(&page.scroll)
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(list),
            ))
            .child(crate::scrollbar::page(
                "browse-scrollbar",
                page.scroll.clone(),
                cx,
            ))
    }
}

#[::core::prelude::v1::test]
fn the_highlight_follows_its_session_when_results_reorder() {
    let list = |rows| crate::sidebar::tests::list(rows);
    let id = |sidebar: &gsp_core::Sidebar, highlight: &Highlight| {
        let hits = sidebar.search("");
        hits[highlight.index(&hits)].session.id
    };
    let mut sidebar = list(&[(1, "a"), (2, "b"), (3, "c")]);
    let mut highlight = Highlight::first(&sidebar.search(""));
    assert_eq!(id(&sidebar, &highlight), 3);
    sidebar.rows[0].updated = 4;
    assert_eq!(id(&sidebar, &highlight), 3);
    highlight.step(&sidebar.search(""), false);
    assert_eq!(id(&sidebar, &highlight), 2);
    sidebar.rows[1].updated = 5;
    assert_eq!(id(&sidebar, &highlight), 2);
    assert_eq!(
        highlight.step(&sidebar.search(""), true),
        0,
        "already first"
    );
    assert_eq!(id(&list(&[(7, "a"), (8, "b")]), &highlight), 8, "gone");
}

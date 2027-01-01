mod details;
mod diff;
mod layout;
pub(super) use layout::assign_colors;
mod paint;
mod rows;

use super::{Desktop, past::Past, view::Keyboard};
use crate::tokens::space;
use gpui_kit::{base::A11yDisabledExt, prelude::FluentBuilder, *};
use gsp_core::Graph;
use std::{collections::HashMap, path::PathBuf, time::Duration};

const PAGE: usize = 100;
const HEIGHT: f32 = 32.;
const WIDTH: f32 = 1180.;

#[derive(Default)]
pub(super) struct Graphs {
    pages: HashMap<u64, Page>,
    pub(super) colors: HashMap<PathBuf, usize>,
    pub poll: Option<Task<()>>,
}

struct Page {
    data: Graph,
    active: bool,
    selected: usize,
    drill_down: bool,
    back: FocusHandle,
    details: Option<gsp_core::Details>,
    files: ScrollHandle,
    file: Option<usize>,
    diff: Option<diff::Preview>,
    file_focus: Vec<FocusHandle>,
    tabs: [FocusHandle; 2],
    focus: FocusHandle,
    list: ListState,
    limit: usize,
    rows: Vec<layout::Row>,
    lanes: usize,
}

impl Page {
    fn new(cx: &App) -> Self {
        Self {
            data: Graph::Outside,
            active: false,
            selected: 0,
            drill_down: false,
            back: cx.focus_handle().tab_index(0).tab_stop(true),
            details: None,
            files: ScrollHandle::new(),
            file: None,
            diff: None,
            file_focus: vec![],
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            list: ListState::new(0, ListAlignment::Top, px(80.)),
            limit: PAGE,
            rows: vec![],
            lanes: 0,
        }
    }

    fn sessions<'a>(
        &self,
        id: u64,
        row: &layout::Row,
        sidebar: &'a gsp_core::Sidebar,
    ) -> Vec<&'a gsp_core::SessionRow> {
        let Graph::Ready(repo) = &self.data else {
            return vec![];
        };
        if row.label.is_none() {
            return vec![];
        }
        let sessions: Vec<_> = repo
            .trees
            .iter()
            .filter(|tree| match &row.key {
                gsp_core::Selection::Tree(path) => tree.path == *path,
                gsp_core::Selection::Commit(head) => tree.changes.is_none() && tree.head == *head,
            })
            .flat_map(|tree| tree.sessions.iter().copied())
            .collect();
        sidebar
            .overview(id)
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .filter(|session| sessions.contains(&session.session.id))
            .collect()
    }

    fn select(&mut self, index: usize) {
        if self.selected != index {
            self.details = None;
            self.file = None;
            self.files = ScrollHandle::new();
        }
        self.selected = index;
    }

    fn refresh(&mut self, data: Graph, colors: &mut HashMap<PathBuf, usize>) {
        if let Graph::Ready(repo) = &data {
            let (rows, lanes) = layout::build(repo, colors);
            let index = self
                .rows
                .get(self.selected)
                .and_then(|old| rows.iter().position(|r| r.key == old.key))
                .unwrap_or_default();
            if self.rows.get(self.selected).map(|r| &r.key) != rows.get(index).map(|r| &r.key) {
                self.details = None;
                self.file = None;
                self.diff = None;
                self.files = ScrollHandle::new();
                self.drill_down = false;
            }
            self.selected = index;
            let top = self.list.logical_scroll_top();
            self.list.reset_with_uniform_height(rows.len(), px(HEIGHT));
            if top.item_ix < rows.len() {
                self.list.scroll_to(top);
            }
            self.rows = rows;
            self.lanes = lanes;
        } else {
            self.rows.clear();
            self.diff = None;
            self.drill_down = false;
            self.details = None;
        }
        self.data = data;
    }
}

impl Desktop {
    pub(super) fn watch_graph(
        &self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let client = self.client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut next_poll = std::time::Instant::now();
            let mut previous = None;
            loop {
                let Ok(request) = this.update_in(cx, |this, _, _| {
                    (this.sidebar.visible_page() == super::Page::Overview(id)).then(|| {
                        let page = this.graphs.pages.get(&id);
                        let key = page
                            .filter(|p| p.active)
                            .and_then(|p| p.rows.get(p.selected))
                            .map(|row| row.key.clone());
                        (
                            page.map_or(PAGE, |page| page.limit),
                            key,
                            page.and_then(Page::diff_target),
                        )
                    })
                }) else {
                    return;
                };
                let Some((limit, key, target)) = request else {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    continue;
                };
                if previous.as_ref() == Some(&(limit, key.clone(), target.clone()))
                    && std::time::Instant::now() < next_poll
                {
                    cx.background_executor()
                        .timer(Duration::from_millis(80))
                        .await;
                    continue;
                }
                previous = Some((limit, key.clone(), target.clone()));
                let reader = client.clone();
                let graph = cx
                    .background_executor()
                    .spawn(async move { reader.graph(id, limit) })
                    .await;
                let mut delay = match graph {
                    Ok(None) => 100,
                    Ok(Some(graph)) => {
                        if this
                            .update_in(cx, |this, _, cx| {
                                let graphs = &mut this.graphs;
                                let page = graphs.pages.entry(id).or_insert_with(|| Page::new(cx));
                                if graph == page.data
                                    || (matches!(graph, Graph::Failed(_))
                                        && matches!(page.data, Graph::Ready(_)))
                                {
                                    return;
                                }
                                page.refresh(graph, &mut graphs.colors);
                                cx.notify();
                            })
                            .is_err()
                        {
                            return;
                        }
                        1000
                    }
                    Err(_) => 2000,
                };
                if let Some(key) = key {
                    let reader = client.clone();
                    let selection = key.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move { reader.details(id, selection) })
                        .await;
                    delay = match result {
                        Ok(Some(details)) => {
                            if this
                                .update_in(cx, |this, _, cx| {
                                    if let Some(page) = this.graphs.pages.get_mut(&id)
                                        && page
                                            .rows
                                            .get(page.selected)
                                            .is_some_and(|r| r.key == key)
                                        && page.details.as_ref() != Some(&details)
                                    {
                                        page.file_focus.resize_with(details.files.len(), || {
                                            cx.focus_handle().tab_index(0).tab_stop(true)
                                        });
                                        page.file = page
                                            .file
                                            .and_then(|i| page.details.as_ref()?.files.get(i))
                                            .and_then(|old| {
                                                details.files.iter().position(|f| {
                                                    f.group == old.group && f.path == old.path
                                                })
                                            });
                                        if page.file.is_none() {
                                            page.diff = None;
                                        }
                                        page.details = Some(details);
                                        cx.notify();
                                    }
                                })
                                .is_err()
                            {
                                return;
                            }
                            1000
                        }
                        Ok(None) => 100,
                        Err(_) => 1000,
                    };
                }
                if let Some((key, group, path)) = target {
                    let reader = client.clone();
                    let request = (key.clone(), group.clone(), path.clone());
                    let result = cx
                        .background_executor()
                        .spawn(async move { reader.diff(id, key, group, path) })
                        .await;
                    if matches!(result, Ok(None)) {
                        delay = 100;
                    } else if this
                        .update_in(cx, |this, _, cx| {
                            if let Some(page) = this.graphs.pages.get_mut(&id)
                                && page.diff_target() == Some(request)
                                && let Some(diff) = &mut page.diff
                                && diff.update(result.ok().flatten())
                            {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                next_poll = std::time::Instant::now() + Duration::from_millis(delay);
            }
        })
    }

    pub(super) fn has_tabs(&self, id: u64) -> bool {
        self.graphs
            .pages
            .get(&id)
            .is_some_and(|page| !matches!(page.data, Graph::Outside))
    }

    fn narrow_graph(&self, window: &Window) -> bool {
        f32::from(window.viewport_size().width) - self.width(window) < 820.
    }

    pub(super) fn page_width(&self, id: u64) -> f32 {
        if self.has_tabs(id) { WIDTH } else { 780. }
    }

    pub(super) fn overview(
        &self,
        id: u64,
        past: &Past,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut outer = div().flex().flex_col().flex_1().min_h_0();
        if !self.has_tabs(id) {
            return outer.child(self.sessions_tab(id, past, cx));
        }
        let page = &self.graphs.pages[&id];
        let c = self.colors();
        let compact = f32::from(window.viewport_size().width) - self.width(window) < 510.;
        let narrow = self.narrow_graph(window);
        let margin = if compact { space::LG } else { space::XL };
        outer = outer.relative().pr(px(space::LG));
        if let Some(diff) = &page.diff
            && let Some(file) = page.diff_file()
        {
            return outer
                .items_center()
                .pl(px(margin))
                .pr(px(margin + space::LG))
                .child(crate::scrollbar::page(
                    "diff-scrollbar",
                    diff.scroll.clone(),
                    cx,
                ))
                .child(self.diff_page(id, page, diff, file, cx));
        }
        if page.active && narrow && page.drill_down {
            return outer
                .pl(px(margin))
                .pr(px(margin + space::LG))
                .child(crate::scrollbar::page(
                    "detail-scrollbar",
                    page.files.clone(),
                    cx,
                ))
                .child(self.detail_panel(id, page, true, cx));
        }
        let count = self
            .sidebar
            .overview(id)
            .iter()
            .map(|(_, rows)| rows.len())
            .sum::<usize>();
        let trees = match &page.data {
            Graph::Ready(repo) => format!("Worktrees {}", repo.trees.len()),
            _ => "Worktrees".to_owned(),
        };
        let mut tabs = div()
            .flex()
            .mt(px(space::LG + space::TIGHT))
            .gap(px(space::XS))
            .border_b_1()
            .border_color(rgb(c.edge));
        for (active, key, label) in [
            (false, "overview-sessions", format!("Sessions {count}")),
            (true, "overview-worktrees", trees),
        ] {
            tabs = tabs.child(
                div()
                    .id(key)
                    .keyboard(c)
                    .test_support()
                    .track_focus(&page.tabs[usize::from(active)])
                    .cursor_pointer()
                    .px(px(space::MD))
                    .h(px(space::INDENT))
                    .flex()
                    .items_center()
                    .border_b_2()
                    .border_color(transparent_black())
                    .text_color(rgb(c.secondary))
                    .hover(move |el| el.text_color(rgb(c.ink)))
                    .when(page.active == active, |el| {
                        el.text_color(rgb(c.ink)).border_color(rgb(c.ink))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = this.graphs.pages.get_mut(&id) {
                            if active && !page.active {
                                page.select(0);
                                page.drill_down = false;
                                page.list.scroll_to(ListOffset {
                                    item_ix: 0,
                                    offset_in_item: px(0.),
                                });
                            }
                            page.active = active;
                            cx.notify();
                        }
                    }))
                    .child(label)
                    .a11y_disabled(false),
            );
        }
        outer = outer.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .px(px(margin))
                .flex_none()
                .child(
                    div()
                        .w_full()
                        .max_w(px(WIDTH))
                        .child(self.title(id, compact, false, cx))
                        .child(tabs),
                ),
        );
        if !page.active {
            return outer.child(self.sessions_tab(id, past, cx));
        }
        outer
            .child(crate::scrollbar::page(
                "graph-scrollbar",
                page.list.clone(),
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(margin))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(WIDTH))
                            .min_h_0()
                            .flex_1()
                            .flex()
                            .gap(px(space::COMPACT_PAGE))
                            .child(self.graph_list(id, page, cx))
                            .when(!narrow && !page.rows.is_empty(), |el| {
                                el.child(self.detail_panel(id, page, false, cx))
                            }),
                    ),
            )
    }
}

mod layout;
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
    colors: HashMap<PathBuf, usize>,
    pub poll: Option<Task<()>>,
}

struct Page {
    data: Graph,
    active: bool,
    selected: usize,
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
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            list: ListState::new(0, ListAlignment::Top, px(80.)),
            limit: PAGE,
            rows: vec![],
            lanes: 0,
        }
    }

    fn refresh(&mut self, data: Graph, colors: &mut HashMap<PathBuf, usize>) {
        if let Graph::Ready(repo) = &data {
            let (rows, lanes) = layout::build(repo, colors);
            self.selected = self
                .rows
                .get(self.selected)
                .and_then(|old| rows.iter().position(|r| r.key == old.key))
                .unwrap_or_default();
            let top = self.list.logical_scroll_top();
            self.list.reset_with_uniform_height(rows.len(), px(HEIGHT));
            if top.item_ix < rows.len() {
                self.list.scroll_to(top);
            }
            self.rows = rows;
            self.lanes = lanes;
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
            loop {
                let Ok(limit) = this.update_in(cx, |this, _, _| {
                    (this.sidebar.visible_page() == super::Page::Overview(id))
                        .then(|| this.graphs.pages.get(&id).map_or(PAGE, |page| page.limit))
                }) else {
                    return;
                };
                let Some(limit) = limit else {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    continue;
                };
                let reader = client.clone();
                let graph = cx
                    .background_executor()
                    .spawn(async move { reader.graph(id, limit) })
                    .await;
                let delay = match graph {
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
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
            }
        })
    }

    pub(super) fn has_tabs(&self, id: u64) -> bool {
        self.graphs
            .pages
            .get(&id)
            .is_some_and(|page| !matches!(page.data, Graph::Outside))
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
            .mt(px(space::LG))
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
                    .py(px(space::SM))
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
                                page.selected = 0;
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
        let margin = if compact { space::LG } else { space::XL };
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
        outer.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .px(px(margin))
                .child(self.graph_list(id, page, cx)),
        )
    }
}

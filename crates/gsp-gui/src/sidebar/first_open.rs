use super::{
    Command, Desktop,
    view::{Colors, Keyboard, icon},
    workspace_label,
};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    component::{
        Icon,
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder,
    *,
};
use gsp_core::HistoryFolder;
use std::time::Duration;

pub(super) struct Picker {
    input: Entity<InputState>,
    folders: Vec<HistoryFolder>,
    loading: bool,
    hits: Vec<usize>,
    selected: usize,
    scroll: UniformListScrollHandle,
    _poll: Task<()>,
}

impl Picker {
    fn filter(&mut self, cx: &App) {
        let query = self.input.read(cx).value().to_lowercase();
        self.hits = self
            .folders
            .iter()
            .enumerate()
            .filter_map(|(i, folder)| {
                workspace_label(&folder.directory)
                    .to_lowercase()
                    .contains(&query)
                    .then_some(i)
            })
            .collect();
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Nearest);
    }
}

impl Desktop {
    pub(super) fn picker_input(&self) -> Option<&Entity<InputState>> {
        self.first_open
            .as_ref()
            .filter(|p| !p.folders.is_empty())
            .map(|p| &p.input)
    }

    pub(super) fn update_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.current().is_some()
            || self.sidebar.selected_workspace.is_some()
            || self.sidebar.workspaces.len() > 1
            || self.page.is_some()
        {
            self.first_open = None;
            return;
        }
        if self.first_open.is_some() {
            return;
        }
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("Filter folders"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(picker) = &mut this.first_open
            {
                picker.filter(cx);
                cx.notify();
            }
        })
        .detach();
        let client = self.preferences.clone();
        let poll = cx.spawn_in(w, async move |this, cx| {
            loop {
                let reader = client.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { reader.history_folders() })
                    .await;
                let delay = if matches!(result, Ok(None)) {
                    100
                } else {
                    2000
                };
                if !matches!(result, Ok(None))
                    && this
                        .update_in(cx, |this, w, cx| {
                            let Some(picker) = &mut this.first_open else {
                                return;
                            };
                            let folders = result.unwrap_or_default().unwrap_or_default();
                            if !picker.loading && folders == picker.folders {
                                return;
                            }
                            let focus = this.focus.is_focused(w)
                                && this.settings_page.is_none()
                                && this.quick.is_none();
                            if focus && picker.folders.is_empty() && !folders.is_empty() {
                                picker.input.update(cx, |input, cx| input.focus(w, cx));
                            }
                            let selected = picker
                                .hits
                                .get(picker.selected)
                                .map(|&i| picker.folders[i].directory.clone());
                            picker.loading = false;
                            picker.folders = folders;
                            picker.filter(cx);
                            if let Some(index) = picker.hits.iter().position(|&i| {
                                Some(&picker.folders[i].directory) == selected.as_ref()
                            }) {
                                picker.selected = index;
                                picker.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                            }
                            cx.notify();
                        })
                        .is_err()
                {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
            }
        });
        self.first_open = Some(Picker {
            input,
            folders: vec![],
            loading: true,
            hits: vec![],
            selected: 0,
            scroll: Default::default(),
            _poll: poll,
        });
    }

    pub(super) fn picker_key(&mut self, key: &str, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(picker) = &mut self.first_open else {
            return false;
        };
        if picker.folders.is_empty() && self.focus.is_focused(w) && key == "enter" {
            self.add_workspace(cx);
            return true;
        }
        if !picker.input.focus_handle(cx).is_focused(w) {
            return false;
        }
        match key {
            "up" => picker.selected = picker.selected.saturating_sub(1),
            "down" => {
                picker.selected = (picker.selected + 1).min(picker.hits.len().saturating_sub(1))
            }
            "enter" => {
                if let Some(&i) = picker.hits.get(picker.selected) {
                    let _ = self
                        .commands
                        .send(Command::AddWorkspace(picker.folders[i].directory.clone()));
                }
                return true;
            }
            _ => return false,
        }
        picker
            .scroll
            .scroll_to_item(picker.selected, ScrollStrategy::Nearest);
        true
    }

    pub(super) fn render_picker(&self, picker: &Picker, w: &Window, cx: &mut Context<Self>) -> Div {
        let c = self.colors();
        let width = f32::from(w.viewport_size().width) - self.width(w);
        let compact = width < 510.;
        let empty = picker.folders.is_empty();
        let action = |id: &'static str, symbol, label, hint, primary| {
            let ink = if primary { c.pane } else { c.ink };
            div()
                .id(id)
                .role(Role::Button)
                .keyboard(c)
                .test_support()
                .cursor_pointer()
                .flex()
                .items_center()
                .flex_none()
                .h(px(if empty { 46. } else { 38. }))
                .px(px(space::MD))
                .gap(px(space::SM))
                .rounded(px(radius::ROW))
                .border_1()
                .border_color(rgb(if primary { c.ink } else { c.selected }))
                .text_color(rgb(ink))
                .font_weight(FontWeight::MEDIUM)
                .when(primary, |el| el.bg(rgb(c.ink)))
                .hover(move |el| el.bg(rgb(if primary { c.secondary } else { c.selected })))
                .child(icon(symbol, if primary { ink } else { c.muted }))
                .child(label)
                .when(empty, |el| {
                    el.child(div().flex_1()).child(
                        div()
                            .text_size(px(type_size::LABEL))
                            .font_weight(FontWeight::NORMAL)
                            .child(hint),
                    )
                })
        };
        let open = action("open-folder", "folder-plus", "Open folder…", "Enter", empty)
            .on_click(cx.listener(|this, _, _, cx| this.add_workspace(cx)));
        let play = action(
            "start-session",
            "flask-conical",
            if empty {
                "Start in Playground"
            } else {
                "Playground"
            },
            if self.sidebar.workspace(gsp_core::PLAYGROUND).directory
                == std::env::temp_dir().join("graspace-playground")
            {
                "Temporary folder"
            } else {
                ""
            },
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| this.new_session(cx)));
        let controls = div()
            .flex()
            .gap(px(space::SM))
            .when(empty, |el| el.flex_col())
            .child(open)
            .child(play);
        let chart = ((width - 420.) / 4.).floor().clamp(0., 84.) as usize;
        let subtitle = if picker.loading {
            "Looking for pi conversations…"
        } else if empty {
            "No pi conversations found on this computer. Choose the folder you want to work in."
        } else if chart < 24 {
            "Folders where you’ve used pi."
        } else {
            "Folders where you’ve used pi. Each mark is a conversation."
        };
        let body = div()
            .w_full()
            .max_w(px(if empty { 400. } else { 860. }))
            .flex()
            .flex_col()
            .child(
                div()
                    .line_height(px(space::SECTION))
                    .text_size(px(type_size::TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Open a workspace"),
            )
            .child(
                div()
                    .mt(px(space::XS))
                    .mb(px(space::XL))
                    .text_color(rgb(c.muted))
                    .child(subtitle),
            );
        let container = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .px(px(if compact { space::LG } else { space::SECTION }));
        if empty {
            return container
                .justify_center()
                .pb(px(space::HEADER))
                .child(body.child(controls));
        }
        let rows = uniform_list(
            "history-folders",
            picker.hits.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let Some(picker) = &this.first_open else {
                    return Vec::new();
                };
                range
                    .filter_map(|index| {
                        let row = &picker.folders[*picker.hits.get(index)?];
                        let path = row.directory.clone();
                        let name = path
                            .file_name()
                            .unwrap_or(path.as_os_str())
                            .to_string_lossy()
                            .into_owned();
                        let label = workspace_label(&path);
                        let age = last_used(row.last_used);
                        let full_path = label.clone();
                        Some(
                            div()
                                .id(SharedString::from(format!("history-{index}")))
                                .role(Role::Button)
                                .test_support()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .w_full()
                                .h(px(56.))
                                .px(px(space::MD))
                                .rounded(px(radius::ROW))
                                .when(index == picker.selected, |el| el.bg(rgb(c.selected)))
                                .hover(move |el| el.bg(rgba(c.hover)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_color(rgb(c.secondary))
                                                .text_size(px(type_size::DETAIL))
                                                .child(label),
                                        ),
                                )
                                .when(chart >= 24, |el| el.child(activity(row, chart, c)))
                                .child(totals(row.count.to_string(), age, c))
                                .tooltip(move |w, cx| {
                                    component::tooltip::Tooltip::new(full_path.clone()).build(w, cx)
                                })
                                .on_click(cx.listener(move |this, _, _, _| {
                                    let _ = this.commands.send(Command::AddWorkspace(path.clone()));
                                })),
                        )
                    })
                    .collect()
            }),
        )
        .track_scroll(&picker.scroll)
        .flex_1()
        .min_h_0();
        let top = if f32::from(w.viewport_size().height) < 620. {
            space::LG
        } else {
            space::PAGE_Y
        };
        container.pt(px(top)).pb(px(space::LG)).child(
            body.flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .gap(px(space::SM))
                        .when(compact, |el| el.flex_col())
                        .when(!compact, |el| el.items_center())
                        .child(
                            div().when(!compact, |el| el.flex_1().min_w_0()).child(
                                Input::new(&picker.input)
                                    .prefix(Icon::default().path("icons/search.svg")),
                            ),
                        )
                        .child(controls),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .px(px(space::MD))
                        .mt(px(space::LG))
                        .mb(px(space::XS))
                        .text_color(rgb(c.muted))
                        .text_size(px(type_size::DETAIL))
                        .when(chart >= 24, |el| {
                            el.child(
                                div()
                                    .w(px(chart as f32 * 4.))
                                    .flex()
                                    .justify_between()
                                    .child(
                                        (jiff::Zoned::now().date()
                                            - jiff::Span::new().days(chart as i64 - 1))
                                        .strftime("%-d %b")
                                        .to_string(),
                                    )
                                    .child("Today"),
                            )
                        })
                        .child(totals("Total".into(), "Last used".into(), c)),
                )
                .when(picker.hits.is_empty(), |el| {
                    el.child(div().text_color(rgb(c.muted)).child("No folders match"))
                })
                .child(rows),
        )
    }
}

fn totals(count: String, age: String, c: Colors) -> Div {
    div()
        .flex()
        .flex_none()
        .text_right()
        .text_size(px(type_size::DETAIL))
        .text_color(rgb(c.secondary))
        .child(div().w(px(60.)).child(count))
        .child(div().w(px(96.)).child(age))
}

fn activity(row: &HistoryFolder, days: usize, c: Colors) -> Div {
    let counts = &row.activity[row.activity.len() - days..];
    div()
        .w(px(days as f32 * 4.))
        .h(px(38.))
        .flex_none()
        .flex()
        .items_end()
        .border_b_1()
        .border_color(rgb(c.selected))
        .children(
            counts
                .iter()
                .enumerate()
                .filter(|(_, n)| **n > 0)
                .map(|(i, &n)| {
                    div()
                        .absolute()
                        .left(px(i as f32 * 4.))
                        .bottom(px(space::TIGHT))
                        .flex()
                        .flex_col()
                        .gap(px(space::HAIRLINE))
                        .children((0..n.min(6)).map(|_| {
                            div()
                                .w(px(space::INSET))
                                .h(px(space::XS))
                                .bg(rgb(c.secondary))
                        }))
                }),
        )
}

fn last_used(millis: i64) -> String {
    let now = jiff::Zoned::now();
    let age = (now.timestamp().as_millisecond() - millis) / 60_000;
    match age {
        ..=0 => "Just now".into(),
        1..=59 => format!("{age} min ago"),
        60..=1439 => format!("{} h ago", age / 60),
        _ => jiff::Timestamp::from_millisecond(millis)
            .unwrap()
            .to_zoned(now.time_zone().clone())
            .strftime(if age < 10080 { "%A" } else { "%-d %b" })
            .to_string(),
    }
}

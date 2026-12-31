use super::{Command, Desktop, view::Keyboard};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    base::A11yDisabledExt,
    component::{
        Icon,
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder,
    *,
};
use gsp_core::{PLAYGROUND, PastConversation};
use jiff::{Timestamp, Zoned};
use std::time::Duration;

const ROW_HEIGHT: f32 = space::SECTION + space::XS;

pub(super) struct Past {
    workspace: u64,
    input: Entity<InputState>,
    pub rows: Vec<PastConversation>,
    hits: Vec<usize>,
    list: ListState,
    focused: Option<(String, FocusHandle)>,
    _poll: Task<()>,
}

impl Past {
    fn filter(&mut self, cx: &App, reset: bool) {
        let query = self.input.read(cx).value().trim().to_lowercase();
        self.hits = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                (query.is_empty() || row.title.to_lowercase().contains(&query)).then_some(i)
            })
            .collect();
        // The status section and filter share the scroll surface with history.
        let top = self.list.logical_scroll_top();
        self.list
            .reset_with_uniform_height(1 + self.hits.len(), px(ROW_HEIGHT));
        if !reset || top.item_ix == 0 {
            self.list.scroll_to(top);
        }
    }
}

impl Desktop {
    pub(super) fn update_past(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self
            .sidebar
            .selected_workspace
            .filter(|_| self.sidebar.current().is_none() && self.page.is_none())
        else {
            self.past = None;
            return;
        };
        if self.past.as_ref().is_some_and(|p| p.workspace == workspace) {
            return;
        }
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("Filter"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(past) = &mut this.past
            {
                past.filter(cx, true);
                cx.notify();
            }
        })
        .detach();
        let client = self.preferences.clone();
        let poll = cx.spawn_in(w, async move |this, cx| {
            if workspace == PLAYGROUND {
                return;
            }
            loop {
                let reader = client.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { reader.conversations(workspace) })
                    .await;
                let delay = if matches!(result, Ok(None)) {
                    100
                } else {
                    2000
                };
                if let Ok(Some(rows)) = result
                    && this
                        .update_in(cx, |this, _, cx| {
                            if let Some(past) = &mut this.past
                                && past.workspace == workspace
                                && past.rows != rows
                            {
                                past.rows = rows;
                                past.filter(cx, false);
                                cx.notify();
                            }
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
        self.past = Some(Past {
            workspace,
            input,
            rows: vec![],
            hits: vec![],
            focused: None,
            list: ListState::new(1, ListAlignment::Top, px(space::SEARCH_TOP)),
            _poll: poll,
        });
    }

    // Only a viewport of history is mounted, so Tab alone can't reach distant rows.
    fn history_key(
        &mut self,
        index: usize,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(past) = &mut self.past else { return };
        let end = past.hits.len();
        if end == 0 || event.keystroke.modifiers != Modifiers::default() {
            return;
        }
        let next = match event.keystroke.key.as_str() {
            "down" => (index + 1).min(end),
            "up" if index > 0 => index - 1,
            "home" if index > 0 => 1,
            "end" if index > 0 => end,
            _ => return,
        };
        if next == 0 {
            past.list.scroll_to(ListOffset {
                item_ix: 1,
                offset_in_item: px(0.),
            });
            past.list.scroll_by(-px(space::SEARCH_TOP));
            past.input.focus_handle(cx).focus(w, cx);
        } else {
            past.list.scroll_to_reveal_item(next);
            let focus = cx.focus_handle().tab_index(0).tab_stop(true);
            focus.focus(w, cx);
            past.focused = Some((past.rows[past.hits[next - 1]].id.clone(), focus));
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn overview(&self, id: u64, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let past = self.past.as_ref().unwrap();
        let today = Zoned::now();
        let rows = list(
            past.list.clone(),
            cx.processor(move |this, index: usize, window, cx| {
                let compact = f32::from(window.viewport_size().width) - this.width(window) < 510.;
                let container = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(if compact { space::LG } else { space::XL }));
                if index == 0 {
                    return container
                        .child(this.overview_header(id, compact, cx))
                        .into_any_element();
                }
                let Some(past) = &this.past else {
                    return container.into_any_element();
                };
                let Some(&hit) = past.hits.get(index - 1) else {
                    return container.into_any_element();
                };
                let row = &past.rows[hit];
                let (label, stamp) = date(row, &today);
                let first = index == 1 || date(&past.rows[past.hits[index - 2]], &today).0 != label;
                let c = this.colors();
                let key = row.id.clone();
                let item =
                    div()
                        .w_full()
                        .max_w(px(780.))
                        .when(first, |el| {
                            el.child(
                                div()
                                    .mt(px(space::MD))
                                    .mb(px(space::XS))
                                    .text_color(rgb(c.muted))
                                    .text_size(px(type_size::LABEL))
                                    .child(label),
                            )
                        })
                        .when(index == past.hits.len(), |el| el.pb(px(space::INDENT)))
                        .child(
                            div()
                                .id(SharedString::from(format!("past-{key}")))
                                .keyboard(c)
                                .test_support()
                                .when_some(
                                    past.focused.as_ref().filter(|(id, _)| *id == key),
                                    |el, (_, focus)| el.track_focus(focus),
                                )
                                .on_key_down(cx.listener(move |this, e, w, cx| {
                                    this.history_key(index, e, w, cx)
                                }))
                                .flex()
                                .items_center()
                                .gap(px(space::MD))
                                .h(px(ROW_HEIGHT))
                                .cursor_pointer()
                                .rounded(px(radius::ROW))
                                .hover(move |el| el.bg(rgba(c.hover)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.start(Command::Conversation(id, key.clone()), cx)
                                }))
                                .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(type_size::DETAIL))
                                        .text_color(rgb(c.secondary))
                                        .child(stamp),
                                )
                                .a11y_disabled(false),
                        );
                container.child(item).into_any_element()
            }),
        )
        .flex_1()
        .min_h_0()
        .w_full();
        super::view::focus_scroll("overview-scroll", &past.list, rows)
    }

    pub(super) fn past_filter(&self, past: &Past, cx: &Context<Self>) -> Div {
        let c = self.colors();
        div()
            .mt(px(space::PAGE_X))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(space::MD))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Past conversations"),
                    )
                    .child(
                        div()
                            .id("past-filter")
                            .test_support()
                            .capture_key_down(
                                cx.listener(|this, e, w, cx| this.history_key(0, e, w, cx)),
                            )
                            .max_w(relative(0.48))
                            .w(px(180.))
                            .child(
                                Input::new(&past.input)
                                    .prefix(Icon::default().path("icons/search.svg")),
                            ),
                    ),
            )
            .when(past.hits.is_empty(), |el| {
                el.child(
                    div()
                        .mt(px(space::LG))
                        .text_color(rgb(c.secondary))
                        .child("No matching conversations"),
                )
            })
    }
}

fn date(row: &PastConversation, today: &Zoned) -> (String, String) {
    let time = Timestamp::from_millisecond(row.last_used)
        .unwrap()
        .to_zoned(today.time_zone().clone());
    let days = time.date().until(today.date()).unwrap().get_days();
    let group = match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => "Earlier this week".into(),
        _ if time.year() == today.year() => time.strftime("%B").to_string(),
        _ => time.strftime("%B %Y").to_string(),
    };
    let stamp = time
        .strftime(if (0..=1).contains(&days) {
            "%H:%M"
        } else {
            "%-d %b"
        })
        .to_string();
    (group, stamp)
}

mod charts;
mod report;

use super::{Colors, Desktop, Keyboard, group};
use crate::{
    sidebar::view::icon,
    tokens::{radius, space, type_size},
};
use gpui_kit::{base::A11yDisabledExt, prelude::FluentBuilder, *};
use gsp_core::{AgentKind, Usage};
use jiff::{Zoned, civil::Date};
use report::{Measure, Period, Report};
use std::time::Duration;

pub(super) struct Dashboard {
    data: Option<Usage>,
    failed: bool,
    agent: Option<AgentKind>,
    today: Date,
    date: Date,
    period: Period,
    measure: Measure,
    bar: usize,
    day: Date,
    calendar: FocusHandle,
    bars: FocusHandle,
    chart_offset: std::rc::Rc<std::cell::Cell<Pixels>>,
    pub scroll: ScrollHandle,
    _poll: Subscription,
}

fn current(desktop: &mut Desktop) -> Option<&mut Dashboard> {
    desktop.sidebar.settings_mut()?.usage.as_mut()
}

impl Dashboard {
    pub fn start(
        client: gsp_daemon::Client,
        window: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Self {
        let today = Zoned::now().date();
        let poll = Desktop::while_visible(window, cx, async move |this, cx| {
            loop {
                let client = client.clone();
                let data = cx
                    .background_executor()
                    .spawn(async move { client.usage().ok() })
                    .await;
                let delay = if matches!(data, Some(Usage::Scanning(_))) {
                    150
                } else {
                    2500
                };
                if this
                    .update_in(cx, |desktop, _, cx| {
                        let Some(page) = current(desktop) else { return };
                        let now = Zoned::now().date();
                        if page.today != now || page.data != data || page.failed != data.is_none() {
                            page.failed = data.is_none();
                            if page.date == page.today {
                                page.date = now;
                            }
                            if page.day == page.today {
                                page.day = now;
                            }
                            page.today = now;
                            page.data = data;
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
        let scroll = ScrollHandle::new();
        Self {
            today,
            date: today,
            period: Period::Month,
            measure: Measure::Tokens,
            data: None,
            failed: false,
            agent: None,
            bar: 0,
            day: today,
            calendar: cx.focus_handle().tab_index(0).tab_stop(true),
            bars: cx.focus_handle().tab_index(0).tab_stop(true),
            chart_offset: Default::default(),
            scroll,
            _poll: poll,
        }
    }

    pub fn render(&self, desktop: &Desktop, window: &Window, cx: &Context<Desktop>) -> Div {
        let c = desktop.colors();
        let root = div().mt(px(space::XL));
        let rows =
            match &self.data {
                None if self.failed => return root.child("Couldn’t load usage. Retrying…"),
                None => return root,
                Some(Usage::Scanning(n)) => {
                    return root.child(format!("Scanning history… {n} files checked"));
                }
                Some(Usage::Ready(rows)) if rows.is_empty() => return root.child(
                    "No conversations yet. Usage will appear here after your first conversation.",
                ),
                Some(Usage::Ready(rows)) => rows,
            };
        let report = Report::new(rows, self.agent, self.date, self.period, self.measure);
        let narrow = window.viewport_size().width < px(880.);
        let workspace_name = |id: Option<u64>| {
            desktop
                .sidebar
                .workspaces
                .iter()
                .find(|w| Some(w.id) == id)
                .map_or_else(|| "Other folders".to_string(), |w| w.name.clone())
        };
        let workspaces = report
            .workspaces
            .iter()
            .map(|(&id, &n)| (workspace_name(id), n, None));
        let models = report
            .models
            .iter()
            .map(|(&name, &n)| (name.to_owned(), n, report.model_costs.get(name).copied()));
        let notes = div()
            .mt(px(space::XL))
            .text_color(rgb(c.secondary))
            .when_some(report.cost, |notes, cost| notes.child(format!("Cost: ${cost:.2}")))
            .child(div().mt(px(space::SM)).child(
                "Sessions count when started. Each user message is one turn. Subagents count toward tokens and cost only.",
            ));
        root.child(self.filter(rows, c, cx))
            .child(self.controls(&report, c, cx))
            .child(self.bars(&report, c, narrow, window, cx))
            .child(self.calendar(&report, c, narrow, window, cx))
            .child(breakdown("By workspace", workspaces, c))
            .child(breakdown("By model", models, c))
            .child(notes)
    }

    fn filter(&self, rows: &[gsp_core::UsageRow], c: Colors, cx: &Context<Desktop>) -> Div {
        let mut agents: Vec<_> = gsp_agents::ALL
            .iter()
            .filter(|agent| rows.iter().any(|row| row.kind == agent.kind()))
            .map(|agent| (agent.name(), Some(agent.kind())))
            .collect();
        agents.sort_by_key(|(name, _)| name.to_lowercase());
        let mut choices = div()
            .flex()
            .flex_wrap()
            .gap(px(space::XS))
            .mb(px(space::MD));
        for (name, kind) in std::iter::once(("All agents", None)).chain(agents) {
            choices = choices.child(
                button(name, self.agent == kind, c)
                    .test_support()
                    .px(px(space::CHOICE_X))
                    .h(px(28.))
                    .rounded_full()
                    .child(name)
                    .on_click(change(cx, move |page| page.agent = kind)),
            );
        }
        choices
    }

    fn controls(&self, r: &Report, c: Colors, cx: &Context<Desktop>) -> Div {
        let mut options = group(c);
        for period in Period::ALL {
            let label = period.label();
            options = options.child(
                button(label, period == self.period, c)
                    .test_support()
                    .px(px(space::CHOICE_X))
                    .h(px(28.))
                    .rounded_full()
                    .child(label)
                    .on_click(change(cx, move |page| {
                        page.period = period;
                        page.bar = 0;
                    })),
            );
        }
        let mut totals = div()
            .mt(px(space::ACTION_GAP))
            .flex()
            .border_1()
            .border_color(rgb(c.selected))
            .rounded(px(radius::POPOVER))
            .p(px(space::XS));
        for measure in Measure::ALL {
            let label = measure.label();
            let total = r.totals[measure as usize];
            totals = totals.child(
                button(label, measure == self.measure, c)
                    .test_support()
                    .aria_label(format!("{label}: {total}"))
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .items_start()
                    .rounded(px(radius::ROW))
                    .p(px(space::MD))
                    .child(
                        div()
                            .text_color(rgb(c.secondary))
                            .text_size(px(type_size::DETAIL))
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(type_size::TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(short(total)),
                    )
                    .on_click(change(cx, move |page| page.measure = measure))
                    .a11y_disabled(false),
            );
        }
        let nav = |step: i64, id, name, enabled| {
            button(id, false, c)
                .test_support()
                .size(px(30.))
                .rounded_full()
                .child(icon(name, if enabled { c.secondary } else { c.selected }))
                .when(enabled, |b| {
                    b.on_click(change(cx, move |page| {
                        page.date = page.period.shift(page.date, step).min(page.today);
                        page.bar = 0;
                    }))
                })
                .when(!enabled, |b| b.tab_stop(false).cursor_default())
        };
        let dates = div()
            .flex()
            .items_center()
            .gap(px(space::SM))
            .child(nav(-1, "previous-period", "chevron-left", true))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .min_w(px(128.))
                    .text_center()
                    .child(self.period.title(r.start)),
            )
            .child(nav(1, "next-period", "chevron-right", r.end <= self.today));
        div()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(space::SM))
                    .items_center()
                    .justify_between()
                    .child(dates)
                    .child(options),
            )
            .child(totals)
    }
}

fn change(
    cx: &Context<Desktop>,
    f: impl Fn(&mut Dashboard) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _, _, cx| {
        if let Some(page) = current(this) {
            f(page);
            cx.notify();
        }
    })
}

fn button(id: &'static str, active: bool, c: Colors) -> Stateful<Div> {
    div()
        .id(id)
        .keyboard(c)
        .role(Role::Button)
        .aria_label(id)
        .flex()
        .items_center()
        .justify_center()
        .when(active, |el| {
            el.bg(rgb(c.selected)).font_weight(FontWeight::MEDIUM)
        })
        .hover(move |el| el.bg(rgba(c.hover)))
}

fn short(n: u64) -> String {
    for (value, suffix) in [(1_000_000_000, "B"), (1_000_000, "M"), (1_000, "K")] {
        if n >= value {
            return format!("{:.1}{suffix}", n as f64 / value as f64);
        }
    }
    n.to_string()
}

fn title(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

fn breakdown(
    label: &'static str,
    values: impl Iterator<Item = (String, u64, Option<f64>)>,
    c: Colors,
) -> Div {
    let mut rows: Vec<_> = values.collect();
    rows.sort_by_key(|(_, n, _)| std::cmp::Reverse(*n));
    let mut list = div()
        .mt(px(space::SECTION))
        .child(title(label).mb(px(space::SM)));
    let Some(&(_, peak, _)) = rows.first() else {
        return list.child(
            div()
                .text_color(rgb(c.secondary))
                .child("No activity in this period"),
        );
    };
    let show_costs = rows.iter().any(|(_, _, cost)| cost.is_some());
    for (i, (name, n, cost)) in rows.into_iter().enumerate() {
        let detail = format!("{name}: {n}");
        list = list.child(
            div()
                .id((label, i))
                .flex()
                .items_center()
                .h(px(32.))
                .tooltip(move |w, cx| component::tooltip::Tooltip::new(detail.clone()).build(w, cx))
                .child(
                    div()
                        .w(relative(0.33))
                        .pr(px(space::SM))
                        .truncate()
                        .child(name),
                )
                .child(
                    div().flex_1().child(
                        div()
                            .w(relative(n as f32 / peak as f32))
                            .min_w(px(space::TIGHT))
                            .h(px(space::SM))
                            .rounded_full()
                            .bg(rgb(c.chart)),
                    ),
                )
                .child(div().w(px(78.)).text_right().child(short(n)))
                .when(show_costs, |row| {
                    row.child(
                        div()
                            .w(px(78.))
                            .text_right()
                            .children(cost.map(|cost| format!("${cost:.2}"))),
                    )
                }),
        );
    }
    list
}

#[cfg(all(test, feature = "ui-smoke"))]
mod tests {
    use super::{Dashboard, Duration, current};
    use gpui_kit::{TestAppContext, VisualContext as _, VisualTestContext, WindowVisibility};
    #[gpui_kit::test]
    fn hidden_usage_waits_for_restore_before_reading(cx: &mut TestAppContext) {
        use crate::sidebar::tests::{list, offline};
        let (desktop, mut cx) = offline(list(&[]), cx);
        cx.simulate_visibility_change(WindowVisibility::Hidden);
        cx.update_window_entity(&desktop, |desktop, window, cx| {
            desktop.open_settings(window, cx);
            let page = desktop.sidebar.settings_mut().unwrap();
            page.section = super::super::Section::Usage;
            page.usage = Some(Dashboard::start(desktop.client.clone(), window, cx));
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        // In the offline fixture every attempt shows the retry message.
        let attempted = |cx: &mut VisualTestContext| {
            cx.update_window_entity(&desktop, |d, _, _| current(d).unwrap().failed)
        };
        assert!(!attempted(&mut cx));
        cx.simulate_visibility_change(WindowVisibility::Visible);
        cx.run_until_parked();
        assert!(attempted(&mut cx));
    }
}

use super::*;
use gpui_kit::base::A11yDisabledExt;
use jiff::ToSpan;

fn count_label(n: u64, measure: Measure) -> String {
    let mut label = measure.label().to_lowercase();
    if n == 1 {
        label.pop();
    }
    format!("{n} {label}")
}

fn detail(text: impl Into<SharedString>, c: Colors) -> Div {
    div()
        .text_size(px(type_size::LABEL))
        .text_color(rgb(c.secondary))
        .child(text.into())
}

fn keyboard_focused(handle: &FocusHandle, window: &Window) -> bool {
    handle.is_focused(window) && window.last_input_was_keyboard()
}

impl Dashboard {
    pub(super) fn bars(
        &self,
        r: &Report,
        c: Colors,
        narrow: bool,
        window: &Window,
        cx: &Context<Desktop>,
    ) -> Div {
        let focused = keyboard_focused(&self.bars, window);
        let count = r.bars.len();
        let max = r.bars.iter().copied().max().unwrap_or_default().max(1);
        let selected = self.bar.min(count - 1);
        let tick = |i| self.period.tick(r.start, i);
        let value = |i: usize| format!("{}: {}", tick(i), count_label(r.bars[i], self.measure));
        let label = format!("{} by {}", self.measure.label(), self.period.unit());
        let mut plot = div()
            .relative()
            .flex()
            .flex_1()
            .gap(px(space::TIGHT))
            .border_b_1()
            .border_color(rgb(c.selected));
        let mut ticks = div().ml(px(space::PAGE_X)).relative().h(px(space::LG));
        let stride = match self.period {
            Period::Week => {
                if narrow {
                    2
                } else {
                    1
                }
            }
            Period::Month => 7,
            Period::Year => {
                if narrow {
                    3
                } else {
                    1
                }
            }
            Period::Day => {
                if narrow {
                    6
                } else {
                    3
                }
            }
        };
        if max > 1 {
            plot = plot.child(
                div()
                    .absolute()
                    .w_full()
                    .top(relative(0.5))
                    .h(px(space::HAIRLINE))
                    .bg(rgb(c.edge)),
            );
        }
        for (i, &n) in r.bars.iter().enumerate() {
            let text = value(i);
            plot = plot.child(
                div()
                    .id(("usage-bar", i))
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .hover(move |s| s.bg(rgba(c.hover)))
                    .tooltip(move |w, cx| {
                        component::tooltip::Tooltip::new(text.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(page) = current(this) {
                            page.bar = i;
                            page.bars.focus(w, cx);
                            cx.notify();
                        }
                    }))
                    .when(n != 0, |bar| {
                        bar.child(
                            div()
                                .w_full()
                                .h(relative(n as f32 / max as f32))
                                .min_h(px(space::TIGHT))
                                .rounded_t(px(space::XS))
                                .bg(rgb(c.chart)),
                        )
                    })
                    .when(i == selected, |bar| {
                        bar.child(
                            div()
                                .absolute()
                                .bottom(px(-space::INSET))
                                .w_full()
                                .h(px(if focused {
                                    space::COMPACT
                                } else {
                                    space::INSET
                                }))
                                .bg(rgb(c.ink)),
                        )
                    }),
            );
            if i % stride == 0 && (count - i > if narrow { 3 } else { 1 } || count <= 12) {
                ticks = ticks.child(
                    detail(tick(i), c)
                        .absolute()
                        .left(relative(i as f32 / count as f32)),
                );
            }
        }
        let chart = div()
            .id("usage-bars")
            .tab_index(0)
            .test_support()
            .track_focus(&self.bars)
            .role(Role::Button)
            .aria_label(format!(
                "{label}. {}. Use left and right arrows",
                value(selected)
            ))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let Some(page) = current(this) else { return };
                page.bar = match event.keystroke.key.as_str() {
                    "left" => selected.saturating_sub(1),
                    "right" => (selected + 1).min(count - 1),
                    "home" => 0,
                    "end" => count - 1,
                    _ => return,
                };
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .child(title(label))
                    .child(detail(value(selected), c)),
            )
            .child(
                div()
                    .mt(px(space::MD))
                    .flex()
                    .h(px(144.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .w(px(space::PAGE_X))
                            .child(detail(short(max), c))
                            .when(max > 1 && max.is_multiple_of(2), |axis| {
                                axis.child(detail(short(max / 2), c))
                            })
                            .child(detail("0", c)),
                    )
                    .child(plot),
            )
            .child(ticks)
            .a11y_disabled(false);
        // Activating a calendar cell moves focus without Tab. Reveal the plot
        // even when the controls above it have wrapped onto multiple lines.
        let scroll = self.scroll.clone();
        let offset = self.chart_offset.clone();
        div()
            .mt(px(space::SECTION))
            .child(chart)
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(chart) = bounds.first() {
                    offset.set(
                        (scroll.offset().y + scroll.bounds().bottom()
                            - chart.bottom()
                            - px(space::SM))
                        .min(px(0.)),
                    );
                }
            })
    }

    fn open_day(&mut self, date: Date, window: &mut Window, cx: &mut Context<Desktop>) {
        self.date = date;
        self.day = date;
        self.period = Period::Day;
        self.bar = 0;
        self.scroll
            .set_offset(point(px(0.), self.chart_offset.get()));
        self.bars.focus(window, cx);
        cx.notify();
    }

    pub(super) fn calendar(
        &self,
        r: &Report,
        c: Colors,
        narrow: bool,
        window: &Window,
        cx: &Context<Desktop>,
    ) -> Div {
        let focused = keyboard_focused(&self.calendar, window);
        let today = self.today;
        let first = today - 1.year() + 1.day();
        let start = Period::Week.start(first);
        let peak = r
            .days
            .range(first..=today)
            .map(|(_, n)| *n)
            .max()
            .unwrap_or(1);
        let value = |date: Date| {
            format!(
                "{}: {}",
                date.strftime("%-d %b %Y"),
                count_label(r.days.get(&date).copied().unwrap_or_default(), self.measure)
            )
        };
        let scale = c.usage_scale();
        let mut grid = div().flex().gap(px(space::TIGHT));
        let mut dates = div()
            .flex()
            .flex_col()
            .w(px(space::SECTION))
            .flex_none()
            .pt(px(space::COMPACT_PAGE))
            .gap(px(space::TIGHT));
        for label in ["Mon", "", "Wed", "", "Fri", "", ""] {
            dates = dates.child(detail(label, c).h(px(space::MD)).line_height(px(space::MD)));
        }
        grid = grid.child(dates);
        let mut monday = start;
        while monday <= today {
            let mut week = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(space::TIGHT));
            let show = monday.day() <= 7
                && monday + 2.weeks() <= today
                && (!narrow || monday.month() % 3 == 1);
            week = week.child(div().h(px(space::LG)).when(show, |el| {
                el.child(detail(monday.strftime("%b").to_string(), c).w(px(space::SECTION)))
            }));
            for i in 0..7 {
                let date = monday + i.days();
                let cell = div().w_full().h(px(space::MD)).rounded(px(space::TIGHT));
                if date < first || date > today {
                    week = week.child(cell);
                    continue;
                }
                let n = r.days.get(&date).copied().unwrap_or_default();
                let color = rgb(scale[(4. * n as f32 / peak as f32).ceil() as usize]);
                let measure = self.measure;
                week = week.child(
                    cell.id((
                        "usage-day",
                        date.day_of_year() as usize
                            + if date.year() == today.year() { 366 } else { 0 },
                    ))
                    .bg(color)
                    .when(date >= r.start && date < r.end, |cell| {
                        cell.border_1().border_color(rgb(c.secondary))
                    })
                    .when(date == self.day, |cell| {
                        cell.border_2()
                            .border_color(rgb(c.ink))
                            .when(focused, |cell| cell.bg(rgb(c.ink)))
                    })
                    .hover(move |cell| cell.border_2().border_color(rgb(c.ink)))
                    .tooltip(move |w, cx| {
                        component::tooltip::Tooltip::new(format!(
                            "{}: {}",
                            date.strftime("%-d %b %Y"),
                            count_label(n, measure)
                        ))
                        .build(w, cx)
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(page) = current(this) {
                            page.open_day(date, w, cx);
                        }
                    })),
                );
            }
            grid = grid.child(week);
            monday += 1.week();
        }
        let mut key = div()
            .flex()
            .items_center()
            .gap(px(space::XS))
            .child(detail("Less", c));
        for n in scale {
            key = key.child(
                div()
                    .size(px(space::ICON_GAP))
                    .rounded(px(space::TIGHT))
                    .bg(rgb(n)),
            );
        }
        key = key.child(detail("More", c));
        let chart = div()
            .id("usage-calendar")
            .tab_index(0)
            .test_support()
            .track_focus(&self.calendar)
            .role(Role::Button)
            .aria_label(format!(
                "Past year. {}. Use arrow keys and Enter to open a day",
                value(self.day)
            ))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, cx| {
                let Some(page) = current(this) else { return };
                page.day = match event.keystroke.key.as_str() {
                    "left" => page.day - 1.week(),
                    "right" => page.day + 1.week(),
                    "up" => page.day - 1.day(),
                    "down" => page.day + 1.day(),
                    "home" => first,
                    "end" => today,
                    "enter" | "space" => {
                        page.open_day(page.day, w, cx);
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                }
                .clamp(first, today);
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb(px(space::SM))
                    .child(title("Past year"))
                    .child(key),
            )
            .child(grid)
            .child(detail(value(self.day), c).mt(px(space::SM)))
            .a11y_disabled(false);
        div().mt(px(space::SECTION)).child(chart)
    }
}

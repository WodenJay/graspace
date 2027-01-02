use crate::tokens::{radius, space, type_size};
use crate::{
    attachment::{Event, Grid, Input, Source, Terminal, attach},
    effects, input,
    reading::{Metrics, Reading},
    render,
};
use gpui_kit::{prelude::FluentBuilder, *};
use gsp_terminal::{Frame, ScrollTarget};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub struct Pane {
    pub live: bool,
    pub(crate) running_agent: Option<gsp_core::AgentKind>,
    pub frame: Arc<Frame>,
    pub focus: FocusHandle,
    pub error: Option<String>,
    grid: std::rc::Rc<std::cell::RefCell<TerminalGrid>>,
    pub(crate) terminal: Terminal,
    pub(super) reading: Reading,
    pub(super) copy_on_select: bool,
    pub(super) shell: crate::keys::Quoting,
    pub(super) metrics: Metrics,
    pub(super) family: SharedString,
    images: render::Textures,
    pub(crate) composition: input::Composition,
    blink_on: bool,
}
#[::core::prelude::v1::test]
fn drag_coalesces_terminal_resizes_and_delivers_the_last_grid() {
    let now = Instant::now();
    let metrics = Metrics {
        width: 8.,
        height: 20.,
        font: 13.,
    };
    let (terminal, inputs) = Terminal::scripted();
    let mut grid = TerminalGrid::new((80, 24), metrics);
    for ms in 0..100 {
        grid.fit(
            size(px(800. - ms as f32), px(501.)),
            metrics,
            now + Duration::from_millis(ms),
            &terminal,
        );
    }
    let last = size(px(701.), px(501.));
    for ms in [150, 220] {
        assert!(!grid.fit(last, metrics, now + Duration::from_millis(ms), &terminal));
    }
    let sizes: Vec<_> = inputs
        .try_iter()
        .map(|event| match event {
            Input::Resize(grid, _) => grid,
            _ => unreachable!(),
        })
        .collect();
    assert!(sizes.len() <= 3);
    assert_eq!(sizes.last(), Some(&(87, 25)));
}

#[derive(Clone)]
struct History {
    bar: gsp_terminal::Scrollbar,
    rows: usize,
    terminal: Terminal,
}

impl base::ScrollbarHandle for History {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        Bounds::new(Point::default(), size(px(0.), px(self.rows as f32)))
    }

    fn content_size(&self) -> Size<Pixels> {
        size(px(0.), px((self.rows + self.bar.max) as f32))
    }

    fn offset(&self) -> Point<Pixels> {
        point(px(0.), -px(self.bar.offset as f32))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let row = (-f32::from(offset.y)).round() as usize;
        // Output can advance between the drag and the reader handling it.
        let target = if row < self.bar.max {
            ScrollTarget::Row(row)
        } else {
            ScrollTarget::Bottom
        };
        self.terminal.send(Input::ScrollTo(target));
    }
}

pub struct FileLink {
    /// In the order to look them up.
    pub paths: Vec<String>,
    pub hover: Option<(u16, u16)>,
}
impl EventEmitter<FileLink> for Pane {}

pub struct Submitted;
impl EventEmitter<Submitted> for Pane {}

fn cells(area: Size<Pixels>, metrics: Metrics) -> Grid {
    (
        (f32::from(area.width) / metrics.width).max(1.) as u16,
        (f32::from(area.height) / metrics.height).max(1.) as u16,
    )
}

struct TerminalGrid {
    sent: (Grid, Metrics),
    next: Option<Instant>,
}

impl TerminalGrid {
    fn new(grid: Grid, metrics: Metrics) -> Self {
        Self {
            sent: (grid, metrics),
            next: None,
        }
    }

    // Keep painting at display speed, but let the PTY reflow at most 20 times a second.
    // A deferred frame measures again instead of replaying stale drag positions.
    fn fit(
        &mut self,
        area: Size<Pixels>,
        metrics: Metrics,
        now: Instant,
        terminal: &Terminal,
    ) -> bool {
        let grid = cells(area, metrics);
        if self.sent == (grid, metrics) {
            return false;
        }
        if self.next.is_some_and(|deadline| now < deadline) {
            return true;
        }
        self.sent = (grid, metrics);
        self.next = Some(now + Duration::from_millis(50));
        terminal.send(Input::Resize(grid, metrics));
        false
    }
}
impl Pane {
    pub fn apply_settings(
        &mut self,
        old: &gsp_core::Settings,
        next: &gsp_core::Settings,
        cx: &mut Context<Self>,
    ) {
        self.copy_on_select = next.copy_on_select;
        if next.font != old.font || next.font_size != old.font_size {
            self.family = next.font.clone().into();
            let size = if next.font_size == old.font_size {
                self.metrics.font
            } else {
                next.font_size.into()
            };
            self.metrics = Metrics::new(&self.family, size, cx);
        }

        cx.notify();
    }

    pub fn set_theme(&self, theme: gsp_core::Theme) {
        self.terminal.send(Input::Theme(theme));
    }

    pub fn new(
        source: Source,
        sidebar_width: f32,
        settings: &gsp_core::Settings,
        theme: gsp_core::Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        cx.on_blur(&focus, window, Self::blur_input).detach();
        cx.observe_window_activation(window, |pane, window, cx| {
            if !window.is_window_active() {
                pane.unmark_text(window, cx);
            }
        })
        .detach();
        let family = settings.font.clone().into();
        let metrics = Metrics::new(&family, settings.font_size.into(), cx);
        let live = source.live;
        let running_agent = source.session.agent.as_ref().map(|a| a.kind);
        // Attach before the first layout. The measured terminal surface takes over below.
        let viewport = window.viewport_size();
        let grid = cells(
            size(
                viewport.width - px(sidebar_width + 2. * space::XL),
                viewport.height - px(space::HEADER + space::SM + space::XL),
            ),
            metrics,
        );
        let (terminal, events) = attach(source, grid, metrics, theme);
        cx.spawn(async move |pane, cx| {
            let mut blink = Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let events = events.take();
                if events.is_empty() && blink.elapsed() < Duration::from_millis(550) {
                    continue;
                }
                if pane
                    .update(cx, |pane, cx| {
                        pane.blink_on = !pane.blink_on;
                        for event in events {
                            match event {
                                Event::Copied(text) => effects::copy(text, cx),
                                Event::Link(url) => effects::open_url(&url, cx),
                                Event::Submitted => cx.emit(Submitted),
                                Event::File(link) => cx.emit(link),
                                Event::Matches(result) => pane.reading.matches = result,
                                Event::Failed(error) => pane.error = Some(error),
                                Event::Frame(frame) => {
                                    if let Some((_, y)) = pane.reading.hover {
                                        let row = y as usize;
                                        if !matches!((pane.frame.rows.get(row), frame.rows.get(row)), (Some(a), Some(b)) if std::sync::Arc::ptr_eq(a, b)) {
                                            pane.hover_link(None, cx);
                                        }
                                    }
                                    pane.frame = frame;
                                    pane.blink_on = true;
                                }
                            }
                        }
                        blink = Instant::now();
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            live,
            running_agent,
            metrics,
            family,
            images: Default::default(),
            reading: Reading::default(),
            copy_on_select: settings.copy_on_select,
            shell: crate::keys::Quoting::configured(settings),
            focus,
            terminal,
            grid: std::rc::Rc::new(std::cell::RefCell::new(TerminalGrid::new(grid, metrics))),
            frame: Arc::new(Frame {
                background: theme.palette().pane,
                ..Default::default()
            }),
            composition: Default::default(),
            blink_on: true,
            error: None,
        }
    }
}
impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let grid = self.grid.clone();
        let metrics = self.metrics;
        let terminal = self.terminal.clone();
        let ui = component::Theme::global(cx);
        let (ink, muted, surface) = (ui.foreground, ui.muted_foreground, ui.popover);
        div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            // Missing snapshots have no decoder to receive theme changes.
            .bg(if !self.live && self.error.is_some() {
                ui.background
            } else {
                rgb(self.frame.background).into()
            })
            .text_color(ink)
            .font_family(crate::tokens::FONT)
            .text_size(px(type_size::BODY))
            .px(px(space::XL))
            .pt(px(space::SM))
            .pb(px(space::XL))
            .track_focus(&self.focus)
            .key_context("Terminal")
            .when(cfg!(target_os = "macos"), |el| Self::edit_actions(el, cx))
            .on_key_down(cx.listener(Self::key_down))
            .when_some(self.reading.query.as_ref(), |el, query| {
                let count = self
                    .reading
                    .matches
                    .map(|(i, n)| format!("{i} of {n}"))
                    .unwrap_or_else(|| {
                        if query.is_empty() {
                            "Enter to step".into()
                        } else {
                            "No matches".into()
                        }
                    });
                el.child(
                    div()
                        .absolute()
                        .top(px(-space::HEADER + space::CONTROL_Y))
                        .right(px(116.))
                        .max_w(relative(0.7))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(px(space::LG))
                        .bg(surface)
                        .rounded(px(radius::CONTROL))
                        .px(px(space::MD))
                        .py(px(space::COMPACT))
                        .child(format!("Find  {query}│"))
                        .child(div().text_color(muted).child(count)),
                )
            })
            .child(
                self.surface(cx)
                    .id("terminal-surface")
                    .test_support()
                    .relative()
                    .child(
                        canvas(
                            move |bounds, window, _| {
                                if grid.borrow_mut().fit(
                                    bounds.size,
                                    metrics,
                                    Instant::now(),
                                    &terminal,
                                ) {
                                    window.request_animation_frame();
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(render::terminal(
                        self.frame.clone(),
                        self.blink_on,
                        self.family.clone(),
                        self.metrics,
                        self.reading.origin.clone(),
                        self.images.update(&self.frame, window),
                    ))
                    .when(self.live || self.reading.query.is_some(), |el| {
                        el.child(self.input_layer(cx))
                    })
                    .when(!self.live && self.error.is_some(), |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .justify_center()
                                .items_center()
                                .text_color(muted)
                                .child("No saved output"),
                        )
                    }),
            )
            .child(crate::scrollbar::page(
                "terminal-scrollbar",
                History {
                    bar: self.frame.scrollbar,
                    rows: self.frame.rows.len(),
                    terminal: self.terminal.clone(),
                },
                cx,
            ))
            .when(self.live && self.error.is_some(), |el| {
                el.child(
                    div()
                        .bg(surface)
                        .text_color(muted)
                        .child("Quoting disconnected. Reopen Graspace to reconnect."),
                )
            })
    }
}

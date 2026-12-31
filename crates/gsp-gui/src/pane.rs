use crate::tokens::{radius, space, type_size};
use crate::{
    input,
    reading::{Metrics, Reading, Response},
    render,
    shell::{Grid, Input, Shell},
};
use gpui_kit::{prelude::FluentBuilder, *};
use gsp_terminal::Frame;
use std::{
    sync::{Arc, mpsc::Sender},
    time::{Duration, Instant},
};

pub struct Pane {
    pub live: bool,
    pub frame: Arc<Frame>,
    pub focus: FocusHandle,
    pub error: Option<String>,
    pub sidebar_width: f32,
    pub(crate) tx: Sender<Input>,
    pub(super) reading: Reading,
    pub(super) metrics: Metrics,
    pub(super) family: SharedString,
    images: render::Textures,
    last_metrics: Metrics,
    pub(crate) composition: input::Composition,
    pub(crate) pending_chars: usize,
    grid: Grid,
    blink_on: bool,
}
pub struct Submitted;
impl EventEmitter<Submitted> for Pane {}

fn grid(window: &Window, sidebar_width: f32, metrics: Metrics, live: bool) -> Grid {
    let viewport = window.viewport_size();
    let footer = if live { 0. } else { space::HEADER + space::LG };
    (
        ((f32::from(viewport.width) - sidebar_width - 48.) / metrics.width).max(1.) as u16,
        ((f32::from(viewport.height) - 84. - footer) / metrics.height).max(1.) as u16,
    )
}
impl Pane {
    pub fn apply_settings(
        &mut self,
        old: &gsp_core::Settings,
        next: &gsp_core::Settings,
        cx: &mut Context<Self>,
    ) {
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
    pub fn new(
        shell: Shell,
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
        let live = shell.live;
        let grid = grid(window, sidebar_width, metrics, live);
        let (tx, latest, responses) = shell.start(grid, metrics);
        let _ = tx.send(Input::Theme(theme));
        let hidden = std::env::var_os("GSP_SMOKE").is_some();
        cx.spawn(async move |pane, cx| {
            let mut blink = Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let frame = latest.lock().unwrap().take();
                let mut events = responses.try_iter().peekable();
                if frame.is_none()
                    && events.peek().is_none()
                    && blink.elapsed() < Duration::from_millis(550)
                {
                    continue;
                }
                if pane
                    .update(cx, |pane, cx| {
                        for event in events {
                            match event {
                                Response::Copy(text) if !hidden => {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text))
                                }
                                Response::Open(url) if !hidden => cx.open_url(&url),
                                Response::Matches(result) => pane.reading.matches = result,
                                _ => (),
                            }
                        }
                        match frame {
                            Some(Ok(frame)) => {
                                pane.frame = frame;
                                pane.blink_on = true;
                            }
                            Some(Err(error)) => {
                                pane.error = Some(error.to_string());
                            }
                            None => pane.blink_on = !pane.blink_on,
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
            sidebar_width,
            metrics,
            family,
            last_metrics: metrics,
            images: Default::default(),
            reading: Reading::default(),
            focus,
            tx,
            grid,
            frame: Arc::new(Frame {
                background: theme.palette().pane,
                ..Default::default()
            }),
            composition: Default::default(),
            pending_chars: 0,
            blink_on: true,
            error: None,
        }
    }
}
impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let next = grid(window, self.sidebar_width, self.metrics, self.live);
        if self.grid != next || self.last_metrics != self.metrics {
            self.last_metrics = self.metrics;
            self.grid = next;
            let _ = self.tx.send(Input::Resize(next, self.metrics));
        }
        let ui = component::Theme::global(cx);
        let (ink, muted, surface) = (ui.foreground, ui.muted_foreground, ui.popover);
        div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .bg(rgb(self.frame.background))
            .text_color(ink)
            .font_family(crate::tokens::FONT)
            .text_size(px(type_size::BODY))
            .px(px(space::XL))
            .pt(px(space::SM))
            .pb(px(space::XL))
            .track_focus(&self.focus)
            .key_context("Terminal")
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
                        .top(px(-44.))
                        .right(px(24.))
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
                    .relative()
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
            .when(self.live && self.error.is_some(), |el| {
                el.child(
                    div()
                        .bg(surface)
                        .text_color(muted)
                        .child("Shell disconnected. Reopen Graspace to reconnect."),
                )
            })
    }
}

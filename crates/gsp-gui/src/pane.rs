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
    last_font: f32,
    pub(crate) composition: input::Composition,
    pub(crate) pending_chars: usize,
    grid: Grid,
    blink_on: bool,
}
pub struct Submitted;
impl EventEmitter<Submitted> for Pane {}

fn grid(window: &Window, sidebar_width: f32, metrics: Metrics, live: bool) -> Grid {
    let viewport = window.viewport_size();
    (
        ((f32::from(viewport.width) - sidebar_width - 48.) / metrics.width).max(1.) as u16,
        ((f32::from(viewport.height) - if live { 84. } else { 150. }) / metrics.height).max(1.)
            as u16,
    )
}
impl Pane {
    pub fn apply_settings(
        &mut self,
        old: &gsp_core::Settings,
        next: &gsp_core::Settings,
        cx: &mut Context<Self>,
    ) {
        self.family = next.font.clone().into();
        if next.font_size != old.font_size {
            self.metrics = Metrics::new(next.font_size.into());
        }
        if old.light_terminal() != next.light_terminal() {
            let _ = self.tx.send(Input::Light(next.light_terminal()));
        }
        cx.notify();
    }
    pub fn new(
        shell: Shell,
        sidebar_width: f32,
        settings: &gsp_core::Settings,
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
        let metrics = Metrics::new(settings.font_size.into());
        let live = shell.live;
        let grid = grid(window, sidebar_width, metrics, live);
        let (tx, latest, responses) = shell.start(grid, metrics);
        if settings.light_terminal() {
            let _ = tx.send(Input::Light(true));
        }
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
            family: settings.font.clone().into(),
            last_font: metrics.font,
            images: Default::default(),
            reading: Reading::default(),
            focus,
            tx,
            grid,
            frame: Arc::new(Frame {
                background: if settings.light_terminal() {
                    0xffffff
                } else {
                    0x111214
                },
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
        if self.grid != next || self.last_font != self.metrics.font {
            self.last_font = self.metrics.font;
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
            .font_family("Geist")
            .text_size(px(13.5))
            .px(px(24.))
            .pt(px(8.))
            .pb(px(24.))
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
                        .gap(px(16.))
                        .bg(surface)
                        .rounded_md()
                        .px(px(12.))
                        .py(px(6.))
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

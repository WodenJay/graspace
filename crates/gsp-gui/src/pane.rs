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
    pub frame: Arc<Frame>,
    pub focus: FocusHandle,
    pub error: Option<String>,
    title: String,
    workspace: String,
    pub(crate) tx: Sender<Input>,
    pub(super) reading: Reading,
    pub(super) metrics: Metrics,
    images: render::Textures,
    last_font: f32,
    pub(crate) composition: input::Composition,
    grid: Grid,
    blink_on: bool,
}
fn grid(window: &Window, metrics: Metrics) -> Grid {
    let viewport = window.viewport_size();
    (
        ((f32::from(viewport.width) - 48.) / metrics.width).max(1.) as u16,
        ((f32::from(viewport.height) - 84.) / metrics.height).max(1.) as u16,
    )
}
impl Pane {
    pub fn new(shell: Shell, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        cx.on_blur(&focus, window, Self::blur_input).detach();
        cx.observe_window_activation(window, |pane, window, cx| {
            if !window.is_window_active() {
                pane.unmark_text(window, cx);
            }
        })
        .detach();
        let path = &shell.session.workspace;
        let title = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let workspace = path.display().to_string();
        let metrics = Metrics::new(13.);
        let grid = grid(window, metrics);
        let (tx, latest, responses) = shell.start(grid, metrics);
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
            title,
            workspace,
            metrics,
            last_font: metrics.font,
            images: Default::default(),
            reading: Reading::default(),
            focus,
            tx,
            grid,
            frame: Arc::new(Frame {
                background: 0x111214,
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
        let next = grid(window, self.metrics);
        if self.grid != next || self.last_font != self.metrics.font {
            self.last_font = self.metrics.font;
            self.grid = next;
            let _ = self.tx.send(Input::Resize(next, self.metrics));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(self.frame.background))
            .text_color(rgb(0xededef))
            .font_family("Geist")
            .text_size(px(13.5))
            .px(px(24.))
            .pb(px(24.))
            .track_focus(&self.focus)
            .key_context("Terminal")
            .on_key_down(cx.listener(Self::key_down))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(52.))
                    .flex_none()
                    .gap(px(10.))
                    .mb(px(8.))
                    .overflow_hidden()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(self.title.clone()),
                    )
                    .child(
                        div()
                            .text_color(rgb(0x8a8d95))
                            .text_size(px(12.5))
                            .truncate()
                            .child(self.workspace.clone()),
                    )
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
                                .ml_auto()
                                .flex()
                                .items_center()
                                .gap(px(16.))
                                .bg(rgb(0x25272b))
                                .rounded_md()
                                .px(px(12.))
                                .py(px(6.))
                                .child(format!("Find  {query}│"))
                                .child(div().text_color(rgb(0xb4b7bd)).child(count)),
                        )
                    }),
            )
            .child(
                self.surface(cx)
                    .relative()
                    .child(render::terminal(
                        self.frame.clone(),
                        self.blink_on,
                        self.metrics,
                        self.reading.origin.clone(),
                        self.images.update(&self.frame, window),
                    ))
                    .child(self.input_layer(cx)),
            )
            .when(self.error.is_some(), |el| {
                el.child("Shell disconnected. Reopen Graspace to reconnect.")
            })
    }
}

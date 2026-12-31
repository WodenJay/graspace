use crate::{
    input, render,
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
    pub sidebar_width: f32,
    pub(crate) tx: Sender<Input>,
    pub(crate) composition: input::Composition,
    pub(crate) selected_text: fn(&Pane) -> Option<String>,
    grid: Grid,
    blink_on: bool,
}
fn grid(window: &Window, sidebar_width: f32) -> Grid {
    let viewport = window.viewport_size();
    (
        ((f32::from(viewport.width) - sidebar_width - 48.) / render::WIDTH).max(1.) as u16,
        ((f32::from(viewport.height) - 84.) / render::HEIGHT).max(1.) as u16,
    )
}
impl Pane {
    pub fn new(
        shell: Shell,
        sidebar_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        cx.on_blur(&focus, window, Self::blur_input).detach();
        cx.observe_window_activation(window, |pane, window, cx| {
            if !window.is_window_active() {
                pane.unmark_text(window, cx);
            }
        })
        .detach();
        let grid = grid(window, sidebar_width);
        let (tx, latest) = shell.start(grid);
        cx.spawn(async move |pane, cx| {
            let mut blink = Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let frame = latest.lock().unwrap().take();
                if frame.is_none() && blink.elapsed() < Duration::from_millis(550) {
                    continue;
                }
                if pane
                    .update(cx, |pane, cx| {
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
            sidebar_width,
            focus,
            tx,
            grid,
            frame: Arc::new(Frame {
                background: 0x111214,
                ..Default::default()
            }),
            composition: Default::default(),
            selected_text: |_| None,
            blink_on: true,
            error: None,
        }
    }
}
impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let next = grid(window, self.sidebar_width);
        if self.grid != next {
            self.grid = next;
            let _ = self.tx.send(Input::Resize(next));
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
            .pt(px(8.))
            .pb(px(24.))
            .track_focus(&self.focus)
            .key_context("Terminal")
            .on_key_down(cx.listener(Self::key_down))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .overflow_hidden()
                    .child(render::terminal(self.frame.clone(), self.blink_on))
                    .child(self.input_layer(cx)),
            )
            .when(self.error.is_some(), |el| {
                el.child("Shell disconnected. Reopen Graspace to reconnect.")
            })
    }
}

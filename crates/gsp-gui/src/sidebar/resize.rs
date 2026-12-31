use super::{Desktop, WIDTH};
use crate::tokens::space;
use gpui_kit::{prelude::FluentBuilder, *};
use std::{fs, path::PathBuf};

pub(super) struct Split {
    path: PathBuf,
    preferred: f32,
    offset: Option<f32>,
}

fn limit(value: f32, window: &Window) -> f32 {
    let available = f32::from(window.viewport_size().width) - 360.;
    // Reserve additional room for the native traffic lights.
    let min = if cfg!(target_os = "macos") {
        256.
    } else {
        208.
    };
    value.clamp(min, available.clamp(min, 460.))
}

impl Split {
    pub(super) fn load(path: PathBuf) -> Self {
        let preferred = fs::read_to_string(&path)
            .ok()
            .and_then(|v| v.parse::<u16>().ok())
            .map(f32::from)
            .unwrap_or(WIDTH);
        Self {
            path,
            preferred,
            offset: None,
        }
    }

    pub(super) fn width(&self, window: &Window) -> f32 {
        limit(self.preferred, window)
    }

    fn save(&self) {
        if let Err(error) = fs::write(&self.path, self.preferred.to_string()) {
            eprintln!("Could not save sidebar width: {error}");
        }
    }
}

impl Desktop {
    pub(super) fn resize_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.hidden || event.keystroke.modifiers != Modifiers::default() {
            return;
        }
        let width = self.split.width(window);
        self.split.preferred = match event.keystroke.key.as_str() {
            "left" => limit(width - space::LG, window),
            "right" => limit(width + space::LG, window),
            "home" => WIDTH,
            _ => return,
        };
        self.split.save();
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn finish_resize(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.split.offset.take().is_some() {
            self.split.save();
            cx.notify();
            cx.stop_propagation();
        }
    }

    pub(super) fn resizable(&self, root: Div, width: f32, cx: &Context<Self>) -> Div {
        let active = self.split.offset.is_some();
        let highlight = rgb(self.colors().done);
        let track = |el: Div| {
            el.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if let Some(offset) = this.split.offset {
                    if event.dragging() {
                        this.split.preferred =
                            limit((f32::from(event.position.x) - offset).round(), window);
                    } else {
                        this.split.offset = None;
                        this.split.save();
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_resize))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_resize))
        };
        let root = if active {
            root.child(track(
                div().absolute().inset_0().cursor_col_resize().occlude(),
            ))
        } else {
            track(root)
        };
        root.child(
            div()
                .absolute()
                .left(px(width - space::XS))
                .w(px(space::SM))
                .h_full()
                .id("sidebar-edge")
                .test_support()
                .cursor_col_resize()
                .group("divider")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                        if event.click_count == 2 {
                            this.split.preferred = WIDTH;
                            this.split.save();
                        } else {
                            this.split.offset = Some(f32::from(event.position.x) - width);
                        }
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .ml(px(space::INSET))
                        .w(px(space::TIGHT))
                        .h_full()
                        .when(active, |el| el.bg(highlight))
                        .group_hover("divider", move |el| el.bg(highlight)),
                ),
        )
    }
}

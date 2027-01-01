use super::{Desktop, workspaces::Item};
use gpui_kit::*;
use gsp_core::Organize;

pub(super) const ROW: f32 = 34.;

pub(super) struct Drag {
    id: u64,
    start: Point<Pixels>,
    moving: bool,
}

impl Desktop {
    pub(super) fn begin_drag(&mut self, id: u64, start: Point<Pixels>, cx: &mut Context<Self>) {
        self.drag = Some(Drag {
            id,
            start,
            moving: false,
        });
        cx.notify();
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.moving)
    }

    pub(super) fn heading_click(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| !d.moving)
    }

    pub(super) fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if self.drag.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    // Resolve the nearest group boundary against today's rows, not a snapshot
    // of indices from before the latest daemon report or auto-scroll.
    pub(super) fn insertion(&self, pointer: Point<Pixels>) -> Option<usize> {
        let list = &self.scroll.0.borrow().base_handle;
        let bounds = list.bounds();
        if pointer.x < bounds.left() || pointer.x > bounds.right() {
            return None;
        }
        let y = pointer.y - bounds.top() - list.offset().y;
        let items = self.sidebar.items();
        items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| matches!(item, Item::Heading(_)).then_some(i))
            .chain([items.len()])
            .min_by_key(|&i| (px(i as f32 * ROW) - y).abs())
    }

    pub(super) fn scroll_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = &self.drag else { return };
        if self.hidden || !self.sidebar.active_workspaces().any(|w| w.id == drag.id) {
            self.cancel_drag(cx);
            return;
        }
        if !drag.moving {
            return;
        }
        let list = &self.scroll.0.borrow().base_handle;
        let bounds = list.bounds();
        let pointer = window.mouse_position();
        if pointer.x < bounds.left() || pointer.x > bounds.right() {
            return;
        }
        let speed = if pointer.y < bounds.top() + px(ROW) {
            px(7.)
        } else if pointer.y > bounds.bottom() - px(ROW) {
            px(-7.)
        } else {
            return;
        };
        let offset = list.offset();
        let y = (offset.y + speed).clamp(-list.max_offset().y, px(0.));
        if y != offset.y {
            list.set_offset(point(offset.x, y));
            window.request_animation_frame();
        }
    }

    pub(super) fn dragged_group(&self) -> std::ops::Range<usize> {
        let Some(drag) = self.drag.as_ref().filter(|d| d.moving) else {
            return 0..0;
        };
        let items = self.sidebar.items();
        let mut headings = items.iter().enumerate().filter_map(|(i, item)| match item {
            Item::Heading(id) => Some((i, *id)),
            _ => None,
        });
        let Some((start, _)) = headings.find(|&(_, id)| id == drag.id) else {
            return 0..0;
        };
        start..headings.next().map_or(items.len(), |(i, _)| i)
    }

    fn drop_workspace(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        cx.notify();
        if !drag.moving {
            return;
        }
        cx.stop_propagation();
        if let Some(index) = self.insertion(event.position) {
            let before = match self.sidebar.items().get(index) {
                Some(Item::Heading(id)) => Some(*id),
                _ => None,
            };
            self.organize(Organize::MoveWorkspace(drag.id, before), cx);
        }
    }

    pub(super) fn track_drag(&self, layer: Div, cx: &Context<Self>) -> Div {
        layer
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if let Some(drag) = &mut this.drag {
                    if !e.dragging() {
                        this.cancel_drag(cx);
                    } else if drag.moving || (e.position - drag.start).magnitude() >= 4. {
                        drag.moving = true;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::drop_workspace))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::drop_workspace))
    }
}

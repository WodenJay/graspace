use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    component::{button::Button, menu::PopupMenu},
    *,
};
use std::time::Duration;

// The kit popover unmounts on dismissal. Keep the menu only for its exit frames.
#[derive(Default)]
struct State {
    menu: Option<Entity<PopupMenu>>,
    open: bool,
}

#[derive(IntoElement)]
pub(super) struct Dropdown<
    F: Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
> {
    id: &'static str,
    trigger: Button,
    build: F,
}

pub(super) fn dropdown<F>(id: &'static str, trigger: Button, build: F) -> Dropdown<F>
where
    F: Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
{
    Dropdown { id, trigger, build }
}

impl<F> RenderOnce for Dropdown<F>
where
    F: Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
{
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = w.use_keyed_state(self.id, cx, |_, _| State::default());
        let fade = base::Presence::new(self.id, state.read(cx).open)
            .transition(base::Transition::new(Duration::from_millis(130)))
            .sample(w, cx);
        if !fade.should_render() && state.read(cx).menu.is_some() {
            state.update(cx, |s, _| s.menu = None);
        }
        let open = state.read(cx).open;
        let popup = state.read(cx).menu.clone();
        let button = self.trigger.on_click(move |_, w, cx| {
            let previous = w.focused(cx);
            let menu = PopupMenu::build(w, cx, |menu, w, cx| {
                let menu = if let Some(handle) = previous {
                    menu.action_context(handle)
                } else {
                    menu
                };
                (self.build)(menu, w, cx)
            });
            let weak = state.downgrade();
            w.subscribe(&menu, cx, move |menu, _: &DismissEvent, _, cx| {
                let _ = weak.update(cx, |s, cx| {
                    if s.menu.as_ref() == Some(&menu) {
                        s.open = false;
                        cx.notify();
                    }
                });
            })
            .detach();
            menu.focus_handle(cx).focus(w, cx);
            state.update(cx, |s, cx| {
                s.menu = Some(menu);
                s.open = true;
                cx.notify();
            });
        });
        base::Popup::new(self.id, button).when_some(popup, |el, menu| {
            el.content(
                div()
                    .opacity(fade.progress)
                    .child(menu)
                    .when(!open, |el| el.child(div().absolute().inset_0().occlude())),
            )
        })
    }
}

use super::{Command, Desktop, launch_choices::Choice, menus::Target};
use gpui_kit::{component::button::Button, *};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Site {
    Sidebar(u64),
    Overview(u64),
}

impl Site {
    pub fn workspace(self) -> u64 {
        match self {
            Self::Sidebar(id) | Self::Overview(id) => id,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Surface {
    Trigger,
    Popup,
}

#[derive(Default)]
pub(super) struct Interaction {
    pub expanded: Option<u64>,
    hovered: Option<(Site, Surface)>,
    opening: Option<Task<()>>,
    closing: Option<Task<()>>,
}

impl Desktop {
    pub(super) fn launch_buttons(&self) -> Vec<Choice> {
        self.choices.buttons(self.settings.new_buttons)
    }

    pub(super) fn other_types(&self) -> Vec<Choice> {
        self.choices.others(self.settings.new_buttons)
    }

    pub(super) fn new_session(&mut self, cx: &mut Context<Self>) {
        self.choices.refresh();
        let first = self.launch_buttons()[0];
        self.send(
            Command::Create(self.sidebar.start_workspace(), first.agent),
            cx,
        );
    }

    pub(super) fn start_in(
        &mut self,
        id: u64,
        slot: usize,
        displayed: Choice,
        cx: &mut Context<Self>,
    ) {
        self.choices.refresh();
        let choice = self
            .choices
            .clicked(slot, displayed, self.settings.new_buttons);
        self.send(Command::Create(id, choice.agent), cx);
    }

    pub(super) fn more_types(&self, button: Button, site: Site, cx: &Context<Self>) -> Button {
        button
            .accessibility_label("Choose session type")
            .on_hover(cx.listener(move |this, hovered: &bool, w, cx| {
                this.menu_hover(site, Surface::Trigger, *hovered, w, cx);
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                this.launch.opening = None;
                this.launch.closing = None;
                this.open_menu(
                    Target::Kinds(site),
                    event.position() + point(px(0.), px(18.)),
                    w,
                    cx,
                );
            }))
    }

    pub(super) fn menu_hover(
        &mut self,
        site: Site,
        surface: Surface,
        inside: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Enter can precede leave when crossing between the trigger and the popup.
        if inside {
            self.launch.hovered = Some((site, surface));
        } else if self.launch.hovered == Some((site, surface)) {
            self.launch.hovered = None;
        } else {
            return;
        }
        self.launch.opening = None;
        let open = self.sidebar.menu().and_then(|menu| menu.launch_site());
        if let Some(source) = open {
            if inside && source == site {
                self.launch.closing = None;
                return;
            }
            self.launch.closing = Some(cx.spawn_in(w, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(220))
                    .await;
                let _ = this.update_in(cx, |this, w, cx| {
                    if this.sidebar.menu().and_then(|m| m.launch_site()) == Some(source) {
                        this.dismiss_kinds(w, cx);
                    }
                });
            }));
        }
        if inside && surface == Surface::Trigger {
            self.launch.opening = Some(cx.spawn_in(w, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let _ = this.update_in(cx, |this, w, cx| {
                    if this.sidebar.menu().and_then(|m| m.launch_site()).is_some() {
                        this.dismiss_kinds(w, cx);
                    }
                    if this.sidebar.overlay().is_none() && this.sidebar.settings().is_none() {
                        let below = w.mouse_position() + point(px(0.), px(18.));
                        this.show_menu(Target::Kinds(site), below, false, w, cx);
                    }
                });
            }));
        }
    }
}

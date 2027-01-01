use super::{Command, Desktop, menus::Target, view::agent_symbol};
use gpui_kit::{component::button::Button, *};
use gsp_core::{AgentKind, NewButton};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Choice {
    pub agent: Option<AgentKind>,
    pub label: &'static str,
}

impl Choice {
    pub fn kind(self) -> NewButton {
        self.agent.map_or(NewButton::Terminal, NewButton::Agent)
    }

    pub fn icon(self) -> String {
        self.agent.map_or_else(|| "terminal".into(), agent_symbol)
    }
}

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
    pub(super) fn installed_agents() -> Vec<AgentKind> {
        gsp_agents::ALL
            .iter()
            .filter(|a| a.launcher().is_ok())
            .map(|a| a.kind())
            .collect()
    }

    pub(super) fn session_choices(&self) -> impl Iterator<Item = Choice> {
        self.installed
            .iter()
            .filter_map(|&kind| {
                Some(Choice {
                    agent: Some(kind),
                    label: gsp_agents::adapter(kind).ok()?.name(),
                })
            })
            .chain([Choice {
                agent: None,
                label: "Terminal",
            }])
    }

    pub(super) fn launch_buttons(&self) -> Vec<Choice> {
        let [first, second] = self.settings.new_buttons;
        let saved = |kind| self.session_choices().find(|c| c.kind() == kind);
        // A fallback must not displace an explicit second preference.
        let second = saved(second);
        let first = saved(first)
            .or_else(|| self.session_choices().find(|c| Some(*c) != second))
            .or(second)
            .expect("Terminal is always available");
        let second = second
            .filter(|c| *c != first)
            .or_else(|| self.session_choices().find(|c| *c != first));
        let mut buttons = vec![first];
        buttons.extend(second);
        buttons
    }

    pub(super) fn has_more_types(&self) -> bool {
        self.installed.len() > 1
    }

    pub(super) fn new_session(&mut self, cx: &mut Context<Self>) {
        self.installed = Self::installed_agents();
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
        self.installed = Self::installed_agents();
        // A newly discovered agent must not change the meaning of this click.
        let choice = if self.session_choices().any(|c| c == displayed) {
            displayed
        } else {
            let buttons = self.launch_buttons();
            buttons.get(slot).copied().unwrap_or(buttons[0])
        };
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

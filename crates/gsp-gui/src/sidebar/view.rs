use super::{Command, Desktop, Kind, WIDTH};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    component::{
        Disableable, Icon,
        button::{Button, ButtonVariants},
        menu::PopupMenuItem,
    },
    prelude::FluentBuilder,
    *,
};
use std::collections::HashSet;

pub(super) trait Keyboard: StatefulInteractiveElement + Sized {
    fn keyboard(self, colors: Colors) -> Self {
        self.tab_index(0)
            .focus_visible(move |s| s.border_1().border_color(rgb(colors.done)))
    }
}
impl Keyboard for Stateful<Div> {}

pub(super) fn actions(
    id: impl Into<ElementId>,
    group: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let id = id.into();
    let state = window.use_keyed_state(id.clone(), cx, |_, cx| cx.focus_handle());
    let focus = state.read(cx);
    div()
        .id(id)
        .track_focus(focus)
        .opacity(if focus.contains_focused(window, cx) {
            1.
        } else {
            0.
        })
        .group_hover(group, |el| el.opacity(1.))
}

fn glide() -> base::Transition {
    base::Transition::new(crate::tokens::GLIDE).ease(|t| 1. - (1. - t).powi(4))
}

#[::core::prelude::v1::test]
fn chrome_text_meets_wcag_aa_even_on_selection() {
    fn luminance(color: u32) -> f64 {
        let channel = |shift: u32| {
            let s = f64::from((color >> shift) & 255) / 255.;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }
    for theme in gsp_core::Theme::ALL {
        let colors = Colors::for_theme(theme);
        for fg in [colors.ink, colors.secondary, colors.muted] {
            for base in [colors.side, colors.pane, colors.selected, colors.surface] {
                let hovered = u32::from(rgb(base).blend(rgba(colors.hover))) >> 8;
                for bg in [base, hovered] {
                    let (a, b) = (luminance(fg), luminance(bg));
                    assert!(
                        (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                        "{fg:x} on {bg:x}"
                    );
                }
            }
        }
    }
}

pub(super) use crate::tokens::Colors;
impl Desktop {
    pub(super) fn colors(&self) -> Colors {
        Colors::for_theme(self.settings.active_theme(self.system_light))
    }
}

pub(super) fn icon(name: &'static str, color: u32) -> impl IntoElement {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(16.))
        .flex_none()
        .text_color(rgb(color))
}
pub(super) fn line(name: &'static str, label: impl Into<SharedString>, color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(34.))
        .flex_none()
        .px(px(space::MD))
        .gap(px(space::ICON_GAP))
        .rounded(px(radius::ROW))
        .child(icon(name, color))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
}
pub(super) fn section(label: &'static str, colors: Colors) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(28.))
        .flex_none()
        .pl(px(space::MD))
        .text_size(px(type_size::LABEL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(colors.muted))
        .child(label)
}

impl Desktop {
    pub(super) fn ready_version(&self) -> Option<&str> {
        let state = self.updates.as_ref()?;
        state.ready.as_deref().filter(|version| {
            state
                .install_failed
                .as_ref()
                .is_none_or(|failed| failed.version != *version)
                && state.status != gsp_core::UpdateStatus::Installing
        })
    }

    pub(super) fn update_dot(&self) -> Div {
        div()
            .size(px(8.))
            .flex_none()
            .rounded_full()
            .bg(rgb(self.colors().ready))
    }

    pub(super) fn toggle_button(
        &self,
        colors: Colors,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .id("toggle-sidebar")
            .track_focus(&self.toggle_focus)
            .keyboard(colors)
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(radius::CONTROL))
            .cursor_pointer()
            .hover(move |el| el.bg(rgba(colors.hover)))
            .role(Role::Button)
            .aria_label(if self.hidden {
                "Show sidebar"
            } else {
                "Hide sidebar"
            })
            .child(icon("panel-left", colors.muted))
            .when(self.hidden && self.ready_version().is_some(), |el| {
                el.aria_label("Show sidebar, update ready")
                    .child(self.update_dot().absolute().right(px(1.)).top(px(1.)))
            })
            .on_click(cx.listener(|this, _, w, cx| this.toggle(w, cx)))
    }

    fn workspace_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let desktop = cx.weak_entity();
        let has_agent = self.has_agent;
        super::dropdown::dropdown(
            "workspace-menu",
            Button::new("choose-workspace")
                .ghost()
                .size(px(28.))
                .icon(Icon::default().path("icons/chevron-down.svg")),
            move |menu, window, cx| {
                let mut menu = menu.label("Start in a workspace");
                for (kind, label, icon) in [
                    (
                        Kind::Agent,
                        gsp_agents::DEFAULT.name(),
                        "icons/square-pen.svg",
                    ),
                    (Kind::Terminal, "Terminal", "icons/terminal.svg"),
                ] {
                    if kind == Kind::Agent && !has_agent {
                        continue;
                    }
                    let desktop = desktop.clone();
                    menu = menu.submenu_with_icon(
                        Some(Icon::default().path(icon)),
                        label,
                        window,
                        cx,
                        move |mut menu, _, cx| {
                            let Some(view) = desktop.upgrade() else {
                                return menu;
                            };
                            let mut seen = HashSet::new();
                            let last = view.read(cx).last_workspace();
                            let sidebar = &view.read(cx).sidebar;
                            for row in sidebar.rows.iter().chain(&sidebar.archived) {
                                let path = &row.session.workspace;
                                if !seen.insert(path) {
                                    continue;
                                }
                                let path = path.clone();
                                let desktop = desktop.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(super::workspace_label(&path))
                                        .checked(path == last)
                                        .on_click(move |_, _, cx| {
                                            let _ = desktop.update(cx, |this, cx| {
                                                this.start(Command::Create(path.clone(), kind), cx)
                                            });
                                        }),
                                );
                            }
                            let desktop = desktop.clone();
                            menu.scrollable(true).separator().item(
                                PopupMenuItem::new("Browse...")
                                    .icon(Icon::default().path("icons/folder.svg"))
                                    .on_click(move |_, _, cx| {
                                        let paths = cx.prompt_for_paths(PathPromptOptions {
                                            files: false,
                                            directories: true,
                                            multiple: false,
                                            prompt: None,
                                        });
                                        let desktop = desktop.clone();
                                        cx.spawn(async move |cx| {
                                            if let Ok(Ok(Some(mut paths))) = paths.await
                                                && let Some(path) = paths.pop()
                                            {
                                                let _ = desktop.update(cx, |this, cx| {
                                                    this.start(Command::Create(path, kind), cx)
                                                });
                                            }
                                        })
                                        .detach();
                                    }),
                            )
                        },
                    );
                }
                menu
            },
        )
    }

    fn sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = self.colors();
        let (symbol, label, id) = match self.new_button() {
            Kind::Agent => ("square-pen", "New session", "new-session"),
            Kind::Terminal => ("terminal", "New terminal", "new-terminal"),
        };
        let selected = self
            .current_item()
            .filter(|_| self.page.is_none())
            .map(|i| base::transition("selection", i as f32, glide(), window, cx));
        let rows = uniform_list(
            "sessions",
            self.items.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                // The heading remains mounted while its children are folded away.
                let mut expansion = 1.;
                let mut projects = 1.;
                range
                    .map(|i| {
                        let index = i as f32;
                        let mut reveal = expansion;
                        let y = match &this.items[i] {
                            super::projects::Item::Session(row) => base::transition(
                                ElementId::from(("row-y", this.sidebar.rows[*row].session.id)),
                                index,
                                glide(),
                                window,
                                cx,
                            ),
                            super::projects::Item::Heading(group) => {
                                reveal = if matches!(group, gsp_core::Group::Project(_)) {
                                    projects
                                } else {
                                    1.
                                };
                                expansion = base::transition(
                                    format!("expand-{group:?}"),
                                    if this.sidebar.collapsed.contains(group) {
                                        0.
                                    } else {
                                        1.
                                    },
                                    glide(),
                                    window,
                                    cx,
                                );
                                if *group == gsp_core::Group::Projects {
                                    projects = expansion;
                                }
                                expansion *= reveal;
                                base::transition(
                                    format!("heading-{group:?}"),
                                    index,
                                    glide(),
                                    window,
                                    cx,
                                )
                            }
                            _ => index,
                        };
                        // Clip the shared highlight into each slot so it always paints behind text.
                        div()
                            .relative()
                            .h(px(34.))
                            .w_full()
                            .when_some(selected.filter(|s| (s - index).abs() < 1.), |el, s| {
                                el.child(
                                    div().absolute().inset_0().overflow_hidden().child(
                                        div()
                                            .absolute()
                                            .top(px((s - index) * 34.))
                                            .h(px(34.))
                                            .w_full()
                                            .rounded(px(radius::ROW))
                                            .bg(rgb(colors.selected)),
                                    ),
                                )
                            })
                            .child(
                                div()
                                    .relative()
                                    .opacity(reveal)
                                    .top(px((y - index) * 34. - (1. - reveal) * 12.))
                                    .on_key_down(cx.listener(move |this, event, w, cx| {
                                        this.row_key(i, event, w, cx)
                                    }))
                                    .child(this.item(i, window, cx)),
                            )
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0();
        div()
            .w(px(WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(colors.side))
            .border_r_1()
            .border_color(rgb(colors.edge))
            .px(px(space::SM))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .h(px(52.))
                    .pl(px(space::MD))
                    .pr(px(space::TIGHT))
                    .gap(px(space::TIGHT))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(type_size::BRAND))
                            .child("Graspace"),
                    )
                    .child(
                        div()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .id("quick-search")
                            .track_focus(&self.search_focus)
                            .keyboard(colors)
                            .test_support()
                            .cursor_pointer()
                            .rounded(px(radius::CONTROL))
                            .hover(move |el| el.bg(rgba(colors.hover)))
                            .on_click(cx.listener(|this, _, w, cx| this.open_quick(w, cx)))
                            .child(icon("search", colors.muted)),
                    )
                    .when(!self.hidden, |el| el.child(self.toggle_button(colors, cx))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .rounded(px(radius::ROW))
                    .group("new")
                    .pr(px(space::INSET))
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .child(
                        line(symbol, label, colors.secondary)
                            .id(id)
                            .keyboard(colors)
                            .test_support()
                            .cursor_pointer()
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| this.new_session(cx))),
                    )
                    .child(
                        actions("workspace-arrow", "new", window, cx)
                            .child(self.workspace_menu(cx)),
                    ),
            )
            .child(
                line("layout-list", "Sessions", colors.secondary)
                    .mt(px(space::TIGHT))
                    .id("browse")
                    .keyboard(colors)
                    .test_support()
                    .cursor_pointer()
                    .when(self.page.is_some(), |el| el.bg(rgb(colors.selected)))
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .on_click(cx.listener(|this, _, w, cx| this.open_page(w, cx))),
            )
            .child(rows.mt(px(space::ICON_GAP)))
            .child(
                line("settings", "Settings", colors.muted)
                    .id("settings")
                    .role(Role::Button)
                    .aria_label("Settings")
                    .when(self.ready_version().is_some(), |el| {
                        el.aria_label("Settings, update ready")
                            .child(self.update_dot().absolute().left(px(23.)).top(px(7.)))
                    })
                    .track_focus(&self.settings_focus)
                    .keyboard(colors)
                    .test_support()
                    .cursor_pointer()
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))
                    .text_color(rgb(colors.secondary))
                    .h(px(38.))
                    .mb(px(space::SM)),
            )
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let mut layer = div().size_full();
        let mut opacity = 1.;
        if let Some((old, started)) = self.theme_fade {
            let t = started.elapsed().as_secs_f32() / crate::tokens::FADE.as_secs_f32();
            if t < 1. && !cx.reduce_motion() {
                layer = layer.bg(rgb(old));
                opacity = 1. - (1. - t).powi(3);
                window.request_animation_frame();
            } else {
                self.theme_fade = None;
            }
        }
        let root = div()
            .opacity(opacity)
            .size_full()
            .flex()
            .bg(rgb(colors.pane))
            .font_family(crate::tokens::FONT)
            .text_color(rgb(colors.ink))
            .text_size(px(type_size::BODY))
            .track_focus(&self.focus);
        if let Some(page) = &self.settings_page {
            return layer.child(self.render_settings(root, page, window, cx));
        }
        let width = base::transition("sidebar-width", self.width(), glide(), window, cx);
        let fade = base::Transition::new(crate::tokens::FADE);
        let menu = base::Presence::new("menu", self.menu.is_some())
            .transition(fade.clone())
            .sample(window, cx);
        let quick = base::Presence::new("quick", self.quick.is_some())
            .transition(fade)
            .sample(window, cx);
        if !menu.should_render() || self.menu.is_some() {
            self.leaving_menu = None;
        }
        if !quick.should_render() || self.quick.is_some() {
            self.leaving_quick = None;
        }
        let row = self.sidebar.current();
        let header = div()
            .flex()
            .items_center()
            .h(px(52.))
            .flex_none()
            .gap(px(space::ICON_GAP))
            .px(px(space::XL))
            .overflow_hidden()
            .when(self.hidden, |el| {
                el.pl(px(space::ACTION_GAP))
                    .child(self.toggle_button(colors, cx))
            })
            .when_some(row, |header, row| {
                header
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(row.title().into_owned()),
                    )
                    .child(
                        div()
                            .text_color(rgb(colors.muted))
                            .text_size(px(type_size::DETAIL))
                            .truncate()
                            .child(super::workspace_label(&row.session.workspace)),
                    )
            });
        layer.child(
            root.capture_key_down(cx.listener(Self::key))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                    if event.keystroke.key == "escape"
                        && event.keystroke.modifiers == Modifiers::default()
                        && !this.pane_focus(cx).is_focused(w)
                    {
                        this.pane_focus(cx).focus(w, cx);
                        cx.stop_propagation();
                    }
                }))
                .when(width > 0. || !self.hidden, |el| {
                    el.child(
                        div()
                            .w(px(width))
                            .flex_none()
                            .overflow_hidden()
                            .opacity(width / WIDTH)
                            .child(self.sidebar(window, cx)),
                    )
                })
                .when_some(
                    self.menu.as_ref().or(self.leaving_menu.as_ref()),
                    |el, popup| el.child(popup.layer(menu.progress, self.menu.is_some())),
                )
                .when_some(self.page.as_ref(), |el, page| {
                    el.child(self.sessions_page(page, cx))
                })
                .when(self.page.is_none(), |el| {
                    el.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(header)
                            .when_some(
                                row.and_then(|r| r.jump_to()).filter(|id| {
                                    let rows = &self.sidebar.rows;
                                    rows.iter().any(|r| r.live && r.session.id == *id)
                                }),
                                |el, id| {
                                    el.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .px(px(space::XL))
                                            .gap(px(space::ICON_GAP))
                                            .child("This conversation is already open.")
                                            .child(
                                                Button::new("jump").label("Jump there").on_click(
                                                    cx.listener(move |this, _, window, cx| {
                                                        this.open(id, window, cx);
                                                    }),
                                                ),
                                            ),
                                    )
                                },
                            )
                            .when_some(self.error.clone(), |el, message| {
                                el.child(div().px(px(space::XL)).child(message))
                            })
                            .when_some(self.pane.clone(), |el, pane| {
                                el.child(div().flex_1().min_h_0().child(pane))
                            })
                            .when(row.is_none(), |el| {
                                el.child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .pb(px(space::HEADER))
                                        .gap(px(space::ACTION_GAP))
                                        .text_color(rgb(colors.muted))
                                        .child(self.ended())
                                        .child(
                                            Button::new("start-session")
                                                .label(match self.new_button() {
                                                    Kind::Agent => "New session",
                                                    Kind::Terminal => "New terminal",
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.new_session(cx)
                                                })),
                                        ),
                                )
                            })
                            .when_some(row.filter(|r| !r.live), |el, row| {
                                let id = row.session.id;
                                let label = if row.session.agent.is_some() {
                                    "Resume"
                                } else {
                                    "New shell"
                                };
                                el.child(
                                    div()
                                        .mx(px(space::LG))
                                        .mb(px(space::LG))
                                        .h(px(space::HEADER))
                                        .flex_none()
                                        .rounded(px(radius::ROW))
                                        .border_1()
                                        .border_color(rgb(colors.edge))
                                        .bg(rgb(colors.surface))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .relative()
                                        .when(
                                            f32::from(window.viewport_size().width) - self.width()
                                                > 400.,
                                            |bar| {
                                                bar.child(
                                                    div()
                                                        .absolute()
                                                        .left(px(space::LG))
                                                        .child(self.ended()),
                                                )
                                            },
                                        )
                                        .child(
                                            Button::new("resume")
                                                .primary()
                                                .label(label)
                                                .child(
                                                    div()
                                                        .text_size(px(type_size::LABEL))
                                                        .child("Enter"),
                                                )
                                                .disabled(self.pending)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.start(Command::Reopen(id, false), cx)
                                                })),
                                        ),
                                )
                            }),
                    )
                })
                .when_some(
                    self.quick.as_ref().or(self.leaving_quick.as_ref()),
                    |el, q| el.child(self.quick_layer(q, quick.progress, cx)),
                ),
        )
    }
}

use super::{Action, Command, Desktop};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    component::{
        Disableable,
        button::{Button, ButtonVariants},
    },
    prelude::FluentBuilder,
    *,
};

pub(super) trait Keyboard: StatefulInteractiveElement + Sized {
    fn keyboard(self, colors: Colors) -> Self {
        // Insets keep focus inside clipped rows without reflowing their text.
        let ring = |color| BoxShadow {
            color: rgb(color).into(),
            offset: Default::default(),
            blur_radius: px(0.),
            spread_radius: px(space::TIGHT),
            inset: true,
        };
        self.tab_index(0)
            .active(move |s| s.shadow(vec![ring(colors.muted)]))
            .focus_visible(move |s| s.shadow(vec![ring(colors.chart)]))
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

// The kit connects Tab navigation to scroll owners through ScrollBounce.
// Keep native wheel handling; only use its focus-reveal behavior.
pub(super) fn focus_scroll<H: base::ScrollbarHandle + Clone>(
    id: &'static str,
    handle: &H,
    content: impl IntoElement,
) -> base::ScrollBounce {
    base::ScrollBounce::new(id, handle, content)
        .enabled(false)
        .scroll_wheel(false)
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
        assert_ne!(colors.surface, colors.menu_highlight, "{theme:?}");
        for bg in [colors.side, colors.pane] {
            let (a, b) = (luminance(colors.ended), luminance(bg));
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5, "{theme:?}");
        }
        let [empty, activity @ ..] = colors.usage_scale();
        for fg in activity {
            for bg in [empty, colors.pane] {
                let (a, b) = (luminance(fg), luminance(bg));
                assert!(
                    (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 3.,
                    "{theme:?}: {fg:x} on {bg:x}"
                );
            }
        }
        for fg in [colors.ink, colors.secondary, colors.muted] {
            for base in [
                colors.side,
                colors.pane,
                colors.selected,
                colors.surface,
                colors.menu_highlight,
            ] {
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

pub(super) fn agent_symbol(kind: gsp_core::AgentKind) -> String {
    format!("agent-{}", kind.0)
}

pub(super) fn symbol(row: &gsp_core::SessionRow) -> String {
    row.session
        .agent
        .as_ref()
        .map_or_else(|| "terminal".into(), |agent| agent_symbol(agent.kind))
}

use gsp_core::{SessionRow, SessionState};

fn session_color(row: &SessionRow, colors: Colors) -> u32 {
    match row.state() {
        SessionState::Ended => colors.ended,
        SessionState::NeedsYou => colors.ink,
        SessionState::Working | SessionState::Idle => colors.secondary,
    }
}

pub(super) fn session_icon(row: &SessionRow, colors: Colors) -> impl IntoElement {
    icon(symbol(row), session_color(row, colors))
}

pub(super) fn session_name(row: &SessionRow, colors: Colors) -> Div {
    div()
        .truncate()
        .text_color(rgb(session_color(row, colors)))
        .when(row.state() == SessionState::NeedsYou, |el| {
            el.font_weight(FontWeight::MEDIUM)
        })
        .child(row.title().into_owned())
}

pub(super) fn marker(state: SessionState, colors: Colors) -> Option<AnyElement> {
    use component::{Icon, IconName, Sizable};
    let (label, mark) = match state {
        SessionState::Idle | SessionState::Ended => return None,
        SessionState::Working => (
            "Working",
            Icon::new(IconName::Loader)
                .with_size(px(13.))
                .text_color(rgb(colors.secondary))
                .with_animation(
                    "working",
                    Animation::new(std::time::Duration::from_millis(1200)).repeat(),
                    |icon, t| icon.transform(Transformation::rotate(percentage(t))),
                )
                .into_any_element(),
        ),
        SessionState::NeedsYou => (
            "Needs you",
            div()
                .size(px(7.))
                .rounded_full()
                .bg(rgb(colors.done))
                .into_any_element(),
        ),
    };
    Some(
        div()
            .id("status")
            .size(px(14.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(mark)
            .tooltip(move |w, cx| component::tooltip::Tooltip::new(label).build(w, cx))
            .into_any_element(),
    )
}

pub(super) fn icon(name: impl std::fmt::Display, color: u32) -> impl IntoElement {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(16.))
        .flex_none()
        .text_color(rgb(color))
}
pub(super) fn line(
    name: impl std::fmt::Display,
    label: impl Into<SharedString>,
    color: u32,
) -> Div {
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
            .keyboard(colors)
            .test_support()
            .track_focus(&self.toggle_focus)
            .on_key_down(cx.listener(Self::resize_key))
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
                "Hide sidebar. Left and right resize, Home resets width."
            })
            .child(icon("panel-left", colors.muted))
            .when(self.hidden && self.ready_version().is_some(), |el| {
                el.aria_label("Show sidebar, update ready")
                    .child(self.update_dot().absolute().right(px(1.)).top(px(1.)))
            })
            .on_click(cx.listener(|this, _, w, cx| this.toggle(w, cx)))
    }

    fn sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let colors = self.colors();
        let selected = self
            .sidebar
            .current_item()
            .filter(|_| self.sidebar.browser().is_none())
            .map(|i| base::transition("selection", i as f32, glide(), window, cx));
        let rows = uniform_list(
            "sessions",
            self.sidebar.items().len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|i| {
                        let index = i as f32;
                        let y = match &this.sidebar.items()[i] {
                            super::workspaces::Item::Session(row) => base::transition(
                                ElementId::from(("row-y", this.sidebar.rows[*row].session.id)),
                                index,
                                glide(),
                                window,
                                cx,
                            ),
                            _ => index,
                        };
                        // Clip the shared highlight into each slot so it always paints behind text.
                        div()
                            .relative()
                            .h(px(34.))
                            .w_full()
                            .pr(px(space::ICON_GAP))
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
                                    .top(px((y - index) * 34.))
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
            .w(px(self.split.width(window)))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(colors.side))
            .border_r_1()
            .border_color(rgb(colors.edge))
            .px(px(space::SM))
            .child(
                line("layout-list", "Sessions", colors.secondary)
                    .mt(px(space::TIGHT))
                    .id("browse")
                    .keyboard(colors)
                    .test_support()
                    .cursor_pointer()
                    .when(self.sidebar.browser().is_some(), |el| {
                        el.bg(rgb(colors.selected))
                    })
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .on_click(cx.listener(|this, _, w, cx| this.open_page(w, cx))),
            )
            .child(focus_scroll(
                "sidebar-scroll",
                &self.scroll,
                // Leave the outer four pixels to the resize handle.
                rows.mt(px(space::ICON_GAP)).mr(px(-4.)),
            ))
            .child(crate::scrollbar::bar(
                "sidebar-scrollbar",
                &self.scroll,
                crate::scrollbar::Style::Compact,
                cx,
            ))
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
        self.update_viewing(window);
        let mut layer = div().size_full().flex().flex_col().track_focus(&self.focus);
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
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .bg(rgb(colors.pane))
            .font_family(crate::tokens::FONT)
            .text_color(rgb(colors.ink))
            .text_size(px(type_size::BODY));
        if let Some(page) = self.sidebar.settings() {
            let width = super::settings::nav_width(window);
            return layer
                .child(self.title_bar(width, window, cx))
                .child(self.render_settings(root, page, window, cx));
        }
        let reveal = base::transition(
            "sidebar-reveal",
            if self.hidden { 0. } else { 1. },
            glide(),
            window,
            cx,
        );
        let width = self.split.width(window) * reveal;
        let fade = base::Transition::new(crate::tokens::FADE);
        let menu = base::Presence::new("menu", self.sidebar.menu().is_some())
            .transition(fade.clone())
            .sample(window, cx);
        let quick = base::Presence::new("quick", self.sidebar.quick().is_some())
            .transition(fade)
            .sample(window, cx);
        if !menu.should_render() || self.sidebar.menu().is_some() {
            self.leaving_menu = None;
        }
        if !quick.should_render() || self.sidebar.quick().is_some() {
            self.leaving_quick = None;
        }
        self.update_picker(window, cx);
        self.update_past(window, cx);
        let row = self.sidebar.current();
        let layer = layer
            .capture_key_down(cx.listener(Self::key))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape"
                    && event.keystroke.modifiers == Modifiers::default()
                    && !this.pane_focus(cx).is_focused(w)
                {
                    this.pane_focus(cx).focus(w, cx);
                    cx.stop_propagation();
                }
            }));
        layer.child(self.title_bar(width, window, cx)).child(
            root.when(width > 0. || !self.hidden, |el| {
                el.child(
                    div()
                        .w(px(width))
                        .flex_none()
                        .overflow_hidden()
                        .opacity(reveal)
                        .child(self.sidebar(window, cx)),
                )
            })
            .when_some(
                self.sidebar.menu().or(self.leaving_menu.as_ref()),
                |el, popup| el.child(popup.layer(menu.progress, self.sidebar.menu().is_some())),
            )
            .when_some(self.sidebar.browser(), |el, page| {
                el.child(self.sessions_page(page, window, cx))
            })
            .when(self.sidebar.browser().is_none(), |el| {
                el.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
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
                                        .child(Button::new("jump").label("Jump there").on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.open(id, window, cx);
                                            }),
                                        )),
                                )
                            },
                        )
                        .when(self.sidebar.updates_delayed, |el| {
                            el.child(
                                div().px(px(space::XL)).child(
                                    "Session updates are delayed. Graspace will keep trying.",
                                ),
                            )
                        })
                        .when_some(self.error(), |el, message| {
                            el.child(div().px(px(space::XL)).child(message))
                        })
                        .when_some(self.pane.clone(), |el, pane| {
                            el.child(div().flex_1().min_h_0().child(pane))
                        })
                        .when_some(self.first_open.as_ref(), |el, picker| {
                            el.child(self.render_picker(picker, window, cx))
                        })
                        .when(row.is_none() && self.first_open.is_none(), |el| {
                            if let super::Page::Overview(id) = self.sidebar.visible_page() {
                                return el.child(self.overview(id, cx));
                            }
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
                                            .label("Start in Playground")
                                            .on_click(cx.listener(|this, _, w, cx| {
                                                this.new_session(w, cx)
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
                                        f32::from(window.viewport_size().width) - width > 400.,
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
                                            .disabled(self.pending())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.send(
                                                    Command::Manage(Action::Resume(id), false),
                                                    cx,
                                                )
                                            })),
                                    ),
                            )
                        }),
                )
            })
            .when(!self.hidden, |root| self.resizable(root, width, cx))
            .when_some(self.sidebar.undo_remove, |root, id| {
                root.child(
                    div()
                        .absolute()
                        .bottom(px(space::XL))
                        .right(px(space::XL))
                        .occlude()
                        .flex()
                        .items_center()
                        .gap(px(space::LG))
                        .pl(px(space::LG))
                        .pr(px(space::SM))
                        .py(px(space::SM))
                        .bg(rgb(colors.surface))
                        .border_1()
                        .border_color(rgb(colors.edge))
                        .rounded(px(radius::ROW))
                        .shadow_md()
                        .child("Session removed")
                        .child(
                            Button::new("undo-remove")
                                .label("Undo")
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.pane_focus(cx).focus(w, cx);
                                    this.send(Command::Undo(id), cx);
                                })),
                        ),
                )
            })
            .when_some(
                self.sidebar.quick().or(self.leaving_quick.as_ref()),
                |el, q| {
                    el.child(self.quick_layer(
                        q,
                        f32::from(window.viewport_size().height),
                        quick.progress,
                        cx,
                    ))
                },
            ),
        )
    }
}

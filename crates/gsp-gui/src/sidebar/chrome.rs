use super::{
    Desktop,
    view::{Keyboard, icon},
};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{component::TitleBar, prelude::FluentBuilder, *};

// Occlusion keeps Windows' caption hit test out of interactive regions.
// Also consume presses and double clicks for app-driven dragging on macOS/Linux.
fn client_area(el: Div) -> Div {
    el.occlude()
        .on_mouse_down(MouseButton::Left, |_, w, cx| {
            w.prevent_default();
            cx.stop_propagation();
        })
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

impl Desktop {
    pub(super) fn title_bar(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = self.colors();
        let settings = self.sidebar.settings_page.is_some();
        let collapsed = self.hidden && !settings;
        let system =
            cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Server);
        let inset = if cfg!(target_os = "macos") && !window.is_fullscreen() {
            80.
        } else {
            space::ACTION_GAP
        };
        let brand = client_area(div())
            .id("brand")
            .test_support()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(space::SM))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(type_size::BRAND))
            .child(img("icons/graspace.png").size(px(space::COMPACT_PAGE)))
            .child("Graspace");
        let nav = div()
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .pl(px(inset))
            .pr(px(space::ICON_GAP))
            .when(!collapsed, |el| {
                el.w(px(width))
                    .overflow_hidden()
                    .bg(rgb(colors.side))
                    .border_r_1()
                    .border_color(rgb(colors.edge))
            })
            .when(!system, |el| el.child(brand))
            .child(div().flex_1().min_w(px(space::SM)))
            .when(!settings, |el| {
                el.child(
                    client_area(div())
                        .flex()
                        .flex_none()
                        .gap(px(space::TIGHT))
                        .when(!collapsed, |el| {
                            el.child(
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
                        })
                        .child(self.toggle_button(colors, cx)),
                )
            });
        let row = self
            .sidebar
            .current()
            .filter(|_| self.sidebar.visible_page() == super::Page::Session);
        let caption = div()
            .id("caption")
            .test_support()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(px(space::ICON_GAP))
            .px(px(space::XL))
            .overflow_hidden()
            .when(settings, |header| {
                header.child(div().font_weight(FontWeight::MEDIUM).child("Settings"))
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
        div()
            .flex_none()
            .font_family(crate::tokens::FONT)
            .text_size(px(type_size::BODY))
            .child(
                TitleBar::new()
                    .h(px(space::HEADER))
                    .pl_0()
                    .border_b_0()
                    .bg(rgb(colors.pane))
                    .text_color(rgb(colors.muted))
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .min_w_0()
                            .h_full()
                            .text_color(rgb(colors.ink))
                            .child(nav)
                            .child(caption),
                    ),
            )
    }
}

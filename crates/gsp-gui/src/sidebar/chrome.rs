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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = self.colors();
        let settings = self.sidebar.settings().is_some();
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
                                    .rounded(px(radius::CONTROL))
                                    .hover(move |el| el.bg(rgba(colors.hover)))
                                    .on_click(cx.listener(|this, _, w, cx| this.open_quick(w, cx)))
                                    .child(icon("search", colors.muted)),
                            )
                        })
                        .child(self.toggle_button(colors, cx)),
                )
            });
        let file = self.editor.caption().filter(|_| !settings);
        let row = self
            .sidebar
            .current()
            .filter(|_| file.is_none() && self.sidebar.visible_page() == super::Page::Session);
        let caption = div()
            .id("caption")
            .test_support()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(px(space::SM))
            .px(px(space::XL))
            .overflow_hidden()
            .when(settings, |header| {
                header.child(div().font_weight(FontWeight::MEDIUM).child("Settings"))
            })
            .when_some(file, |header, file| {
                header.child(div().truncate().text_color(rgb(colors.ink)).child(file))
            })
            .when_some(row, |header, row| {
                let id = row.session.workspace_id;
                let workspace = self.sidebar.workspace(id);
                let path = super::workspace_label(&row.session.workspace);
                let symbol = super::view::workspace_icon(id);
                let focus = window.use_keyed_state("title-focus", cx, |_, cx| {
                    cx.focus_handle().tab_index(0).tab_stop(true)
                });
                let crumb = div()
                    .id("title-workspace")
                    .keyboard(colors)
                    .test_support()
                    .track_focus(focus.read(cx))
                    .role(Role::Button)
                    .aria_label(format!("Open Overview for {}", workspace.name))
                    .flex()
                    .min_w_0()
                    .h(px(28.))
                    .items_center()
                    .px(px(space::SM))
                    .gap(px(space::COMPACT))
                    .rounded(px(radius::CONTROL))
                    .text_color(rgb(colors.secondary))
                    .hover(move |el| el.bg(rgba(colors.hover)).text_color(rgb(colors.ink)))
                    .child(icon(symbol, colors.muted))
                    .child(div().min_w_0().truncate().child(workspace.name.clone()))
                    .tooltip(move |w, cx| {
                        component::tooltip::Tooltip::new(path.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.organize(gsp_core::Organize::SelectWorkspace(id), cx)
                    }));
                header
                    .pl(px(space::LG))
                    .child(
                        client_area(div())
                            .flex()
                            .flex_none()
                            .max_w(relative(0.45))
                            .child(crumb),
                    )
                    .child(div().flex_none().text_color(rgb(colors.muted)).child("/"))
                    .child(
                        div()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(row.title().into_owned()),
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

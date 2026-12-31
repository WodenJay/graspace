use crate::tokens::{Colors, radius, space, type_size};
use gpui_kit::{
    component::{
        Icon,
        button::{Button, ButtonVariants},
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};
use gsp_core::Theme;

pub(super) fn toggle(colors: Colors, id: &'static str, label: &'static str) -> Switch {
    Switch::new(id)
        .accessibility_label(label)
        .color(rgb(colors.done))
}

pub(super) fn action(id: &'static str, label: &'static str) -> Button {
    Button::new(id).label(label).rounded(px(radius::PILL))
}

pub(super) fn picker(
    colors: Colors,
    id: &'static str,
    label: String,
    sample: Option<Theme>,
) -> Button {
    Button::new(id)
        .ghost()
        .accessibility_label(label.clone())
        .rounded(px(radius::PILL))
        .border_1()
        .border_color(rgb(colors.edge))
        .max_w(px(290.))
        .when_some(sample, |button, theme| {
            let palette = theme.palette();
            button.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(space::XL))
                    .rounded_full()
                    .bg(rgb(palette.pane))
                    .text_color(rgb(palette.ink))
                    .text_size(px(type_size::LABEL))
                    .child("Aa"),
            )
        })
        .child(div().min_w_0().truncate().child(label))
        .child(
            Icon::default()
                .path("icons/chevron-down.svg")
                .size(px(space::MD)),
        )
}

pub(super) fn heading(colors: Colors, title: &'static str) -> Div {
    div()
        .mt(px(space::SECTION))
        .pb(px(space::MD))
        .border_b_1()
        .border_color(rgb(colors.edge))
        .text_size(px(type_size::BRAND))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

pub(super) fn row(
    colors: Colors,
    title: impl IntoElement,
    description: impl IntoElement,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(space::SM))
        .py(px(space::SM))
        .min_h(px(70.))
        .border_b_1()
        .border_color(rgb(colors.edge))
        .child(
            div()
                .flex_1()
                .min_w(px(210.))
                .flex()
                .flex_col()
                .gap(px(space::TIGHT))
                .child(title)
                .child(
                    div()
                        .text_size(px(type_size::DETAIL))
                        .text_color(rgb(colors.secondary))
                        .child(description),
                ),
        )
        .child(control)
}

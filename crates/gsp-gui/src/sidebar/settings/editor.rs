use super::{Desktop, group, heading};
use crate::tokens::{space, type_size};
use gpui_kit::{
    component::button::{Button, ButtonVariants},
    prelude::FluentBuilder,
    *,
};
use gsp_core::{AutoSave, Settings};

impl Desktop {
    pub(super) fn editor_settings(&self, cx: &Context<Self>) -> Div {
        let colors = self.colors();
        let line = |title: &'static str, last| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(space::SM))
                .min_h(px(64.))
                .py(px(space::SM))
                .when(!last, |el| el.border_b_1().border_color(rgb(colors.edge)))
                .child(div().font_weight(FontWeight::MEDIUM).child(title))
        };
        let option = |id: &'static str, label: &'static str, selected, edit: fn(&mut Settings)| {
            Button::new(id)
                .ghost()
                .rounded_full()
                .h(px(28.))
                .px(px(space::MD))
                .accessibility_label(label)
                .child(div().text_size(px(type_size::CONTROL)).child(label))
                .text_color(rgb(if selected {
                    colors.ink
                } else {
                    colors.secondary
                }))
                .when(selected, |el| el.bg(rgb(colors.selected)))
                .on_click(cx.listener(move |this, _, _, cx| this.change(edit, cx)))
        };
        let wrap = self.settings.word_wrap;
        let save = self.settings.auto_save;
        div()
            .child(heading(colors, "Text").mt(px(space::XL + space::XS)))
            .child(line("Font", false).child(self.font_picker(true, cx)))
            .child(line("Font size", false).child(self.font_size(true, cx)))
            .child(
                line("Word wrap", true).child(
                    group(colors)
                        .child(option("wrap-off", "Off", !wrap, |s| s.word_wrap = false))
                        .child(option("wrap-on", "On", wrap, |s| s.word_wrap = true)),
                ),
            )
            .child(heading(colors, "Files"))
            .child(
                line("Auto save", true).child(
                    group(colors)
                        .child(option("save-off", "Off", save == AutoSave::Off, |s| {
                            s.auto_save = AutoSave::Off
                        }))
                        .child(option(
                            "save-focus",
                            "On focus change",
                            save == AutoSave::OnFocusChange,
                            |s| s.auto_save = AutoSave::OnFocusChange,
                        ))
                        .child(option(
                            "save-delay",
                            "After delay",
                            save == AutoSave::AfterDelay,
                            |s| s.auto_save = AutoSave::AfterDelay,
                        )),
                ),
            )
    }
}

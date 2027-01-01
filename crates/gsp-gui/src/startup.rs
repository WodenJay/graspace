use crate::tokens::{Colors, FONT, space, type_size};
use gpui_kit::{
    component::button::{Button, ButtonVariants},
    *,
};

pub struct StartupError {
    pub message: String,
}

impl Render for StartupError {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = Colors::for_theme(gsp_core::Theme::Light);
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(space::LG))
            .p(px(space::SECTION))
            .bg(rgb(colors.surface))
            .font_family(FONT)
            .text_color(rgb(colors.ink))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(type_size::TITLE))
                    .child("Graspace couldn’t start"),
            )
            .child(
                div()
                    .text_size(px(type_size::BODY))
                    .child(self.message.clone()),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new("close")
                        .primary()
                        .label("Close")
                        .on_click(|_, window, _| window.remove_window()),
                ),
            )
    }
}

pub fn show(
    error: anyhow::Error,
    hidden: bool,
    cx: &mut App,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<StartupError>)>> {
    let options = WindowOptions {
        show: !hidden,
        focus: !hidden,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(600.), px(320.)),
            cx,
        ))),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        #[cfg(all(windows, debug_assertions, feature = "ui-smoke"))]
        if hidden {
            crate::smoke::initialize_size(window, cx);
        }
        window.set_window_title("Graspace");
        let message = error.to_string();
        let message = if message.starts_with("Could not read ")
            && message.ends_with("The file was not changed.")
        {
            message
        } else {
            eprintln!("{error:#}");
            "Could not start the background service. Try opening Graspace again. If the problem continues, reinstall Graspace.".to_owned()
        };
        cx.new(|_| StartupError { message })
    })
}

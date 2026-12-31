use super::{Command, Desktop, Kind, WIDTH};
use gpui_kit::{
    component::{
        Icon,
        button::{Button, ButtonVariants},
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
    *,
};
use std::collections::HashSet;

const INK: u32 = 0xededef;
const SECONDARY: u32 = 0xb3b5bb;
const MUTED: u32 = 0x8a8d95;

fn icon(name: &'static str, color: u32) -> impl IntoElement {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(16.))
        .flex_none()
        .text_color(rgb(color))
}
fn line(name: &'static str, label: impl Into<SharedString>, color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(34.))
        .flex_none()
        .px(px(12.))
        .gap(px(10.))
        .rounded(px(9.))
        .child(icon(name, color))
        .child(div().min_w_0().truncate().child(label.into()))
}
fn section(label: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(28.))
        .flex_none()
        .pl(px(12.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(MUTED))
        .child(label)
}

impl Desktop {
    fn toggle_button(cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("toggle-sidebar")
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .cursor_pointer()
            .hover(|el| el.bg(rgba(0xffffff0a)))
            .child(icon("panel-left", MUTED))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)))
    }

    fn workspace_menu(cx: &Context<Self>) -> impl IntoElement + use<> {
        let desktop = cx.weak_entity();
        let restore = desktop.clone();
        Button::new("choose-workspace")
            .ghost()
            .size(px(28.))
            .icon(Icon::default().path("icons/chevron-down.svg"))
            .dropdown_menu(move |menu, window, cx| {
                let mut menu = menu.label("Start in a workspace");
                for (kind, label, icon) in [
                    (
                        Kind::Agent,
                        gsp_agents::DEFAULT.name(),
                        "icons/square-pen.svg",
                    ),
                    (Kind::Terminal, "Terminal", "icons/terminal.svg"),
                ] {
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
                            for row in &view.read(cx).rows {
                                let path = &row.session.workspace;
                                if !seen.insert(path) {
                                    continue;
                                }
                                let path = path.clone();
                                let desktop = desktop.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(path.display().to_string())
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
            })
            .on_open_change(move |open, window, cx| {
                if !open && let Some(view) = restore.upgrade() {
                    let desktop = view.read(cx);
                    let focus = desktop
                        .pane
                        .as_ref()
                        .map_or(&desktop.focus, |pane| &pane.read(cx).focus)
                        .clone();
                    focus.focus(window, cx);
                }
            })
    }

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let rows = uniform_list(
            "sessions",
            self.rows.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let row = &this.rows[i];
                        let selected = i == this.selected;
                        line(
                            if row.session.agent.is_some() {
                                "agent"
                            } else {
                                "terminal"
                            },
                            row.title().into_owned(),
                            if selected { SECONDARY } else { MUTED },
                        )
                        .w_full()
                        .id(("session", row.session.id))
                        .cursor_pointer()
                        .text_color(rgb(SECONDARY))
                        .when(selected, |el| el.bg(rgb(0x2b2c2e)).text_color(rgb(INK)))
                        .when(!selected, |el| {
                            el.hover(|el| el.bg(rgba(0xffffff0a)).text_color(rgb(INK)))
                        })
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.select(i, window, cx)),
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
            .bg(rgb(0x1a1b1e))
            .border_r_1()
            .border_color(rgb(0x202123))
            .px(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .h(px(52.))
                    .pl(px(12.))
                    .pr(px(2.))
                    .gap(px(2.))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .child("Graspace"),
                    )
                    .child(
                        div()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("search", MUTED)),
                    )
                    .child(Self::toggle_button(cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .rounded(px(9.))
                    .group("new")
                    .pr(px(3.))
                    .hover(|el| el.bg(rgba(0xffffff0a)))
                    .child(
                        line("square-pen", "New session", SECONDARY)
                            .id("new-session")
                            .cursor_pointer()
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| this.new_session(cx))),
                    )
                    .child(
                        div()
                            .id("workspace-arrow")
                            .group_hover("new", |el| el.opacity(1.))
                            .opacity(0.)
                            .child(Self::workspace_menu(cx)),
                    ),
            )
            .child(line("layout-list", "Sessions", SECONDARY).mt(px(2.)))
            .child(section("Projects").mt(px(16.)))
            .child(section("Unsorted").mt(px(18.)))
            .child(rows)
            .child(
                line("settings", "Settings", MUTED)
                    .text_color(rgb(SECONDARY))
                    .h(px(38.))
                    .mb(px(8.)),
            )
    }
}

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = &self.rows[self.selected];
        let header = div()
            .flex()
            .items_center()
            .h(px(52.))
            .flex_none()
            .gap(px(10.))
            .px(px(24.))
            .overflow_hidden()
            .when(self.hidden, |el| {
                el.pl(px(14.)).child(Self::toggle_button(cx))
            })
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(row.title().into_owned()),
            )
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .text_size(px(12.5))
                    .truncate()
                    .child(row.session.workspace.display().to_string()),
            );
        div()
            .size_full()
            .flex()
            .bg(rgb(0x111214))
            .font_family("Geist")
            .text_color(rgb(INK))
            .text_size(px(13.5))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key))
            .when(!self.hidden, |el| el.child(self.sidebar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(header)
                    .when_some(
                        row.jump_to().and_then(|id| {
                            self.rows.iter().position(|r| r.live && r.session.id == id)
                        }),
                        |el, index| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .px(px(24.))
                                    .gap(px(10.))
                                    .child("This conversation is already open.")
                                    .child(Button::new("jump").label("Jump there").on_click(
                                        cx.listener(move |this, _, window, cx| {
                                            this.select(index, window, cx)
                                        }),
                                    )),
                            )
                        },
                    )
                    .when(self.error.is_some(), |el| {
                        el.child("Could not update sessions. Try again.")
                    })
                    .when_some(self.pane.clone(), |el, pane| {
                        el.child(div().flex_1().min_h_0().child(pane))
                    })
                    .when(self.pane.is_none(), |el| {
                        el.child(
                            div()
                                .px(px(24.))
                                .pt(px(8.))
                                .text_color(rgb(MUTED))
                                .child(self.ended()),
                        )
                    }),
            )
    }
}

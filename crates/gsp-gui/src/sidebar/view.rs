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

#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub(super) ink: u32,
    pub(super) secondary: u32,
    pub(super) muted: u32,
    pub(super) side: u32,
    pane: u32,
    pub(super) hover: u32,
    pub(super) selected: u32,
    edge: u32,
    pub(super) blocked: u32,
    pub(super) done: u32,
}
impl Desktop {
    pub(super) fn colors(&self) -> Colors {
        match self.settings.theme {
            gsp_core::Theme::Dark => Colors {
                ink: 0xededef,
                secondary: 0xb3b5bb,
                muted: 0x8a8d95,
                side: 0x1a1b1e,
                pane: 0x111214,
                hover: 0xffffff0a,
                selected: 0x2b2c2e,
                edge: 0x202123,
                blocked: 0xf2b155,
                done: 0x74a8ff,
            },
            gsp_core::Theme::Light => Colors {
                ink: 0x1b1c1f,
                secondary: 0x50535b,
                muted: 0x6b6e77,
                side: 0xf5f5f7,
                pane: 0xffffff,
                hover: 0x1018280a,
                selected: 0xe5e5e8,
                edge: 0xececef,
                blocked: 0xb26a00,
                done: 0x1f66d6,
            },
        }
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
        .px(px(12.))
        .gap(px(10.))
        .rounded(px(9.))
        .child(icon(name, color))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
}
pub(super) fn section(label: &'static str, colors: Colors) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(28.))
        .flex_none()
        .pl(px(12.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(colors.muted))
        .child(label)
}

impl Desktop {
    pub(super) fn toggle_button(colors: Colors, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("toggle-sidebar")
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .cursor_pointer()
            .hover(move |el| el.bg(rgba(colors.hover)))
            .child(icon("panel-left", colors.muted))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)))
    }

    fn workspace_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let desktop = cx.weak_entity();
        let restore = desktop.clone();
        let has_agent = self.has_agent;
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
        let colors = self.colors();
        let (symbol, label, id) = match self.new_button() {
            Kind::Agent => ("square-pen", "New session", "new-session"),
            Kind::Terminal => ("terminal", "New terminal", "new-terminal"),
        };
        let rows = uniform_list(
            "sessions",
            self.items.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|i| this.item(i, cx)).collect()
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
                            .id("quick-search")
                            .test_support()
                            .cursor_pointer()
                            .rounded(px(7.))
                            .hover(move |el| el.bg(rgba(colors.hover)))
                            .on_click(cx.listener(|this, _, w, cx| this.open_quick(w, cx)))
                            .child(icon("search", colors.muted)),
                    )
                    .child(Self::toggle_button(colors, cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_none()
                    .rounded(px(9.))
                    .group("new")
                    .pr(px(3.))
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .child(
                        line(symbol, label, colors.secondary)
                            .id(id)
                            .test_support()
                            .cursor_pointer()
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| this.new_session(cx))),
                    )
                    .child(
                        div()
                            .id("workspace-arrow")
                            .group_hover("new", |el| el.opacity(1.))
                            .opacity(0.)
                            .child(self.workspace_menu(cx)),
                    ),
            )
            .child(
                line("layout-list", "Sessions", colors.secondary)
                    .mt(px(2.))
                    .id("browse")
                    .test_support()
                    .cursor_pointer()
                    .when(self.page.is_some(), |el| el.bg(rgb(colors.selected)))
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .on_click(cx.listener(|this, _, w, cx| this.open_page(w, cx))),
            )
            .child(rows.mt(px(10.)))
            .child(
                line("settings", "Settings", colors.muted)
                    .id("settings")
                    .test_support()
                    .cursor_pointer()
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))
                    .text_color(rgb(colors.secondary))
                    .h(px(38.))
                    .mb(px(8.)),
            )
    }
}

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors();
        let row = self.selected.map(|index| &self.sidebar.rows[index]);
        let header = div()
            .flex()
            .items_center()
            .h(px(52.))
            .flex_none()
            .gap(px(10.))
            .px(px(24.))
            .overflow_hidden()
            .when(self.hidden, |el| {
                el.pl(px(14.)).child(Self::toggle_button(colors, cx))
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
                            .text_size(px(12.5))
                            .truncate()
                            .child(row.session.workspace.display().to_string()),
                    )
            });
        div()
            .size_full()
            .flex()
            .bg(rgb(colors.pane))
            .font_family("Geist")
            .text_color(rgb(colors.ink))
            .text_size(px(13.5))
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::key))
            .when(!self.hidden, |el| el.child(self.sidebar(cx)))
            .when_some(self.menu.as_ref(), |el, menu| el.child(menu.layer()))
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
                            row.and_then(|r| r.jump_to()).and_then(|id| {
                                self.sidebar
                                    .rows
                                    .iter()
                                    .position(|r| r.live && r.session.id == id)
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
                        .when_some(self.error.clone(), |el, message| {
                            el.child(div().px(px(24.)).child(message))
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
                                    .pb(px(52.))
                                    .gap(px(14.))
                                    .text_color(rgb(colors.muted))
                                    .child(self.ended())
                                    .child(
                                        Button::new("start-session")
                                            .label(match self.new_button() {
                                                Kind::Agent => "New session",
                                                Kind::Terminal => "New terminal",
                                            })
                                            .on_click(
                                                cx.listener(|this, _, _, cx| this.new_session(cx)),
                                            ),
                                    ),
                            )
                        })
                        .when(
                            row.is_some()
                                && self.pane.is_none()
                                && !self.pending
                                && self.error.is_none(),
                            |el| {
                                el.child(
                                    div()
                                        .px(px(24.))
                                        .pt(px(8.))
                                        .text_color(rgb(colors.muted))
                                        .child(self.ended()),
                                )
                            },
                        ),
                )
            })
            .when_some(self.quick.as_ref(), |el, quick| {
                el.child(self.quick_layer(quick, cx))
            })
    }
}

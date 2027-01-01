use super::{Command, Desktop, menus::Target, view::*};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{prelude::FluentBuilder, *};
use gsp_core::{Group, Organize, SessionState, Sidebar};

pub(super) enum Item {
    Workspaces,
    Heading(Group),
    Session(usize),
    Empty(&'static str),
}

pub(super) fn visible(sidebar: &Sidebar, row: &gsp_core::SessionRow) -> bool {
    !sidebar.playground_folded || row.group() != Group::Workspace(gsp_core::PLAYGROUND)
}

pub(super) fn items(sidebar: &Sidebar) -> Vec<Item> {
    let mut items = vec![];
    let mut rows = sidebar
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| visible(sidebar, row))
        .peekable();
    if rows.peek().is_some_and(|(_, r)| r.label.pinned) {
        items.push(Item::Heading(Group::Pinned));
        while let Some((i, _)) = rows.next_if(|(_, row)| row.label.pinned) {
            items.push(Item::Session(i));
        }
    }
    items.push(Item::Workspaces);
    for workspace in &sidebar.workspaces {
        let group = Group::Workspace(workspace.id);
        items.push(Item::Heading(group.clone()));
        if workspace.id == gsp_core::PLAYGROUND && sidebar.playground_folded {
            continue;
        }
        let start = items.len();
        while let Some((i, _)) = rows.next_if(|(_, row)| row.group() == group) {
            items.push(Item::Session(i));
        }
        if items.len() == start {
            items.push(Item::Empty("No sessions"));
        }
    }
    if sidebar.workspaces.len() == 1 {
        items.push(Item::Empty("No other workspaces"));
    }
    items
}

fn button(id: String, name: &str) -> component::button::Button {
    use component::button::{Button, ButtonVariants};
    Button::new(SharedString::from(id))
        .ghost()
        .size(px(26.))
        .icon(component::Icon::default().path(format!("icons/{name}.svg")))
}

impl Desktop {
    pub(super) fn organize(&mut self, change: Organize, cx: &mut Context<Self>) {
        self.send(Command::Organize(change), cx);
    }

    pub(super) fn reveal_current(&self) {
        if let Some(i) = self.sidebar.current_item() {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    // Rows move when pinned; headings stay in place when renamed.
    fn focus_key(&self, i: usize) -> ElementId {
        match self.sidebar.items()[i] {
            Item::Session(row) => ("session", self.sidebar.rows[row].session.id).into(),
            _ => ("group", i).into(),
        }
    }

    fn focus_item(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        // The target can be outside the virtual list's mounted range.
        self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        focus.focus(w, cx);
        self.row_focus = Some((self.focus_key(i), focus));
        cx.notify();
    }

    pub(super) fn focus_session(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.sidebar.items().iter().position(
            |item| matches!(item, Item::Session(row) if self.sidebar.rows[*row].session.id == id),
        ) {
            self.focus_item(i, w, cx);
        } else {
            self.pane_focus(cx).focus(w, cx);
        }
    }

    pub(super) fn row_key(
        &mut self,
        i: usize,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if self.sidebar.rename().is_some() {
            return;
        }
        if key.key == "f10" && key.modifiers.shift {
            let target = match &self.sidebar.items()[i] {
                Item::Heading(Group::Workspace(id)) if *id != gsp_core::PLAYGROUND => {
                    Target::Workspace(*id)
                }
                Item::Session(row) => Target::Session(self.sidebar.rows[*row].session.id),
                _ => return,
            };
            let list = self.scroll.0.borrow().base_handle.clone();
            let position = list.bounds().top_right()
                + point(px(-20.), list.offset().y + px((i + 1) as f32 * 34.));
            self.open_menu(target, position, w, cx);
        } else if key.modifiers == Modifiers::default() {
            let selectable = |n: &usize| {
                matches!(
                    self.sidebar.items()[*n],
                    Item::Session(_) | Item::Heading(Group::Workspace(_))
                )
            };
            let end = self.sidebar.items().len();
            let Some(next) = (match key.key.as_str() {
                "home" => (0..end).find(selectable),
                "end" => (0..end).rfind(selectable),
                "up" => (0..i).rfind(selectable),
                "down" => (i + 1..end).find(selectable),
                _ => None,
            }) else {
                return;
            };
            self.focus_item(next, w, cx);
        } else {
            return;
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn item(&self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let focus = self
            .row_focus
            .as_ref()
            .filter(|(target, _)| *target == self.focus_key(i))
            .map(|(_, handle)| handle);
        let colors = self.colors();
        match &self.sidebar.items()[i] {
            Item::Session(index) => self.session_row(*index, focus, window, cx),
            Item::Empty(text) => div()
                .h(px(34.))
                .pl(px(space::INDENT))
                .flex()
                .items_center()
                .text_size(px(type_size::DETAIL))
                .text_color(rgb(colors.muted))
                .child(*text)
                .into_any_element(),
            Item::Heading(Group::Pinned) => section("Pinned", colors).h(px(34.)).into_any_element(),
            Item::Workspaces => section("Workspaces", colors)
                .h(px(34.))
                .justify_between()
                .pr(px(space::CONTROL_Y))
                .child(
                    button("add-workspace".into(), "folder-plus")
                        .tooltip("Add workspace")
                        .on_click(cx.listener(|this, _, _, cx| this.add_workspace(cx))),
                )
                .into_any_element(),
            Item::Heading(Group::Workspace(id)) => {
                let id = *id;
                let workspace = self.sidebar.workspace(id);
                let path = super::workspace_label(&workspace.directory);
                div()
                    .id(SharedString::from(format!("workspace-{id}")))
                    .flex()
                    .items_center()
                    .h(px(34.))
                    .pr(px(space::CONTROL_Y))
                    .rounded(px(radius::ROW))
                    .test_support()
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .child(
                        if id == gsp_core::PLAYGROUND {
                            let arrow = if self.sidebar.playground_folded {
                                "chevron-right"
                            } else {
                                "chevron-down"
                            };
                            div()
                                .flex()
                                .items_center()
                                .h_full()
                                .pl(px(space::MD))
                                .gap(px(space::ICON_GAP))
                                .child(icon("flask-conical", colors.secondary))
                                .child(
                                    div()
                                        .id("playground-name")
                                        .test_support()
                                        .truncate()
                                        .child(workspace.name.clone()),
                                )
                                .child(
                                    div()
                                        .id("playground-arrow")
                                        .test_support()
                                        .flex()
                                        .child(icon(arrow, colors.muted)),
                                )
                                .when(
                                    self.sidebar.playground_folded
                                        && self.sidebar.rows.iter().any(|row| {
                                            row.session.workspace_id == id
                                                && row.state() == SessionState::NeedsYou
                                        }),
                                    |el| el.children(marker(SessionState::NeedsYou, colors)),
                                )
                        } else {
                            line("folder", workspace.name.clone(), colors.secondary)
                        }
                        .id(("select-workspace", id))
                        .flex_1()
                        .min_w_0()
                        .pr_0()
                        .keyboard(colors)
                        .when_some(focus, |el, handle| el.track_focus(handle))
                        .font_weight(FontWeight::MEDIUM)
                        .tooltip(move |w, cx| {
                            component::tooltip::Tooltip::new(path.clone()).build(w, cx)
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let change = if id == gsp_core::PLAYGROUND {
                                Organize::TogglePlayground
                            } else {
                                Organize::SelectWorkspace(id)
                            };
                            this.organize(change, cx)
                        })),
                    )
                    .child(self.workspace_buttons(id, window, cx))
                    .when(id != gsp_core::PLAYGROUND, |el| {
                        el.on_mouse_up(
                            MouseButton::Right,
                            cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                                this.open_menu(Target::Workspace(id), e.position, w, cx)
                            }),
                        )
                    })
                    .into_any_element()
            }
        }
    }

    fn workspace_buttons(
        &self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let site = super::launch::Site::Sidebar(id);
        let buttons = self.launch_buttons();
        let more = self.has_more_types();
        let key = ("workspace-actions", id);
        let state = w.use_keyed_state(key, cx, |_, cx| cx.focus_handle());
        let focus = state.read(cx).clone();
        let focused = focus.contains_focused(w, cx) && w.last_input_was_keyboard();
        let expanded = focused
            || self.launch.expanded == Some(id)
            || self.sidebar.menu().and_then(|m| m.launch_site()) == Some(site);
        let reveal = base::transition(
            (ElementId::from(key), "reveal"),
            if expanded { 1. } else { 0. },
            base::Transition::new(std::time::Duration::from_millis(200))
                .ease(|t| 1. - (1. - t).powi(3)),
            w,
            cx,
        );
        let launch = |slot: usize, name: &str| {
            let choice = buttons[slot];
            button(format!("{name}-{id}"), &choice.icon())
                .tooltip(choice.label)
                .accessibility_label(choice.label)
                .on_click(cx.listener(move |this, _, _, cx| this.start_in(id, slot, choice, cx)))
        };
        div()
            .id(key)
            .track_focus(&focus)
            .flex()
            .flex_none()
            .items_center()
            .on_hover(cx.listener(move |this, inside: &bool, _, cx| {
                if *inside {
                    this.launch.expanded = Some(id);
                } else if this.launch.expanded == Some(id) {
                    this.launch.expanded = None;
                }
                cx.notify();
            }))
            .when(buttons.len() > 1, |group| {
                let width = if more { 52. } else { 26. };
                group.child(
                    div()
                        .flex()
                        .flex_none()
                        .overflow_hidden()
                        .w(px(width * reveal))
                        .when(more, |el| {
                            el.child(self.more_types(
                                button(format!("kinds-{id}"), "ellipsis"),
                                site,
                                cx,
                            ))
                        })
                        .child(launch(1, "second")),
                )
            })
            .child(launch(0, "start"))
    }

    pub(super) fn add_workspace(&mut self, cx: &mut Context<Self>) {
        self.choose_folder(Command::AddWorkspace, cx);
    }

    pub(super) fn choose_folder(
        &mut self,
        command: fn(std::path::PathBuf) -> Command,
        cx: &mut Context<Self>,
    ) {
        self.commands.dismiss_error();
        let path = crate::effects::pick_folder(cx);
        cx.spawn(async move |this, cx| {
            if let Some(path) = path.await {
                let _ = this.update(cx, |this, cx| this.send(command(path), cx));
            }
        })
        .detach();
    }

    fn session_row(
        &self,
        index: usize,
        focus: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = self.colors();
        let row = &self.sidebar.rows[index];
        let id = row.session.id;
        let pinned = row.label.pinned;
        let selected = self.sidebar.visible_page() == super::Page::Session
            && Some(index) == self.sidebar.index();
        let base = div()
            .w_full()
            .flex()
            .items_center()
            .relative()
            .h(px(34.))
            .pl(px(if pinned { space::MD } else { space::INDENT }))
            .pr(px(space::MD))
            .gap(px(space::ICON_GAP))
            .rounded(px(radius::ROW))
            .child(session_icon(row, colors));
        if let Some((editing, input)) = self.sidebar.rename()
            && *editing == id
        {
            return base
                .child(div().flex_1().min_w_0().child(text_field(input)))
                .into_any_element();
        }
        let bg = if selected {
            colors.selected
        } else {
            u32::from(rgb(colors.side).blend(rgba(colors.hover))) >> 8
        };
        base.id(("session", id))
            .keyboard(colors)
            .when_some(focus, |el, handle| el.track_focus(handle))
            .group("session")
            .hover(move |el| el.bg(rgb(bg)))
            .child(session_name(row, colors).flex_1().min_w_0())
            .when(pinned, |el| {
                el.child(
                    div()
                        .max_w(px(90.))
                        .truncate()
                        .text_size(px(type_size::LABEL))
                        .text_color(rgb(colors.muted))
                        .child(
                            self.sidebar
                                .workspace(row.session.workspace_id)
                                .name
                                .clone(),
                        ),
                )
            })
            .children(marker(row.state(), colors))
            .child(
                actions(("row-actions", id), "session", window, cx)
                    .absolute()
                    .right(px(4.))
                    .flex()
                    .bg(rgb(bg))
                    .child(
                        button(format!("pin-{id}"), if pinned { "pin-off" } else { "pin" })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                if !w.last_input_was_keyboard() {
                                    this.pane_focus(cx).focus(w, cx);
                                }
                                this.organize(Organize::Pin(id, !pinned), cx);
                            })),
                    )
                    .child(
                        button(format!("more-{id}"), "ellipsis").on_click(cx.listener(
                            move |this, e: &ClickEvent, w, cx| {
                                cx.stop_propagation();
                                this.open_menu(Target::Session(id), e.position(), w, cx)
                            },
                        )),
                    ),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                    this.open_menu(Target::Session(id), e.position, w, cx)
                }),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                if e.click_count() == 2 {
                    this.rename(id, w, cx)
                } else {
                    this.open(id, w, cx);
                }
            }))
            .into_any_element()
    }
}

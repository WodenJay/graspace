use super::{Command, Desktop, menus::Target, view::*};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{prelude::FluentBuilder, *};
use gsp_core::{Organize, SessionState, Sidebar, Workspace};

pub(super) enum Item {
    Workspaces,
    Heading(u64),
    Session(usize),
    Empty(&'static str),
}

pub(super) fn visible(sidebar: &Sidebar, row: &gsp_core::SessionRow) -> bool {
    shows(sidebar.workspace(row.session.workspace_id), row)
}

fn shows(workspace: &Workspace, row: &gsp_core::SessionRow) -> bool {
    !workspace.folded || row.label.pinned
}

pub(super) fn items(sidebar: &Sidebar) -> Vec<Item> {
    let mut items = vec![Item::Workspaces];
    let mut rows = sidebar.rows.iter().enumerate().peekable();
    for workspace in sidebar.active_workspaces() {
        items.push(Item::Heading(workspace.id));
        let start = items.len();
        while let Some((i, row)) = rows.next_if(|(_, r)| r.session.workspace_id == workspace.id) {
            if shows(workspace, row) {
                items.push(Item::Session(i));
            }
        }
        if items.len() == start && !workspace.folded {
            items.push(Item::Empty("No sessions"));
        }
    }
    if sidebar.active_workspaces().count() == 1 {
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
    /// Forgets the clicked row when a new series of clicks starts, even on a menu or
    /// dialog above the window's content, which hides the press from its elements.
    pub(super) fn track_clicks(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && event.click_count == 1 {
                        let _ = view.update(cx, |this, _| this.clicked = None);
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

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
            Item::Heading(id) => ("workspace", id).into(),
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
                Item::Heading(id) => Target::Workspace(*id),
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
                    Item::Session(_) | Item::Heading(_)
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
            Item::Workspaces => section("Workspaces", colors)
                .h(px(34.))
                .justify_between()
                .pr(px(space::CONTROL_Y))
                .child(
                    button(
                        "add-workspace".into(),
                        if self.editor.active {
                            "plus"
                        } else {
                            "folder-plus"
                        },
                    )
                    .tooltip("Add workspace")
                    .on_click(cx.listener(|this, _, _, cx| this.add_workspace(cx))),
                )
                .into_any_element(),
            Item::Heading(id) => self.heading(*id, focus, window, cx).into_any_element(),
        }
    }

    fn heading(
        &self,
        id: u64,
        focus: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = self.colors();
        let workspace = self.sidebar.workspace(id);
        let folded = workspace.folded;
        let arrow = if folded {
            "chevron-right"
        } else {
            "chevron-down"
        };
        let action = if folded { "Expand" } else { "Collapse" };
        let symbol = workspace_icon(id);
        let tooltip = format!(
            "{}\n{}",
            workspace.name,
            super::workspace_label(&workspace.directory)
        );
        let attention = folded
            && self
                .sidebar
                .rows
                .iter()
                .any(|r| r.session.workspace_id == id && r.state() == SessionState::NeedsYou);
        let arrow_focus = window.use_keyed_state(("arrow-focus", id), cx, |_, cx| {
            cx.focus_handle().tab_index(0).tab_stop(true)
        });
        let handle = window.use_keyed_state(("heading-focus", id), cx, |_, cx| {
            cx.focus_handle().tab_index(0).tab_stop(true)
        });
        let focus = focus.unwrap_or_else(|| handle.read(cx));
        let hint = focus.is_focused(window) && window.last_input_was_keyboard();
        let label = |symbol, text: String| {
            line(symbol, text, colors.secondary)
                .absolute()
                .inset_0()
                .px(px(space::XS))
                .gap(px(space::ICON_GAP))
        };
        let name = div()
            .id(SharedString::from(format!("workspace-{id}")))
            .keyboard(colors)
            .test_support()
            .role(Role::Button)
            .aria_label(format!("Open Overview for {}", workspace.name))
            .track_focus(focus)
            .relative()
            .h_full()
            .flex_1()
            .min_w_0()
            .rounded(px(radius::CONTROL))
            .font_weight(FontWeight::MEDIUM)
            .group("workspace-name")
            .hover(move |el| el.bg(rgba(colors.hover)))
            .when(!self.dragging() && hint, |el| {
                el.child(label("layout-dashboard", "Overview".into()))
            })
            .when(!hint || self.dragging(), |el| {
                el.child(
                    label(symbol, workspace.name.clone()).when(!self.dragging(), |el| {
                        el.group_hover("workspace-name", |s| s.opacity(0.))
                    }),
                )
                .when(!self.dragging(), |el| {
                    el.child(
                        label("layout-dashboard", "Overview".into())
                            .opacity(0.)
                            .group_hover("workspace-name", |s| s.opacity(1.)),
                    )
                })
            })
            .tooltip(move |w, cx| component::tooltip::Tooltip::new(tooltip.clone()).build(w, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    w.prevent_default();
                    this.begin_drag(id, e.position, cx)
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.is_keyboard() || this.heading_click() {
                    this.organize(Organize::SelectWorkspace(id), cx);
                }
            }));
        div()
            .flex()
            .items_center()
            .h(px(34.))
            .pr(px(space::CONTROL_Y))
            .child(
                div()
                    .id(SharedString::from(format!("workspace-arrow-{id}")))
                    .keyboard(colors)
                    .test_support()
                    .role(Role::Button)
                    .track_focus(arrow_focus.read(cx))
                    .aria_label(format!("{action} {}", workspace.name))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(px(24.))
                    .h_full()
                    .rounded(px(radius::CONTROL))
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .child(icon(arrow, colors.muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.organize(Organize::ToggleWorkspace(id), cx)
                    })),
            )
            .child(name)
            .when(attention, |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!("workspace-dot-{id}")))
                        .test_support()
                        .children(marker(SessionState::NeedsYou, colors)),
                )
            })
            .child(self.workspace_buttons(id, window, cx))
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                    this.open_menu(Target::Workspace(id), e.position, w, cx)
                }),
            )
    }

    fn workspace_buttons(
        &self,
        id: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let site = super::launch::Site::Sidebar(id);
        let buttons = self.launch_buttons();
        let more = !self.other_types().is_empty();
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
        let selected =
            self.visible_page() == super::Page::Session && Some(index) == self.sidebar.index();
        let base = div()
            .w_full()
            .flex()
            .items_center()
            .relative()
            .h(px(34.))
            .pl(px(space::INDENT))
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
            .children(marker(row.state(), colors))
            .child(
                actions(("row-actions", id), "session", window, cx)
                    .flex()
                    .items_center()
                    .when(pinned, |el| el.opacity(1.))
                    .when(!pinned, |el| el.absolute().right(px(4.)).bg(rgb(bg)))
                    .child(
                        button(format!("pin-{id}"), "pin")
                            .tooltip(if pinned { "Unpin" } else { "Pin" })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                if !w.last_input_was_keyboard() {
                                    this.pane_focus(cx).focus(w, cx);
                                }
                                this.organize(Organize::Pin(id, !pinned), cx);
                            })),
                    )
                    .child(actions(("more-action", id), "session", window, cx).child(
                        button(format!("more-{id}"), "ellipsis").on_click(cx.listener(
                            move |this, e: &ClickEvent, w, cx| {
                                cx.stop_propagation();
                                this.open_menu(Target::Session(id), e.position(), w, cx)
                            },
                        )),
                    )),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                    this.open_menu(Target::Session(id), e.position, w, cx)
                }),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                // The first click can reorder the rows, putting another one under the pointer.
                match this.clicked {
                    Some(first) if e.click_count() > 1 => this.rename(first, w, cx),
                    _ => {
                        this.clicked = Some(id);
                        this.open(id, w, cx);
                    }
                }
            }))
            .into_any_element()
    }
}

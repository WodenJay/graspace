use super::{Command, Desktop, menus::Target, view::*};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{component::input::Input, prelude::FluentBuilder, *};
use gsp_core::{Group, Organize, Sidebar, Status};

pub(super) fn marker(status: Status, colors: Colors) -> Option<AnyElement> {
    use component::{Sizable, spinner::Spinner};
    let (label, mark) = match status {
        Status::None => return None,
        Status::Working => (
            "Working",
            Spinner::new()
                .with_size(px(13.))
                .color(rgb(colors.secondary).into())
                .into_any_element(),
        ),
        Status::Blocked => (
            "Needs you",
            div()
                .size(px(7.))
                .rounded_full()
                .bg(rgb(colors.blocked))
                .into_any_element(),
        ),
        Status::Done => (
            "Finished",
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

pub(super) enum Item {
    Heading(Group),
    Session(usize),
    Empty(&'static str),
}

pub(super) fn items(sidebar: &Sidebar) -> Vec<Item> {
    let mut items = vec![];
    let mut rows = sidebar.rows.iter().enumerate().peekable();
    let groups = [Group::Pinned, Group::Projects]
        .into_iter()
        .chain(sidebar.projects.iter().cloned().map(Group::Project))
        .chain([Group::Unsorted]);
    for group in groups {
        let child = matches!(group, Group::Project(_));
        let visible = !child || !sidebar.collapsed.contains(&Group::Projects);
        let start = items.len();
        if visible && (group != Group::Pinned || rows.peek().is_some_and(|(_, r)| r.label.pinned)) {
            items.push(Item::Heading(group.clone()));
        }
        let open = visible && !sidebar.collapsed.contains(&group);
        while let Some((i, _)) = rows.next_if(|(_, row)| row.group() == group) {
            if open {
                items.push(Item::Session(i));
            }
        }
        if open && items.len() == start + 1 && (child || group == Group::Unsorted) {
            items.push(Item::Empty(if child {
                "No sessions"
            } else {
                "New sessions appear here"
            }));
        }
    }
    items
}

fn button(id: String, name: &'static str) -> component::button::Button {
    use component::button::{Button, ButtonVariants};
    Button::new(SharedString::from(id))
        .ghost()
        .size(px(26.))
        .icon(component::Icon::default().path(format!("icons/{name}.svg")))
}

impl Desktop {
    pub(super) fn organize(&mut self, change: Organize) {
        self.error = None;
        let _ = self.commands.send(Command::Organize(change));
    }

    pub(super) fn current_item(&self) -> Option<usize> {
        let index = self.sidebar.index()?;
        self.items
            .iter()
            .position(|item| matches!(item, Item::Session(row) if *row == index))
    }

    pub(super) fn reveal_current(&self) {
        if let Some(i) = self.current_item() {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    // Rows move when pinned; headings stay in place when renamed.
    fn focus_key(&self, i: usize) -> ElementId {
        match self.items[i] {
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
        if let Some(i) = self.items.iter().position(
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
        if self.rename.is_some() {
            return;
        }
        if key.key == "f10" && key.modifiers.shift {
            let target = match &self.items[i] {
                Item::Heading(Group::Project(p)) => Target::Project(p.clone()),
                Item::Session(row) => Target::Session(self.sidebar.rows[*row].session.id),
                _ => return,
            };
            let list = self.scroll.0.borrow().base_handle.clone();
            let position = list.bounds().top_right()
                + point(px(-20.), list.offset().y + px((i + 1) as f32 * 34.));
            self.open_menu(target, position, w, cx);
        } else if key.modifiers == Modifiers::default() {
            let selectable = |n: &usize| !matches!(self.items[*n], Item::Empty(_));
            let end = self.items.len();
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
        match &self.items[i] {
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
            Item::Heading(group) => {
                let closed = self.sidebar.collapsed.contains(group);
                let toggle = group.clone();
                let row = match group {
                    Group::Project(name) => line(
                        if closed { "folder" } else { "folder-open" },
                        name.clone(),
                        colors.secondary,
                    )
                    .children(marker(self.sidebar.collapsed_status(group), colors))
                    .font_weight(FontWeight::MEDIUM),
                    _ => section(
                        match group {
                            Group::Pinned => "Pinned",
                            Group::Projects => "Projects",
                            _ => "Unsorted",
                        },
                        colors,
                    )
                    .h(px(34.))
                    .pt(px(space::COMPACT))
                    .gap(px(space::XS))
                    .when(closed, |el| el.child(icon("chevron-right", colors.muted))),
                };
                row.w_full()
                    .id(SharedString::from(format!("group-{i}")))
                    .keyboard(colors)
                    .when_some(focus, |el, handle| el.track_focus(handle))
                    .test_support()
                    .cursor_pointer()
                    .hover(move |el| el.text_color(rgb(colors.ink)))
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.organize(Organize::Toggle(toggle.clone()))
                    }))
                    .when(*group == Group::Projects, |el| {
                        el.justify_between().pr(px(space::CONTROL_Y)).child(
                            button("new-project".into(), "plus").on_click(cx.listener(
                                |this, _, w, cx| {
                                    cx.stop_propagation();
                                    this.project_dialog(Target::New(None), w, cx)
                                },
                            )),
                        )
                    })
                    .when_some(
                        if let Group::Project(p) = group {
                            Some(p.clone())
                        } else {
                            None
                        },
                        |el, p| {
                            el.on_mouse_up(
                                MouseButton::Right,
                                cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                                    this.open_menu(Target::Project(p.clone()), e.position, w, cx)
                                }),
                            )
                        },
                    )
                    .into_any_element()
            }
        }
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
        let selected = self.page.is_none() && Some(index) == self.sidebar.index();
        let base = div()
            .w_full()
            .flex()
            .items_center()
            .relative()
            .h(px(34.))
            .pl(px(if !pinned && row.label.project.is_some() {
                space::INDENT
            } else {
                space::MD
            }))
            .pr(px(space::MD))
            .gap(px(space::ICON_GAP))
            .rounded(px(radius::ROW))
            .child(icon(
                if row.session.agent.is_some() {
                    "agent"
                } else {
                    "terminal"
                },
                if selected {
                    colors.secondary
                } else {
                    colors.muted
                },
            ));
        if let Some((editing, input)) = &self.rename
            && *editing == id
        {
            return base
                .child(div().flex_1().min_w_0().child(Input::new(input)))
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
            .cursor_pointer()
            .text_color(rgb(colors.secondary))
            .when(selected, |el| el.text_color(rgb(colors.ink)))
            .hover(move |el| el.bg(rgb(bg)).text_color(rgb(colors.ink)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(row.title().into_owned()),
            )
            .children(marker(row.status, colors))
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
                                this.organize(Organize::Pin(id, !pinned));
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

use super::Desktop;
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    component::{
        Icon, WindowExt,
        input::{Input, InputEvent, InputState},
        menu::{PopupMenu, PopupMenuItem},
    },
    *,
};
use gsp_core::Organize;
use std::cell::Cell;

#[derive(Clone)]
pub(super) enum Target {
    Session(u64),
    Project(String),
    Move(u64),
    New(Option<u64>),
    Remove(String),
}

pub(super) struct Menu {
    target: Target,
    position: Point<Pixels>,
    popup: Entity<PopupMenu>,
    restore: FocusHandle,
}
impl Menu {
    pub(super) fn layer(&self, opacity: f32, open: bool) -> impl IntoElement + use<> {
        deferred(
            anchored()
                .position(self.position)
                .snap_to_window_with_margin(px(6.))
                .child(
                    div()
                        .opacity(opacity)
                        .child(self.popup.clone())
                        .children((!open).then(|| div().absolute().inset_0().occlude())),
                ),
        )
    }
}

fn item(text: &'static str, icon: &'static str) -> PopupMenuItem {
    PopupMenuItem::new(text).icon(Icon::default().path(format!("icons/{icon}.svg")))
}

fn command(label: &'static str, icon: &'static str, shortcut: &'static str) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_between()
            .pr(px(space::XS))
            .h(px(space::SECTION))
            .text_size(px(type_size::BODY))
            .child(label)
            .child(
                div()
                    .w(px(space::MD))
                    .text_center()
                    .text_size(px(type_size::LABEL))
                    .text_color(component::Theme::global(cx).muted_foreground)
                    .child(shortcut),
            )
    })
    .accessibility_label(label)
    .icon(Icon::default().path(format!("icons/{icon}.svg")))
}

impl Desktop {
    pub(super) fn pane_focus(&self, cx: &App) -> FocusHandle {
        if let Some(page) = &self.page {
            return page.input.focus_handle(cx);
        }
        self.pane
            .as_ref()
            .map_or(&self.focus, |p| &p.read(cx).focus)
            .clone()
    }

    pub(super) fn return_focus(&self, w: &Window, cx: &App) -> FocusHandle {
        w.focused(cx)
            .filter(|_| w.last_input_was_keyboard())
            .unwrap_or_else(|| self.pane_focus(cx))
    }

    pub(super) fn rename(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.sidebar.rows.iter().find(|r| r.session.id == id) else {
            return;
        };
        let input = cx.new(|cx| InputState::new(w, cx).default_value(row.title().into_owned()));
        input.update(cx, |input, cx| {
            input.focus(w, cx);
            input.select_all(w, cx);
        });
        cx.subscribe_in(&input, w, move |this, input, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                && this
                    .rename
                    .as_ref()
                    .is_some_and(|(_, active)| active == input)
            {
                this.rename = None;
                let text = input.read(cx).value();
                if !text.trim().is_empty()
                    && this
                        .sidebar
                        .rows
                        .iter()
                        .any(|r| r.session.id == id && r.title() != text.trim())
                {
                    this.organize(Organize::Rename(id, text.to_string()));
                }
                if !matches!(event, InputEvent::Blur) {
                    this.focus_session(id, w, cx);
                }
                cx.notify();
            }
        })
        .detach();
        self.rename = Some((id, input));
        cx.notify();
    }

    pub(super) fn project_dialog(&self, target: Target, w: &mut Window, cx: &mut Context<Self>) {
        let (title, initial) = match &target {
            Target::New(_) => ("New project", String::new()),
            Target::Project(p) => ("Rename project", p.clone()),
            Target::Remove(_) => ("Remove this project?", String::new()),
            _ => unreachable!(),
        };
        let remove = matches!(target, Target::Remove(_));
        let input = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("Name")
                .default_value(initial)
        });
        let first = Cell::new(true);
        let view = cx.weak_entity();
        // The menu still owns focus until its item callback returns.
        if let Some(menu) = &self.menu {
            menu.restore.focus(w, cx);
        } else {
            self.return_focus(w, cx).focus(w, cx);
        }
        w.open_alert_dialog(cx, move |dialog, w, cx| {
            if !remove && first.replace(false) {
                input.update(cx, |input, cx| {
                    input.focus(w, cx);
                    input.select_all(w, cx);
                });
            }
            let dialog = dialog
                .bg(component::Theme::global(cx).popover)
                .rounded(px(radius::DIALOG))
                .confirm()
                .entrance(component::dialog::DialogEntrance::FadeSlide)
                .centered()
                .width(px(402.))
                .title(title)
                .close_button(false)
                .ok_text(if remove { "Remove project" } else { "Save" });
            let dialog = if remove {
                dialog
                    .ok_variant(component::button::ButtonVariant::Secondary)
                    .child("Its sessions move to Unsorted. Nothing is stopped.")
            } else {
                dialog.child(Input::new(&input))
            };
            let input = input.clone();
            let view = view.clone();
            let target = target.clone();
            dialog.on_ok(move |_, _, cx| {
                let name = input.read(cx).value().trim().to_owned();
                if !remove && name.is_empty() {
                    return false;
                }
                let change = match &target {
                    Target::New(id) => Organize::CreateProject(name, *id),
                    Target::Project(old) => Organize::RenameProject(old.clone(), name),
                    Target::Remove(p) => Organize::RemoveProject(p.clone()),
                    _ => unreachable!(),
                };
                let _ = view.update(cx, |this, _| this.organize(change));
                true
            })
        });
    }

    fn destinations(&self, id: u64, cx: &Context<Self>) -> Vec<PopupMenuItem> {
        let Some(row) = self.sidebar.rows.iter().find(|r| r.session.id == id) else {
            return vec![];
        };
        let mut menu = vec![];
        for p in &self.sidebar.projects {
            let dest = p.clone();
            menu.push(
                PopupMenuItem::new(p.clone())
                    .checked(row.label.project.as_ref() == Some(p))
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.organize(Organize::Move(id, Some(dest.clone())))
                    })),
            );
        }
        if !menu.is_empty() {
            menu.push(PopupMenuItem::separator());
        }
        menu.push(item("New project...", "plus").on_click(
            cx.listener(move |this, _, w, cx| this.project_dialog(Target::New(Some(id)), w, cx)),
        ));
        if row.label.project.is_some() {
            menu.push(item("Remove from project", "folder").danger().on_click(
                cx.listener(move |this, _, _, _| this.organize(Organize::Move(id, None))),
            ));
        }
        menu
    }

    pub(super) fn open_menu(
        &mut self,
        target: Target,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut entries = vec![];
        let mut destinations = vec![];
        match target.clone() {
            Target::Session(id) => {
                let Some(row) = self.sidebar.rows.iter().find(|r| r.session.id == id) else {
                    return;
                };
                let pin = !row.label.pinned;
                entries.push(
                    command(
                        if pin { "Pin" } else { "Unpin" },
                        if pin { "pin" } else { "pin-off" },
                        "P",
                    )
                    .on_click(
                        cx.listener(move |this, _, _, _| this.organize(Organize::Pin(id, pin))),
                    ),
                );
                entries.push(
                    command("Rename", "pencil", "R")
                        .on_click(cx.listener(move |this, _, w, cx| this.rename(id, w, cx))),
                );
                destinations = self.destinations(id, cx);
            }
            Target::Move(id) => entries = self.destinations(id, cx),
            Target::Project(p) => {
                let old = p.clone();
                entries.push(command("Rename", "pencil", "R").on_click(cx.listener(
                    move |this, _, w, cx| this.project_dialog(Target::Project(old.clone()), w, cx),
                )));
                entries.push(PopupMenuItem::separator());
                entries.push(
                    item("Remove project", "trash")
                        .danger()
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.project_dialog(Target::Remove(p.clone()), w, cx)
                        })),
                );
            }
            _ => unreachable!(),
        }
        let restore = self.return_focus(w, cx);
        let focus = restore.clone();
        let archive = if let Target::Session(id) = target {
            Some(
                command("Archive", "archive", "A")
                    .on_click(cx.listener(move |this, _, _, _| this.archive(id, false))),
            )
        } else {
            None
        };
        let popup = PopupMenu::build(w, cx, move |menu, w, cx| {
            let menu = entries.into_iter().fold(
                menu.action_context(focus).min_w(px(210.)).scrollable(true),
                PopupMenu::item,
            );
            if destinations.is_empty() {
                return menu;
            }
            let destinations = Cell::new(destinations);
            let menu = menu.separator().submenu_with_icon(
                Some(Icon::default().path("icons/folder.svg")),
                "Move to project",
                w,
                cx,
                move |menu, _, _| {
                    destinations
                        .take()
                        .into_iter()
                        .fold(menu.scrollable(true), PopupMenu::item)
                },
            );
            if let Some(item) = archive {
                menu.separator().item(item)
            } else {
                menu
            }
        });
        cx.subscribe_in(&popup, w, |this, popup, _: &DismissEvent, w, cx| {
            if this.menu.as_ref().is_some_and(|m| m.popup == *popup) {
                this.leaving_menu = this.menu.take();
                if popup.focus_handle(cx).contains_focused(w, cx) {
                    this.pane_focus(cx).focus(w, cx);
                }
                cx.notify();
            }
        })
        .detach();
        popup.focus_handle(cx).focus(w, cx);
        self.menu = Some(Menu {
            target,
            position,
            popup,
            restore,
        });
        cx.notify();
    }

    pub(super) fn project_key(&mut self, key: &Keystroke, w: &mut Window, cx: &mut Context<Self>) {
        if key.modifiers != Modifiers::default() {
            return;
        }
        if let Some(menu) = &self.menu {
            let pos = menu.position;
            let target = menu.target.clone();
            match (&target, key.key.as_str()) {
                (Target::Session(_), "p" | "r" | "m" | "a") | (Target::Project(_), "r") => (),
                _ => return,
            }
            menu.restore.focus(w, cx);
            self.leaving_menu = self.menu.take();
            match target {
                Target::Session(id) if key.key == "p" => {
                    if let Some(r) = self.sidebar.rows.iter().find(|r| r.session.id == id) {
                        self.organize(Organize::Pin(id, !r.label.pinned));
                    }
                }
                Target::Session(id) if key.key == "a" => self.archive(id, false),
                Target::Session(id) if key.key == "m" => {
                    self.open_menu(Target::Move(id), pos, w, cx)
                }
                Target::Session(id) => self.rename(id, w, cx),
                _ => self.project_dialog(target, w, cx),
            }
        } else if key.key == "escape"
            && let Some((id, _)) = self.rename.take()
        {
            self.focus_session(id, w, cx);
        } else {
            return;
        }
        cx.notify();
        cx.stop_propagation();
        w.prevent_default();
    }
}

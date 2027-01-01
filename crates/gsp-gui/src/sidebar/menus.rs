use super::{
    Desktop, Page,
    launch::{Site, Surface},
    menu_actions::{MenuAction, REMOVE_KEY},
};
use crate::tokens::{radius, space, type_size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    component::{
        Icon, WindowExt,
        input::{InputEvent, InputState},
        menu::{PopupMenu, PopupMenuItem},
    },
    *,
};
use gsp_core::Organize;
use std::cell::Cell;

actions!(sidebar, [RemoveItem]);

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(REMOVE_KEY, RemoveItem, Some("ListMenu"))]);
}

#[derive(Clone, Copy)]
pub(super) enum Target {
    File,
    Session(u64),
    Workspace(u64),
    Overview(u64),
    Kinds(Site),
}

pub(super) struct Menu {
    target: Target,
    position: Point<Pixels>,
    popup: Entity<PopupMenu>,
    restore: Option<FocusHandle>,
}
impl Menu {
    pub(super) fn launch_site(&self) -> Option<Site> {
        if let Target::Kinds(site) = self.target {
            Some(site)
        } else {
            None
        }
    }

    pub(super) fn layer(
        &self,
        opacity: f32,
        open: bool,
        cx: &Context<Desktop>,
    ) -> impl IntoElement + use<> {
        deferred(
            anchored()
                .position(self.position)
                .snap_to_window_with_margin(px(6.))
                .child(
                    div()
                        .id("list-menu")
                        .test_support()
                        .key_context("ListMenu")
                        .opacity(opacity)
                        .child(self.popup.clone())
                        // PopupMenu occludes its ancestors. Track its surface above it
                        // without intercepting clicks on the items.
                        .when_some(self.launch_site().filter(|_| open), |el, site| {
                            el.child(div().id("menu-surface").absolute().inset_0().on_hover(
                                cx.listener(move |this, inside: &bool, w, cx| {
                                    this.menu_hover(site, Surface::Popup, *inside, w, cx);
                                }),
                            ))
                        })
                        .children((!open).then(|| div().absolute().inset_0().occlude())),
                ),
        )
    }
}

pub(super) fn item(text: &'static str, icon: impl std::fmt::Display) -> PopupMenuItem {
    PopupMenuItem::new(text).icon(Icon::default().path(format!("icons/{icon}.svg")))
}

fn action_item(action: MenuAction) -> PopupMenuItem {
    match (action, action.key()) {
        // Only a native item honors danger(), including its keyboard highlight.
        (MenuAction::Remove(_), _) => item(action.label(), action.icon())
            .action(Box::new(RemoveItem))
            .danger(),
        (_, Some(key)) => command(action.label(), action.icon(), key),
        (_, None) => item(action.label(), action.icon()),
    }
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
                    .child(shortcut.to_uppercase()),
            )
    })
    .accessibility_label(label)
    .icon(Icon::default().path(format!("icons/{icon}.svg")))
}

impl Desktop {
    pub(super) fn pane_focus(&self, cx: &App) -> FocusHandle {
        if self.editor.showing() {
            return self.editor.content_focus(cx);
        }
        match self.sidebar.content() {
            Page::Browse => self.sidebar.browser().map(|p| p.input.focus_handle(cx)),
            Page::FirstOpen => self.picker_input().map(|input| input.focus_handle(cx)),
            Page::Session => self.pane.as_ref().map(|pane| pane.read(cx).focus.clone()),
            _ => None,
        }
        .unwrap_or_else(|| self.focus.clone())
    }

    // A refresh may replace the pane while a menu or search owns focus.
    pub(super) fn return_focus(&self, w: &Window, cx: &App) -> Option<FocusHandle> {
        w.focused(cx)
            .filter(|focus| w.last_input_was_keyboard() && *focus != self.pane_focus(cx))
    }

    pub(super) fn restore_focus(&self, target: &Option<FocusHandle>, w: &mut Window, cx: &mut App) {
        target
            .clone()
            .unwrap_or_else(|| self.pane_focus(cx))
            .focus(w, cx);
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
                    .sidebar
                    .rename()
                    .is_some_and(|(_, active)| active == input)
            {
                this.sidebar.close_rename();
                let text = input.read(cx).value();
                if !text.trim().is_empty()
                    && this
                        .sidebar
                        .rows
                        .iter()
                        .any(|r| r.session.id == id && r.title() != text.trim())
                {
                    this.organize(Organize::Rename(id, text.to_string()), cx);
                }
                if !matches!(event, InputEvent::Blur) {
                    this.focus_session(id, w, cx);
                }
                cx.notify();
            }
        })
        .detach();
        self.sidebar.open_rename(id, input);
        cx.notify();
    }

    pub(super) fn rename_workspace(&self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        let initial = self.sidebar.workspace(id).name.clone();
        let input = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("Name")
                .default_value(initial)
        });
        let first = Cell::new(true);
        let view = cx.weak_entity();
        // The menu still owns focus until its item callback returns.
        if let Some(menu) = self.sidebar.menu() {
            self.restore_focus(&menu.restore, w, cx);
        } else {
            self.restore_focus(&self.return_focus(w, cx), w, cx);
        }
        w.open_alert_dialog(cx, move |dialog, w, cx| {
            if first.replace(false) {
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
                .title("Rename workspace")
                .close_button(false)
                .ok_text("Save")
                .child(super::view::text_field(&input));
            let input = input.clone();
            let view = view.clone();
            dialog.on_ok(move |_, _, cx| {
                let name = input.read(cx).value().trim().to_owned();
                if name.is_empty() {
                    return false;
                }
                let change = Organize::RenameWorkspace(id, name);
                let _ = view.update(cx, |this, cx| this.organize(change, cx));
                true
            })
        });
    }

    pub(super) fn open_menu(
        &mut self,
        target: Target,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_menu(target, position, true, w, cx);
    }

    pub(super) fn show_menu(
        &mut self,
        target: Target,
        position: Point<Pixels>,
        focus_menu: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut entries = vec![];
        if let Target::Kinds(site) = target {
            self.choices.refresh();
            for choice in self.other_types() {
                entries.push(item(choice.label, choice.icon()).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.send(super::Command::Create(site.workspace(), choice.agent), cx);
                    },
                )));
            }
        }
        if self.editor.active && matches!(target, Target::Workspace(_) | Target::File) {
            entries.extend(self.file_actions(matches!(target, Target::File), cx));
        }
        for action in self.menu_actions(target) {
            if matches!(action, MenuAction::Archive(_)) {
                entries.push(PopupMenuItem::separator());
            }
            entries.push(
                action_item(action)
                    .on_click(cx.listener(move |this, _, w, cx| this.perform(action, w, cx))),
            );
        }
        if entries.is_empty() {
            cx.notify();
            return;
        }
        let restore = self.return_focus(w, cx);
        let focus = restore.clone().unwrap_or_else(|| self.pane_focus(cx));
        let popup = PopupMenu::build(w, cx, move |menu, _, _| {
            entries.into_iter().fold(
                menu.action_context(focus).min_w(px(210.)).scrollable(true),
                PopupMenu::item,
            )
        });
        cx.subscribe_in(&popup, w, |this, popup, _: &DismissEvent, w, cx| {
            if this.sidebar.menu().is_some_and(|m| m.popup == *popup) {
                this.leaving_menu = this.sidebar.close_menu();
                if popup.focus_handle(cx).contains_focused(w, cx) {
                    this.pane_focus(cx).focus(w, cx);
                }
                cx.notify();
            }
        })
        .detach();
        if focus_menu {
            popup.focus_handle(cx).focus(w, cx);
        }
        self.sidebar.open_menu(Menu {
            target,
            position,
            popup,
            restore,
        });
        cx.notify();
    }

    pub(super) fn dismiss_kinds(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.leaving_menu = self.sidebar.close_menu();
        if let Some(menu) = &self.leaving_menu
            && menu.popup.focus_handle(cx).contains_focused(w, cx)
        {
            self.restore_focus(&menu.restore, w, cx);
        }
        cx.notify();
    }

    pub(super) fn menu_key(&mut self, key: &Keystroke, w: &mut Window, cx: &mut Context<Self>) {
        if key.modifiers != Modifiers::default() {
            return;
        }
        if let Some(menu) = self.sidebar.menu() {
            if menu.launch_site().is_some() && key.key == "escape" {
                self.dismiss_kinds(w, cx);
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
            if matches!(menu.target, Target::File) {
                return;
            }
            let actions = self.menu_actions(menu.target);
            // The Session can leave the list while its menu is open.
            let stale = menu.launch_site().is_none() && actions.is_empty();
            let chosen = actions
                .into_iter()
                .find(|action| action.key() == Some(key.key.as_str()));
            if chosen.is_none() && !stale {
                return;
            }
            self.restore_focus(&menu.restore, w, cx);
            self.leaving_menu = self.sidebar.close_menu();
            if let Some(action) = chosen {
                self.perform(action, w, cx);
            }
        } else if key.key == "escape"
            && let Some(id) = self.sidebar.close_rename()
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

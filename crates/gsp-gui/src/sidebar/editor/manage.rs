use super::{Desktop, Key};
use crate::{
    sidebar::{menus::item, view::text_field},
    tokens::space,
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{InputEvent, InputState},
        menu::PopupMenuItem,
    },
    *,
};
use gsp_core::Place;

pub(super) struct Naming {
    pub index: usize,
    pub rename: bool,
    pub key: Key,
    folder: bool,
    input: Entity<InputState>,
}

enum Change {
    Create(String, bool),
    Rename(String),
    Delete,
}

impl Desktop {
    pub(in crate::sidebar) fn file_actions(
        &self,
        entry: bool,
        cx: &Context<Self>,
    ) -> Vec<PopupMenuItem> {
        let mut entries = Vec::new();
        for (label, symbol, folder) in [("New File", "file", false), ("New Folder", "folder", true)]
        {
            entries.push(item(label, symbol).on_click(
                cx.listener(move |this, _, w, cx| this.name_entry(folder, false, w, cx)),
            ));
        }
        entries.push(PopupMenuItem::separator());
        if entry {
            let row = &self.editor.rows[self.editor.selected];
            let path = row.key.1.clone();
            let folder = row.folder;
            let key = row.key.clone();
            let place = self.editor.place(&key);
            let source = place.request();
            let absolute = self.editor.absolute(&place);
            entries.push(
                item("Rename", "pencil").on_click(cx.listener(move |this, _, w, cx| {
                    if this
                        .editor
                        .rows
                        .get(this.editor.selected)
                        .is_some_and(|r| r.key == key)
                    {
                        this.name_entry(folder, true, w, cx);
                    }
                })),
            );
            entries.push(item("Delete", "trash").danger().on_click(
                cx.listener(move |this, _, w, cx| this.delete_entry(source.clone(), w, cx)),
            ));
            entries.push(PopupMenuItem::separator());
            // Git reports Worktree roots with forward slashes, even on Windows.
            let full = absolute
                .display()
                .to_string()
                .replace('/', std::path::MAIN_SEPARATOR_STR);
            entries.push(
                item("Copy Path", "copy")
                    .on_click(move |_, _, cx| crate::effects::copy(full.clone(), cx)),
            );
            entries.push(
                item("Copy Relative Path", "files").on_click(move |_, _, cx| {
                    crate::effects::copy(
                        path.to_string_lossy()
                            .replace(std::path::MAIN_SEPARATOR, "/"),
                        cx,
                    )
                }),
            );
            let label = if cfg!(windows) {
                "Reveal in File Explorer"
            } else if cfg!(target_os = "macos") {
                "Reveal in Finder"
            } else {
                "Open Containing Folder"
            };
            entries.push(
                item(label, "folder-open")
                    .on_click(move |_, _, cx| crate::effects::reveal(&absolute, cx)),
            );
        }
        entries
    }

    pub(in crate::sidebar) fn manage_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let browser = &mut self.editor;
        if browser.naming.is_some() {
            if key.key != "escape" {
                return false;
            }
            browser.naming = None;
            browser.focus.focus(w, cx);
            cx.notify();
            return true;
        }
        let m = key.modifiers;
        if !key.key.eq_ignore_ascii_case("n")
            || m.shift
            || !(browser.focus.is_focused(w) || browser.content_focus(cx).is_focused(w))
        {
            return false;
        }
        let shortcut = if cfg!(target_os = "macos") {
            crate::keys::command(m)
        } else {
            !m.platform && (m.control != m.alt)
        };
        if !shortcut {
            return false;
        }
        if self.hidden {
            self.toggle(w, cx);
        }
        self.name_entry(m.alt, false, w, cx);
        true
    }

    fn name_entry(&mut self, folder: bool, rename: bool, w: &mut Window, cx: &mut Context<Self>) {
        let browser = &mut self.editor;
        let Some(row) = browser.rows.get(browser.selected) else {
            return;
        };
        let mut key = row.key.clone();
        let mut index = browser.selected;
        if !rename {
            if !row.folder {
                key.1.pop();
            } else {
                index += 1;
            }
            if browser.rows.get(index).is_some_and(|r| r.chooser) {
                index += 1;
            }
            browser.expanded.insert(key.clone());
        }
        let name = if rename {
            row.name.clone()
        } else {
            String::new()
        };
        let input = cx.new(|cx| InputState::new(w, cx).default_value(name));
        input.update(cx, |input, cx| {
            input.focus(w, cx);
            input.select_all(w, cx);
        });
        cx.subscribe_in(&input, w, |this, input, event: &InputEvent, w, cx| {
            if !this
                .editor
                .naming
                .as_ref()
                .is_some_and(|n| n.input == *input)
            {
                return;
            }
            match event {
                InputEvent::Blur => this.editor.naming = None,
                InputEvent::PressEnter { .. } => {
                    let n = this.editor.naming.take().unwrap();
                    this.editor.focus.focus(w, cx);
                    let name = input.read(cx).value().to_string();
                    let change = if n.rename {
                        Change::Rename(name)
                    } else {
                        Change::Create(name, n.folder)
                    };
                    this.submit(n.key, change, w, cx);
                }
                _ => return,
            }
            cx.notify();
        })
        .detach();
        browser.naming = Some(Naming {
            index,
            rename,
            key,
            folder,
            input,
        });
        browser.reveal_row(index);
        self.refresh_files(w, cx);
        cx.notify();
    }

    pub(super) fn name_field(&self, n: &Naming, cx: &App) -> Div {
        let depth = n.key.1.components().count() + usize::from(!n.rename);
        let name = n.input.read(cx).value();
        div()
            .h(px(self.editor.row_height()))
            .w_full()
            .flex()
            .items_center()
            .pl(px(space::MD
                + depth as f32 * space::ACTION_GAP
                + 12.
                + space::SM))
            .pr(px(space::SM))
            .gap(px(space::SM))
            .child(self.entry_icon(
                &name,
                n.folder,
                self.editor.expanded.contains(&n.key) && n.rename,
            ))
            .child(
                div()
                    .id("file-name")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .child(text_field(&n.input)),
            )
    }

    fn delete_entry(&mut self, source: Key, w: &mut Window, cx: &mut Context<Self>) {
        if !self
            .editor
            .tabs
            .iter()
            .any(|t| t.place.is_under(&source) && t.edits.dirty())
        {
            self.submit(source, Change::Delete, w, cx);
            return;
        }
        let title = format!(
            "Delete {}?",
            source.1.file_name().unwrap_or_default().to_string_lossy()
        );
        let view = cx.weak_entity();
        w.open_alert_dialog(cx, move |dialog, _, cx| {
            let view = view.clone();
            let key = source.clone();
            dialog
                .confirm()
                .title(title.clone())
                .close_button(false)
                .width(px(402.))
                .margin_top(px(110.))
                .bg(component::Theme::global(cx).popover)
                .rounded(px(crate::tokens::radius::DIALOG))
                .child(
                    div()
                        .id("delete-warning")
                        .test_support()
                        .child("There are unsaved edits. The tabs will stay open."),
                )
                .ok_text("Delete")
                .ok_variant(component::button::ButtonVariant::Danger)
                .on_ok(move |_, w, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.submit(key.clone(), Change::Delete, w, cx)
                    });
                    true
                })
        });
    }

    fn submit(&mut self, old: Key, change: Change, w: &mut Window, cx: &mut Context<Self>) {
        let client = self.client.clone();
        let place = self.editor.place(&old);
        let source = if matches!(change, Change::Delete) {
            old.clone()
        } else {
            place.request()
        };
        let (id, path) = source.clone();
        let moving = !matches!(change, Change::Create(..));
        if moving {
            if self.editor.moving.is_some()
                || self
                    .editor
                    .tabs
                    .iter()
                    .any(|t| t.place.is_under(&source) && t.edits.saving())
            {
                w.open_alert_dialog(cx, |d, _, _| {
                    d.title("File busy")
                        .child("Try again when saving finishes.")
                });
                return;
            }
            self.editor.moving = Some(source.clone());
        }
        let name_hint = "Try a different name or check the folder’s permissions.";
        let (title, message) = match change {
            Change::Create(_, false) => ("Cannot create file", name_hint),
            Change::Create(_, true) => ("Cannot create folder", name_hint),
            Change::Rename(_) => ("Cannot rename", name_hint),
            Change::Delete => (
                "Cannot move to trash",
                "Check that the trash is available and you have permission to move this item.",
            ),
        };
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut files = client.files()?;
                    match &change {
                        Change::Create(name, folder) => files.create(id, &path, name, *folder),
                        Change::Rename(name) => files.rename(id, &path, name),
                        Change::Delete => files.delete(id, &path),
                    }?;
                    Ok::<_, std::io::Error>(change)
                })
                .await;
            let _ = this.update_in(cx, |this, w, cx| {
                let browser = &mut this.editor;
                if moving {
                    browser.moving = None;
                }
                match result {
                    Ok(Change::Create(name, false)) => {
                        let path = old.1.join(name);
                        return this.open_editor_file(Place { path, ..place }, w, cx);
                    }
                    Ok(Change::Create(name, true)) => browser.reveal = Some((id, old.1.join(name))),
                    Ok(Change::Rename(name)) => {
                        let dest = old.1.with_file_name(name);
                        let retarget = |path: &mut std::path::PathBuf| {
                            if let Ok(rest) = path.strip_prefix(&old.1) {
                                *path = if rest.as_os_str().is_empty() {
                                    dest.clone()
                                } else {
                                    dest.join(rest)
                                };
                            }
                        };
                        for t in browser.tabs.iter_mut() {
                            if t.place.is_under(&source) {
                                retarget(&mut t.place.path);
                            }
                        }
                        browser.expanded = browser
                            .expanded
                            .drain()
                            .map(|mut key| {
                                if key.0 == id {
                                    retarget(&mut key.1);
                                }
                                key
                            })
                            .collect();
                        browser.reveal = Some((id, dest));
                        this.store_tabs(cx);
                    }
                    Ok(Change::Delete) => {
                        // A late save would bring the file back.
                        for t in browser.tabs.iter_mut() {
                            if t.place.is_under(&source) {
                                t.edits.take_owed();
                            }
                        }
                    }
                    Err(_) => {
                        // An automatic save would wait behind the message.
                        this.resume_saves(w, cx);
                        w.open_alert_dialog(cx, move |d, _, _| d.title(title).child(message));
                    }
                }
                this.refresh_files(w, cx);
                if moving {
                    this.resume_saves(w, cx);
                }
            });
        })
        .detach();
    }
}

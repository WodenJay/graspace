use super::{Desktop, Preview, location};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    component::{
        self, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
    },
    *,
};
use gsp_core::{AutoSave, Revision, Save, Settings};
use std::sync::Arc;

enum Intent {
    Automatic,
    Manual {
        overwrite: Option<Revision>,
        close: bool,
    },
}

impl Desktop {
    pub(in crate::sidebar) fn apply_editor_settings(
        &mut self,
        next: &Settings,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for i in 0..self.editor.tabs.len() {
            let tab = &mut self.editor.tabs[i];
            if self.settings.word_wrap != next.word_wrap
                && let Some(Preview::Text(state)) = &tab.content
            {
                state.update(cx, |s, cx| s.set_soft_wrap(next.word_wrap, w, cx));
            }
            if self.settings.auto_save != next.auto_save {
                tab.edits.delay = None;
                tab.edits.save_again = false;
                if next.auto_save == AutoSave::AfterDelay {
                    self.delay_save(i, w, cx);
                }
            }
        }
    }

    pub(super) fn delay_save(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.editor.tabs[i];
        let Some(Preview::Text(state)) = &tab.content else {
            return;
        };
        let id = state.entity_id();
        tab.edits.save_again = false;
        tab.edits.delay = (tab.edits.dirty || tab.edits.saving).then(|| {
            cx.spawn_in(w, async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let _ = this.update_in(cx, |this, w, cx| {
                    if let Some(i) = this.editor.tabs.iter().position(
                        |t| matches!(&t.content, Some(Preview::Text(s)) if s.entity_id() == id),
                    ) {
                        this.auto_save(i, w, cx);
                    }
                });
            })
        });
    }

    pub(in crate::sidebar) fn save_on_blur(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.showing() {
            self.blur_editor(self.editor.current, w, cx);
        }
    }

    pub(super) fn blur_editor(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        // Windows can leave a preedit marked after focus moves.
        if let Some(Preview::Text(state)) = &self.editor.tabs[i].content
            && state.read(cx).is_composing()
        {
            state.update(cx, |s, cx| s.unmark_text(w, cx));
        }
        if self.settings.auto_save == AutoSave::OnFocusChange {
            self.auto_save(i, w, cx);
        }
    }

    pub(super) fn auto_save(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let edits = &mut self.editor.tabs[i].edits;
        if edits.changed || edits.missing || w.has_active_dialog(cx) {
            return;
        }
        if edits.saving {
            edits.save_again = true;
            return;
        }
        self.save_tab(i, Intent::Automatic, w, cx);
    }

    pub(in crate::sidebar) fn save_current(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.save_tab(
            self.editor.current,
            Intent::Manual {
                overwrite: None,
                close: false,
            },
            w,
            cx,
        );
    }

    fn save_tab(&mut self, i: usize, intent: Intent, w: &mut Window, cx: &mut Context<Self>) {
        // A save to a missing path recreates it, so wait for the new key.
        if self
            .editor
            .moving
            .as_ref()
            .is_some_and(|key| self.editor.tabs[i].under(key))
        {
            return;
        }
        let tab = &mut self.editor.tabs[i];
        let (Some(Preview::Text(state)), Some(original)) =
            (&tab.content, tab.edits.original.clone())
        else {
            return;
        };
        if tab.edits.saving
            || state.read(cx).is_composing()
            || !(tab.edits.dirty || tab.edits.missing)
        {
            return;
        }
        tab.edits.delay = None;
        tab.edits.saving = true;
        let text = state.read(cx).value();
        let editor = state.clone();
        let mut key = location(&tab.key, tab.tree.as_ref());
        // The Playground may move before the background connection is opened.
        if key.0 == gsp_core::PLAYGROUND {
            key = (
                gsp_core::EXTERNAL_FILE,
                self.editor.directories[&key.0].join(key.1),
            );
        }
        let client = self.client.clone();
        let (automatic, close, expected) = match intent {
            Intent::Automatic => (true, false, original.revision),
            Intent::Manual { overwrite, close } => {
                (false, close, overwrite.unwrap_or(original.revision))
            }
        };
        cx.spawn_in(w, async move |this, cx| {
            let (text, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = client.files().and_then(|mut files| {
                        if key.0 != gsp_core::EXTERNAL_FILE && key.1.is_absolute() {
                            files.trees(key.0)?;
                        }
                        if automatic {
                            files.auto_save(key.0, &key.1, &original, &text)
                        } else {
                            files.save(key.0, &key.1, &original, &text, expected)
                        }
                    });
                    (text, result)
                })
                .await;
            let _ = this.update_in(cx, |this, w, cx| {
                let Some(i) = this
                    .editor
                    .tabs
                    .iter()
                    .position(|t| matches!(&t.content, Some(Preview::Text(s)) if s == &editor))
                else {
                    return;
                };
                let tab = &mut this.editor.tabs[i];
                tab.edits.saving = false;
                let again = std::mem::take(&mut tab.edits.save_again);
                match result {
                    Ok(Save::Saved(doc)) => {
                        tab.edits.original = Some(Arc::new(doc));
                        tab.edits.baseline = text;
                        tab.edits.changed = false;
                        tab.edits.missing = false;
                        if let Some(Preview::Text(state)) = &tab.content {
                            tab.edits.dirty = state.read(cx).value() != tab.edits.baseline;
                        }
                        if close && !tab.edits.dirty {
                            this.remove_tab(i, w, cx);
                        } else {
                            this.store_tabs(cx);
                            this.refresh_files(w, cx);
                            if again {
                                this.auto_save(i, w, cx);
                            }
                        }
                    }
                    Ok(Save::Changed(actual)) => {
                        tab.edits.changed = true;
                        if automatic {
                            this.refresh_files(w, cx);
                        } else {
                            this.ask_save(i, Some(actual), close, w, cx);
                        }
                    }
                    Err(error) => {
                        // A delete can race the watcher between editing and committing.
                        this.refresh_files(w, cx);
                        let message = if error.kind() == std::io::ErrorKind::InvalidInput {
                            "Some characters can’t be saved in this file’s encoding."
                        } else {
                            "Your edits are still open. Check the file and folder permissions, then try again."
                        };
                        w.open_alert_dialog(cx, move |d, _, _| {
                            d.title("Cannot save file").child(message)
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn ask_save(
        &self,
        i: usize,
        overwrite: Option<Revision>,
        close: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = &self.editor.tabs[i];
        let key = location(&tab.key, tab.tree.as_ref());
        let name = key.1.file_name().unwrap_or_default().to_string_lossy();
        let (title, message, discard, confirm) = if overwrite.is_some() {
            (
                format!("{name} changed on disk"),
                "The file was changed after you opened it.",
                "Discard My Edits",
                "Overwrite",
            )
        } else {
            (
                format!("Save changes to {name}?"),
                "Your edits will be lost if you don’t save them.",
                "Don't Save",
                "Save",
            )
        };
        let view = cx.weak_entity();
        w.open_alert_dialog(cx, move |dialog, _, cx| {
            let button = |id, label: &'static str| {
                Button::new(id)
                    .label(label)
                    .rounded(px(radius::CONTROL))
                    .h(px(30.))
                    .text_size(px(type_size::BODY))
                    .font_weight(FontWeight::MEDIUM)
            };
            let action = |id, label: &'static str, save| {
                let view = view.clone();
                let key = key.clone();
                button(id, label).on_click(move |_, w, cx| {
                    w.close_dialog(cx);
                    let _ = view.update(cx, |this, cx| {
                        let Some(i) = this
                            .editor
                            .tabs
                            .iter()
                            .position(|t| location(&t.key, t.tree.as_ref()) == key)
                        else {
                            return;
                        };
                        if save {
                            this.save_tab(i, Intent::Manual { overwrite, close }, w, cx);
                        } else if close {
                            this.remove_tab(i, w, cx);
                        } else {
                            let tab = &mut this.editor.tabs[i];
                            tab.edits.dirty = false;
                            tab.edits.changed = false;
                            tab.edits.original = None;
                            tab.content = None;
                            this.store_tabs(cx);
                            this.refresh_files(w, cx);
                        }
                    });
                })
            };
            dialog
                .bg(component::Theme::global(cx).popover)
                .rounded(px(radius::DIALOG))
                .width(px(402.))
                .p(px(space::COMPACT_PAGE))
                .margin_top(px(110.))
                .close_button(false)
                .title(div().text_size(px(15.)).child(title.clone()))
                .description(div().text_size(px(type_size::BODY)).child(message))
                .footer(
                    DialogFooter::new()
                        .child(
                            button("save-cancel", "Cancel").on_click(|_, w, cx| w.close_dialog(cx)),
                        )
                        .child(action("save-discard", discard, false))
                        .child(action("save-confirm", confirm, true).primary()),
                )
        });
    }
}

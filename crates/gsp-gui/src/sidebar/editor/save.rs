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
use gsp_core::{Revision, Save};
use std::sync::Arc;

impl Desktop {
    pub(in crate::sidebar) fn save_current(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.save_tab(self.editor.current, None, false, w, cx);
    }

    fn save_tab(
        &mut self,
        i: usize,
        overwrite: Option<Revision>,
        close: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        tab.edits.saving = true;
        let text = state.read(cx).value();
        let editor = state.clone();
        let mut key = location(&tab.key, tab.tree.as_ref());
        // The Playground may move before the background connection is opened.
        if key.0 == gsp_core::PLAYGROUND {
            key = (gsp_core::EXTERNAL_FILE, self.editor.playground.join(key.1));
        }
        let client = self.client.clone();
        let expected = overwrite.unwrap_or(original.revision);
        cx.spawn_in(w, async move |this, cx| {
            let (text, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = client.files().and_then(|mut files| {
                        if key.0 != gsp_core::EXTERNAL_FILE && key.1.is_absolute() {
                            files.trees(key.0)?;
                        }
                        files.save(key.0, &key.1, &original, &text, expected)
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
                match result {
                    Ok(Save::Saved(doc)) => {
                        tab.edits.original = Some(Arc::new(doc));
                        tab.edits.baseline = text;
                        tab.edits.changed = false;
                        tab.edits.missing = false;
                        if let Some(Preview::Text(state)) = &tab.content {
                            tab.edits.dirty = state.read(cx).value() != tab.edits.baseline;
                        }
                        let remove = close && !tab.edits.dirty;
                        this.keep_tabs(cx);
                        if remove {
                            this.remove_tab(i, w, cx);
                        } else {
                            this.refresh_files(w, cx);
                        }
                    }
                    Ok(Save::Changed(actual)) => {
                        tab.edits.changed = true;
                        this.ask_save(i, Some(actual), close, w, cx);
                    }
                    Err(error) => {
                        w.open_alert_dialog(cx, move |d, _, _| {
                            d.title("Cannot save file").child(error.to_string())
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
                            this.save_tab(i, overwrite, close, w, cx);
                        } else if close {
                            this.remove_tab(i, w, cx);
                        } else {
                            let tab = &mut this.editor.tabs[i];
                            tab.edits.dirty = false;
                            tab.edits.changed = false;
                            tab.edits.original = None;
                            tab.content = None;
                            this.keep_tabs(cx);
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

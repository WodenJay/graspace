use super::{
    Desktop, Preview,
    edits::{Finish, Hold, Intent, Start},
};
use crate::sidebar::Page;
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    component::{
        self, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
    },
    *,
};
use gsp_core::{AutoSave, Revision, Settings};

const ENCODING: &str = "Some characters can’t be saved in this file’s encoding.";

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
                tab.delay = None;
                tab.edits.forget_automatic();
                if next.auto_save == AutoSave::AfterDelay {
                    self.delay_save(i, w, cx);
                }
            }
        }
    }

    pub(super) fn delay_save(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.editor.tabs[i];
        let id = tab.id;
        tab.delay = tab.edits.unsaved().then(|| {
            cx.spawn_in(w, async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let _ = this.update_in(cx, |this, w, cx| {
                    if let Some(i) = this.editor.tabs.position(id) {
                        this.save_tab(i, Intent::Automatic, w, cx);
                    }
                });
            })
        });
    }

    pub(in crate::sidebar) fn save_on_blur(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.content() == Page::File {
            self.blur_editor(self.editor.tabs.index(), w, cx);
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
            self.save_tab(i, Intent::Automatic, w, cx);
        }
    }

    pub(in crate::sidebar) fn save_current(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let intent = Intent::Manual {
            overwrite: None,
            close: false,
        };
        self.save_tab(self.editor.tabs.index(), intent, w, cx);
    }

    /// Starts the save that waited for the file, if there is one.
    fn resume_save(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.editor.tabs[i];
        if !tab.edits.saving()
            && let Some(intent) = tab.edits.take_owed()
        {
            self.save_tab(i, intent, w, cx);
        }
    }

    pub(super) fn resume_saves(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for i in 0..self.editor.tabs.len() {
            self.resume_save(i, w, cx);
        }
    }

    fn save_tab(&mut self, i: usize, intent: Intent, w: &mut Window, cx: &mut Context<Self>) {
        let dialog = intent == Intent::Automatic && w.has_active_dialog(cx);
        let moving = self.editor.moving.as_ref();
        let tab = &mut self.editor.tabs[i];
        let Some(Preview::Text(state)) = &tab.content else {
            return;
        };
        let hold = if moving.is_some_and(|key| tab.place.is_under(key)) {
            Hold::Moving
        } else if dialog || state.read(cx).is_composing() {
            Hold::Input
        } else {
            Hold::None
        };
        let (original, expected) = match tab.edits.save(intent, hold) {
            Start::Write { original, expected } => (original, expected),
            Start::Retry => {
                if self.settings.auto_save == AutoSave::AfterDelay {
                    self.delay_save(i, w, cx);
                }
                return;
            }
            Start::Refuse => {
                w.open_alert_dialog(cx, |d, _, _| {
                    d.title("Cannot save file")
                        .child("The file’s encoding is uncertain. Copy your edits to a new file.")
                });
                return;
            }
            Start::Nothing => return,
        };
        tab.delay = None;
        let id = tab.id;
        let text = state.read(cx).value();
        let mut place = tab.place.clone();
        // The Playground may move before the background connection is opened.
        if place.workspace == gsp_core::PLAYGROUND {
            place.detach(&self.editor.directories[&place.workspace]);
        }
        let key = place.request();
        let client = self.client.clone();
        cx.spawn_in(w, async move |this, cx| {
            let (text, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = client.files().and_then(|mut files| {
                        if intent == Intent::Automatic {
                            files.auto_save(key.0, &key.1, &original, &text)
                        } else {
                            files.save(key.0, &key.1, &original, &text, expected)
                        }
                    });
                    (text, result)
                })
                .await;
            let _ = this.update_in(cx, |this, w, cx| {
                let Some(i) = this.editor.tabs.position(id) else {
                    return;
                };
                let tab = &mut this.editor.tabs[i];
                let Some(Preview::Text(state)) = &tab.content else {
                    return;
                };
                match tab.edits.saved(result, text, state.read(cx).value()) {
                    Finish::Close => this.remove_tab(i, w, cx),
                    Finish::Saved => {
                        this.store_tabs(cx);
                        this.refresh_files(w, cx);
                        this.resume_save(i, w, cx);
                    }
                    Finish::Changed => this.refresh_files(w, cx),
                    Finish::Ask { actual, close } => this.ask_save(i, Some(actual), close, w, cx),
                    Finish::Failed(error) => {
                        // A delete can race the watcher between editing and committing.
                        this.refresh_files(w, cx);
                        let message = match error.kind() {
                            std::io::ErrorKind::InvalidInput => ENCODING,
                            std::io::ErrorKind::NotFound => "The file or its folder is missing. Your edits are still open. Restore the folder and save again.",
                            _ => "Your edits are still open. Check the file and folder permissions, then try again.",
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
        let asked = tab.id;
        let name = tab
            .place
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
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
                button(id, label).on_click(move |_, w, cx| {
                    w.close_dialog(cx);
                    let _ = view.update(cx, |this, cx| {
                        let Some(i) = this.editor.tabs.position(asked) else {
                            return;
                        };
                        if save {
                            this.save_tab(i, Intent::Manual { overwrite, close }, w, cx);
                        } else if close {
                            this.remove_tab(i, w, cx);
                        } else {
                            let tab = &mut this.editor.tabs[i];
                            tab.edits = Default::default();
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

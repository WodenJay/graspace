use super::{Desktop, FileContent, Preview, Tab};
use crate::sidebar::Command;
use gpui_kit::*;
use gsp_core::Place;
use gsp_daemon::{OpenTab, Tabs};
use std::time::Duration;

impl Desktop {
    pub(crate) fn restore_tabs(&mut self, tabs: Tabs, w: &mut Window, cx: &mut Context<Self>) {
        self.editor.current = tabs.current;
        for saved in tabs.open {
            let root = self
                .sidebar
                .workspaces
                .iter()
                .find(|r| r.id == saved.workspace);
            let place = match root {
                Some(root) => Place::new(root.id, &root.directory, saved.tree, saved.path),
                None => Place::external(saved.path),
            };
            let mut tab = Tab {
                place,
                preview: saved.preview,
                content: None,
                edits: Default::default(),
            };
            // Install every draft before a watch or a new checkpoint can replace it.
            if let Some((original, text)) = saved.draft {
                tab.display(
                    Ok(FileContent::Text(original)),
                    Some(text),
                    self.settings.word_wrap,
                    w,
                    cx,
                );
            }
            self.editor.tabs.push(tab);
        }
        self.sync_roots(w, cx);
    }

    // Throttle rather than debounce: continuous typing must still reach the daemon.
    pub(super) fn keep_tabs(&mut self, cx: &mut Context<Self>) {
        if self.editor.checkpoint.is_none() {
            self.editor.checkpoint = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let _ = this.update(cx, |this, cx| this.flush_tabs(cx));
            }));
        }
    }

    pub(in crate::sidebar) fn flush_tabs(&mut self, cx: &App) {
        if self.editor.checkpoint.is_some() {
            self.store_tabs(cx);
        }
    }

    pub(super) fn store_tabs(&mut self, cx: &App) {
        self.editor.checkpoint = None;
        let open = self
            .editor
            .tabs
            .iter()
            .map(|tab| {
                let draft = match (&tab.content, &tab.edits.original) {
                    (Some(Preview::Text(state)), Some(doc)) if tab.edits.dirty => {
                        Some((doc.as_ref().clone(), state.read(cx).value().to_string()))
                    }
                    _ => None,
                };
                OpenTab {
                    workspace: tab.place.workspace,
                    path: self.editor.absolute(&tab.place),
                    tree: tab.place.tree.clone(),
                    preview: tab.preview,
                    draft,
                }
            })
            .collect();
        self.commands.send(Command::StoreTabs(
            Tabs {
                current: self.editor.current,
                open,
            }
            .into(),
        ));
    }
}

use super::{Desktop, FileContent, Preview, Tab, location};
use crate::sidebar::Command;
use gpui_kit::*;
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
            let base = root.map(|r| match &saved.tree {
                Some(tree) if !tree.own => &tree.directory,
                _ => &r.directory,
            });
            let relative = base
                .and_then(|dir| saved.path.strip_prefix(dir).ok())
                .filter(|path| path.file_name().is_some());
            let (key, tree) = match relative {
                Some(path) => ((saved.workspace, path.to_owned()), saved.tree),
                None => ((gsp_core::EXTERNAL_FILE, saved.path), None),
            };
            let mut tab = Tab {
                key,
                tree,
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
                let (workspace, mut path) = location(&tab.key, tab.tree.as_ref());
                if !path.is_absolute() {
                    path = self.editor.directories[&workspace].join(path);
                }
                let draft = match (&tab.content, &tab.edits.original) {
                    (Some(Preview::Text(state)), Some(doc)) if tab.edits.dirty => {
                        Some((doc.as_ref().clone(), state.read(cx).value().to_string()))
                    }
                    _ => None,
                };
                OpenTab {
                    workspace,
                    path,
                    tree: tab.tree.clone(),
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

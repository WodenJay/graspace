use super::{Browser, Desktop, Preview, location};
use crate::pane::{FileLink, Pane};
use gpui_kit::*;
use std::time::Duration;

impl Desktop {
    pub(in crate::sidebar) fn jump_to_file(
        &mut self,
        id: u64,
        tree: Option<gsp_core::FileTree>,
        path: std::path::PathBuf,
        position: Option<(usize, usize)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.jump = Some((location(&(id, path.clone()), tree.as_ref()), position));
        self.open_editor_file(id, tree, path, w, cx);
    }

    pub(in crate::sidebar) fn terminal_link(
        &mut self,
        pane: &Entity<Pane>,
        link: &FileLink,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pane.as_ref() != Some(pane) || self.editor.showing() {
            return;
        }
        let Some(row) = self.sidebar.current() else {
            return;
        };
        let session = row.session.id;
        let client = self.client.clone();
        let word = link.word.clone();
        let hover = link.hover;
        let source = pane.downgrade();
        let task = cx.spawn_in(w, async move |this, cx| {
            if hover.is_some() {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
            }
            let file = cx
                .background_executor()
                .spawn(async move { client.terminal_path(session, &word).ok().flatten() })
                .await;
            let Some(file) = file else { return };
            let _ = this.update_in(cx, |this, w, cx| {
                let Some(pane) = source.upgrade() else { return };
                if this.pane.as_ref() != Some(&pane) || this.editor.showing() {
                    return;
                }
                if hover.is_some() {
                    pane.update(cx, |pane, cx| {
                        if pane.reading.hover == hover {
                            pane.reading.linked = true;
                            cx.notify();
                        }
                    });
                } else {
                    this.jump_to_file(file.workspace, file.tree, file.path, file.position, w, cx);
                }
            });
        });
        if hover.is_some() {
            pane.update(cx, |pane, _| {
                if pane.reading.hover == hover {
                    pane.reading.lookup = Some(task);
                }
            });
        } else {
            task.detach();
        }
    }
}

impl Browser {
    pub(super) fn finish_jump(&mut self, w: &mut Window, cx: &mut Context<Desktop>) {
        let Some((key, position)) = self.jump.take() else {
            return;
        };
        if !self.active
            || self
                .current()
                .is_none_or(|t| location(&t.key, t.tree.as_ref()) != key)
        {
            return;
        }
        if let Some((line, col)) = position
            && let Some(Preview::Text(state)) = self.content()
        {
            state.update(cx, |state, cx| {
                let mut pos = state.cursor_position();
                pos.line = (line - 1).min(u32::MAX as usize) as u32;
                pos.character = (col - 1).min(u32::MAX as usize) as u32;
                state.set_cursor_position(pos, w, cx);
            });
        } else {
            self.content_focus(cx).focus(w, cx);
        }
    }
}

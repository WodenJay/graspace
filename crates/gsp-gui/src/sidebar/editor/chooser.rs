use super::{Browser, Desktop, FileTree, Key};
use crate::tokens::{space, type_size};
use gpui_kit::{
    component::menu::{PopupMenu, PopupMenuItem},
    prelude::FluentBuilder,
    *,
};
use gsp_core::Place;

impl Browser {
    pub(super) fn tree(&self, id: u64) -> Option<&FileTree> {
        FileTree::choose(self.trees.get(&id)?, self.choices.get(&id))
    }

    /// The place of a row in the tree, which shows one checkout per Workspace.
    pub(super) fn place(&self, (workspace, path): &Key) -> Place {
        Place {
            workspace: *workspace,
            tree: self.tree(*workspace).cloned(),
            path: path.clone(),
        }
    }
}

fn branch(color: u32) -> Svg {
    svg()
        .path("icons/git-branch.svg")
        .size(px(type_size::LABEL))
        .flex_none()
        .text_color(rgb(color))
}

impl Desktop {
    fn branch_color(&self, tree: &FileTree) -> u32 {
        let lane = if tree.base {
            0
        } else {
            self.graphs.colors.get(&tree.path).copied().unwrap_or(1)
        };
        self.colors().lanes[lane]
    }

    pub(super) fn branch_icon(&self, tree: &FileTree) -> Svg {
        branch(self.branch_color(tree))
    }

    pub(super) fn tree_choice(
        &self,
        id: u64,
        i: usize,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let tree = self.editor.tree(id).unwrap();
        let colors = self.colors();
        let popup = self.editor.menu.as_ref().filter(|m| m.0 == id);
        let name = tree.name.clone();
        let trigger = div()
            .id(SharedString::from(format!("tree-{id}")))
            .test_support()
            .role(Role::Button)
            .aria_label(name.clone())
            .tooltip(move |w, cx| component::tooltip::Tooltip::new(name.clone()).build(w, cx))
            .flex()
            .items_center()
            .h(px(28.))
            .max_w_full()
            .gap(px(space::XS))
            .px(px(space::COMPACT))
            .rounded(px(crate::tokens::radius::CONTROL))
            .hover(move |s| s.bg(rgba(colors.hover)))
            .when(
                self.editor.focus.is_focused(w)
                    && self.editor.selected == i
                    && w.last_input_was_keyboard(),
                |el| el.border_1().border_color(rgb(colors.chart)),
            )
            .text_color(rgb(colors.muted))
            .text_size(px(type_size::LABEL))
            .child(self.branch_icon(tree))
            .child(
                div()
                    .id(("tree-name", id))
                    .min_w_0()
                    .truncate()
                    .child(tree.name.clone()),
            )
            .child(
                svg()
                    .path("icons/chevron-down.svg")
                    .text_color(rgb(colors.muted))
                    .size(px(space::MD))
                    .flex_none(),
            )
            .on_click(cx.listener(move |this, _, w, cx| {
                this.editor.selected = i;
                this.editor.focus.focus(w, cx);
                this.choose_tree(id, w, cx);
            }));
        div()
            .pl(px(space::SECTION + space::TIGHT))
            .h(px(self.editor.row_height()))
            .flex()
            .items_center()
            .child(
                base::Popup::new(("tree-popup", id), trigger)
                    .min_w_0()
                    .max_w_full()
                    .offset(px(space::TIGHT))
                    .when_some(popup, |el, (_, menu)| el.content(menu.clone())),
            )
    }

    pub(super) fn choose_tree(&mut self, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        let colors = self.colors();
        let view = cx.weak_entity();
        let popup = PopupMenu::build(w, cx, |mut menu, _, _| {
            menu = menu
                .action_context(self.editor.focus.clone())
                .min_w(px(234.))
                .max_w(px(320.));
            for tree in &self.editor.trees[&id] {
                let current = self.editor.tree(id) == Some(tree);
                let color = self.branch_color(tree);
                let name = tree.name.clone();
                let path = tree.path.clone();
                let view = view.clone();
                menu = menu.item(
                    PopupMenuItem::element(move |_, _| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_w(px(296.))
                            .flex()
                            .min_h(px(31.))
                            .font_weight(FontWeight::MEDIUM)
                            .pl(px(space::INSET))
                            .pr(px(space::XS))
                            .items_center()
                            .gap(px(space::SM))
                            .text_size(px(type_size::BODY))
                            .child(branch(color))
                            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                            .when(current, |el| {
                                el.child(
                                    svg()
                                        .path("icons/check.svg")
                                        .size(px(space::MD))
                                        .flex_none()
                                        .text_color(rgb(colors.ready)),
                                )
                            })
                    })
                    .accessibility_label(tree.name.clone())
                    .on_click(move |_, w, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.editor.choices.insert(id, path.clone());
                            this.refresh_files(w, cx);
                        });
                    }),
                );
            }
            menu
        });
        cx.subscribe(&popup, |this, menu, _: &DismissEvent, cx| {
            if this.editor.menu.as_ref().is_some_and(|m| m.1 == menu) {
                this.editor.menu = None;
                cx.notify();
            }
        })
        .detach();
        popup.focus_handle(cx).focus(w, cx);
        self.editor.menu = Some((id, popup));
        cx.notify();
    }
}

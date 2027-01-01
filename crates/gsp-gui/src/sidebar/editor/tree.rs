use super::super::view::{Keyboard, focus_scroll, icon, workspace_icon};
use super::{Desktop, Row, Tab};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{prelude::FluentBuilder, *};

impl super::Browser {
    // The list measures one item in physical pixels. Pair rows so that a
    // 27px row at 150% scale keeps its half pixel throughout a long tree.
    pub(super) fn reveal_row(&self, index: usize) {
        self.scroll
            .scroll_to_item(index.div_ceil(2), ScrollStrategy::Nearest);
    }

    pub(super) fn row_height(&self) -> f32 {
        if self.expanded.is_empty() { 34. } else { 27. }
    }
}

impl Desktop {
    pub(in crate::sidebar) fn mode_switch(&self, cx: &Context<Self>) -> Div {
        let colors = self.colors();
        let segment = |id: &'static str, name: &'static str, label: &'static str, active: bool| {
            let selected = self.editor.active == active;
            let color = if selected { colors.ink } else { colors.muted };
            div()
                .id(id)
                .keyboard(colors)
                .test_support()
                .track_focus(&self.editor.segments[usize::from(active)])
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .flex_1()
                .h_full()
                .items_center()
                .justify_center()
                .gap(px(space::COMPACT))
                .rounded(px(radius::CONTROL))
                .text_color(rgb(color))
                .when(selected, |el| {
                    el.bg(rgb(colors.selected)).font_weight(FontWeight::MEDIUM)
                })
                .when(!selected, |el| el.hover(move |s| s.bg(rgba(colors.hover))))
                .child(icon(name, color))
                .child(label)
                .on_click(cx.listener(move |this, _, w, cx| this.switch_mode(active, w, cx)))
        };
        div()
            .flex()
            .flex_none()
            .h(px(34.))
            .mt(px(space::TIGHT))
            .p(px(space::INSET))
            .rounded(px(radius::ROW))
            .bg(rgba(colors.hover))
            .child(segment("mode-agent", "bot", "Agent", false))
            .child(segment("mode-editor", "files", "Editor", true))
    }

    pub(in crate::sidebar) fn file_tree(&self, side: Div, cx: &mut Context<Self>) -> Div {
        let browser = &self.editor;
        let count = browser.rows.len()
            + 1
            + usize::from(browser.naming.as_ref().is_some_and(|n| !n.rename));
        let rows = uniform_list(
            "files",
            count.div_ceil(2),
            cx.processor(move |this, range: std::ops::Range<usize>, w, cx| {
                range
                    .map(|pair| {
                        let start = pair * 2;
                        div()
                            .w_full()
                            .h(px(this.editor.row_height() * 2.))
                            .children(
                                (start..(start + 2).min(count)).map(|i| this.tree_row(i, w, cx)),
                            )
                    })
                    .collect()
            }),
        )
        .track_scroll(&browser.scroll)
        .pr(px(space::ICON_GAP))
        .w_full()
        .flex_1()
        .min_h_0()
        .mt(px(if browser.expanded.is_empty() {
            space::ICON_GAP
        } else {
            space::XL
        }));
        side.child(
            div()
                .id("file-tree")
                .test_support()
                .w_full()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .track_focus(&browser.focus)
                .on_key_down(cx.listener(Self::file_key))
                .child(focus_scroll("files-scroll", &browser.scroll, rows)),
        )
        .child(crate::scrollbar::bar(
            "files-scrollbar",
            &browser.scroll,
            crate::scrollbar::Style::Compact,
            cx,
        ))
    }

    fn tree_row(&self, i: usize, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if i == 0 {
            return div()
                .w_full()
                .h(px(self.editor.row_height()))
                .when(!self.editor.expanded.is_empty(), |el| {
                    el.relative().bottom(px(space::MD))
                })
                .child(self.item(0, w, cx))
                .into_any_element();
        }
        let mut row = i - 1;
        if let Some(n) = &self.editor.naming {
            if row == n.index {
                return self.name_field(n, cx).into_any_element();
            }
            if row > n.index && !n.rename {
                row -= 1;
            }
        }
        self.entry_row(row, w, cx).into_any_element()
    }

    fn entry_row(&self, i: usize, w: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let colors = self.colors();
        let browser = &self.editor;
        let Row {
            key,
            name,
            folder,
            ignored,
            chooser,
            status,
        } = &browser.rows[i];
        if *chooser {
            return self.tree_choice(key.0, i, w, cx).into_any_element();
        }
        let root = key.1.as_os_str().is_empty();
        let expanded = browser.expanded.contains(key);
        let color = match status {
            Some(gsp_core::FileStatus::New) => colors.file_status()[0],
            Some(gsp_core::FileStatus::Changed) => colors.file_status()[1],
            None if *ignored => colors.ended,
            None if root => colors.ink,
            None => colors.secondary,
        };
        let id = if root {
            format!("files-{}", key.0)
        } else {
            format!(
                "entry-{}-{}",
                key.0,
                key.1.to_string_lossy().replace('\\', "/")
            )
        };
        let indent = key.1.components().count() as f32;
        let focused = browser.focus.is_focused(w) && i == browser.selected;
        div()
            .id(SharedString::from(id))
            .test_support()
            .w_full()
            .h(px(browser.row_height()))
            .when(root && !browser.expanded.is_empty(), |el| {
                el.relative().bottom(px(space::XS))
            })
            .pl(px(space::MD + indent * space::ACTION_GAP))
            .pr(px(space::SM))
            .flex()
            .items_center()
            .gap(px(if root { space::ICON_GAP } else { space::SM }))
            .rounded(px(radius::ROW))
            .when(root, |el| el.font_weight(FontWeight::MEDIUM))
            .when(!root, |el| el.text_size(px(type_size::BODY)))
            .when(
                browser
                    .current()
                    .is_some_and(|tab| browser.matches(tab, key)),
                |el| el.bg(rgb(colors.selected)),
            )
            .when(focused && w.last_input_was_keyboard(), |el| {
                el.border_1().border_color(rgb(colors.chart))
            })
            .hover(move |s| s.bg(rgba(colors.hover)))
            .text_color(rgb(color))
            .when(!root, |el| {
                el.child(div().w(px(12.)).flex_none().when(*folder, |el| {
                    let name = if expanded {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    };
                    el.child(
                        svg()
                            .path(format!("icons/{name}.svg"))
                            .size(px(space::MD))
                            .text_color(rgb(colors.muted)),
                    )
                }))
            })
            .child(if root {
                let symbol = if expanded && key.0 != gsp_core::PLAYGROUND {
                    "folder-open"
                } else {
                    workspace_icon(key.0)
                };
                icon(symbol, color).into_any_element()
            } else {
                self.entry_icon(name, *folder, expanded)
                    .when(*ignored, |el| el.opacity(0.5))
                    .into_any_element()
            })
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseUpEvent, w, cx| {
                    this.editor.selected = i;
                    this.editor.focus.focus(w, cx);
                    this.entry_menu(event.position, w, cx);
                }),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                this.editor.focus.focus(w, cx);
                this.editor.selected = i;
                this.activate_entry(e.click_count() >= 2, w, cx);
            }))
            .into_any_element()
    }

    fn activate_entry(&mut self, keep: bool, w: &mut Window, cx: &mut Context<Self>) {
        let browser = &mut self.editor;
        let Some(row) = browser.rows.get(browser.selected) else {
            return;
        };
        if row.chooser {
            let id = row.key.0;
            self.choose_tree(id, w, cx);
            return;
        }
        if row.folder {
            if !browser.expanded.remove(&row.key) {
                browser.expanded.insert(row.key.clone());
            }
        } else if let Some(i) = browser
            .tabs
            .iter()
            .position(|t| browser.matches(t, &row.key))
        {
            self.select_tab(i, keep, w, cx);
            return;
        } else {
            let tab = Tab {
                key: row.key.clone(),
                tree: browser.tree(row.key.0).cloned(),
                preview: !keep,
                content: None,
                edits: Default::default(),
            };
            self.save_on_blur(w, cx);
            let browser = &mut self.editor;
            browser.current = if let Some(i) = browser.tabs.iter().position(|t| t.preview) {
                browser.tabs[i] = tab;
                i
            } else {
                let i = (browser.current + 1).min(browser.tabs.len());
                browser.tabs.insert(i, tab);
                i
            };
            browser.tab_scroll.scroll_to_item(browser.current);
            self.keep_tabs(cx);
        }
        self.refresh_files(w, cx);
        cx.notify();
    }

    fn entry_menu(&mut self, position: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        use super::super::menus::Target;
        let row = &self.editor.rows[self.editor.selected];
        let target = if row.key.1.as_os_str().is_empty() {
            Target::Workspace(row.key.0)
        } else {
            Target::File
        };
        self.open_menu(target, position, w, cx);
    }

    fn file_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let browser = &mut self.editor;
        if !browser.focus.is_focused(w) {
            return;
        }
        let i = browser.selected;
        let Some(row) = browser.rows.get(i) else {
            return;
        };
        let key = &event.keystroke;
        if key.key == "f10" && key.modifiers.shift {
            let list = browser.scroll.0.borrow().base_handle.clone();
            let y = list.offset().y + px((i + 2) as f32 * browser.row_height());
            self.entry_menu(list.bounds().origin + point(px(space::INDENT), y), w, cx);
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if key.modifiers != Modifiers::default() {
            return;
        }
        let last = browser.rows.len() - 1;
        let expanded = browser.expanded.contains(&row.key);
        let next = match event.keystroke.key.as_str() {
            "home" => 0,
            "end" => last,
            "down" => (i + 1).min(last),
            "up" => i.saturating_sub(1),
            "left" if row.chooser => i - 1,
            "left" if !expanded => browser.rows[..i]
                .iter()
                .rposition(|r| {
                    !r.chooser
                        && r.key.0 == row.key.0
                        && Some(r.key.1.as_path()) == row.key.1.parent()
                })
                .unwrap_or(i),
            "right" if expanded => browser
                .rows
                .get(i + 1)
                .filter(|r| {
                    r.key.0 == row.key.0 && (r.chooser || r.key.1.parent() == Some(&row.key.1))
                })
                .map_or(i, |_| i + 1),
            "right" if !row.folder => return,
            "enter" | "space" | "left" | "right" => {
                self.activate_entry(false, w, cx);
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        browser.selected = next;
        browser.reveal_row(next);
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
}

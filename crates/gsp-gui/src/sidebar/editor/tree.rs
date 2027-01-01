use super::super::view::{Keyboard, focus_scroll, icon, workspace_icon};
use super::{Desktop, Row, Tab};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{prelude::FluentBuilder, *};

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
        let rows = uniform_list(
            "files",
            browser.rows.len() + 1,
            cx.processor(|this, range: std::ops::Range<usize>, w, cx| {
                range
                    .map(|i| {
                        if i == 0 {
                            return div().w_full().child(this.item(0, w, cx)).into_any_element();
                        }
                        this.entry_row(i - 1, w, cx).into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(&browser.scroll)
        .w_full()
        .flex_1()
        .min_h_0()
        .mt(px(space::ICON_GAP));
        side.child(
            div()
                .id("file-tree")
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
            None => colors.ink,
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
        let symbol = if root && (!expanded || key.0 == gsp_core::PLAYGROUND) {
            workspace_icon(key.0)
        } else if *folder && expanded {
            "folder-open"
        } else if *folder {
            "folder"
        } else {
            "file"
        };
        let indent = key.1.components().count() as f32;
        let focused = browser.focus.is_focused(w) && i == browser.selected;
        div()
            .id(SharedString::from(id))
            .test_support()
            .w_full()
            .h(px(34.))
            .pl(px(space::MD + indent * space::ACTION_GAP))
            .pr(px(space::SM))
            .flex()
            .items_center()
            .gap(px(space::ICON_GAP))
            .rounded(px(radius::ROW))
            .when(root, |el| el.font_weight(FontWeight::MEDIUM))
            .when(!root, |el| el.text_size(px(type_size::DETAIL)))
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
                    el.child(icon(
                        if expanded {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        colors.muted,
                    ))
                }))
            })
            .child(icon(
                symbol,
                if root || *ignored {
                    color
                } else if *folder {
                    colors.lanes[2]
                } else {
                    colors.secondary
                },
            ))
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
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

    fn file_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let browser = &mut self.editor;
        if !browser.focus.is_focused(w) || event.keystroke.modifiers != Modifiers::default() {
            return;
        }
        let i = browser.selected;
        let Some(row) = browser.rows.get(i) else {
            return;
        };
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
        browser
            .scroll
            .scroll_to_item(next + 1, ScrollStrategy::Nearest);
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
}

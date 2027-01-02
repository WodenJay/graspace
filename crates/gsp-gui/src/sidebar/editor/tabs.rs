use super::super::chrome::client_area;
use super::{Browser, Desktop, Tab};
use crate::tokens::{space, type_size};
use gpui_kit::{prelude::FluentBuilder, *};
use std::path::PathBuf;

impl Browser {
    pub(in crate::sidebar) fn resize_tabs(&mut self, width: Pixels) {
        if self.tab_width != width {
            self.tab_width = width;
            self.tab_scroll.scroll_to_item(self.current);
        }
    }
}

impl Tab {
    pub(super) fn caption(&self) -> String {
        let path = &self.place.path;
        if path.is_absolute() {
            path.display().to_string()
        } else {
            path.to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/")
        }
    }
}

impl Desktop {
    pub(in crate::sidebar) fn step_tab(
        &mut self,
        backward: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let len = self.editor.tabs.len();
        let delta = if backward { len - 1 } else { 1 };
        self.select_tab((self.editor.current + delta) % len, false, w, cx);
    }

    pub(in crate::sidebar) fn close_current_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.close_tab(self.editor.current, w, cx);
    }

    fn close_tab(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let tab = &self.editor.tabs[i];
        if tab.edits.saving {
            return;
        }
        if tab.edits.dirty {
            self.ask_save(i, None, true, w, cx);
            return;
        }
        self.remove_tab(i, w, cx);
    }

    pub(super) fn remove_tab(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let browser = &mut self.editor;
        browser.tabs.remove(i);
        if i < browser.current || browser.current == browser.tabs.len() {
            browser.current = browser.current.saturating_sub(1);
        }
        browser.tab_scroll.scroll_to_item(browser.current);
        self.store_tabs(cx);
        self.pane_focus(cx).focus(w, cx);
        self.refresh_files(w, cx);
        cx.notify();
    }

    pub(super) fn select_tab(
        &mut self,
        i: usize,
        keep: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.current != i {
            self.save_on_blur(w, cx);
        }
        let browser = &mut self.editor;
        browser.current = i;
        if keep {
            browser.tabs[i].preview = false;
        }
        browser.tab_scroll.scroll_to_item(i);
        browser.content_focus(cx).focus(w, cx);
        self.keep_tabs(cx);
        cx.notify();
    }

    fn tab_parent(&self, tab: &Tab) -> PathBuf {
        let path = self.editor.absolute(&tab.place);
        path.parent().unwrap().to_owned()
    }

    fn tab_label(&self, tab: &Tab) -> String {
        let file = tab.place.path.file_name().unwrap_or_default();
        let name = file.to_string_lossy();
        let mut peers = self
            .editor
            .tabs
            .iter()
            .filter(|other| {
                !std::ptr::eq(*other, tab) && other.place.path.file_name() == Some(file)
            })
            .peekable();
        if peers.peek().is_none() {
            return name.into_owned();
        }
        if let Some(tree) = &tab.place.tree
            && peers.clone().all(|other| {
                other
                    .place
                    .tree
                    .as_ref()
                    .is_none_or(|t| t.name != tree.name)
            })
        {
            return format!("{name} — {}", tree.name);
        }
        let parent = self.tab_parent(tab);
        let folder = parent.file_name();
        if let Some(folder) = folder
            && !peers.any(|other| self.tab_parent(other).file_name() == Some(folder))
        {
            return format!("{name} — {}", folder.to_string_lossy());
        }
        format!("{name} — {}", parent.display())
    }

    pub(in crate::sidebar) fn file_tabs(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let colors = self.colors();
        let browser = &self.editor;
        div()
            .id("file-tabs")
            .flex()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .track_scroll(&browser.tab_scroll)
            .children(browser.tabs.iter().enumerate().map(|(i, tab)| {
                let active = i == browser.current;
                let name = self.tab_label(tab);
                let caption = tab.caption();
                client_area(div())
                    .id(SharedString::from(format!("tab-{name}")))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(name.clone())
                    .tooltip(move |w, cx| {
                        component::tooltip::Tooltip::new(caption.clone()).build(w, cx)
                    })
                    .group("file-tab")
                    .max_w(px(if tab.place.tree.is_some() { 390. } else { 300. }))
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .pl(px(space::ACTION_GAP))
                    .pr(px(space::SM))
                    .gap(px(space::SM))
                    .border_r_1()
                    .when(!active, |el| el.border_b_1())
                    .border_color(rgb(colors.edge))
                    .text_size(px(type_size::CONTROL))
                    .text_color(rgb(if active { colors.ink } else { colors.muted }))
                    .when(active, |el| {
                        el.bg(rgba(colors.hover)).child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .w_full()
                                .h(px(space::TIGHT))
                                .bg(rgb(colors.ink)),
                        )
                    })
                    .when(!active, |el| el.hover(move |s| s.bg(rgba(colors.hover))))
                    .child(
                        self.entry_icon(
                            &tab.place
                                .path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy(),
                            false,
                            false,
                        ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .when(tab.preview, |el| el.italic())
                            .id(SharedString::from(format!(
                                "{}-{name}",
                                if tab.edits.missing {
                                    "missing"
                                } else {
                                    "filename"
                                }
                            )))
                            .test_support()
                            .when(tab.edits.missing, |el| el.line_through())
                            .child(name.clone()),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.close_tab(i, w, cx);
                        }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("close-{name}")))
                            .test_support()
                            .role(Role::Button)
                            .aria_label(format!("Close {name}"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.close_tab(i, w, cx);
                            }))
                            .rounded(px(space::XS))
                            .hover(move |s| s.bg(rgba(colors.hover)))
                            .size(px(space::COMPACT_PAGE))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(!active && !tab.edits.dirty, |el| {
                                el.opacity(0.).group_hover("file-tab", |s| s.opacity(1.))
                            })
                            .when(tab.edits.dirty, |el| {
                                let (status, color) = if tab.edits.changed {
                                    ("conflict", colors.syntax()[2])
                                } else {
                                    ("dirty", colors.ink)
                                };
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("{status}-{name}")))
                                        .test_support()
                                        .size(px(space::SM))
                                        .rounded_full()
                                        .bg(rgb(color)),
                                )
                            })
                            .when(!tab.edits.dirty, |el| {
                                el.child(
                                    svg()
                                        .path("icons/x.svg")
                                        .size(px(type_size::LABEL))
                                        .text_color(rgb(colors.ink)),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                        this.select_tab(i, e.click_count() >= 2, w, cx)
                    }))
            }))
    }
}

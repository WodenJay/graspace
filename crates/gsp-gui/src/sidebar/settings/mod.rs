mod editor;
mod usage;

use super::{
    Command, Desktop, WIDTH,
    dropdown::dropdown,
    launch_choices::assign,
    settings_controls::{action, heading, picker, row, toggle},
    view::{Colors, Keyboard, line},
};
use crate::tokens::{radius, space, type_size};
use gpui_kit::{
    base::A11yDisabledExt,
    component::{Disableable, WindowExt, menu::PopupMenuItem},
    prelude::FluentBuilder,
    *,
};
use gsp_core::{ColorMode, Settings, Theme};

pub(super) fn system_light(window: &Window) -> bool {
    matches!(
        window.appearance(),
        WindowAppearance::Light | WindowAppearance::VibrantLight
    )
}

pub(super) fn set_theme(theme: Theme, cx: &mut App) {
    component::Theme::change(
        if theme.light() {
            component::ThemeMode::Light
        } else {
            component::ThemeMode::Dark
        },
        None,
        cx,
    );
    let colors = Colors::for_theme(theme);
    component::Theme::update(cx, |ui| {
        ui.font_family = crate::tokens::FONT.into();
        super::editor::syntax(ui, colors);
        ui.foreground = rgb(colors.ink).into();
        ui.muted_foreground = rgb(colors.muted).into();
        ui.background = rgb(colors.pane).into();
        ui.popover = rgb(colors.surface).into();
        ui.overlay = rgba(crate::tokens::SCRIM).into();
        ui.popover_foreground = ui.foreground;
        ui.accent = rgb(colors.menu_highlight).into();
        ui.radius = px(radius::POPOVER);
        ui.accent_foreground = ui.foreground;
        ui.primary = ui.foreground;
        ui.primary_foreground = ui.background;
        ui.ring = rgb(colors.done).into();
        ui.border = rgb(colors.selected).into();
        ui.danger = rgb(colors.danger).into();
        ui.success = rgb(colors.ready).into();
        ui.input = ui.border;
        ui.caret = ui.foreground;
        // The diff paints its hunk headers over muted and tints changed rows
        // with 12% of the status colors.
        ui.muted = ui.background;
        if theme == Theme::Dark {
            ui.danger.a = 0.76;
            ui.success.a = 0.93;
        }
        ui.button = ui.popover;
        ui.button_foreground = ui.foreground;
        ui.button_hover = ui.accent;
        ui.button_active = ui.accent;
        ui.button_secondary = ui.accent;
        ui.button_secondary_foreground = ui.foreground;
        ui.button_secondary_hover = ui.popover;
        ui.button_secondary_active = ui.popover;
        ui.button_primary = ui.primary;
        ui.button_primary_foreground = ui.primary_foreground;
        ui.button_primary_hover = rgb(colors.secondary).into();
        ui.button_primary_active = ui.button_primary_hover;

        ui.list_active = ui.accent;
        ui.list_hover = ui.accent;
    });
    let bar = &mut base::Theme::global_mut(cx).scrollbar;
    *bar = bar.clone().with_motion(
        bar.motion()
            .with_idle(std::time::Duration::from_millis(1100)),
    );
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    General,
    Appearance,
    Editor,
    Usage,
    Updates,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Editor => "Editor",
            Self::Usage => "Usage",
            Self::Updates => "Updates",
        }
    }
}

const SECTIONS: [(Section, &str, &str); 5] = [
    (Section::General, "general", "sliders-horizontal"),
    (Section::Appearance, "appearance", "palette"),
    (Section::Editor, "editor", "square-pen"),
    (Section::Usage, "usage", "chart-column"),
    (Section::Updates, "updates", "refresh-cw"),
];

const MODES: [(&str, &str, ColorMode); 3] = [
    ("theme-system", "System", ColorMode::System),
    ("theme-light", "Light", ColorMode::Light),
    ("theme-dark", "Dark", ColorMode::Dark),
];

pub(super) struct Page {
    section: Section,
    usage: Option<usage::Dashboard>,
    scroll: ScrollHandle,
    back: FocusHandle,
    sections: [FocusHandle; SECTIONS.len()],
    modes: [FocusHandle; MODES.len()],
    return_to_sidebar: bool,
    shell_missing: bool,
}

fn preview(theme: Theme) -> Div {
    let colors = Colors::for_theme(theme);
    let line = |width, color| {
        div()
            .w(relative(width))
            .h(px(space::INSET))
            .rounded_full()
            .bg(color)
    };
    let muted = rgb(colors.muted).opacity(0.47);
    div()
        .flex_1()
        .flex()
        .bg(rgb(colors.pane))
        .child(div().w(relative(0.32)).bg(rgb(colors.side)))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .justify_center()
                .px(px(space::COMPACT))
                .gap(px(space::COMPACT))
                .child(line(0.8, rgb(colors.done)))
                .child(line(1., muted))
                .child(line(0.6, muted))
                .child(line(0.75, rgb(colors.ready))),
        )
}

fn group(colors: Colors) -> Div {
    div()
        .flex()
        .items_center()
        .rounded_full()
        .bg(rgba(colors.hover))
        .border_1()
        .border_color(rgb(colors.selected))
        .p(px(space::HAIRLINE))
}

pub(super) fn nav_width(window: &Window) -> f32 {
    if window.viewport_size().width >= px(800.) {
        WIDTH
    } else if cfg!(target_os = "macos") {
        208.
    } else {
        168.
    }
}

impl Desktop {
    pub(super) fn refresh_theme(&mut self, old: Theme, cx: &mut Context<Self>) {
        let theme = self.settings.active_theme(self.system_light);
        if old == theme {
            return;
        }
        base::apply_system_reduce_motion(cx);
        self.theme_fade =
            (!cx.reduce_motion()).then(|| (old.palette().pane, std::time::Instant::now()));
        set_theme(theme, cx);
        if let Some(pane) = &self.pane {
            pane.read(cx).set_theme(theme);
        }
        cx.notify();
    }

    fn change(
        &mut self,
        edit: impl FnOnce(&mut Settings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.send(Command::Edit(Box::new(edit)), cx);
    }

    /// Takes effect only once the daemon has saved it.
    pub(super) fn apply_settings(
        &mut self,
        next: Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = self.settings.active_theme(self.system_light);
        if let Some(pane) = &self.pane {
            pane.update(cx, |pane, cx| {
                pane.apply_settings(&self.settings, &next, cx)
            });
        }
        self.apply_editor_settings(&next, window, cx);
        self.settings = next;
        self.check_shell();
        self.refresh_theme(old, cx);
        cx.notify();
        cx.refresh_windows();
    }

    pub(super) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.close_all_dialogs(cx);
        self.send(Command::Quit { confirmed: false }, cx);
    }

    pub(super) fn confirm_quit(
        &mut self,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let noun = if count == 1 { "task" } else { "tasks" };
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let view = view.clone();
            dialog
                .bg(component::Theme::global(cx).popover)
                .rounded(px(radius::DIALOG))
                .confirm()
                .entrance(component::dialog::DialogEntrance::FadeSlide)
                .centered()
                .width(px(402.))
                .close_button(false)
                .title("Quit Graspace?")
                .child(format!("{count} running {noun} will stop."))
                .ok_variant(component::button::ButtonVariant::Secondary)
                .ok_text("Quit All")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.send(Command::Quit { confirmed: true }, cx)
                    });
                    true
                })
        });
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choices.refresh();
        let focus = || cx.focus_handle().tab_index(0).tab_stop(true);
        let back = focus();
        let sections = std::array::from_fn(|_| focus());
        let modes = std::array::from_fn(|_| focus());
        back.focus(window, cx);
        let page = Page {
            usage: None,
            section: if self.ready_version().is_some() {
                Section::Updates
            } else {
                Section::General
            },
            scroll: ScrollHandle::new(),
            back,
            sections,
            modes,
            return_to_sidebar: window.last_input_was_keyboard(),
            shell_missing: false,
        };
        self.sidebar.open_settings(page);
        self.check_shell();
        cx.notify();
    }

    /// Kept out of rendering, which must not wait for the disk.
    pub(super) fn check_shell(&mut self) {
        if let Some(page) = self.sidebar.settings_mut() {
            let shell = self.settings.shell.as_ref();
            page.shell_missing = shell.is_some_and(|p| !gsp_daemon::executable(p));
        }
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.sidebar.close_settings() {
            self.commands.dismiss_error();
            if page.return_to_sidebar {
                self.settings_focus.focus(window, cx);
            } else {
                self.pane_focus(cx).focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn render_settings(
        &self,
        root: Div,
        page: &Page,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let colors = self.colors();
        let compact = window.viewport_size().width < px(800.);
        let mut nav = div()
            .w(px(nav_width(window)))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(colors.side))
            .border_r_1()
            .border_color(rgb(colors.edge))
            .px(px(space::SM))
            .pt(px(space::NAV_TOP))
            .child(
                line("arrow-left", "Back to app", colors.secondary)
                    .id("back-to-app")
                    .track_focus(&page.back)
                    .keyboard(colors)
                    .text_color(rgb(colors.secondary))
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .mb(px(space::LG))
                    .on_click(cx.listener(|this, _, w, cx| this.close_settings(w, cx))),
            );
        for ((section, id, icon), focus) in SECTIONS.into_iter().zip(&page.sections) {
            let title = section.title();
            let selected = page.section == section;
            let color = if selected {
                colors.ink
            } else {
                colors.secondary
            };
            nav = nav.child(
                line(icon, title, color)
                    .id(id)
                    .keyboard(colors)
                    .test_support()
                    .track_focus(focus)
                    .role(Role::Button)
                    .aria_label(title)
                    .when(
                        section == Section::Updates && self.ready_version().is_some(),
                        |el| {
                            el.aria_label("Updates, update ready")
                                .child(self.update_dot())
                        },
                    )
                    .text_color(rgb(color))
                    .when(selected, |el| {
                        el.bg(rgb(colors.selected)).font_weight(FontWeight::MEDIUM)
                    })
                    .when(!selected, |el| {
                        el.hover(move |el| el.bg(rgba(colors.hover)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(page) = this.sidebar.settings_mut() {
                            if page.section != section {
                                page.usage = (section == Section::Usage).then(|| {
                                    usage::Dashboard::start(this.client.clone(), window, cx)
                                });
                                page.section = section;
                                page.scroll.set_offset(Default::default());
                            }
                            cx.notify();
                        }
                    })),
            );
        }
        let (subtitle, rows) = match page.section {
            Section::General => (
                "Choose how sessions start and when to get notified",
                self.general(cx),
            ),
            Section::Appearance => (
                "Choose the colors and fonts you see in the app",
                self.appearance(page, cx),
            ),
            Section::Editor => ("", self.editor_settings(cx)),
            Section::Usage => (
                "Conversations on this computer, including those started outside Graspace",
                page.usage.as_ref().unwrap().render(self, window, cx),
            ),
            Section::Updates => (
                "Check for new versions and choose how to get them",
                self.updates(cx),
            ),
        };
        let scroll = page
            .usage
            .as_ref()
            .map_or(&page.scroll, |usage| &usage.scroll);
        let content = div()
            .id(if page.section == Section::Usage {
                "usage-content"
            } else {
                "settings-content"
            })
            .track_scroll(scroll)
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .px(px(if compact {
                space::COMPACT_PAGE
            } else {
                space::PAGE_X
            }))
            .py(px(if page.section == Section::Editor && !compact {
                space::INDENT
            } else if compact || window.viewport_size().height < px(800.) {
                space::XL
            } else {
                space::PAGE_Y
            }))
            .child(
                div()
                    .w_full()
                    .max_w(px(if page.section == Section::Editor {
                        862.
                    } else {
                        756.
                    }))
                    .when(page.section == Section::Editor && !compact, |el| {
                        el.mr(px(space::LG))
                    })
                    .flex_none()
                    .child(
                        div()
                            .text_size(px(type_size::TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .when(!subtitle.is_empty(), |el| el.mb(px(space::XS)))
                            .child(page.section.title()),
                    )
                    .when(!subtitle.is_empty(), |el| {
                        el.child(
                            div()
                                .text_color(rgb(colors.secondary))
                                .child(subtitle.to_owned()),
                        )
                    })
                    .child(rows)
                    .when_some(self.error(), |el, message| {
                        el.child(div().mt(px(space::LG)).child(message))
                    }),
            );
        root.on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.modifiers != Modifiers::default() {
                return;
            }
            if let Some(page) = this.sidebar.settings().and_then(|p| p.usage.as_ref())
                && matches!(event.keystroke.key.as_str(), "pageup" | "pagedown")
            {
                let step = window.viewport_size().height * 0.75;
                let mut offset = page.scroll.offset();
                offset.y += if event.keystroke.key == "pageup" {
                    step
                } else {
                    -step
                };
                page.scroll.set_offset(offset);
                cx.notify();
                cx.stop_propagation();
            }
            if event.keystroke.key == "escape" {
                this.close_settings(window, cx);
                cx.stop_propagation();
            }
        }))
        .child(nav)
        .child(super::view::focus_scroll(
            "settings-scroll",
            scroll,
            content,
        ))
        .child(crate::scrollbar::bar(
            "settings-scrollbar",
            scroll,
            crate::scrollbar::Style::Regular,
            cx,
        ))
    }

    fn session_picker(&self, slot: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let buttons = self.launch_buttons();
        let selected = buttons.get(slot).copied();
        let (id, menu_id) = if slot == 0 {
            ("default-session", "default-menu")
        } else {
            ("second-session", "second-menu")
        };
        let label = selected.map_or("—", |choice| choice.label);
        dropdown(
            menu_id,
            picker(self.colors(), id, label.into(), None).disabled(selected.is_none()),
            move |mut menu, _, cx| {
                for choice in view.read(cx).choices.all() {
                    let view = view.clone();
                    let shown = buttons.clone();
                    menu = menu.item(
                        PopupMenuItem::new(choice.label)
                            .checked(selected == Some(choice))
                            .on_click(move |_, _, cx| {
                                let shown = shown.clone();
                                view.update(cx, |this, cx| {
                                    this.change(
                                        move |s| assign(&mut s.new_buttons, slot, choice, &shown),
                                        cx,
                                    )
                                })
                            }),
                    );
                }
                menu
            },
        )
    }

    pub(super) fn change_playground_folder(&mut self, cx: &mut Context<Self>) {
        self.choose_folder(
            |path| Command::Organize(gsp_core::Organize::SetPlaygroundDirectory(path)),
            cx,
        );
    }

    fn general(&self, cx: &Context<Self>) -> Div {
        let colors = self.colors();
        let path = super::workspace_label(&self.sidebar.workspace(gsp_core::PLAYGROUND).directory);
        let desktop_label = "Desktop notifications";
        let sound_label = "Notification sounds";
        let notifications = div().id(desktop_label).test_support().child(
            toggle(colors, "notify", desktop_label)
                .checked(self.settings.notifications)
                .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                    let enabled = *enabled;
                    this.change(move |s| s.notifications = enabled, cx)
                })),
        );
        let sounds = div().id(sound_label).test_support().child(
            toggle(colors, "sounds", sound_label)
                .checked(self.settings.notification_sounds)
                .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                    let enabled = *enabled;
                    this.change(move |s| s.notification_sounds = enabled, cx)
                })),
        );
        div()
            .child(heading(colors, "Sessions"))
            .child(row(
                colors,
                "First choice",
                div(),
                self.session_picker(0, cx),
            ))
            .child(row(
                colors,
                "Second choice",
                div(),
                self.session_picker(1, cx),
            ))
            .child(row(
                colors,
                "Shell",
                "The program to run in new terminals",
                self.shell_picker(cx),
            ))
            .child(row(
                colors,
                "Playground folder",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space::TIGHT))
                    .child("Only new Playground sessions start here")
                    .child(
                        div()
                            .id("playground-path")
                            .truncate()
                            .child(path.clone())
                            .tooltip(move |w, cx| {
                                component::tooltip::Tooltip::new(path.clone()).build(w, cx)
                            }),
                    ),
                div().id("change-playground").test_support().child(
                    action("choose-folder", "Change folder…")
                        .on_click(cx.listener(|this, _, _, cx| this.change_playground_folder(cx))),
                ),
            ))
            .child(row(
                colors,
                "Copy on select",
                div(),
                div().id("copy-on-select").test_support().child(
                    toggle(colors, "copy-selection", "Copy on select")
                        .checked(self.settings.copy_on_select)
                        .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                            let enabled = *enabled;
                            this.change(move |s| s.copy_on_select = enabled, cx)
                        })),
                ),
            ))
            .child(heading(colors, "Application"))
            .child(row(
                colors,
                desktop_label,
                "When an agent finishes or needs approval while you’re away",
                notifications,
            ))
            .child(row(
                colors,
                sound_label,
                "When an agent finishes or needs approval, even while you’re watching",
                sounds,
            ))
            .child(row(
                colors,
                "Quit Graspace",
                "Stop all running sessions and close the app",
                div().id("quit").test_support().child(
                    action("quit-all", "Quit All")
                        .on_click(cx.listener(|this, _, window, cx| this.quit(window, cx))),
                ),
            ))
    }

    fn shell_picker(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let label = |path: &Option<std::path::PathBuf>| {
            path.as_ref()
                .and_then(|p| p.file_name())
                .map_or_else(|| "Default".into(), |p| p.to_string_lossy().into_owned())
        };
        let missing = self.sidebar.settings().is_some_and(|p| p.shell_missing);
        let mut current = label(&self.settings.shell);
        if missing {
            current.push_str(" (Missing)");
        }
        dropdown(
            "shell-menu",
            picker(self.colors(), "shell", current.clone(), None),
            move |mut menu, _, cx| {
                let this = view.read(cx);
                for path in std::iter::once(None).chain(this.shells.iter().cloned().map(Some)) {
                    let view = view.clone();
                    let chosen = path == this.settings.shell;
                    let name = if chosen {
                        current.clone()
                    } else {
                        label(&path)
                    };
                    menu = menu.item(PopupMenuItem::new(name).checked(chosen).on_click(
                        move |_, _, cx| {
                            let path = path.clone();
                            view.update(cx, |this, cx| this.change(move |s| s.shell = path, cx))
                        },
                    ));
                }
                let view = view.clone();
                menu.scrollable(true).separator().item(
                    PopupMenuItem::new("Custom path...").on_click(move |_, _, cx| {
                        let path = crate::effects::pick_file(cx);
                        let view = view.clone();
                        cx.spawn(async move |cx| {
                            if let Some(path) = path.await {
                                view.update(cx, |this, cx| {
                                    this.change(move |s| s.shell = Some(path), cx)
                                });
                            }
                        })
                        .detach();
                    }),
                )
            },
        )
    }

    fn theme_picker(&self, theme: Theme, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let (id, menu_id) = if theme.light() {
            ("light-palette", "light-menu")
        } else {
            ("dark-palette", "dark-menu")
        };
        dropdown(
            menu_id,
            picker(self.colors(), id, theme.name().into(), Some(theme)),
            move |mut menu, _, _| {
                for item in Theme::ALL
                    .into_iter()
                    .filter(|t| t.light() == theme.light())
                {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(item.name())
                            .checked(item == theme)
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    this.change(
                                        move |s| {
                                            if item.light() {
                                                s.light_theme = item
                                            } else {
                                                s.dark_theme = item
                                            }
                                        },
                                        cx,
                                    )
                                })
                            }),
                    );
                }
                menu.scrollable(true)
            },
        )
    }

    fn appearance(&self, page: &Page, cx: &Context<Self>) -> Div {
        let colors = self.colors();
        let mut mode = div().flex().flex_wrap().gap(px(space::ACTION_GAP));
        for ((id, label, value), focus) in MODES.into_iter().zip(&page.modes) {
            let active = self.settings.color_mode == value;
            let thumb = div()
                .flex()
                .w(px(88.))
                .h(px(60.))
                .overflow_hidden()
                .rounded(px(radius::ROW))
                .border_1()
                .border_color(rgb(colors.edge))
                .when(value != ColorMode::Dark, |el| {
                    el.child(preview(self.settings.light_theme))
                })
                .when(value != ColorMode::Light, |el| {
                    el.child(preview(self.settings.dark_theme))
                });
            mode = mode.child(
                div()
                    .id(id)
                    .keyboard(colors)
                    .test_support()
                    .track_focus(focus)
                    .role(Role::Button)
                    .aria_label(label)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(space::XS))
                    .text_size(px(type_size::LABEL))
                    .text_color(rgb(if active { colors.ink } else { colors.muted }))
                    .hover(move |el| el.text_color(rgb(colors.ink)))
                    .child(
                        div()
                            .p(px(space::TIGHT))
                            .border_2()
                            .border_color(rgb(if active { colors.done } else { colors.pane }))
                            .rounded(px(radius::POPOVER))
                            .child(thumb),
                    )
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change(move |s| s.color_mode = value, cx)
                    }))
                    .a11y_disabled(false),
            );
        }
        let size = self.font_size(false, cx);
        div()
            .child(heading(colors, "Theme"))
            .child(row(
                colors,
                "Color mode",
                "Use light or dark colors, or follow your system",
                mode,
            ))
            .child(row(
                colors,
                "Dark theme",
                "Used when the app is dark",
                self.theme_picker(self.settings.dark_theme, cx),
            ))
            .child(row(
                colors,
                "Light theme",
                "Used when the app is light",
                self.theme_picker(self.settings.light_theme, cx),
            ))
            .child(heading(colors, "Terminal"))
            .child(row(
                colors,
                "Font",
                "Icons missing from a font come from the included Nerd Font",
                self.font_picker(false, cx),
            ))
            .child(row(colors, "Font size", "Text size inside sessions", size))
            .child(self.font_sample())
    }

    fn font_size(&self, editor: bool, cx: &Context<Self>) -> Div {
        let (smaller, larger, current) = if editor {
            (
                "editor-smaller",
                "editor-larger",
                self.settings.editor_font_size,
            )
        } else {
            ("smaller", "larger", self.settings.font_size)
        };
        let step = |id: &'static str, symbol, label: &'static str, delta: i8| {
            use component::{
                Disableable,
                button::{Button, ButtonVariants},
            };
            let resize = move |size: u8| size.saturating_add_signed(delta).clamp(8, 32);
            let path = format!("icons/{symbol}.svg");
            let button = Button::new(id).ghost().rounded_full();
            let button = if editor {
                button.w(px(34.)).h(px(28.)).child(
                    svg()
                        .path(path)
                        .size(px(space::ICON_GAP))
                        .text_color(rgb(self.colors().secondary)),
                )
            } else {
                button
                    .size(px(26.))
                    .icon(component::Icon::default().path(path))
            };
            button
                .accessibility_label(label)
                .disabled(resize(current) == current)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change(
                        move |s| {
                            let size = if editor {
                                &mut s.editor_font_size
                            } else {
                                &mut s.font_size
                            };
                            *size = resize(*size);
                        },
                        cx,
                    )
                }))
        };
        group(self.colors())
            .child(step(smaller, "minus", "Decrease font size", -1))
            .child(
                div()
                    .w(px(35.))
                    .when(editor, |el| el.text_color(rgb(self.colors().secondary)))
                    .text_center()
                    .child(current.to_string()),
            )
            .child(step(larger, "plus", "Increase font size", 1))
    }

    fn font_sample(&self) -> Div {
        let palette = self.settings.active_theme(self.system_light).palette();
        let word = |label: &'static str, index: usize| {
            div().text_color(rgb(palette.ansi[index])).child(label)
        };
        div()
            .mt(px(space::LG))
            .p(px(space::LG))
            .rounded(px(radius::ROW))
            .border_1()
            .border_color(rgb(self.colors().edge))
            .font_family(self.settings.font.clone())
            .text_size(px(self.settings.font_size as f32))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(space::SM))
                    .child(word("~/graspace", 4))
                    .child(word("main", 5)),
            )
            .child("cargo test")
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(space::SM))
                    .child(word("error", 1))
                    .child(word("warning", 3))
                    .child(word("ok", 2))
                    .child(word("info", 6))
                    .child(word("debug", 4))
                    .child(word("trace", 5)),
            )
    }

    fn font_picker(&self, editor: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let (id, selected) = if editor {
            ("editor-font", self.settings.editor_font.clone())
        } else {
            ("font", self.settings.font.clone())
        };
        dropdown(
            "font-menu",
            picker(self.colors(), id, selected.clone(), None).when(editor, |el| {
                el.h(px(32.))
                    .w(px(246.))
                    .font_weight(FontWeight::MEDIUM)
                    .px(px(space::XS))
                    .text_size(px(type_size::BODY))
                    .bg(rgb(self.colors().surface))
            }),
            move |mut menu, window, cx| {
                for name in crate::fonts::families(window, cx) {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(selected == name)
                            .on_click(move |_, _, cx| {
                                let name = name.clone();
                                view.update(cx, |this, cx| {
                                    this.change(
                                        move |s| {
                                            if editor {
                                                s.editor_font = name
                                            } else {
                                                s.font = name
                                            }
                                        },
                                        cx,
                                    )
                                })
                            }),
                    );
                }
                menu.scrollable(true)
            },
        )
    }
}

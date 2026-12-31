use super::{
    Desktop, Kind, WIDTH,
    dropdown::dropdown,
    view::{Colors, Keyboard, line},
};
use gpui_kit::{
    component::{Disableable, Icon, WindowExt, button::Button, menu::PopupMenuItem},
    prelude::FluentBuilder,
    *,
};
use gsp_core::{Scheme, Settings, Theme, UpdateStatus, Updates, VERSION};
use std::time::Duration;

pub fn set_theme(theme: Theme, cx: &mut App) {
    component::Theme::change(
        match theme {
            Theme::Dark => component::ThemeMode::Dark,
            Theme::Light => component::ThemeMode::Light,
        },
        None,
        cx,
    );
    let colors = Colors::for_theme(theme);
    component::Theme::update(cx, |ui| {
        ui.font_family = "Geist".into();
        ui.foreground = rgb(colors.ink).into();
        ui.muted_foreground = rgb(colors.muted).into();
        ui.background = rgb(colors.pane).into();
        ui.popover = rgb(colors.surface).into();
        ui.popover_foreground = ui.foreground;
        ui.accent = rgb(colors.selected).into();
        ui.accent_foreground = ui.foreground;
        ui.primary = ui.foreground;
        ui.primary_foreground = ui.background;
        ui.ring = rgb(colors.done).into();
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    General,
    Appearance,
    Updates,
}

pub(super) struct Page {
    section: Section,
    back: FocusHandle,
    return_to_sidebar: bool,
}

fn picker(id: &'static str, label: String) -> Button {
    Button::new(id)
        .label(label)
        .icon(Icon::default().path("icons/chevron-down.svg"))
        .max_w(px(290.))
}

fn row(colors: Colors, label: impl IntoElement, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .py_2()
        .min_h(px(58.))
        .border_b_1()
        .border_color(rgb(colors.edge))
        .child(label)
        .child(control)
}

fn group(colors: Colors) -> Div {
    div()
        .flex()
        .items_center()
        .rounded(px(9.))
        .bg(rgba(colors.hover))
        .border_1()
        .border_color(rgb(colors.selected))
        .p(px(1.))
}

impl Desktop {
    fn change(&mut self, edit: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let mut next = self.settings.clone();
        edit(&mut next);
        self.save_error = self.preferences.set_settings(&next).is_err();
        if !self.save_error {
            if next.theme != self.settings.theme {
                set_theme(next.theme, cx);
            }
            if let Some(pane) = &self.pane {
                pane.update(cx, |pane, cx| {
                    pane.apply_settings(&self.settings, &next, cx)
                });
            }
            self.settings = next;
        }
        cx.notify();
        cx.refresh_windows();
    }

    pub(super) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.close_all_dialogs(cx);
        let count = match self.preferences.request_quit() {
            Ok(0) => return cx.quit(),
            Ok(n) => n,
            Err(e) => {
                eprintln!("Quit failed: {e}");
                self.error = Some("Could not quit Graspace. Try again.".into());
                cx.notify();
                return;
            }
        };
        let noun = if count == 1 { "task" } else { "tasks" };
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let view = view.clone();
            dialog
                .bg(component::Theme::global(cx).popover)
                .rounded(px(16.))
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
                    let _ = view.update(cx, |this, cx| match this.preferences.quit_all() {
                        Ok(()) => cx.quit(),
                        Err(e) => {
                            eprintln!("Quit failed: {e}");
                            this.error = Some("Could not quit Graspace. Try again.".into());
                            cx.notify();
                        }
                    });
                    true
                })
        });
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = cx.focus_handle().tab_index(0).tab_stop(true);
        back.focus(window, cx);
        self.settings_page = Some(Page {
            section: if self.ready_version().is_some() {
                Section::Updates
            } else {
                Section::General
            },
            back,
            return_to_sidebar: window.last_input_was_keyboard(),
        });
        self.update_viewing(window);
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.settings_page.take() {
            if page.return_to_sidebar {
                self.settings_focus.focus(window, cx);
            } else {
                self.pane_focus(cx).focus(window, cx);
            }
            self.update_viewing(window);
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
            .w(px(if compact { 168. } else { WIDTH }))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(rgb(colors.side))
            .border_r_1()
            .border_color(rgb(colors.edge))
            .px(px(8.))
            .pt(px(9.))
            .child(
                line("arrow-left", "Back to app", colors.secondary)
                    .id("back-to-app")
                    .track_focus(&page.back)
                    .keyboard(colors)
                    .text_color(rgb(colors.secondary))
                    .cursor_pointer()
                    .hover(move |el| el.bg(rgba(colors.hover)))
                    .mb(px(16.))
                    .on_click(cx.listener(|this, _, w, cx| this.close_settings(w, cx))),
            );
        for (section, id, icon, title) in [
            (Section::General, "general", "sliders-horizontal", "General"),
            (Section::Appearance, "appearance", "palette", "Appearance"),
            (Section::Updates, "updates", "refresh-cw", "Updates"),
        ] {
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
                    .cursor_pointer()
                    .when(selected, |el| {
                        el.bg(rgb(colors.selected)).font_weight(FontWeight::MEDIUM)
                    })
                    .when(!selected, |el| {
                        el.hover(move |el| el.bg(rgba(colors.hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings_page {
                            page.section = section;
                            cx.notify();
                        }
                    })),
            );
        }
        let (title, rows) = match page.section {
            Section::General => ("General", self.general(cx)),
            Section::Appearance => ("Appearance", self.appearance(cx)),
            Section::Updates => ("Updates", self.updates(cx)),
        };
        let content = div()
            .id("settings-content")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .px(px(if compact { 20. } else { 44. }))
            .py(px(if compact { 24. } else { 64. }))
            .child(
                div()
                    .w_full()
                    .max_w(px(756.))
                    .flex_none()
                    .child(
                        div()
                            .text_size(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .mb_4()
                            .child(title),
                    )
                    .child(rows)
                    .when(self.save_error, |el| {
                        el.child(div().mt_4().child("Could not save settings. Try again."))
                    })
                    .when_some(self.error.clone(), |el, message| {
                        el.child(div().mt_4().child(message))
                    }),
            );
        root.on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" && event.keystroke.modifiers == Modifiers::default()
            {
                this.close_settings(window, cx);
                cx.stop_propagation();
            }
        }))
        .child(nav)
        .child(content)
    }

    fn choice(
        &self,
        id: &'static str,
        label: &'static str,
        active: bool,
        change: impl Fn(&mut Settings) + 'static,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let colors = self.colors();
        div()
            .id(id)
            .keyboard(colors)
            .test_support()
            .cursor_pointer()
            .px(px(13.))
            .h(px(26.))
            .flex()
            .items_center()
            .rounded(px(7.))
            .when(active, |el| el.bg(rgb(colors.selected)))
            .hover(move |el| el.bg(rgb(colors.selected)))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| this.change(&change, cx)))
    }

    fn general(&self, cx: &Context<Self>) -> Div {
        let colors = self.colors();
        let buttons = group(colors)
            .when(self.has_agent, |group| {
                group.child(self.choice(
                    "prefer-agent",
                    gsp_agents::DEFAULT.name(),
                    self.new_button() == Kind::Agent,
                    |s| s.new_button = Kind::Agent,
                    cx,
                ))
            })
            .child(self.choice(
                "prefer-terminal",
                "Terminal",
                self.new_button() == Kind::Terminal,
                |s| s.new_button = Kind::Terminal,
                cx,
            ));
        let notifications = div().id("notifications").test_support().child(
            component::switch::Switch::new("notify")
                .accessibility_label("Notifications")
                .color(rgb(colors.done))
                .checked(self.settings.notifications)
                .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                    this.change(|s| s.notifications = *enabled, cx)
                })),
        );
        div()
            .child(row(colors, "New button opens", buttons))
            .child(row(colors, "Shell", self.shell_picker(cx)))
            .child(
                row(
                    colors,
                    div().child("Notifications").child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(colors.muted))
                            .child("When a session finishes or needs you"),
                    ),
                    notifications,
                )
                .min_h(px(64.)),
            )
            .child(
                div().flex().justify_end().pt(px(14.)).child(
                    div().id("quit").test_support().child(
                        Button::new("quit-all")
                            .label("Quit All")
                            .on_click(cx.listener(|this, _, window, cx| this.quit(window, cx))),
                    ),
                ),
            )
    }

    fn shell_picker(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let label = |path: &Option<std::path::PathBuf>| {
            path.as_ref()
                .and_then(|p| p.file_name())
                .map_or_else(|| "Default".into(), |p| p.to_string_lossy().into_owned())
        };
        dropdown(
            "shell-menu",
            picker("shell", label(&self.settings.shell)),
            move |mut menu, _, cx| {
                let this = view.read(cx);
                for path in std::iter::once(None).chain(this.shells.iter().cloned().map(Some)) {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(&path))
                            .checked(path == this.settings.shell)
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    this.change(|s| s.shell = path.clone(), cx)
                                })
                            }),
                    );
                }
                let view = view.clone();
                menu.scrollable(true).separator().item(
                    PopupMenuItem::new("Custom path...").on_click(move |_, _, cx| {
                        let paths = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: false,
                            prompt: None,
                        });
                        let view = view.clone();
                        cx.spawn(async move |cx| {
                            if let Ok(Ok(Some(mut paths))) = paths.await
                                && let Some(path) = paths.pop()
                            {
                                view.update(cx, |this, cx| {
                                    this.change(|s| s.shell = Some(path), cx)
                                });
                            }
                        })
                        .detach();
                    }),
                )
            },
        )
    }

    fn appearance(&self, cx: &Context<Self>) -> Div {
        let colors = self.colors();
        let light = self.settings.theme == Theme::Light;
        let theme = group(colors)
            .child(self.choice("theme-dark", "Dark", !light, |s| s.theme = Theme::Dark, cx))
            .child(self.choice(
                "theme-light",
                "Light",
                light,
                |s| s.theme = Theme::Light,
                cx,
            ));
        let mut scheme = group(colors);
        for (id, label, value) in [
            ("follow", "Follow theme", Scheme::FollowTheme),
            ("scheme-dark", "Dark", Scheme::Dark),
            ("scheme-light", "Light", Scheme::Light),
        ] {
            scheme = scheme.child(self.choice(
                id,
                label,
                self.settings.scheme == value,
                move |s| s.scheme = value,
                cx,
            ));
        }
        let size = group(colors)
            .child(self.choice(
                "smaller",
                "−",
                false,
                |s| s.font_size = (s.font_size - 1).max(8),
                cx,
            ))
            .child(
                div()
                    .w(px(35.))
                    .text_center()
                    .child(self.settings.font_size.to_string()),
            )
            .child(self.choice(
                "larger",
                "+",
                false,
                |s| s.font_size = (s.font_size + 1).min(32),
                cx,
            ));
        div()
            .child(row(colors, "Theme", theme))
            .child(row(colors, "Color scheme", scheme))
            .child(row(colors, "Font", self.font_picker(cx)))
            .child(row(colors, "Font size", size))
    }

    pub(super) fn show_updates(&mut self, state: Option<Updates>, cx: &mut Context<Self>) {
        self.updates = state;
        let client = self.preferences.clone();
        // Replacing the task after an action also discards any older snapshot in flight.
        self.update_poll = Some(cx.spawn(async move |desktop, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let client = client.clone();
                let next = cx
                    .background_executor()
                    .spawn(async move { client.updates().ok() })
                    .await;
                if desktop
                    .update(cx, |this, cx| {
                        if this.updates != next {
                            this.updates = next;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn updates(&self, cx: &Context<Self>) -> Div {
        let colors = self.colors();
        let release = |id: &'static str, label: &'static str, version: String| {
            Button::new(id).label(label).on_click(move |_, _, cx| {
                if std::env::var_os("GSP_SMOKE").is_none() {
                    cx.open_url(&format!(
                        "https://github.com/WodenJay/graspace/releases/tag/v{version}"
                    ));
                }
            })
        };
        let status = self.updates.as_ref().map(|state| &state.status);
        let state = self.updates.as_ref();
        let version = state.and_then(|state| state.ready.as_deref());
        let ready = version.map(|version| format!("Version {version} is ready"));
        let can_install = state.is_some_and(|state| state.can_install);
        let installing = matches!(status, Some(UpdateStatus::Installing));
        let failed = state
            .and_then(|state| state.install_failed.as_deref())
            .filter(|failed| !installing && version.is_none_or(|ready| ready == *failed));
        let (title, reason) = match status {
            Some(UpdateStatus::Installing) => ("Installing update".into(), None),
            Some(UpdateStatus::Unchecked) => ("Not checked yet".into(), None),
            Some(UpdateStatus::Current) => ("Graspace is up to date".into(), None),
            Some(UpdateStatus::Checking) => ("Checking for updates".into(), None),
            Some(UpdateStatus::Ready) => (ready.clone().unwrap_or_default(), None),
            Some(UpdateStatus::Downloading { version, percent }) => {
                (format!("Downloading {version} · {percent}%"), None)
            }
            Some(UpdateStatus::DownloadFailed { version, reason }) => {
                (format!("Couldn't download {version}"), Some(reason.clone()))
            }
            Some(UpdateStatus::Failed(reason)) => {
                ("Couldn't check for updates".into(), Some(reason.clone()))
            }
            None => (
                "Couldn't check for updates".into(),
                Some("Couldn't reach Graspace.".into()),
            ),
        };
        let detail = |text: String| {
            div()
                .text_size(px(12.5))
                .text_color(rgb(colors.muted))
                .child(text)
        };
        let message = div()
            .when_some(failed, |el, version| {
                el.child(format!("Couldn't install {version}"))
                    .child(detail(format!("You're still on version {VERSION}")))
            })
            .when(
                failed.is_none()
                    || !matches!(
                        status,
                        Some(UpdateStatus::Ready | UpdateStatus::Unchecked | UpdateStatus::Current)
                    ),
                |el| el.child(title).children(reason.clone().map(detail)),
            );
        let retry_check = reason.is_some() || (failed.is_some() && version.is_none());
        let check = Button::new("check-updates")
            .label(if retry_check {
                "Try again"
            } else {
                "Check for updates"
            })
            .loading(matches!(status, Some(UpdateStatus::Checking)))
            .disabled(matches!(
                status,
                Some(UpdateStatus::Checking | UpdateStatus::Downloading { .. })
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_updates(this.preferences.check_for_updates().ok(), cx);
            }));
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .when(
                !installing && (version.is_none() || failed.is_none()),
                |el| el.child(check),
            )
            .when_some(version, |el, version| {
                if !can_install {
                    return el.child(release(
                        "download",
                        if failed.is_some() {
                            "Try again"
                        } else {
                            "Download"
                        },
                        version.to_owned(),
                    ));
                }
                let version = version.to_owned();
                el.child(
                    Button::new("install-update")
                        .label(if failed.is_some() {
                            "Try again"
                        } else {
                            "Restart to Update"
                        })
                        .disabled(installing)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show_updates(this.preferences.install_update(&version).ok(), cx);
                        })),
                )
            });
        let message = message.when(!installing && failed.is_none() && ready.is_some(), |el| {
            el.when(!matches!(status, Some(UpdateStatus::Ready)), |el| {
                el.children(ready.map(|label| div().mt_1().child(label)))
            })
            .when(can_install, |el| {
                el.child(detail(
                    "Your sessions keep running while Graspace restarts".into(),
                ))
            })
        });
        let automatic = component::switch::Switch::new("automatic-updates")
            .accessibility_label("Automatic updates")
            .color(rgb(colors.done))
            .checked(self.updates.as_ref().is_some_and(|state| state.automatic))
            .disabled(self.updates.is_none())
            .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                let result = this.preferences.set_automatic_updates(*enabled);
                this.save_error = result.is_err();
                if let Ok(state) = result {
                    this.show_updates(Some(state), cx);
                }
                cx.notify();
            }));
        div()
            .child(row(colors, "Current version", VERSION))
            .child(row(colors, message, actions))
            .child(row(colors, "Automatic updates", automatic))
            .child(row(
                colors,
                "What's new",
                release("release-notes", "View", VERSION.into()),
            ))
    }

    fn font_picker(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        dropdown(
            "font-menu",
            picker("font", self.settings.font.clone()),
            move |mut menu, _, cx| {
                let installed = cx.text_system().all_font_names();
                for name in [
                    "JetBrainsMono Nerd Font Mono",
                    "Consolas",
                    "Cascadia Mono",
                    "Courier New",
                    "Menlo",
                    "Monaco",
                    "DejaVu Sans Mono",
                    "Liberation Mono",
                    "Fira Code",
                ] {
                    if name != "JetBrainsMono Nerd Font Mono"
                        && !installed.iter().any(|f| f == name)
                    {
                        continue;
                    }
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .checked(view.read(cx).settings.font == name)
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    this.change(|s| s.font = name.into(), cx)
                                })
                            }),
                    );
                }
                menu.scrollable(true)
            },
        )
    }
}

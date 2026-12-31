use super::{Desktop, Kind, view::Keyboard};
use gpui_kit::{
    component::{Icon, WindowExt, button::Button, menu::PopupMenuItem},
    prelude::FluentBuilder,
    *,
};
use gsp_core::{Scheme, Settings, Theme};

pub fn set_theme(theme: Theme, cx: &mut App) {
    component::Theme::change(
        match theme {
            Theme::Dark => component::ThemeMode::Dark,
            Theme::Light => component::ThemeMode::Light,
        },
        None,
        cx,
    );
    let colors = super::view::Colors::for_theme(theme);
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

fn picker(id: &'static str, label: String) -> Button {
    Button::new(id)
        .label(label)
        .icon(Icon::default().path("icons/chevron-down.svg"))
        .max_w(px(290.))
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
        let desktop = cx.entity();
        let installed = cx.text_system().all_font_names();
        let fonts: Vec<_> = [
            "JetBrainsMono Nerd Font Mono",
            "Consolas",
            "Cascadia Mono",
            "Courier New",
            "Menlo",
            "Monaco",
            "DejaVu Sans Mono",
            "Liberation Mono",
            "Fira Code",
        ]
        .into_iter()
        .filter(|name| {
            *name == "JetBrainsMono Nerd Font Mono" || installed.iter().any(|f| f == name)
        })
        .collect();
        let restore = self.return_focus(window, cx);
        window.open_dialog(cx, move |dialog, _, cx| {
            let this = desktop.read(cx);
            let s = &this.settings;
            let light = s.theme == Theme::Light;
            let wash = if light { 0x1018280a } else { 0xffffff0a };
            let selected = if light { 0x10182814 } else { 0xffffff14 };
            let line = if light { 0x10182812 } else { 0xffffff0f };
            let row = |label: &'static str, control: AnyElement| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(58.))
                    .border_b_1()
                    .border_color(rgba(line))
                    .child(label)
                    .child(control)
            };
            let group = || {
                div()
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .bg(rgba(wash))
                    .border_1()
                    .border_color(rgba(line))
                    .p(px(1.))
            };
            let colors = this.colors();
            let choice =
                |id: &'static str, label: &'static str, active: bool, change: fn(&mut Settings)| {
                    let desktop = desktop.clone();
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
                        .when(active, |el| el.bg(rgba(selected)))
                        .hover(move |el| el.bg(rgba(selected)))
                        .child(label)
                        .on_click(move |_, _, cx| {
                            desktop.update(cx, |this, cx| this.change(change, cx))
                        })
                };
            let view = desktop.clone();
            let shell = super::dropdown::dropdown(
                "shell-menu",
                picker(
                    "shell",
                    s.shell
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map_or_else(|| "Default".into(), |p| p.to_string_lossy().into_owned()),
                ),
                move |mut menu, _, cx| {
                    let this = view.read(cx);
                    for path in std::iter::once(None).chain(this.shells.iter().cloned().map(Some)) {
                        let view = view.clone();
                        let label = path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map_or_else(|| "Default".into(), |p| p.to_string_lossy().into_owned());
                        menu = menu.item(
                            PopupMenuItem::new(label)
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
            );
            let view = desktop.clone();
            let fonts = fonts.clone();
            let font = super::dropdown::dropdown(
                "font-menu",
                picker("font", s.font.clone()),
                move |mut menu, _, cx| {
                    for &name in &fonts {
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
            );
            let notifications = desktop.clone();
            let quit = desktop.clone();
            let focus = restore.clone();
            dialog
                // Enter activates the focused setting; there is no form to submit.
                .on_ok(|_, _, _| false)
                .on_close(move |_, window, cx| focus.focus(window, cx))
                .centered()
                .entrance(component::dialog::DialogEntrance::FadeSlide)
                .w(px(522.))
                .px(px(26.))
                .py(px(20.))
                .rounded(px(17.))
                .bg(rgb(this.colors().surface))
                .font_family("Geist")
                .close_button(false)
                .title("Settings")
                .child(
                    div()
                        .font_family("Geist")
                        .text_size(px(13.5))
                        .child(row(
                            "New button opens",
                            group()
                                .when(this.has_agent, |group| {
                                    group.child(choice(
                                        "prefer-agent",
                                        gsp_agents::DEFAULT.name(),
                                        this.new_button() == Kind::Agent,
                                        |s| s.new_button = Kind::Agent,
                                    ))
                                })
                                .child(choice(
                                    "prefer-terminal",
                                    "Terminal",
                                    this.new_button() == Kind::Terminal,
                                    |s| s.new_button = Kind::Terminal,
                                ))
                                .into_any_element(),
                        ))
                        .child(row("Shell", shell.into_any_element()))
                        .child(row("Font", font.into_any_element()))
                        .child(row(
                            "Font size",
                            group()
                                .child(choice("smaller", "−", false, |s| {
                                    s.font_size = (s.font_size - 1).max(8)
                                }))
                                .child(
                                    div()
                                        .w(px(35.))
                                        .text_center()
                                        .child(s.font_size.to_string()),
                                )
                                .child(choice("larger", "+", false, |s| {
                                    s.font_size = (s.font_size + 1).min(32)
                                }))
                                .into_any_element(),
                        ))
                        .child(row(
                            "Color scheme",
                            group()
                                .child(choice(
                                    "follow",
                                    "Follow theme",
                                    s.scheme == Scheme::FollowTheme,
                                    |s| s.scheme = Scheme::FollowTheme,
                                ))
                                .child(choice(
                                    "scheme-dark",
                                    "Dark",
                                    s.scheme == Scheme::Dark,
                                    |s| s.scheme = Scheme::Dark,
                                ))
                                .child(choice(
                                    "scheme-light",
                                    "Light",
                                    s.scheme == Scheme::Light,
                                    |s| s.scheme = Scheme::Light,
                                ))
                                .into_any_element(),
                        ))
                        .child(row(
                            "Theme",
                            group()
                                .child(choice("theme-dark", "Dark", !light, |s| {
                                    s.theme = Theme::Dark
                                }))
                                .child(choice("theme-light", "Light", light, |s| {
                                    s.theme = Theme::Light
                                }))
                                .into_any_element(),
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .h(px(64.))
                                .border_b_1()
                                .border_color(rgba(line))
                                .child(
                                    div().child("Notifications").child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(rgb(if light {
                                                0x636873
                                            } else {
                                                0x999da6
                                            }))
                                            .child("When a session finishes or needs you"),
                                    ),
                                )
                                .child(
                                    div().id("notifications").test_support().child(
                                        component::switch::Switch::new("notify")
                                            .accessibility_label("Notifications")
                                            .color(rgb(colors.done))
                                            .checked(s.notifications)
                                            .on_click(move |enabled, _, cx| {
                                                notifications.update(cx, |this, cx| {
                                                    this.change(|s| s.notifications = *enabled, cx)
                                                })
                                            }),
                                    ),
                                ),
                        )
                        .child(div().flex().justify_end().pt(px(14.)).child(
                            div().id("quit").test_support().child(
                                Button::new("quit-all").label("Quit All").on_click(
                                    move |_, window, cx| {
                                        quit.update(cx, |this, cx| this.quit(window, cx))
                                    },
                                ),
                            ),
                        ))
                        .when(this.save_error, |el| {
                            el.child("Could not save settings. Try again.")
                        }),
                )
        });
    }
}

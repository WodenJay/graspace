mod browse;
mod menus;
mod projects;
mod settings;
mod view;
pub use settings::set_theme;

use crate::{pane::Pane, shell::Shell};
use gpui_kit::*;
use gsp_core::{Organize, Sidebar};
use gsp_daemon::Client;
use std::{io, path::PathBuf, sync::mpsc, time::Duration};

const WIDTH: f32 = 269.;
use gsp_core::NewButton as Kind;

enum Command {
    Create(PathBuf, Kind),
    Reopen(u64),
    Activity(u64),
    Organize(Organize),
    Archive(u64, bool),
}

enum Outcome {
    Select(u64),
    Confirm(u64),
    Updated,
}

impl Command {
    fn execute(self, client: &Client) -> io::Result<Outcome> {
        match self {
            Self::Create(path, Kind::Agent) => Ok(Outcome::Select(client.create_agent(&path)?.id)),
            Self::Create(path, Kind::Terminal) => Ok(Outcome::Select(client.create(&path)?.id)),
            Self::Reopen(id) => Ok(Outcome::Select(client.reopen(id)?.id)),
            Self::Organize(change) => {
                client.organize(change)?;
                Ok(Outcome::Updated)
            }
            Self::Archive(id, confirmed) => Ok(if client.archive(id, confirmed)? {
                Outcome::Updated
            } else {
                Outcome::Confirm(id)
            }),
            Self::Activity(id) => {
                client.activity(id)?;
                Ok(Outcome::Updated)
            }
        }
    }
}

pub struct Desktop {
    sidebar: Sidebar,
    page: Option<browse::Page>,
    quick: Option<browse::Quick>,
    items: Vec<projects::Item>,
    menu: Option<menus::Menu>,
    rename: Option<(u64, Entity<component::input::InputState>)>,
    settings: gsp_core::Settings,
    has_agent: bool,
    shells: Vec<PathBuf>,
    preferences: Client,
    save_error: bool,
    selected: usize,
    socket: PathBuf,
    commands: mpsc::Sender<Command>,
    pub pane: Option<Entity<Pane>>,
    pub pending: bool,
    pub error: Option<String>,
    focus: FocusHandle,
    hidden: bool,
    scroll: UniformListScrollHandle,
}

impl Desktop {
    pub fn new(
        client: Client,
        sidebar: Sidebar,
        settings: gsp_core::Settings,
        shells: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (commands, rx) = mpsc::channel();
        let mut desktop = Self {
            settings,
            has_agent: std::env::var_os("GSP_SMOKE").is_some()
                || gsp_agents::DEFAULT.launcher().is_ok(),
            shells,
            preferences: client.clone(),
            save_error: false,
            socket: client.socket.clone(),
            commands,
            items: projects::items(&sidebar),
            sidebar,
            page: None,
            quick: None,
            menu: None,
            rename: None,
            selected: 0,
            pane: None,
            pending: false,
            error: None,
            focus: cx.focus_handle(),
            hidden: false,
            scroll: Default::default(),
        };
        desktop.select(0, window, cx);
        // Serialize writes with snapshots so an older poll can't undo a new selection.
        cx.spawn_in(window, async move |desktop, cx| {
            let mut worker = (client, rx);
            loop {
                let (client, rx) = worker;
                let (state, result, starting) = cx
                    .background_executor()
                    .spawn(async move {
                        let command = rx.recv_timeout(Duration::from_millis(500)).ok();
                        let starting =
                            matches!(command, Some(Command::Create(..) | Command::Reopen(_)));
                        let result = command
                            .map_or(Ok(Outcome::Updated), |cmd| cmd.execute(&client))
                            .and_then(|select| Ok((client.sidebar()?, select)));
                        ((client, rx), result, starting)
                    })
                    .await;
                worker = state;
                if desktop
                    .update_in(cx, |this, window, cx| {
                        if starting {
                            this.pending = false;
                        }
                        match result {
                            Ok((rows, outcome)) => {
                                let select = match outcome {
                                    Outcome::Select(id) => Some(id),
                                    Outcome::Confirm(id) => {
                                        this.confirm_archive(id, window, cx);
                                        None
                                    }
                                    Outcome::Updated => None,
                                };
                                this.refresh(rows, select, window, cx);
                            }
                            Err(e) => {
                                this.error = Some(e.to_string());
                                cx.notify();
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        desktop
    }

    fn refresh(
        &mut self,
        sidebar: Sidebar,
        select: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if select.is_none() && sidebar == self.sidebar {
            return;
        }
        let old = self.sidebar.rows.get(self.selected);
        let rows = &sidebar.rows;
        // Follow the terminal across conversation switches, even if its provisional row vanished.
        let index = select
            .and_then(|id| rows.iter().position(|r| r.session.id == id))
            .or_else(|| {
                let old = old?;
                rows.iter()
                    .position(|r| old.live && r.session.terminal == old.session.terminal)
            })
            .or_else(|| {
                let old = old?;
                rows.iter().position(|r| r.session.id == old.session.id)
            })
            .or_else(|| {
                rows.iter()
                    .enumerate()
                    .max_by_key(|(_, r)| r.updated)
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        let next = rows.get(index);
        let switch = select.is_some()
            || old.zip(next).is_none_or(|(a, b)| {
                a.session.terminal != b.session.terminal
                    || a.live != b.live
                    || a.session.id != b.session.id && !a.live
            });
        let moved = self.selected != index || old.map(|r| r.group()) != next.map(|r| r.group());
        self.items = projects::items(&sidebar);
        self.sidebar = sidebar;
        if moved {
            self.reveal(index);
        }
        self.selected = index;
        if switch && select.is_none() && self.page.is_some() {
            self.pane = None;
        } else if switch {
            self.select(index, window, cx);
        }
        cx.notify();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.page = None;
        self.selected = index;
        self.reveal(index);
        self.error = None;
        let Some(row) = self.sidebar.rows.get(index) else {
            self.pane = None;
            self.focus.focus(window, cx);
            cx.notify();
            return;
        };
        self.pane = if row.live {
            let shell = Shell {
                session: row.session.clone(),
                socket: self.socket.clone(),
            };
            let pane = cx.new(|cx| Pane::new(shell, self.width(), &self.settings, window, cx));
            cx.subscribe(&pane, move |this, _, _: &crate::pane::Submitted, _| {
                let id = this.sidebar.rows[this.selected].session.id;
                let _ = this.commands.send(Command::Activity(id));
            })
            .detach();
            Some(pane)
        } else {
            self.focus.focus(window, cx);
            if row.session.terminal.is_empty() {
                self.start(Command::Reopen(row.session.id), cx);
            }
            None
        };
        cx.notify();
    }

    fn width(&self) -> f32 {
        if self.hidden { 0. } else { WIDTH }
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.hidden = !self.hidden;
        if let Some(pane) = &self.pane {
            pane.update(cx, |pane, cx| {
                pane.sidebar_width = self.width();
                cx.notify();
            });
        }
        cx.notify();
    }

    fn start(&mut self, command: Command, cx: &mut Context<Self>) {
        if !self.pending {
            self.pending = self.commands.send(command).is_ok();
            self.error = None;
            cx.notify();
        }
    }

    fn last_workspace(&self) -> &std::path::Path {
        &self
            .sidebar
            .rows
            .iter()
            .chain(&self.sidebar.archived)
            .max_by_key(|r| r.session.id)
            .unwrap()
            .session
            .workspace
    }

    pub fn ended(&self) -> &'static str {
        if self.sidebar.rows.is_empty() {
            return "No active sessions";
        }
        if self.sidebar.rows[self.selected].session.agent.is_some() {
            "Session ended. Press Enter to resume."
        } else {
            "Shell closed. Press Enter to open a new one."
        }
    }

    fn new_button(&self) -> Kind {
        if self.has_agent {
            self.settings.new_button
        } else {
            Kind::Terminal
        }
    }

    fn new_session(&mut self, cx: &mut Context<Self>) {
        self.start(
            Command::Create(self.last_workspace().to_owned(), self.new_button()),
            cx,
        );
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if self.menu.is_some() || self.rename.is_some() {
            self.project_key(key, window, cx);
            return;
        }
        if self.quick.is_some() {
            self.quick_key(key, window, cx);
            return;
        }
        let mods = key.modifiers;
        let primary = if cfg!(target_os = "macos") {
            mods.platform && !mods.control
        } else {
            mods.control && !mods.platform
        };
        if primary && !mods.alt {
            match key.key.to_ascii_lowercase().as_str() {
                "p" if mods.shift => self.open_quick(window, cx),
                "n" if mods.shift => self.new_session(cx),
                "b" if mods.shift => self.toggle(cx),
                "tab" => {
                    let count = self.sidebar.rows.len();
                    if count > 1 {
                        let step = if mods.shift { count - 1 } else { 1 };
                        self.select((self.selected + step) % count, window, cx);
                    }
                }
                _ => return,
            }
        } else if key.key == "enter"
            && mods == Modifiers::default()
            && self.focus.is_focused(window)
            && self.page.is_none()
            && !self.sidebar.rows.is_empty()
            && self.pane.is_none()
        {
            self.start(
                Command::Reopen(self.sidebar.rows[self.selected].session.id),
                cx,
            );
        } else {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
    }
}

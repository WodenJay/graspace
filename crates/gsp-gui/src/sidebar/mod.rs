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
pub const ENDED: &str = "Shell closed. Press Enter to open a new one.";

enum Command {
    Create(PathBuf),
    Reopen(u64),
    Activity(u64),
    Organize(Organize),
}

impl Command {
    fn execute(self, client: &Client) -> io::Result<Option<u64>> {
        match self {
            Self::Create(path) => Ok(Some(client.create(&path)?.id)),
            Self::Reopen(id) => Ok(Some(client.reopen(id)?.id)),
            Self::Organize(change) => {
                client.organize(change)?;
                Ok(None)
            }
            Self::Activity(id) => {
                client.activity(id)?;
                Ok(None)
            }
        }
    }
}

pub struct Desktop {
    sidebar: Sidebar,
    items: Vec<projects::Item>,
    menu: Option<menus::Menu>,
    rename: Option<(u64, Entity<component::input::InputState>)>,
    settings: gsp_core::Settings,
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
            shells,
            preferences: client.clone(),
            save_error: false,
            socket: client.socket.clone(),
            commands,
            items: projects::items(&sidebar),
            sidebar,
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
                            matches!(command, Some(Command::Create(_) | Command::Reopen(_)));
                        let result = command
                            .map_or(Ok(None), |cmd| cmd.execute(&client))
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
                            Ok((rows, select)) => this.refresh(rows, select, window, cx),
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
        let old = &self.sidebar.rows[self.selected];
        let id = select.unwrap_or(old.session.id);
        let Some(index) = sidebar.rows.iter().position(|row| row.session.id == id) else {
            return;
        };
        let next = &sidebar.rows[index];
        let switch = old.session != next.session || old.live != next.live;
        let moved = self.selected != index || old.group() != next.group();
        self.items = projects::items(&sidebar);
        self.sidebar = sidebar;
        if moved {
            self.reveal(index);
        }
        self.selected = index;
        if switch {
            self.select(index, window, cx);
        }
        cx.notify();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        self.reveal(index);
        self.error = None;
        let row = &self.sidebar.rows[index];
        self.pane = if row.live {
            let shell = Shell {
                session: row.session.clone(),
                socket: self.socket.clone(),
            };
            let pane = cx.new(|cx| Pane::new(shell, self.width(), &self.settings, window, cx));
            let id = row.session.id;
            cx.subscribe(&pane, move |this, _, _: &crate::pane::Submitted, _| {
                let _ = this.commands.send(Command::Activity(id));
            })
            .detach();
            Some(pane)
        } else {
            self.focus.focus(window, cx);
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
            .max_by_key(|r| r.session.id)
            .unwrap()
            .session
            .workspace
    }

    fn new_terminal(&mut self, cx: &mut Context<Self>) {
        self.start(Command::Create(self.last_workspace().to_owned()), cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if self.menu.is_some() || self.rename.is_some() {
            self.project_key(key, window, cx);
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
                "n" if mods.shift => self.new_terminal(cx),
                "b" if mods.shift => self.toggle(cx),
                "tab" => {
                    let count = self.sidebar.rows.len();
                    let step = if mods.shift { count - 1 } else { 1 };
                    if count > 1 {
                        self.select((self.selected + step) % count, window, cx);
                    }
                }
                _ => return,
            }
        } else if key.key == "enter"
            && mods == Modifiers::default()
            && self.focus.is_focused(window)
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

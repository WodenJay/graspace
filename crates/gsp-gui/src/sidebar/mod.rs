mod browse;
mod dropdown;
mod menus;
mod projects;
mod settings;
mod updates;
mod view;
pub use settings::set_theme;

use crate::{pane::Pane, shell::Shell};
use gpui_kit::component::WindowExt;
use gpui_kit::*;
use gsp_core::{Activation, Organize, Sidebar};
use gsp_daemon::Client;
use std::{io, path::PathBuf, sync::mpsc, time::Duration};

const WIDTH: f32 = 269.;
use gsp_core::NewButton as Kind;

fn workspace_label(path: &std::path::Path) -> String {
    // Smoke fixtures live under the user's temp directory. Keep it out of screenshots.
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if std::env::var_os("GSP_SMOKE").is_some() {
        return r"C:\Demo\Graspace".into();
    }
    path.display().to_string()
}

fn user_message(error: io::Error) -> String {
    let detail = error.to_string();
    eprintln!("Session update failed: {detail}");
    match detail.as_str() {
        "Project already exists" => "Choose a different project name.",
        "Invalid name" => "Enter a name without line breaks.",
        "Agent not found" => "Install the agent or open a terminal instead.",
        s if s.starts_with("Cannot open workspace: ") => {
            "Workspace not found. Restore the folder or choose another workspace."
        }
        s if s.starts_with("Cannot find this conversation.") => {
            "Conversation not found. Restore its history or start a new session."
        }
        _ => "Could not update sessions. Try again or reopen Graspace.",
    }
    .into()
}

enum Command {
    Create(PathBuf, Kind),
    Reopen(u64, bool),
    Activity(u64),
    Viewing(Option<u64>),
    Organize(Organize),
    Archive(u64, bool),
}

enum Outcome {
    Select(u64),
    Confirm(u64),
    ConfirmDefaults(u64),
    Activate(Activation),
    Updated,
}

impl Command {
    fn execute(
        self,
        client: &Client,
        viewing: &mut Option<gsp_daemon::Viewing>,
    ) -> io::Result<Outcome> {
        match self {
            Self::Create(path, Kind::Agent) => Ok(Outcome::Select(client.create_agent(&path)?.id)),
            Self::Create(path, Kind::Terminal) => Ok(Outcome::Select(client.create(&path)?.id)),
            Self::Reopen(id, confirmed) => {
                Ok(match client.reopen_with_defaults(id, confirmed)? {
                    Some(row) => Outcome::Select(row.id),
                    None => Outcome::ConfirmDefaults(id),
                })
            }
            Self::Organize(change) => {
                client.organize(change)?;
                Ok(Outcome::Updated)
            }
            Self::Archive(id, confirmed) => Ok(if client.archive(id, confirmed)? {
                Outcome::Updated
            } else {
                Outcome::Confirm(id)
            }),
            Self::Viewing(id) => {
                *viewing = None;
                *viewing = id.map(|id| client.viewing(id)).transpose()?;
                Ok(Outcome::Updated)
            }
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
    settings_page: Option<settings::Page>,
    updates: Option<gsp_core::Updates>,
    update_poll: Option<Task<()>>,
    settings_focus: FocusHandle,
    has_agent: bool,
    shells: Vec<PathBuf>,
    preferences: Client,
    save_error: bool,
    selected: Option<usize>,
    socket: PathBuf,
    commands: mpsc::Sender<Command>,
    pub pane: Option<Entity<Pane>>,
    pub pending: bool,
    pub error: Option<String>,
    focus: FocusHandle,
    search_focus: FocusHandle,
    toggle_focus: FocusHandle,
    row_focus: Option<(ElementId, FocusHandle)>,
    leaving_menu: Option<menus::Menu>,
    leaving_quick: Option<browse::Quick>,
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
            settings_page: None,
            updates: None,
            update_poll: None,
            settings_focus: cx.focus_handle().tab_index(0).tab_stop(true),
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
            selected: None,
            pane: None,
            pending: false,
            error: None,
            focus: cx.focus_handle(),
            search_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            toggle_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            row_focus: None,
            leaving_menu: None,
            leaving_quick: None,
            hidden: false,
            scroll: Default::default(),
        };
        desktop.show_updates(client.updates().ok(), cx);
        let target = client.take_activation().ok().flatten();
        if let Some(index) = desktop
            .sidebar
            .rows
            .iter()
            .position(|row| {
                target == Some(Activation::Session(row.session.id))
                    && !row.session.terminal.is_empty()
            })
            .or_else(|| {
                desktop.sidebar.rows.iter().position(|r| {
                    Some(r.session.id) == desktop.sidebar.selected && !r.session.terminal.is_empty()
                })
            })
            .or_else(|| {
                desktop
                    .sidebar
                    .rows
                    .iter()
                    .position(|row| !row.session.terminal.is_empty())
            })
        {
            desktop.select(index, window, cx);
        } else {
            desktop.focus.focus(window, cx);
        }
        if target == Some(Activation::Quit) {
            cx.defer_in(window, |this, window, cx| this.quit(window, cx));
        }
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                base::apply_system_reduce_motion(cx);
            }
            this.update_viewing(window)
        })
        .detach();
        // Serialize writes with snapshots so an older poll can't undo a new selection.
        cx.spawn_in(window, async move |desktop, cx| {
            let mut worker = (client, rx, None);
            loop {
                let (client, rx, mut viewing) = worker;
                let (state, result, starting) = cx
                    .background_executor()
                    .spawn(async move {
                        let command = rx.recv_timeout(Duration::from_millis(500)).ok();
                        let starting =
                            matches!(command, Some(Command::Create(..) | Command::Reopen(..)));
                        let result = match command {
                            Some(cmd) => cmd.execute(&client, &mut viewing),
                            None => client
                                .take_activation()
                                .map(|target| target.map_or(Outcome::Updated, Outcome::Activate)),
                        }
                        .and_then(|select| Ok((client.sidebar()?, select)));
                        ((client, rx, viewing), result, starting)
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
                                    Outcome::ConfirmDefaults(id) => {
                                        this.confirm_action(id, true, window, cx);
                                        None
                                    }
                                    Outcome::Confirm(id) => {
                                        this.confirm_action(id, false, window, cx);
                                        None
                                    }
                                    Outcome::Activate(action) => {
                                        if std::env::var_os("GSP_SMOKE").is_none() {
                                            cx.activate(true);
                                            window.activate_window();
                                        }
                                        match action {
                                            Activation::Session(id) => {
                                                window.close_all_dialogs(cx);
                                                this.settings_page = None;
                                                this.quick = None;
                                                this.menu = None;
                                                Some(id)
                                            }
                                            Activation::Quit => {
                                                this.quit(window, cx);
                                                None
                                            }
                                            Activation::Open => None,
                                        }
                                    }
                                    Outcome::Updated => None,
                                };
                                this.refresh(rows, select, window, cx);
                            }
                            Err(e) => {
                                this.error = Some(user_message(e));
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
        let old = self.selected.map(|i| &self.sidebar.rows[i]);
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
                old?;
                if self.page.is_some() {
                    return None;
                }
                rows.iter()
                    .enumerate()
                    .filter(|(_, r)| r.live)
                    .max_by_key(|(_, r)| r.updated)
                    .map(|(i, _)| i)
            });
        let next = index.map(|i| &rows[i]);
        let switch = select.is_some()
            || old.zip(next).is_none_or(|(a, b)| {
                a.session.terminal != b.session.terminal
                    || a.live != b.live
                    || a.session.id != b.session.id && !a.live
            });
        let changed_id = old
            .zip(next)
            .is_some_and(|(a, b)| a.session.id != b.session.id);
        let moved = self.selected != index || old.map(|r| r.group()) != next.map(|r| r.group());
        self.items = projects::items(&sidebar);
        self.sidebar = sidebar;
        self.selected = index;
        if let Some(index) = index {
            if switch
                && (select.is_some() || self.page.is_none())
                && (select.is_some() || !self.sidebar.rows[index].session.terminal.is_empty())
            {
                self.select(index, window, cx);
            } else {
                if moved {
                    self.reveal(index);
                }
                if changed_id {
                    self.remember_selection(index);
                }
                if switch {
                    self.pane = None;
                    self.update_viewing(window);
                }
            }
        } else {
            self.pane = None;
        }
        cx.notify();
    }

    fn remember_selection(&self, index: usize) {
        let id = self.sidebar.rows[index].session.id;
        let _ = self.commands.send(Command::Organize(Organize::Select(id)));
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.page = None;
        self.selected = Some(index);
        self.remember_selection(index);
        self.reveal(index);
        self.error = None;
        let row = &self.sidebar.rows[index];
        self.pane = if row.live {
            let shell = Shell {
                session: row.session.clone(),
                socket: self.socket.clone(),
            };
            let pane = cx.new(|cx| Pane::new(shell, self.width(), &self.settings, window, cx));
            cx.subscribe(&pane, move |this, _, _: &crate::pane::Submitted, _| {
                if let Some(index) = this.selected
                    && this.sidebar.rows[index].status != gsp_core::Status::Blocked
                {
                    let _ = this
                        .commands
                        .send(Command::Activity(this.sidebar.rows[index].session.id));
                }
            })
            .detach();
            Some(pane)
        } else {
            if row.session.terminal.is_empty() {
                self.start(Command::Reopen(row.session.id, false), cx);
            }
            None
        };
        // A background refresh can replace the pane while Settings owns focus.
        if self.settings_page.is_none() {
            self.pane_focus(cx).focus(window, cx);
        }
        self.update_viewing(window);
        cx.notify();
    }

    fn update_viewing(&self, window: &Window) {
        let id = self
            .selected
            .filter(|_| {
                window.is_window_active()
                    && self.pane.is_some()
                    && self.page.is_none()
                    && self.settings_page.is_none()
            })
            .map(|index| self.sidebar.rows[index].session.id);
        let _ = self.commands.send(Command::Viewing(id));
    }

    fn width(&self) -> f32 {
        if self.hidden { 0. } else { WIDTH }
    }

    fn toggle(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.hidden = !self.hidden;
        if !self.toggle_focus.is_focused(w) || !w.last_input_was_keyboard() {
            self.pane_focus(cx).focus(w, cx);
        }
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
        let last = self
            .selected
            .map(|i| self.sidebar.rows[i].session.id)
            .or(self.sidebar.selected);
        &self
            .sidebar
            .rows
            .iter()
            .chain(&self.sidebar.archived)
            .max_by_key(|r| (Some(r.session.id) == last, r.session.id))
            .unwrap()
            .session
            .workspace
    }

    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    pub fn dormant_selection(&self) -> Option<(u64, usize)> {
        let rows = &self.sidebar.rows;
        let row = &rows[self.selected?];
        (!row.live && self.pane.is_none() && !self.pending && self.error.is_none())
            .then_some((row.session.id, rows.len()))
    }

    pub fn ended(&self) -> &'static str {
        let Some(index) = self.selected else {
            return if self.sidebar.rows.is_empty() {
                "No active sessions"
            } else {
                "No session open"
            };
        };
        if self.sidebar.rows[index].session.agent.is_some() {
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
        if crate::input::command(mods) && !mods.alt {
            match key.key.to_ascii_lowercase().as_str() {
                "f6" if mods.shift => {
                    if self.hidden {
                        self.toggle(window, cx);
                    }
                    self.search_focus.focus(window, cx);
                }
                "p" if mods.shift => self.open_quick(window, cx),
                "n" if mods.shift => self.new_session(cx),
                "b" if mods.shift => self.toggle(window, cx),
                "tab" => {
                    let count = self.sidebar.rows.len();
                    if count > 0 && (count > 1 || self.selected.is_none() || self.page.is_some()) {
                        let step = if mods.shift { count - 1 } else { 1 };
                        let index = self
                            .selected
                            .map_or(if mods.shift { count - 1 } else { 0 }, |i| {
                                (i + step) % count
                            });
                        self.select(index, window, cx);
                    }
                }
                _ => return,
            }
        } else if key.key == "enter"
            && mods == Modifiers::default()
            && self.focus.is_focused(window)
            && self.page.is_none()
            && self.pane.is_none()
            && let Some(index) = self.selected
        {
            self.start(
                Command::Reopen(self.sidebar.rows[index].session.id, false),
                cx,
            );
        } else {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
    }
}

mod browse;
mod chrome;
mod dropdown;
mod first_open;
mod menus;
mod overview;
mod past;
mod resize;
mod selection;
mod settings;
mod settings_controls;
mod updates;
mod view;
mod workspaces;
pub(crate) use menus::init;
use selection::{Change, Overlay, Page, Selection};

use crate::{pane::Pane, shell::Shell};
use gpui_kit::component::WindowExt;
use gpui_kit::*;
use gsp_core::{Activation, Failure, ListTarget, Organize, Removal, Sidebar};
use gsp_daemon::Client;
use std::{io, path::PathBuf, sync::mpsc, time::Duration};

const WIDTH: f32 = 269.;
use gsp_core::NewButton as Kind;

fn workspace_label(path: &std::path::Path) -> String {
    // Smoke fixtures live under the user's temp directory. Keep it out of screenshots.
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if std::env::var_os("GSP_SMOKE").is_some() {
        return format!(
            r"C:\Demo\{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
    }
    path.display().to_string()
}

fn user_message(error: io::Error) -> String {
    eprintln!("Session update failed: {error}");
    match Failure::from(error) {
        Failure::WorkspaceConflict => return Failure::WorkspaceConflict.to_string(),
        Failure::InvalidName => "Enter a name without line breaks.",
        Failure::AgentNotFound => "Install the agent or open a terminal instead.",
        Failure::WorkspaceNotFound(_) => {
            "Workspace not found. Restore the folder or choose another workspace."
        }
        Failure::ConversationNotFound => {
            "Conversation not found. Restore its history or start a new session."
        }
        Failure::Other(_) => "Could not update sessions. Try again or reopen Graspace.",
    }
    .into()
}

#[derive(Clone, Copy)]
enum Action {
    Resume(u64),
    Archive(ListTarget),
    Remove(ListTarget),
}

enum Command {
    AddWorkspace(PathBuf),
    Create(u64, Kind),
    Conversation(u64, String),
    Manage(Action, bool),
    Restore(u64),
    Activity(u64),
    Viewing(Option<u64>),
    Organize(Organize),
    Undo(u64),
}

enum Outcome {
    Workspace,
    Select(u64),
    Confirm(Action),
    Activate(Activation),
    Unsubscribed,
    Updated,
}

impl Command {
    fn execute(
        self,
        client: &Client,
        viewing: &mut Option<gsp_daemon::Viewing>,
    ) -> io::Result<Outcome> {
        match self {
            Self::AddWorkspace(path) => {
                client.add_workspace(&path)?;
                Ok(Outcome::Workspace)
            }
            Self::Organize(change @ Organize::SelectWorkspace(_)) => {
                client.organize(change)?;
                Ok(Outcome::Workspace)
            }
            Self::Conversation(workspace, id) => Ok(Outcome::Select(
                client.open_conversation(workspace, &id)?.id,
            )),
            Self::Create(id, Kind::Agent) => Ok(Outcome::Select(client.create_agent(id)?.id)),
            Self::Create(id, Kind::Terminal) => Ok(Outcome::Select(client.create(id)?.id)),
            Self::Manage(Action::Resume(id), confirmed) => {
                Ok(match client.reopen_with_defaults(id, confirmed)? {
                    Some(row) => Outcome::Select(row.id),
                    None => Outcome::Confirm(Action::Resume(id)),
                })
            }
            Self::Restore(id) => {
                client.organize(Organize::Unarchive(id))?;
                Ok(Outcome::Select(id))
            }
            Self::Organize(change) => {
                client.organize(change)?;
                Ok(Outcome::Updated)
            }
            Self::Manage(Action::Archive(target), confirmed) => {
                let archived = match target {
                    ListTarget::Session(id) => client.archive(id, confirmed)?,
                    ListTarget::Workspace(id) => client.archive_workspace(id, confirmed)?,
                };
                Ok(if archived {
                    Outcome::Updated
                } else {
                    Outcome::Confirm(Action::Archive(target))
                })
            }
            Self::Manage(Action::Remove(target), confirmed) => {
                Ok(match client.remove(target, confirmed)? {
                    Removal::Confirm => Outcome::Confirm(Action::Remove(target)),
                    Removal::Undo | Removal::Done => Outcome::Updated,
                })
            }
            Self::Undo(id) => {
                client.undo_remove(id)?;
                Ok(Outcome::Updated)
            }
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
    sidebar: Selection,
    first_open: Option<first_open::Picker>,
    past: Option<past::Past>,
    items: Vec<workspaces::Item>,
    settings: gsp_core::Settings,
    system_light: bool,
    theme_fade: Option<(u32, std::time::Instant)>,
    updates: Option<gsp_core::Updates>,
    update_poll: Option<Task<()>>,
    settings_focus: FocusHandle,
    has_agent: bool,
    shells: Vec<PathBuf>,
    preferences: Client,
    save_error: bool,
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
    split: resize::Split,
    scroll: UniformListScrollHandle,
}

impl Desktop {
    fn poll_history<T: Send + 'static>(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        read: impl Fn(&Client) -> io::Result<Option<Vec<T>>> + Copy + Send + 'static,
        apply: impl Fn(&mut Self, io::Result<Vec<T>>, &mut Window, &mut Context<Self>) + 'static,
    ) -> Task<()> {
        let client = self.preferences.clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let reader = client.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { read(&reader) })
                    .await;
                let delay = if let Some(rows) = result.transpose() {
                    if this
                        .update_in(cx, |this, w, cx| apply(this, rows, w, cx))
                        .is_err()
                    {
                        break;
                    }
                    Duration::from_secs(2)
                } else {
                    Duration::from_millis(100)
                };
                cx.background_executor().timer(delay).await;
            }
        })
    }

    pub fn new(
        client: Client,
        sidebar: Sidebar,
        settings: gsp_core::Settings,
        shells: Vec<PathBuf>,
        sidebar_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (commands, rx) = mpsc::channel();
        let target = client.take_activation().ok().flatten();
        let requested = match target {
            Some(Activation::Session(id)) => Some(id),
            _ => None,
        };
        let sidebar = Selection::new(sidebar, requested);
        let system_light = settings::system_light(window);
        settings::set_theme(settings.active_theme(system_light), cx);
        cx.observe_window_appearance(window, |this, window, cx| {
            let old = this.settings.active_theme(this.system_light);
            this.system_light = settings::system_light(window);
            this.refresh_theme(old, cx);
        })
        .detach();
        let mut desktop = Self {
            settings,
            system_light,
            theme_fade: None,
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
            items: workspaces::items(&sidebar),
            sidebar,
            first_open: None,
            past: None,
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
            split: resize::Split::load(sidebar_path),
            scroll: Default::default(),
        };
        desktop.show_updates(client.updates().ok(), cx);
        if desktop.sidebar.current().is_some() {
            desktop.show(window, cx);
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
                        let starting = matches!(
                            command,
                            Some(
                                Command::Create(..)
                                    | Command::Conversation(..)
                                    | Command::Manage(Action::Resume(_), _)
                                    | Command::Restore(_)
                            )
                        );
                        let result = match command {
                            Some(cmd) => cmd.execute(&client, &mut viewing),
                            None => client.take_activation().map(|target| match target {
                                Some(action) => Outcome::Activate(action),
                                None if viewing.is_none() => Outcome::Unsubscribed,
                                None => Outcome::Updated,
                            }),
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
                                    Outcome::Workspace => {
                                        this.sidebar.workspace_selected(rows);
                                        this.items = workspaces::items(&this.sidebar);
                                        this.pane = None;
                                        this.reveal_current();
                                        if this.can_focus_content(window, cx) {
                                            this.focus.focus(window, cx);
                                        }
                                        cx.notify();
                                        return;
                                    }
                                    Outcome::Select(id) => Some(id),
                                    Outcome::Confirm(action) => {
                                        this.confirm_action(action, window, cx);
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
                                                this.sidebar.activate();
                                                Some(id)
                                            }
                                            Activation::Quit => {
                                                this.quit(window, cx);
                                                None
                                            }
                                            Activation::Open => None,
                                        }
                                    }
                                    Outcome::Unsubscribed => {
                                        // Retry only on idle polls, never on every frame or RPC error.
                                        if this.sidebar.subscription_missing() {
                                            cx.notify();
                                        }
                                        None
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
        let Some(change) = self.sidebar.refresh(sidebar, select) else {
            // Refresh elapsed times even when no activity has changed.
            if matches!(self.sidebar.visible_page(), Page::Overview(_)) {
                cx.notify();
            }
            return;
        };
        self.items = workspaces::items(&self.sidebar);
        match change {
            Change::Open => self.show(window, cx),
            Change::Keep {
                close,
                reveal,
                remember,
            } => {
                if reveal {
                    self.reveal_current();
                }
                if remember {
                    self.remember_selection();
                }
                // pi can start or exit without replacing the terminal pane.
                if !close && let (Some(pane), Some(row)) = (&self.pane, self.sidebar.current()) {
                    pane.update(cx, |pane, _| {
                        pane.running_agent = row.session.running_agent().is_some()
                    });
                }
                if close && self.pane.take().is_some() && self.can_focus_content(window, cx) {
                    self.focus.focus(window, cx);
                }
            }
        }
        cx.notify();
    }

    fn remember_selection(&self) {
        if let Some(row) = self.sidebar.current() {
            let change = Organize::Select(row.session.id);
            let _ = self.commands.send(Command::Organize(change));
        }
    }

    /// False if the session is not in the active list.
    fn open(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let found = self.sidebar.open(id);
        if found {
            self.show(window, cx);
        }
        found
    }

    /// Selecting a session is read-only, even after a fresh core or unarchive.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_selection();
        self.reveal_current();
        self.error = None;
        let Some(row) = self.sidebar.current() else {
            return;
        };
        self.pane = {
            let shell = Shell {
                live: row.live,
                session: row.session.clone(),
                socket: self.socket.clone(),
            };
            let pane = cx.new(|cx| {
                Pane::new(
                    shell,
                    self.width(window),
                    &self.settings,
                    self.settings.active_theme(self.system_light),
                    window,
                    cx,
                )
            });
            cx.subscribe(&pane, move |this, _, _: &crate::pane::Submitted, _| {
                if let Some(row) = this.sidebar.current()
                    && row.status != gsp_core::Status::Blocked
                {
                    let _ = this.commands.send(Command::Activity(row.session.id));
                }
            })
            .detach();
            Some(pane)
        };
        if self.can_focus_content(window, cx) {
            self.pane_focus(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn can_focus_content(&self, window: &mut Window, cx: &mut App) -> bool {
        // The GPUI root does not exist yet during initial pane creation.
        let dialog = window.root::<component::Root>().is_some() && window.has_active_dialog(cx);
        self.sidebar
            .visible_page()
            .can_focus_content(self.sidebar.overlay(), dialog)
    }

    fn update_viewing(&mut self, window: &Window) {
        self.sidebar.sync_viewing(window.is_window_active(), |id| {
            let _ = self.commands.send(Command::Viewing(id));
        });
    }

    fn width(&self, window: &Window) -> f32 {
        if self.hidden {
            0.
        } else {
            self.split.width(window)
        }
    }

    fn toggle(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.hidden = !self.hidden;
        if !self.toggle_focus.is_focused(w) || !w.last_input_was_keyboard() {
            self.pane_focus(cx).focus(w, cx);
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

    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    pub fn dormant_selection(&self) -> Option<(u64, usize)> {
        let row = self.sidebar.current()?;
        (!row.live && self.pane.is_some() && !self.pending && self.error.is_none())
            .then_some((row.session.id, self.sidebar.rows.len()))
    }

    pub fn ended(&self) -> &'static str {
        let Some(_) = self.sidebar.current() else {
            return if self.sidebar.rows.is_empty() {
                "No active sessions"
            } else {
                "No session open"
            };
        };
        "Session ended"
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
            Command::Create(self.sidebar.start_workspace(), self.new_button()),
            cx,
        );
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        match self.sidebar.overlay() {
            Some(Overlay::Menu | Overlay::Rename) => return self.menu_key(key, window, cx),
            Some(Overlay::Quick) => return self.quick_key(key, window, cx),
            None => {}
        }
        let mods = key.modifiers;
        if crate::input::shortcut_modifiers(key, cfg!(target_os = "macos")) {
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
                    if self.sidebar.step(mods.shift) {
                        self.show(window, cx);
                    }
                }
                _ => return,
            }
        } else if mods == Modifiers::default() && self.picker_key(&key.key, window, cx) {
            cx.notify();
        } else if key.key == "enter"
            && mods == Modifiers::default()
            && self.pane_focus(cx).is_focused(window)
            && self.sidebar.visible_page() == Page::Session
            && self
                .pane
                .as_ref()
                .is_none_or(|pane| pane.read(cx).reading.query.is_none())
            && let Some(row) = self.sidebar.current()
            && !row.live
        {
            self.start(Command::Manage(Action::Resume(row.session.id), false), cx);
        } else {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
    }
}

mod browse;
mod chrome;
mod commands;
mod drag;
mod dropdown;
mod editor;
mod first_open;
mod graph;
mod launch;
mod launch_choices;
mod menu_actions;
mod menus;
mod navigation;
mod overview;
mod past;
mod resize;
mod settings;
mod settings_controls;
mod updates;
mod view;
mod workspaces;
use commands::{Action, Command, Commands, Connection, Outcome, Report};
pub(crate) use menus::init;
use navigation::{Change, Navigation, Overlay, Page};

use crate::{attachment::Source, effects, pane::Pane};
use gpui_kit::component::WindowExt;
use gpui_kit::*;
use gsp_core::{Activation, ListTarget, Organize, Sidebar};
use gsp_daemon::Client;
use std::{io, path::PathBuf, time::Duration};

const WIDTH: f32 = 269.;

fn workspace_label(path: &std::path::Path) -> String {
    // Smoke fixtures live under the user's temp directory. Keep it out of screenshots.
    if effects::smoke() && std::env::var_os("GSP_SMOKE_OVERVIEW").is_none() {
        return format!(
            r"C:\Demo\{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
    }
    path.display().to_string()
}

pub struct Desktop {
    sidebar: Navigation,
    first_open: Option<first_open::Picker>,
    past: Option<past::Past>,
    graphs: graph::Graphs,
    editor: editor::Browser,
    settings: gsp_core::Settings,
    system_light: bool,
    theme_fade: Option<(u32, std::time::Instant)>,
    updates: Option<gsp_core::Updates>,
    update_poll: Option<Task<()>>,
    settings_focus: FocusHandle,
    browse_focus: FocusHandle,
    choices: launch_choices::Choices,
    launch: launch::Interaction,
    shells: Vec<PathBuf>,
    client: Client,
    socket: PathBuf,
    commands: Commands,
    pub pane: Option<Entity<Pane>>,
    focus: FocusHandle,
    search_focus: FocusHandle,
    toggle_focus: FocusHandle,
    row_focus: Option<(ElementId, FocusHandle)>,
    /// The session whose row got the first click of the current series.
    clicked: Option<u64>,
    leaving_menu: Option<menus::Menu>,
    leaving_quick: Option<browse::Quick>,
    hidden: bool,
    split: resize::Split,
    drag: Option<drag::Drag>,
    scroll: UniformListScrollHandle,
}

impl Desktop {
    // Dropping the task cancels both its timer and any follow-up reads.
    // A fresh task on restore reads immediately, without resetting page state.
    fn while_visible(
        window: &mut Window,
        cx: &mut Context<Self>,
        poll: impl AsyncFnOnce(WeakEntity<Self>, &mut AsyncWindowContext) + Clone + 'static,
    ) -> Subscription {
        // The smoke driver draws into a permanently hidden window.
        let smoke = effects::smoke();
        let mut task = (smoke || window.is_visible()).then(|| cx.spawn_in(window, poll.clone()));
        cx.observe_window_visibility(window, move |_, visibility, window, cx| {
            if visibility.is_visible() || smoke {
                task.get_or_insert_with(|| cx.spawn_in(window, poll.clone()));
            } else {
                task = None;
            }
        })
    }

    /// A failed read changes nothing: the next one may succeed. Until `apply`
    /// returns true the page cannot take the rows yet, so it is offered them again.
    fn poll_history<T: Send + 'static>(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        read: impl Fn(&Client) -> io::Result<Option<Vec<T>>> + Copy + Send + 'static,
        apply: impl Fn(&mut Self, &mut Vec<T>, &mut Window, &mut Context<Self>) -> bool
        + Clone
        + 'static,
    ) -> Subscription {
        let client = self.client.clone();
        Self::while_visible(window, cx, async move |this, cx| {
            loop {
                let reader = client.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { read(&reader) })
                    .await;
                let soon = Duration::from_millis(100);
                let mut delay = Duration::from_secs(2);
                match result {
                    // The daemon has yet to read it.
                    Ok(None) => delay = soon,
                    Ok(Some(mut rows)) => loop {
                        let applied =
                            this.update_in(cx, |this, w, cx| apply(this, &mut rows, w, cx));
                        match applied {
                            Ok(true) => break,
                            Ok(false) => cx.background_executor().timer(soon).await,
                            Err(_) => return,
                        }
                    },
                    Err(_) => (),
                }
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
        let (commands, mut reports) =
            Commands::start(Connection::new(client.clone(), settings.clone()));
        let target = client.take_activation().ok().flatten();
        let requested = match target {
            Some(Activation::Session(id)) => Some(id),
            _ => None,
        };
        let sidebar = Navigation::new(sidebar, requested);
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
            browse_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            choices: launch_choices::Choices::detect(),
            launch: Default::default(),
            shells,
            client: client.clone(),
            socket: client.socket.clone(),
            commands,
            sidebar,
            first_open: None,
            past: None,
            graphs: Default::default(),
            editor: editor::Browser::new(cx),
            pane: None,
            focus: cx.focus_handle(),
            search_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            toggle_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            row_focus: None,
            clicked: None,
            leaving_menu: None,
            leaving_quick: None,
            hidden: false,
            split: resize::Split::load(sidebar_path),
            drag: None,
            scroll: Default::default(),
        };
        desktop.show_updates(client.updates().ok(), cx);
        let login = client.clone();
        cx.spawn(async move |desktop, cx| {
            let path = cx
                .background_executor()
                .spawn(async move { login.login_path() })
                .await;
            if let Ok(Some(path)) = path {
                gsp_agents::environment::adopt(vec![("PATH".into(), path)]);
                let _ = desktop.update(cx, |this, cx| {
                    this.choices.refresh();
                    cx.notify();
                });
            }
        })
        .detach();
        if desktop.sidebar.current().is_some() {
            desktop.show(window, cx);
        } else {
            desktop.sync_page(window, cx);
            desktop.focus.focus(window, cx);
        }
        if target == Some(Activation::Quit) {
            desktop.send(Command::Quit { confirmed: false }, cx);
        }
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                base::apply_system_reduce_motion(cx);
                this.refresh_files(window, cx);
                this.check_shell();
                cx.notify();
            } else {
                this.save_on_blur(window, cx);
            }
            this.update_viewing(window)
        })
        .detach();
        cx.on_release(|this, cx| this.flush_tabs(cx)).detach();
        cx.on_app_quit(|this, cx| {
            this.flush_tabs(cx);
            this.commands.close();
            async {}
        })
        .detach();
        cx.spawn_in(window, async move |desktop, cx| {
            loop {
                let (receiver, report) = cx
                    .background_executor()
                    .spawn(async move {
                        let report = reports.recv();
                        (reports, report)
                    })
                    .await;
                reports = receiver;
                let Ok(report) = report else { break };
                if desktop
                    .update_in(cx, |this, window, cx| this.finish(report, window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        desktop
    }

    fn finish(&mut self, report: Report, window: &mut Window, cx: &mut Context<Self>) {
        let state = |this: &Self| (this.pending(), this.error());
        let before = state(self);
        let (outcomes, sidebar) = self.commands.finish(report);
        if before != state(self) {
            cx.notify();
        }
        let (mut select, mut workspace, mut confirm) = (None, false, vec![]);
        for outcome in outcomes {
            match outcome {
                Outcome::Workspace => workspace = true,
                Outcome::Select(id) => select = Some(id),
                Outcome::Confirm(action) => confirm.push(action),
                Outcome::Activate(action) => {
                    effects::raise(window, cx);
                    self.send(Command::Shown, cx);
                    match action {
                        Activation::Session(id) => {
                            window.close_all_dialogs(cx);
                            confirm.clear();
                            self.sidebar.activate();
                            select = Some(id);
                        }
                        Activation::Quit => {
                            confirm.clear();
                            self.quit(window, cx);
                        }
                        Activation::Open => (),
                    }
                }
                Outcome::Unsubscribed => {
                    if self.sidebar.subscription_missing() {
                        cx.notify();
                    }
                }
                Outcome::Settings(next) => self.apply_settings(*next, window, cx),
                Outcome::Updates(state) => self.show_updates(Some(state), cx),
                Outcome::ConfirmQuit(running) => self.confirm_quit(running, window, cx),
                Outcome::Stopped => cx.quit(),
                Outcome::Updated => (),
            }
        }
        let Some(sidebar) = sidebar else { return };
        if select.is_some() {
            self.leave_file(window, cx);
        }
        if workspace && select.is_none() {
            let change = self.sidebar.workspace_selected(sidebar);
            self.apply(change, window, cx);
        } else {
            self.refresh(sidebar, select, window, cx);
        }
        self.sync_roots(window, cx);
        // Names what it asks about, so the list has to be there first.
        for action in confirm {
            self.confirm_action(action, window, cx);
        }
    }

    fn refresh(
        &mut self,
        sidebar: Sidebar,
        select: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(change) = self.sidebar.refresh(sidebar, select) {
            self.apply(change, window, cx);
        } else if matches!(self.visible_page(), Page::Overview(_)) {
            // Refresh elapsed times even when no activity has changed.
            cx.notify();
        }
    }

    /// Keeps what the current page needs, and nothing from the page before it.
    fn sync_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.sidebar.underlying();
        if page != Page::FirstOpen {
            self.first_open = None;
        } else if self.first_open.is_none() {
            self.first_open = Some(self.start_picker(window, cx));
        }
        let shown = self
            .past
            .as_ref()
            .map(|past| Page::Overview(past.workspace));
        if shown != Some(page) {
            self.graphs.poll = match page {
                Page::Overview(id) => Some(self.watch_graph(id, window, cx)),
                _ => None,
            };
            self.past = match page {
                Page::Overview(id) => Some(self.start_past(id, window, cx)),
                _ => None,
            };
        }
    }

    fn apply(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_page(window, cx);
        match change {
            Change::Open => self.show(window, cx),
            Change::Workspace => {
                self.pane = None;
                self.reveal_current();
                self.focus_content(window, cx);
            }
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
                // An agent can start or exit without replacing the terminal pane.
                if !close && let (Some(pane), Some(row)) = (&self.pane, self.sidebar.current()) {
                    pane.update(cx, |pane, _| {
                        pane.running_agent = row.session.agent.as_ref().map(|a| a.kind)
                    });
                }
                if close && self.pane.take().is_some() {
                    self.focus_content(window, cx);
                }
            }
        }
        cx.notify();
    }

    fn remember_selection(&mut self) {
        if let Some(row) = self.sidebar.current() {
            let change = Organize::Select(row.session.id);
            self.commands.send(Command::Organize(change));
        }
    }

    fn open(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_file(window, cx);
        if self.sidebar.open(id) {
            self.show(window, cx);
        } else {
            self.send(Command::Restore(id), cx);
        }
    }

    /// Selecting a session is read-only, even after a fresh core or unarchive.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_selection();
        self.reveal_current();
        self.commands.dismiss_error();
        let Some(row) = self.sidebar.current() else {
            return;
        };
        self.pane = {
            let source = Source {
                live: row.live,
                session: row.session.clone(),
                socket: self.socket.clone(),
            };
            let pane = cx.new(|cx| {
                Pane::new(
                    source,
                    self.width(window),
                    &self.settings,
                    self.settings.active_theme(self.system_light),
                    window,
                    cx,
                )
            });
            cx.subscribe_in(&pane, window, Self::terminal_link).detach();
            cx.subscribe(&pane, |this, pane, _: &crate::pane::Submitted, _| {
                // The report can arrive just after another session replaced this one.
                if this.pane.as_ref() == Some(&pane)
                    && let Some(row) = this.sidebar.current()
                    && row.status != gsp_core::Status::Blocked
                {
                    this.commands.send(Command::Activity(row.session.id));
                }
            })
            .detach();
            Some(pane)
        };
        self.sync_page(window, cx);
        self.focus_content(window, cx);
        cx.notify();
    }

    fn visible_page(&self) -> Page {
        self.sidebar.visible_page(self.editor.editing())
    }

    /// The page that remains when Settings closes.
    fn content(&self) -> Page {
        self.sidebar.content(self.editor.editing())
    }

    /// Uncovers the page the user just asked for.
    fn leave_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.content() == Page::File {
            self.switch_mode(false, window, cx);
        }
    }

    fn can_focus_content(&self, window: &mut Window, cx: &mut App) -> bool {
        // The GPUI root does not exist yet during initial pane creation.
        let dialog = window.root::<component::Root>().is_some() && window.has_active_dialog(cx);
        self.sidebar
            .can_focus_content(self.editor.editing(), dialog)
    }

    /// Moves the keyboard to content that appeared, unless something covers it.
    fn focus_content(&self, window: &mut Window, cx: &mut App) {
        if self.can_focus_content(window, cx) {
            self.pane_focus(cx).focus(window, cx);
        }
    }

    fn update_viewing(&mut self, window: &Window) {
        let active = window.is_window_active();
        self.sidebar
            .sync_viewing(active, self.editor.editing(), |id| {
                self.commands.send(Command::Viewing(id));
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

    fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        if matches!(command, Command::Quit { .. } | Command::InstallUpdate(_)) {
            self.flush_tabs(cx);
        }
        self.commands.send(command);
        cx.notify();
    }

    pub fn pending(&self) -> bool {
        self.commands.pending()
    }

    pub fn error(&self) -> Option<String> {
        self.commands.error().map(str::to_owned)
    }

    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    pub fn dormant_selection(&self) -> Option<(u64, usize)> {
        let row = self.sidebar.current()?;
        (!row.live && self.pane.is_some() && !self.pending() && self.error().is_none())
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

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.key == "escape" && self.cancel_drag(cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        match self.sidebar.overlay() {
            Some(Overlay::Menu | Overlay::Rename) => return self.menu_key(key, window, cx),
            Some(Overlay::Quick) => return self.quick_key(key, window, cx),
            None => {}
        }
        if self.editor.active && self.manage_key(key, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        let mods = key.modifiers;
        let file = self.content() == Page::File;
        if key.key == "escape"
            && mods == Modifiers::default()
            && let Page::Overview(id) = self.visible_page()
            && self.overview_back(id, window, cx)
        {
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        if crate::keys::shortcut_modifiers(key, cfg!(target_os = "macos")) {
            match key.key.to_ascii_lowercase().as_str() {
                "f6" if mods.shift => {
                    if self.hidden {
                        self.toggle(window, cx);
                    }
                    self.search_focus.focus(window, cx);
                }
                "e" if mods.shift => self.switch_mode(!self.editor.active, window, cx),
                "p" if mods.shift
                    || (self.editor.active
                        && !self
                            .pane
                            .as_ref()
                            .is_some_and(|pane| pane.read(cx).focus.is_focused(window))) =>
                {
                    self.open_quick(window, cx)
                }
                "n" if mods.shift => self.new_session(cx),
                "b" if mods.shift => self.toggle(window, cx),
                "s" if !mods.shift && file => self.save_current(window, cx),
                "w" if !mods.shift && file => self.close_current_tab(window, cx),
                "tab" if file => self.step_tab(mods.shift, window, cx),
                "tab" => {
                    if self.sidebar.step(mods.shift) {
                        self.show(window, cx);
                    }
                }
                _ => return,
            }
        } else if !file && mods == Modifiers::default() && self.picker_key(&key.key, window, cx) {
            cx.notify();
        } else if key.key == "enter"
            && mods == Modifiers::default()
            && self.pane_focus(cx).is_focused(window)
            && self.visible_page() == Page::Session
            && self
                .pane
                .as_ref()
                .is_none_or(|pane| pane.read(cx).reading.query.is_none())
            && let Some(row) = self.sidebar.current()
            && !row.live
        {
            self.send(Command::Manage(Action::Resume(row.session.id), false), cx);
        } else {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
    }
}

#[cfg(test)]
mod tests {
    use gsp_core::{Session, SessionRow, Sidebar};

    /// Lists sessions by id and terminal. A capitalized terminal has ended.
    pub(super) fn list(rows: &[(u64, &str)]) -> Sidebar {
        let rows = rows.iter().map(|&(id, terminal)| SessionRow {
            session: Session {
                id,
                workspace_id: 1,
                workspace: "/w".into(),
                terminal: terminal.into(),
                agent: None,
            },
            live: terminal.starts_with(|c: char| c.is_lowercase()),
            updated: id,
            activity: Default::default(),
            command: None,
            label: Default::default(),
            status: Default::default(),
        });
        Sidebar {
            updates_delayed: false,
            temporary_playground: true,
            selected: None,
            rows: rows.collect(),
            archived: Vec::new(),
            undo_remove: None,
            workspaces: vec![gsp_core::Workspace {
                id: 1,
                directory: "/w".into(),
                name: "w".into(),
                folded: false,
                archived: false,
            }],
            selected_workspace: None,
        }
    }

    /// A hidden window whose daemon fails every request.
    #[cfg(feature = "ui-smoke")]
    pub(super) fn offline(
        sidebar: Sidebar,
        cx: &gpui_kit::TestAppContext,
    ) -> (
        gpui_kit::Entity<super::Desktop>,
        gpui_kit::VisualTestContext,
    ) {
        use gpui_kit::AppContext as _;
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("graspace-gui-test-{}-{next}", std::process::id());
        let home = std::env::temp_dir().join(name);
        std::fs::create_dir(&home).unwrap();
        // Two one-letter paths that nothing listens on.
        let written = std::fs::write(home.join("daemon.addr"), [1, b'x', 1, b'x']);
        let client = gsp_daemon::Client::connect(&home);
        std::fs::remove_dir_all(&home).unwrap();
        written.unwrap();
        let client = client.unwrap();
        let opening = cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(Default::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    let (settings, width) = (Default::default(), home.join("sidebar-width"));
                    let mut desktop =
                        super::Desktop::new(client, sidebar, settings, vec![], width, window, cx);
                    // Its reports arrive in real time, so the test clock could never go idle.
                    desktop.commands.close();
                    desktop
                })
            })
        });
        cx.run_until_parked();
        let (window, desktop) = cx.foreground_executor().block_test(opening).unwrap();
        (
            desktop,
            gpui_kit::VisualTestContext::from_window(window, cx),
        )
    }

    #[cfg(feature = "ui-smoke")]
    #[gpui_kit::test]
    fn hidden_pages_stop_reading_until_restored(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{VisualContext as _, WindowVisibility};
        use std::sync::atomic::{AtomicUsize, Ordering};
        static READS: AtomicUsize = AtomicUsize::new(0);
        let mut sidebar = list(&[]);
        sidebar.selected_workspace = Some(1);
        let (desktop, mut cx) = offline(sidebar, cx);
        let _poll = cx.update_window_entity(&desktop, |desktop, window, cx| {
            desktop.poll_history(
                window,
                cx,
                |_| {
                    READS.fetch_add(1, Ordering::Relaxed);
                    Ok(Some(vec![()]))
                },
                |_, _, _, _| true,
            )
        });
        cx.run_until_parked();
        assert_eq!(READS.load(Ordering::Relaxed), 1);
        cx.simulate_visibility_change(WindowVisibility::Hidden);
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.run_until_parked();
        assert_eq!(READS.load(Ordering::Relaxed), 1);
        cx.simulate_visibility_change(WindowVisibility::Visible);
        cx.run_until_parked();
        assert_eq!(READS.load(Ordering::Relaxed), 2);
    }

    #[cfg(feature = "ui-smoke")]
    #[gpui_kit::test]
    fn a_confirmation_knows_the_list_it_came_with(cx: &mut gpui_kit::TestAppContext) {
        use super::{Action, Outcome, Report};
        use gpui_kit::{VisualContext as _, component::WindowExt as _};
        use gsp_core::ListTarget::{Session, Workspace};

        let (desktop, mut cx) = offline(list(&[]), cx);
        for (target, asks) in [
            (Session(1), true),
            (Session(9), false),
            (Workspace(9), false),
        ] {
            cx.update_window_entity(&desktop, |desktop, window, cx| {
                let outcomes = vec![Outcome::Confirm(Action::Archive(target))];
                desktop.finish(Report::new(outcomes, list(&[(1, "a")])), window, cx);
                assert_eq!(window.has_active_dialog(cx), asks, "{target:?}");
                window.close_all_dialogs(cx);
            });
        }
    }

    #[cfg(feature = "ui-smoke")]
    #[gpui_kit::test]
    fn opening_an_overview_uncovers_it(cx: &mut gpui_kit::TestAppContext) {
        use super::{menu_actions::MenuAction, navigation::Page};
        use gpui_kit::VisualContext as _;

        let (desktop, mut cx) = offline(list(&[]), cx);
        cx.update_window_entity(&desktop, |desktop, window, cx| {
            let file = gsp_core::Place::external("/w/a".into());
            desktop.open_editor_file(file, window, cx);
            assert_eq!(desktop.visible_page(), Page::File);
            desktop.perform(MenuAction::OpenOverview(1), window, cx);
            assert_ne!(desktop.visible_page(), Page::File);
        });
    }

    #[cfg(feature = "ui-smoke")]
    #[gpui_kit::test]
    fn a_refused_restore_leaves_the_keyboard_on_the_page(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{Keystroke, VisualContext as _};

        let mut sidebar = list(&[]);
        sidebar.archived = list(&[(1, "A")]).rows;
        let (desktop, mut cx) = offline(sidebar, cx);
        cx.update_window_entity(&desktop, |desktop, window, cx| {
            desktop.open_quick(window, cx);
            desktop.quick_key(&Keystroke::parse("enter").unwrap(), window, cx);
            assert!(desktop.sidebar.quick().is_none());
            assert!(desktop.pane_focus(cx).is_focused(window));
        });
    }

    #[cfg(feature = "ui-smoke")]
    #[gpui_kit::test]
    fn a_double_click_renames_the_session_clicked_first(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{
            MouseButton, MouseDownEvent, MouseUpEvent, VisualContext as _, point, px,
            test::TestWindowExt as _,
        };

        let (desktop, mut cx) = offline(list(&[(1, "a"), (2, "b")]), cx);
        let row = cx.update(|window, cx| {
            // Rows glide to a new place; the test clock would leave them on the way.
            cx.set_reduce_motion(true);
            window.render_frame(cx);
            point(px(100.), window.find("pin-2").bounds().center().y)
        });
        let outside = point(px(600.), px(300.));
        let click = |cx: &mut gpui_kit::VisualTestContext, position, click_count| {
            let button = MouseButton::Left;
            cx.simulate_event(MouseDownEvent {
                position,
                button,
                click_count,
                ..Default::default()
            });
            cx.simulate_event(MouseUpEvent {
                position,
                button,
                click_count,
                ..Default::default()
            });
        };
        let state = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update_window_entity(&desktop, |desktop, _, _| {
                let open = desktop.sidebar.current().map(|row| row.session.id);
                (open, desktop.sidebar.rename().map(|(id, _)| *id))
            })
        };

        click(&mut cx, row, 1);
        assert_eq!(state(&mut cx), (Some(2), None));
        // Opening b moves it above a, which is now under the pointer.
        cx.update_window_entity(&desktop, |desktop, window, cx| {
            desktop.refresh(list(&[(2, "b"), (1, "a")]), None, window, cx);
        });
        cx.update(|window, cx| window.render_frame(cx));
        click(&mut cx, row, 2);
        assert_eq!(state(&mut cx), (Some(2), Some(2)));
        click(&mut cx, row, 3);
        assert_eq!(state(&mut cx), (Some(2), Some(2)));

        // A first click elsewhere ends the pair: the next one only opens its own row.
        cx.update_window_entity(&desktop, |desktop, _, cx| {
            desktop.sidebar.close_rename();
            cx.notify();
        });
        click(&mut cx, outside, 1);
        click(&mut cx, row, 2);
        assert_eq!(state(&mut cx), (Some(1), None));
    }
}

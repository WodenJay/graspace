//! Runs what the user asks for in order, away from the UI thread.
use gsp_core::{Activation, Failure, ListTarget, Organize, Removal, Settings, Sidebar, Updates};
use gsp_daemon::Client;
use std::{
    io,
    path::PathBuf,
    sync::{Arc, mpsc},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Resume(u64),
    Archive(ListTarget),
    Remove(ListTarget),
}

pub(super) enum Command {
    AddWorkspace(PathBuf),
    Create(u64, Option<gsp_core::AgentKind>),
    Conversation(u64, gsp_core::AgentKind, String),
    Manage(Action, bool),
    Restore(u64),
    Activity(u64),
    Viewing(Option<u64>),
    Organize(Organize),
    Undo(u64),
    Edit(Box<dyn FnOnce(&mut Settings) + Send>),
    AutomaticUpdates(bool),
    CheckForUpdates,
    InstallUpdate(String),
    StoreTabs(Arc<gsp_daemon::Tabs>),
    /// The UI thread handled an activation.
    Shown,
    Quit {
        confirmed: bool,
    },
}

#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    Workspace,
    Select(u64),
    Confirm(Action),
    Activate(Activation),
    Unsubscribed,
    Updated,
    Settings(Box<Settings>),
    Updates(Updates),
    /// This many tasks still run.
    ConfirmQuit(usize),
    Stopped,
}

impl Outcome {
    /// Names something the window may not know yet.
    fn needs_list(&self) -> bool {
        matches!(
            self,
            Self::Workspace | Self::Select(_) | Self::Confirm(_) | Self::Activate(_)
        )
    }
}

const TABS_ERROR: &str = "Could not keep open tabs. Save your edits before closing.";

impl Command {
    /// Ends with another session on screen.
    fn starts(&self) -> bool {
        matches!(
            self,
            Self::Create(..)
                | Self::Conversation(..)
                | Self::Manage(Action::Resume(_), _)
                | Self::Restore(_)
        )
    }

    /// A second press while a session starts would start another one. A restored
    /// session or a confirmed resume has no control left to press again.
    fn ignored_while_starting(&self) -> bool {
        self.starts() && !matches!(self, Self::Restore(_) | Self::Manage(_, true))
    }

    /// Sent by the window itself, so its failures mean nothing to the user.
    fn automatic(&self) -> bool {
        matches!(
            self,
            Self::Activity(_)
                | Self::Viewing(_)
                | Self::Shown
                | Self::Organize(Organize::Select(_))
        )
    }

    fn explain(&self) -> fn(io::Error) -> Option<String> {
        match self {
            Self::Edit(_) | Self::AutomaticUpdates(_) => {
                |_| Some("Could not save settings. Try again.".into())
            }
            Self::StoreTabs(_) => |_| Some(TABS_ERROR.into()),
            Self::Quit { .. } => |_| Some("Could not quit Graspace. Try again.".into()),
            // The updates page polls its own state, including an unreachable daemon.
            Self::CheckForUpdates | Self::InstallUpdate(_) => |_| None,
            _ if self.automatic() => |_| None,
            _ => |error| Some(message(error)),
        }
    }
}

fn log(error: io::Error) -> io::Error {
    eprintln!("Command failed: {error}");
    error
}

fn message(error: io::Error) -> String {
    match Failure::from(error) {
        failure @ (Failure::WorkspaceConflict | Failure::SaveTargetMissing) => {
            return failure.to_string();
        }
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

/// What the worker needs from the daemon.
pub(super) trait Daemon {
    fn run(&mut self, command: Command) -> io::Result<Outcome>;
    /// Called when the user has asked for nothing.
    fn idle(&mut self) -> io::Result<Outcome>;
    fn sidebar(&mut self) -> io::Result<Sidebar>;
}

pub(super) struct Connection {
    client: Client,
    viewing: Option<gsp_daemon::Viewing>,
    // The window can show other values than the daemon saved, such as a font
    // replacing one that is no longer installed.
    settings: Settings,
    /// Idle polls since an activation the UI thread has yet to handle.
    unanswered: Option<u32>,
}

/// About ten seconds.
const STUCK_POLLS: u32 = 20;

fn home() -> io::Result<PathBuf> {
    crate::shell::home().map_err(io::Error::other)
}

impl Connection {
    pub fn new(client: Client, settings: Settings) -> Self {
        Self {
            client,
            viewing: None,
            settings,
            unanswered: None,
        }
    }
}

impl Daemon for Connection {
    fn run(&mut self, command: Command) -> io::Result<Outcome> {
        let client = &self.client;
        Ok(match command {
            Command::AddWorkspace(path) => {
                client.add_workspace(&path)?;
                Outcome::Workspace
            }
            Command::Organize(change) => {
                let selects = matches!(change, Organize::SelectWorkspace(_));
                client.organize(change)?;
                if selects {
                    Outcome::Workspace
                } else {
                    Outcome::Updated
                }
            }
            Command::Conversation(workspace, kind, id) => {
                Outcome::Select(client.open_conversation(workspace, kind, &id)?.id)
            }
            Command::Create(id, Some(kind)) => Outcome::Select(client.create_agent(id, kind)?.id),
            Command::Create(id, None) => Outcome::Select(client.create(id)?.id),
            Command::Manage(Action::Resume(id), confirmed) => {
                match client.reopen_with_defaults(id, confirmed)? {
                    Some(row) => Outcome::Select(row.id),
                    None => Outcome::Confirm(Action::Resume(id)),
                }
            }
            Command::Restore(id) => {
                client.organize(Organize::Reveal(id))?;
                Outcome::Select(id)
            }
            Command::Manage(Action::Archive(target), confirmed) => {
                let archived = match target {
                    ListTarget::Session(id) => client.archive(id, confirmed)?,
                    ListTarget::Workspace(id) => client.archive_workspace(id, confirmed)?,
                };
                if archived {
                    Outcome::Updated
                } else {
                    Outcome::Confirm(Action::Archive(target))
                }
            }
            Command::Manage(Action::Remove(target), confirmed) => {
                match client.remove(target, confirmed)? {
                    Removal::Confirm => Outcome::Confirm(Action::Remove(target)),
                    Removal::Undo | Removal::Done => Outcome::Updated,
                }
            }
            Command::Undo(id) => {
                client.undo_remove(id)?;
                Outcome::Updated
            }
            Command::Viewing(id) => {
                self.viewing = None;
                self.viewing = id.map(|id| client.viewing(id)).transpose()?;
                Outcome::Updated
            }
            Command::Activity(id) => {
                client.activity(id)?;
                Outcome::Updated
            }
            Command::Edit(edit) => {
                let mut next = self.settings.clone();
                edit(&mut next);
                client.set_settings(&next)?;
                self.settings = next.clone();
                Outcome::Settings(Box::new(next))
            }
            Command::AutomaticUpdates(enabled) => {
                Outcome::Updates(client.set_automatic_updates(enabled)?)
            }
            Command::StoreTabs(tabs) => {
                client.files()?.store_tabs(&tabs)?;
                Outcome::Updated
            }
            Command::Shown => {
                self.unanswered = None;
                gsp_daemon::window::shown(&home()?)?;
                Outcome::Updated
            }
            Command::CheckForUpdates => Outcome::Updates(client.check_for_updates()?),
            Command::InstallUpdate(version) => Outcome::Updates(client.install_update(&version)?),
            Command::Quit { confirmed: false } => match client.request_quit()? {
                0 => Outcome::Stopped,
                running => Outcome::ConfirmQuit(running),
            },
            Command::Quit { confirmed: true } => {
                client.quit_all()?;
                Outcome::Stopped
            }
        })
    }

    fn idle(&mut self) -> io::Result<Outcome> {
        let activation = self.client.take_activation()?;
        if let Some(polls) = &mut self.unanswered {
            *polls += 1;
            // The user opened Graspace again and the UI thread is stuck. This
            // thread has already sent every draft, so make way for a new window.
            if *polls >= STUCK_POLLS && gsp_daemon::window::requested(&home()?) {
                std::process::exit(0);
            }
        }
        Ok(match activation {
            Some(action) => {
                self.unanswered.get_or_insert(0);
                Outcome::Activate(action)
            }
            // Retry only on idle polls, never on every frame or RPC error.
            None if self.viewing.is_none() => Outcome::Unsubscribed,
            None => Outcome::Updated,
        })
    }

    fn sidebar(&mut self) -> io::Result<Sidebar> {
        let sidebar = self.client.sidebar();
        // The UI thread hears of an activation only together with the list.
        if let (Err(_), Some(polls)) = (&sidebar, &mut self.unanswered) {
            *polls = 0;
        }
        sidebar
    }
}

/// What one command or idle poll led to.
#[derive(Default)]
pub(super) struct Report {
    outcomes: Vec<Outcome>,
    /// Read after every outcome here, so an older one can't undo a selection.
    sidebar: Option<Sidebar>,
    started: usize,
    /// The daemon refused the command.
    refused: Option<String>,
    tabs_saved: bool,
    offline: Option<String>,
}

#[cfg(all(test, feature = "ui-smoke"))]
impl Report {
    pub fn new(outcomes: Vec<Outcome>, sidebar: Sidebar) -> Self {
        Self {
            outcomes,
            sidebar: Some(sidebar),
            ..Default::default()
        }
    }
}

pub(super) struct Worker<D> {
    daemon: D,
    queue: mpsc::Receiver<Command>,
    /// Outcomes waiting for a readable list, with whether each started a session.
    undelivered: Vec<(Outcome, bool)>,
    interval: Duration,
    pending_tabs: Option<Arc<gsp_daemon::Tabs>>,
}

impl<D: Daemon> Worker<D> {
    /// Waits for a command or the next idle poll. None once the window has
    /// closed and every command has run.
    fn next(&mut self) -> Option<Report> {
        use mpsc::RecvTimeoutError::{Disconnected, Timeout};
        let mut report = Report::default();
        let command = self.queue.recv_timeout(self.interval);
        // Retry on idle and once more before closing or stopping the daemon.
        if matches!(command, Err(_) | Ok(Command::Quit { .. }))
            && let Some(tabs) = &self.pending_tabs
        {
            match self.daemon.run(Command::StoreTabs(tabs.clone())) {
                Ok(_) => {
                    self.pending_tabs = None;
                    report.tabs_saved = true;
                }
                Err(error) => {
                    log(error);
                    report.refused = Some(TABS_ERROR.into());
                    if matches!(command, Ok(Command::Quit { .. })) {
                        return Some(report);
                    }
                }
            }
        }
        match command {
            Ok(command) => {
                let snapshot = match &command {
                    Command::StoreTabs(tabs) => Some(tabs.clone()),
                    _ => None,
                };
                let (started, explain) = (command.starts(), command.explain());
                match self.daemon.run(command) {
                    Ok(Outcome::Stopped) => {
                        report.outcomes.push(Outcome::Stopped);
                        return Some(report);
                    }
                    Ok(outcome) => {
                        if snapshot.is_some() {
                            self.pending_tabs = None;
                            report.tabs_saved = true;
                        }
                        self.undelivered.push((outcome, started));
                    }
                    Err(error) => {
                        if snapshot.is_some() {
                            self.pending_tabs = snapshot;
                        }
                        report.started = usize::from(started);
                        report.refused = explain(log(error));
                        return Some(report);
                    }
                }
            }
            Err(Timeout) => match self.daemon.idle() {
                Ok(outcome) => self.undelivered.push((outcome, false)),
                Err(error) => {
                    report.offline = Some(message(log(error)));
                    return Some(report);
                }
            },
            Err(Disconnected) => return None,
        }
        match self.daemon.sidebar() {
            Ok(sidebar) => report.sidebar = Some(sidebar),
            Err(error) => report.offline = Some(message(log(error))),
        }
        let listed = report.sidebar.is_some();
        for (outcome, started) in std::mem::take(&mut self.undelivered) {
            if listed || !outcome.needs_list() {
                report.outcomes.push(outcome);
                report.started += usize::from(started);
            } else {
                self.undelivered.push((outcome, started));
            }
        }
        Some(report)
    }
}

/// The window's end of the queue.
pub(super) struct Commands {
    queue: Option<mpsc::Sender<Command>>,
    stopped: Option<mpsc::Receiver<()>>,
    starting: usize,
    error: Option<String>,
    offline: Option<String>,
}

impl Drop for Commands {
    fn drop(&mut self) {
        self.close();
    }
}

impl Commands {
    fn new<D: Daemon>(daemon: D) -> (Self, Worker<D>) {
        let (sender, receiver) = mpsc::channel();
        let commands = Self {
            queue: Some(sender),
            stopped: None,
            starting: 0,
            error: None,
            offline: None,
        };
        let worker = Worker {
            daemon,
            queue: receiver,
            undelivered: Vec::new(),
            interval: Duration::from_millis(500),
            pending_tabs: None,
        };
        (commands, worker)
    }

    pub fn start(daemon: impl Daemon + Send + 'static) -> (Self, mpsc::Receiver<Report>) {
        let (mut commands, mut worker) = Self::new(daemon);
        let (sender, reports) = mpsc::channel();
        let (running, stopped) = mpsc::channel();
        commands.stopped = Some(stopped);
        std::thread::spawn(move || {
            let _running: mpsc::Sender<()> = running;
            while let Some(report) = worker.next() {
                // Commands still run after the window stops listening.
                let _ = sender.send(report);
            }
        });
        (commands, reports)
    }

    /// The process exits with its last window, so wait for what the user just
    /// asked for, but not for a daemon that hangs.
    pub fn close(&mut self) {
        self.queue = None;
        if let Some(stopped) = self.stopped.take() {
            let _ = stopped.recv_timeout(Duration::from_secs(2));
        }
    }

    pub fn send(&mut self, command: Command) {
        if self.pending() && command.ignored_while_starting() {
            return;
        }
        if !command.automatic() && !matches!(command, Command::StoreTabs(_)) {
            self.error = None;
        }
        let starts = command.starts();
        let sent = self.queue.as_ref().map(|queue| queue.send(command));
        if matches!(sent, Some(Ok(()))) && starts {
            self.starting += 1;
        }
    }

    /// Whether a session is about to open.
    pub fn pending(&self) -> bool {
        self.starting > 0
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref().or(self.offline.as_deref())
    }

    /// The user moved on from what failed.
    pub fn dismiss_error(&mut self) {
        self.error = None;
    }

    /// Returns what the window still has to show.
    pub fn finish(&mut self, report: Report) -> (Vec<Outcome>, Option<Sidebar>) {
        self.starting -= report.started;
        if report.tabs_saved && self.error.as_deref() == Some(TABS_ERROR) {
            self.error = None;
        }
        if report.refused.is_some() {
            self.error = report.refused;
        }
        if report.sidebar.is_some() {
            self.offline = None;
        } else if report.offline.is_some() {
            self.offline = report.offline;
        }
        (report.outcomes, report.sidebar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers every command, but only lists sessions while it is online.
    struct Fake {
        online: bool,
        refuse: bool,
        ran: mpsc::Sender<()>,
    }

    impl Daemon for Fake {
        fn run(&mut self, command: Command) -> io::Result<Outcome> {
            let _ = self.ran.send(());
            if self.refuse {
                return Err(Failure::InvalidName.into());
            }
            Ok(match command {
                Command::Create(id, _) | Command::Restore(id) => Outcome::Select(id),
                Command::Manage(action, false) => Outcome::Confirm(action),
                Command::Quit { .. } => Outcome::Stopped,
                _ => Outcome::Updated,
            })
        }

        fn idle(&mut self) -> io::Result<Outcome> {
            if self.online {
                Ok(Outcome::Updated)
            } else {
                Err(io::ErrorKind::ConnectionRefused.into())
            }
        }

        fn sidebar(&mut self) -> io::Result<Sidebar> {
            self.idle().map(|_| crate::sidebar::tests::list(&[]))
        }
    }

    fn fake() -> Fake {
        Fake {
            online: true,
            refuse: false,
            ran: mpsc::channel().0,
        }
    }

    fn start() -> (Commands, Worker<Fake>) {
        let (commands, mut worker) = Commands::new(fake());
        worker.interval = Duration::from_millis(1);
        (commands, worker)
    }

    fn step(commands: &mut Commands, worker: &mut Worker<Fake>) -> Vec<Outcome> {
        commands.finish(worker.next().unwrap()).0
    }

    const CREATE: Command = Command::Create(1, None);

    #[test]
    fn an_outcome_waits_for_the_list_it_refers_to() {
        let archive = Action::Archive(ListTarget::Session(1));
        for (command, expected) in [
            (CREATE, Outcome::Select(1)),
            (Command::Manage(archive, false), Outcome::Confirm(archive)),
        ] {
            let (mut commands, mut worker) = start();
            worker.daemon.online = false;
            commands.send(command);
            let pending = commands.pending();
            assert_eq!(step(&mut commands, &mut worker), []);
            assert!(commands.error().is_some());
            assert_eq!(commands.pending(), pending);

            // Commands that need no list go on meanwhile.
            commands.send(Command::AutomaticUpdates(true));
            assert_eq!(step(&mut commands, &mut worker), [Outcome::Updated]);

            worker.daemon.online = true;
            let outcomes = step(&mut commands, &mut worker);
            assert_eq!(outcomes, [expected, Outcome::Updated]);
            assert!(!commands.pending());
            assert_eq!(commands.error(), None);
        }
    }

    #[test]
    fn a_failed_checkpoint_retries_without_more_edits_even_on_close() {
        for close in [false, true] {
            let (mut commands, mut worker) = start();
            let (ran, log) = mpsc::channel();
            worker.daemon.ran = ran;
            worker.daemon.refuse = true;
            commands.send(Command::StoreTabs(Default::default()));
            step(&mut commands, &mut worker);
            assert!(commands.error().is_some());

            worker.daemon.refuse = false;
            if close {
                commands.close();
                assert!(worker.next().is_none());
            } else {
                step(&mut commands, &mut worker);
                step(&mut commands, &mut worker);
                assert_eq!(commands.error(), None);
            }
            assert_eq!(log.try_iter().count(), 2);
        }
    }

    #[test]
    fn closing_the_window_finishes_what_was_asked() {
        let (ran, log) = mpsc::channel();
        let (mut commands, _) = Commands::start(Fake { ran, ..fake() });
        for _ in 0..3 {
            commands.send(Command::Edit(Box::new(|_| ())));
        }
        drop(commands);
        assert_eq!(log.try_iter().count(), 3);
    }

    #[test]
    fn a_connection_error_goes_away_but_a_refusal_stays() {
        let (mut commands, mut worker) = start();
        worker.daemon.online = false;
        step(&mut commands, &mut worker);
        assert!(commands.error().is_some());
        worker.daemon.online = true;
        step(&mut commands, &mut worker);
        assert_eq!(commands.error(), None);

        worker.daemon.refuse = true;
        commands.send(Command::Organize(Organize::Rename(1, "\n".into())));
        step(&mut commands, &mut worker);
        step(&mut commands, &mut worker);
        assert_eq!(commands.error(), Some("Enter a name without line breaks."));
        commands.send(Command::Viewing(None));
        step(&mut commands, &mut worker);
        assert!(commands.error().is_some(), "the user did nothing yet");
        worker.daemon.refuse = false;
        commands.send(Command::Undo(1));
        assert_eq!(commands.error(), None);
    }

    #[test]
    fn restoring_waits_its_turn_while_another_session_starts() {
        let (mut commands, mut worker) = start();
        commands.send(CREATE);
        commands.send(CREATE);
        commands.send(Command::Restore(2));
        assert_eq!(
            step(&mut commands, &mut worker),
            [Outcome::Select(1)],
            "the repeated press is ignored"
        );
        assert!(commands.pending());
        assert_eq!(step(&mut commands, &mut worker), [Outcome::Select(2)]);
        assert!(!commands.pending());
    }

    #[test]
    fn quitting_needs_no_list_from_the_stopped_daemon() {
        let (mut commands, mut worker) = start();
        worker.daemon.online = false;
        commands.send(Command::Quit { confirmed: true });
        assert_eq!(step(&mut commands, &mut worker), [Outcome::Stopped]);
    }
}

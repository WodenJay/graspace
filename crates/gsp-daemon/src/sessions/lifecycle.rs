//! Starts terminals, and the daemon's hold on those already running.
use super::*;
use gsp_agents::Conversations;

fn screens(instance: &str) -> Option<PathBuf> {
    gsp_herdr_client::Accepted::directory(instance).map(|dir| dir.join("screens"))
}

impl Sessions {
    pub fn start(home: &Path, conversations: Conversations) -> io::Result<Self> {
        let mut records = Store::load(home)?;
        let backend = Backend::start(home, |previous| {
            // The daemon may have been offline when the old core exited.
            let output = Output::new(home, previous.and_then(screens));
            let rows = records.rows().to_vec();
            Endings::new(output).close(
                &mut records,
                &conversations,
                &rows,
                Records::forget_terminals,
            )
        })?;
        #[cfg(all(debug_assertions, feature = "ui-smoke"))]
        if std::env::var_os("GSP_SMOKE").is_some()
            && records.rows().is_empty()
            && home.join("session-list").is_file()
        {
            records.change(|r| r.add_ended_sessions(home))?;
        }
        Ok(Self {
            endings: Endings::new(Output::new(home, screens(backend.instance()))),
            backend,
            records,
            observers: Observers::new(conversations),
            retry: Retry::default(),
        })
    }
}

impl<B: Terminals> Sessions<B> {
    /// None asks the caller to confirm dropping the launch restrictions, which
    /// can grant additional tools.
    pub fn reopen(
        &mut self,
        id: u64,
        confirmed: bool,
        shell: Option<&Path>,
    ) -> io::Result<Option<Session>> {
        let mut session = self.records.get(id)?.clone();
        let live = self.backend.live()?;
        let is_live = |row: &Session| live.contains_key(&row.terminal);
        if is_live(&session) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        // Another session can already run this conversation.
        let conversation = session.agent.as_ref().and_then(|a| a.key());
        let running = conversation.and_then(|conversation| {
            let mut rows = self.records.holding(&conversation, is_live);
            rows.find(|row| is_live(row)).cloned()
        });
        if let Some(row) = running {
            self.organize(Organize::Reveal(row.id))?;
            return Ok(Some(row));
        }
        if let Some(agent) = &mut session.agent
            && agent.restricted
        {
            if !confirmed {
                return Ok(None);
            }
            agent.restricted = false;
        }
        self.endings.output.keep(&session);
        // Keep the restored row available for retry even if its workspace is missing.
        self.records.change(|r| r.unarchive(id))?;
        let moved = if session.agent.is_none() {
            self.endings.output.continue_shell(id)?
        } else {
            None
        };
        let result = self.launch(session, shell, false);
        if result.is_err()
            && let Some(moved) = moved
        {
            self.endings.output.restore_shell(id, moved)?;
        }
        result.map(Some)
    }

    pub(super) fn launch(
        &mut self,
        mut session: Session,
        shell: Option<&Path>,
        new: bool,
    ) -> io::Result<Session> {
        if session.workspace_id == gsp_core::PLAYGROUND {
            std::fs::create_dir_all(&session.workspace)?;
        }
        let args = self.observers.conversations.arguments(&mut session, new)?;
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let terminal = self.backend.launch(&session, shell, &args)?;
        relaunch(&mut session, terminal);
        let recorded = self.backend.follow(&session.terminal).and_then(|feed| {
            self.observers.attach(&session.terminal, Some(feed), false);
            self.records.change(|r| r.launched(session.clone()))
        });
        if let Err(error) = recorded {
            // Nothing would ever show or stop a terminal without a row.
            self.stop_terminal(&session, true)?;
            return Err(error);
        }
        Ok(session)
    }
}

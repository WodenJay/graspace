//! Keep output while the old terminal address is still valid.
use super::*;
use crate::backend::Live;

pub(crate) trait Terminals {
    fn live(&self) -> io::Result<Live>;
    fn launch(&self, row: &Session, shell: Option<&Path>) -> io::Result<String>;
    fn observe(&self, observers: &mut Observers, terminal: &str) -> io::Result<()>;
    fn stop_session(&self, row: &Session, confirmed: bool) -> io::Result<bool>;
}

impl Terminals for Backend {
    fn live(&self) -> io::Result<Live> {
        self.live()
    }

    fn launch(&self, row: &Session, shell: Option<&Path>) -> io::Result<String> {
        self.create(&row.workspace, row.agent.as_ref(), shell)
    }

    fn observe(&self, observers: &mut Observers, terminal: &str) -> io::Result<()> {
        observers.attach(self, terminal)
    }

    fn stop_session(&self, row: &Session, confirmed: bool) -> io::Result<bool> {
        self.stop_session(row, confirmed)
    }
}

fn screens(instance: &str) -> Option<PathBuf> {
    gsp_herdr_client::Accepted::directory(instance).map(|dir| dir.join("screens"))
}

fn retire(records: &mut Store, output: &mut Output) -> io::Result<()> {
    for row in records.rows() {
        output.keep(row);
    }
    records.change(|r| r.forget_terminals())
}

impl Sessions {
    pub fn start(home: &Path) -> io::Result<Self> {
        let mut records = Store::load(home)?;
        let backend = Backend::start(home, |previous| {
            // The daemon may have been offline when the old core exited.
            retire(
                &mut records,
                &mut Output::new(home, previous.and_then(screens)),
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
            output: Output::new(home, screens(backend.instance())),
            backend,
            records,
            observers: Observers::default(),
            undo_until: None,
        })
    }

    pub fn stop(&mut self) -> io::Result<()> {
        self.expire()?;
        self.backend.stop(self.records.rows())?;
        retire(&mut self.records, &mut self.output)
    }
}

impl<B: Terminals> Sessions<B> {
    pub(super) fn keep_ended(&mut self) {
        self.output
            .tick(self.records.rows(), || self.backend.live());
    }

    pub(super) fn refresh(&mut self) -> io::Result<Live> {
        let live = self.backend.live()?;
        for row in self.records.rows() {
            if !live.contains_key(&row.terminal) {
                self.output.keep(row);
            }
        }
        Ok(live)
    }

    /// None asks the caller to confirm dropping the launch restrictions, which
    /// can grant additional tools.
    pub fn reopen(
        &mut self,
        id: u64,
        confirmed: bool,
        shell: Option<&Path>,
    ) -> io::Result<Option<Session>> {
        let mut session = self.records.get(id)?.clone();
        if self.backend.live()?.contains_key(&session.terminal) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if let Some(agent) = &mut session.agent
            && agent.restricted
        {
            if !confirmed {
                return Ok(None);
            }
            agent.restricted = false;
        }
        self.output.keep(&session);
        // Keep the restored row available for retry even if its workspace is missing.
        self.records.change(|r| r.unarchive(id))?;
        let moved = if session.agent.is_none() {
            self.output.continue_shell(id)?
        } else {
            None
        };
        let result = self.launch(session, shell);
        if result.is_err()
            && let Some(moved) = moved
        {
            self.output.restore_shell(id, moved)?;
        }
        result.map(Some)
    }

    pub(super) fn launch(
        &mut self,
        mut session: Session,
        shell: Option<&Path>,
    ) -> io::Result<Session> {
        if session.workspace_id == gsp_core::PLAYGROUND {
            std::fs::create_dir_all(&session.workspace)?;
        }
        let terminal = self.backend.launch(&session, shell)?;
        relaunch(&mut session, terminal);
        let recorded = self
            .backend
            .observe(&mut self.observers, &session.terminal)
            .and_then(|()| self.records.change(|r| r.launched(session.clone())));
        if let Err(error) = recorded {
            // Nothing would ever show or stop a terminal without a row.
            self.backend.stop_session(&session, true)?;
            return Err(error);
        }
        Ok(session)
    }

    /// False asks the caller to confirm stopping ongoing work.
    pub fn archive(&mut self, target: ListTarget, confirmed: bool) -> io::Result<bool> {
        let rows = self.target_rows(target)?;
        let live = match target {
            ListTarget::Session(_) => None,
            ListTarget::Workspace(_) => {
                let live = self.backend.live()?;
                if !confirmed && rows.iter().any(|r| live.contains_key(&r.terminal)) {
                    return Ok(false);
                }
                Some(live)
            }
        };
        for row in &rows {
            if live
                .as_ref()
                .is_none_or(|list| list.contains_key(&row.terminal))
                && !self.backend.stop_session(row, confirmed)?
            {
                return Ok(false);
            }
            self.output.keep(row);
        }
        self.records.change(|r| match target {
            ListTarget::Session(id) => r.archive(id),
            ListTarget::Workspace(id) => r.archive_workspace(id),
        })?;
        Ok(true)
    }

    fn target_rows(&self, target: ListTarget) -> io::Result<Vec<Session>> {
        let id = match target {
            ListTarget::Workspace(id) => id,
            ListTarget::Session(id) => return Ok(vec![self.records.get(id)?.clone()]),
        };
        if id == gsp_core::PLAYGROUND {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.records.workspace(id)?;
        Ok(self
            .records
            .rows()
            .iter()
            .filter(|r| r.workspace_id == id)
            .cloned()
            .collect())
    }

    pub fn remove(&mut self, target: ListTarget, confirmed: bool) -> io::Result<Removal> {
        let rows = self.target_rows(target)?;
        if let ListTarget::Session(_) = target
            && rows[0].agent.is_some()
            && !self.backend.live()?.contains_key(&rows[0].terminal)
        {
            self.output.keep(&rows[0]);
            self.records.change(|r| r.remove(target, true))?;
            self.undo_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(6));
            return Ok(Removal::Undo);
        }
        if !confirmed {
            return Ok(Removal::Confirm);
        }
        let live = self.backend.live()?;
        for row in &rows {
            if live.contains_key(&row.terminal) {
                self.backend.stop_session(row, true)?;
            }
        }
        self.records.change(|r| r.remove(target, false))?;
        Ok(Removal::Done)
    }
}

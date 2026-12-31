use gsp_core::Failure;
use gsp_herdr_client::{Accepted, Connection, LiveTerminal, Viewer};
use std::{
    collections::HashMap,
    env, fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

pub type Live = HashMap<String, LiveTerminal>;

pub struct Backend {
    socket: PathBuf,
    instance: String,
    pid: u32,
    child: Option<Child>,
}

fn busy(session: &gsp_core::Session, live: &LiveTerminal) -> bool {
    if session.running_agent().is_some() {
        live.status.as_deref().is_some_and(|state| {
            matches!(
                gsp_agents::DEFAULT.status(state),
                gsp_core::Status::Working | gsp_core::Status::Blocked
            )
        })
    } else {
        live.at_root == Some(false) || live.command.is_some()
    }
}

impl Backend {
    pub fn start(
        home: &Path,
        before_fresh_start: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<Self> {
        let owner = home.join("owner");
        match fs::read(&owner) {
            Ok(bytes) => {
                let (socket, pid, session): (PathBuf, u32, String) =
                    postcard::from_bytes(&bytes).map_err(io::Error::other)?;
                match Connection::connect(&socket) {
                    Ok(mut connection) => {
                        if connection.restart_if_changed(pid)? {
                            return Self::serve(&owner, socket, &session, None);
                        }
                        return Ok(Self {
                            socket,
                            instance: session,
                            pid,
                            child: None,
                        });
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                        ) => {}
                    Err(e) => return Err(e),
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        // A new server may reuse terminal addresses. Invalidate them before publishing its owner.
        before_fresh_start()?;
        let name = tempfile::Builder::new()
            .prefix("graspace-")
            .rand_bytes(20)
            .tempfile_in(home)?;
        let session = name.path().file_name().unwrap().to_str().unwrap();
        #[cfg(windows)]
        let socket = Path::new(r"\\.\pipe").join(session);
        #[cfg(unix)]
        let socket = home.join("hc.sock");
        Self::serve(&owner, socket, session, None)
    }

    /// If server.restart finished but its successor never came up, an old
    /// daemon would invalidate the terminal addresses and start a fresh session.
    pub fn recover(home: &Path, previous: &Path) -> io::Result<()> {
        let owner = home.join("owner");
        let (socket, _, session): (PathBuf, u32, String) =
            postcard::from_bytes(&fs::read(&owner)?).map_err(io::Error::other)?;
        if let Err(e) = Connection::connect(&socket)
            && matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            )
        {
            Self::serve(&owner, socket, &session, Some(previous))?;
        }
        Ok(())
    }

    fn serve(
        owner: &Path,
        socket: PathBuf,
        session: &str,
        previous: Option<&Path>,
    ) -> io::Result<Self> {
        let binary = match env::var_os("GSP_HERDR") {
            Some(file) => PathBuf::from(file),
            None => previous
                .unwrap_or(&env::current_exe()?)
                .with_file_name("herdr")
                .join(format!("herdr-core{}", env::consts::EXE_SUFFIX)),
        };
        let mut command = Command::new(binary);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
        // A launchd handoff would replace the PID we check before adopting or stopping the server.
        #[cfg(target_os = "macos")]
        command.env("HC_LAUNCHD_DIRECT", std::process::id().to_string());
        command
            .arg("serve")
            .env("HC_SESSION", session)
            .env("HC_SOCKET", &socket)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = command.spawn()?;
        let ready = (|| {
            for _ in 0..300 {
                if let Some(status) = child.try_wait()? {
                    if !status.success() {
                        return Err(io::Error::other(format!("herdr-core exited: {status}")));
                    }
                    // The previous core closes its connections before releasing its
                    // lock. Until then, a new core exits successfully.
                    child = command.spawn()?;
                }
                let pid = child.id();
                if let Ok(mut rpc) = Connection::connect(&socket) {
                    // During rollback the previous daemon checks its own pin.
                    let actual = if previous.is_some() {
                        rpc.identity()?.0
                    } else {
                        rpc.pid()?
                    };
                    if actual != pid {
                        return Err(io::Error::other("foreign herdr-core"));
                    }
                    return super::save(
                        owner,
                        postcard::to_stdvec(&(&socket, pid, session)).map_err(io::Error::other)?,
                    );
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(io::ErrorKind::TimedOut.into())
        })();
        let pid = child.id();
        if let Err(e) = ready {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        Ok(Self {
            socket,
            instance: session.to_owned(),
            pid,
            child: Some(child),
        })
    }

    pub fn create(
        &self,
        workspace: &Path,
        agent: Option<&gsp_core::Agent>,
        selected: Option<&Path>,
    ) -> io::Result<String> {
        if !workspace.is_absolute() || !workspace.is_dir() {
            return Err(Failure::WorkspaceNotFound(workspace.to_owned()).into());
        }
        let mut rpc = Connection::connect(&self.socket)?;
        if rpc.pid()? != self.pid {
            return Err(io::Error::other("foreign herdr-core"));
        }
        #[cfg(all(windows, debug_assertions, feature = "ui-smoke"))]
        if env::var_os("GSP_SMOKE").is_some() {
            // Stand in for both launchers. Never run a real agent or a user profile.
            let init = "Remove-Module PSReadLine -ErrorAction SilentlyContinue; function prompt { 'PS > ' }";
            return rpc.run_with_args(
                &shell()?,
                &["-NoProfile", "-NoLogo", "-NoExit", "-Command", init],
                workspace,
            );
        }
        if let Some(agent) = agent {
            let adapter = gsp_agents::DEFAULT;
            let program = adapter.launcher()?;
            if agent.restricted {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            if let Some(id) = &agent.conversation {
                return rpc.run_with_args(&program, &adapter.resume(workspace, id)?, workspace);
            }
            return rpc.run(&program, workspace);
        }
        let program = selected.map_or_else(shell, |path| Ok(path.to_owned()))?;
        #[cfg(unix)]
        {
            rpc.run_with_args(&program, &["-l"], workspace)
        }
        #[cfg(windows)]
        rpc.run(&program, workspace)
    }

    /// Clients attach their panes directly to this server.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn live(&self) -> io::Result<Live> {
        Connection::connect(&self.socket)?.live_terminals()
    }

    pub fn observe(&self, terminal: &str) -> io::Result<Viewer> {
        Connection::connect(&self.socket)?.observe(terminal)
    }

    pub fn accepted(&self) -> Accepted {
        Accepted::read(&self.instance).unwrap_or_default()
    }

    pub fn running(&self, sessions: &[gsp_core::Session]) -> io::Result<usize> {
        let live = self.live()?;
        Ok(sessions
            .iter()
            .filter(|s| live.get(&s.terminal).is_some_and(|t| busy(s, t)))
            .count())
    }

    pub fn stop_session(&self, session: &gsp_core::Session, confirmed: bool) -> io::Result<bool> {
        let terminal = &session.terminal;
        let mut rpc = Connection::connect(&self.socket)?;
        if rpc.pid()? != self.pid {
            return Err(io::Error::other("foreign herdr-core"));
        }
        let Some(live) = rpc.live_terminals()?.remove(terminal) else {
            return Ok(true);
        };
        if !confirmed && busy(session, &live) {
            return Ok(false);
        }
        // Never submit text to an unknown foreground program or a half-typed shell prompt.
        let exit = if session.running_agent().is_some() {
            "\x03\x03"
        } else if live.at_root == Some(true) {
            "\x03\x04" // Cancel pending input before requesting EOF.
        } else {
            "\x03"
        };
        let _ = rpc.send(terminal, exit);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(25));
            if !rpc.live_terminals()?.contains_key(terminal) {
                return Ok(true);
            }
        }
        rpc.kill(terminal)?;
        Ok(true)
    }

    pub fn stop(&mut self, sessions: &[gsp_core::Session]) -> io::Result<()> {
        let mut rpc = Connection::connect(&self.socket)?;
        if rpc.pid()? != self.pid {
            return Err(io::Error::other("foreign herdr-core"));
        }
        // Give all agents the same grace period, even with hundreds of rows.
        let live = rpc.live_terminals()?;
        let agents: Vec<_> = sessions
            .iter()
            .filter(|s| s.running_agent().is_some() && live.contains_key(&s.terminal))
            .map(|s| &s.terminal)
            .collect();
        for terminal in &agents {
            let _ = rpc.send(terminal, "\x03\x03");
        }
        if !agents.is_empty() {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(25));
                let live = rpc.live_terminals()?;
                if agents.iter().all(|t| !live.contains_key(*t)) {
                    break;
                }
            }
        }
        rpc.stop(self.pid)?;
        if let Some(child) = &mut self.child {
            child.wait()?;
        }
        Ok(())
    }
}

#[cfg(windows)]
fn shell() -> io::Result<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    for name in ["pwsh.exe", "powershell.exe"] {
        if let Some(program) = env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|p| p.is_absolute() && p.is_file())
        {
            return Ok(program);
        }
    }
    Err(io::Error::other("PowerShell not found"))
}
#[cfg(unix)]
fn shell() -> io::Result<PathBuf> {
    Ok(env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_file())
        .unwrap_or_else(|| PathBuf::from("/bin/sh")))
}

use crate::foreground::Foreground;
use gsp_core::{Failure, Session};
use gsp_herdr_client::{Accepted, Connection, LiveTerminal, Output};
use std::{
    collections::HashMap,
    env, fs, io,
    path::{Path, PathBuf},
    process::Child,
    time::Duration,
};

pub type Live = HashMap<String, LiveTerminal>;

/// What a terminal printed since the last call, if anything. Fails once it
/// cannot print more, either because it ended or because the connection broke.
pub type Feed = Box<dyn FnMut() -> io::Result<Option<Vec<u8>>>>;

/// Runs terminals and tells facts about them. Whether to believe what they
/// print is up to the caller.
pub trait Terminals {
    fn query(
        &self,
        adapter: &dyn gsp_agents::Adapter,
    ) -> io::Result<std::sync::mpsc::Receiver<Vec<u8>>>;
    fn live(&self) -> io::Result<Live>;
    fn launch(&self, session: &Session, shell: Option<&Path>, args: &[&str]) -> io::Result<String>;
    fn follow(&self, terminal: &str) -> io::Result<Feed>;
    /// The agent reports that were genuine.
    fn accepted(&self) -> Accepted;
    /// Whether a process is the other one or was started under it. The shell may
    /// name a launcher as its foreground process rather than the agent itself.
    fn runs_under(&self, pid: u32, ancestor: u32) -> bool;
    fn argv(&self, pid: u32) -> Vec<String>;
    /// The programs the shell may be waiting on. Empty where the terminal
    /// itself knows its foreground process.
    fn children(&self, _shell: u32) -> Vec<(u32, String)> {
        Vec::new()
    }
    fn alive(&self, pid: u32) -> bool;
    fn stop_session(
        &self,
        session: &Session,
        live: &LiveTerminal,
        foreground: Foreground,
    ) -> io::Result<()>;
    fn stop(&mut self, sessions: &[Session]) -> io::Result<()>;
}

pub struct Backend {
    socket: PathBuf,
    instance: String,
    pid: u32,
    child: Option<Child>,
}

const CONFIG: &str = "core-config";
const SETTINGS: &str = "history_mb = 20\n";

/// The size for terminals no pane is showing. herdr-core rereads its config for each use.
pub fn set_detached_size(home: &Path, (cols, rows): (u16, u16)) -> io::Result<()> {
    let file = home.join(CONFIG).join("herdr-core/config.toml");
    let text = format!("{SETTINGS}headless = \"{cols}x{rows}\"\n");
    if fs::read_to_string(&file).is_ok_and(|old| old == text) {
        return Ok(());
    }
    super::save(&file, text.into_bytes())
}

// Recovery must launch the previous package's pin, even when the new
// daemon was built for a different one. Legacy packages have no pin file.
fn runtime(daemon: &Path, recovering: bool) -> io::Result<PathBuf> {
    let dir = match fs::read_to_string(daemon.with_file_name("herdr-version.txt")) {
        Ok(pin) => {
            let pin = pin.trim();
            if !recovering && pin != gsp_herdr_client::VERSION {
                return Err(io::Error::other("unexpected herdr-core pin"));
            }
            let version = semver::Version::parse(pin).map_err(io::Error::other)?;
            super::cleanup::release(daemon)
                .and_then(Path::parent)
                .ok_or(io::ErrorKind::InvalidData)?
                .join(format!("herdr-{version}"))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => daemon.with_file_name("herdr"),
        Err(e) => return Err(e),
    };
    Ok(dir.join(format!("herdr-core{}", env::consts::EXE_SUFFIX)))
}

impl Backend {
    pub fn start(
        home: &Path,
        before_fresh_start: impl FnOnce(Option<&str>) -> io::Result<()>,
    ) -> io::Result<Self> {
        let owner = home.join("owner");
        let previous = match fs::read(&owner) {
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
                        ) =>
                    {
                        Some(session)
                    }
                    Err(e) => return Err(e),
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        // A new server may reuse terminal addresses. Invalidate them before publishing its owner.
        before_fresh_start(previous.as_deref())?;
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

    /// Stop the core of a daemon that is gone.
    pub fn stop_orphan(home: &Path) -> io::Result<()> {
        let (socket, pid, _): (PathBuf, u32, String) =
            postcard::from_bytes(&fs::read(home.join("owner"))?).map_err(io::Error::other)?;
        Connection::connect(&socket)?.stop(pid)
    }

    fn serve(
        owner: &Path,
        socket: PathBuf,
        session: &str,
        previous: Option<&Path>,
    ) -> io::Result<Self> {
        let binary = match env::var_os("GSP_HERDR") {
            Some(file) => PathBuf::from(file),
            None => runtime(previous.unwrap_or(&env::current_exe()?), previous.is_some())?,
        };
        let config = owner.with_file_name(CONFIG);
        let dir = config.join("herdr-core");
        fs::create_dir_all(&dir)?;
        let file = dir.join("config.toml");
        // Terminals kept across a core restart are still sized for the last window.
        let size = fs::read_to_string(&file).ok().and_then(|text| {
            let line = text.lines().find(|line| line.starts_with("headless"))?;
            Some(format!("{line}\n"))
        });
        super::save(
            &file,
            format!("{SETTINGS}{}", size.unwrap_or_default()).into_bytes(),
        )?;
        let mut command = super::background_command(&binary);
        command.env(gsp_herdr_client::config_variable(), config);
        // A launchd handoff would replace the PID we check before adopting or stopping the server.
        #[cfg(target_os = "macos")]
        command.env("HC_LAUNCHD_DIRECT", std::process::id().to_string());
        command
            .arg("serve")
            .env("HC_SESSION", session)
            .env("HC_SOCKET", &socket);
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

    /// Clients attach their panes directly to this server.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn instance(&self) -> &str {
        &self.instance
    }

    fn control(&self) -> io::Result<Connection> {
        let mut rpc = Connection::connect(&self.socket)?;
        if rpc.pid()? != self.pid {
            return Err(io::Error::other("foreign herdr-core"));
        }
        Ok(rpc)
    }

    // terminal.send submits text. Share delays between key events across terminals.
    fn interrupt_agents<'a>(
        &self,
        agents: impl IntoIterator<Item = (&'a Session, &'a LiveTerminal)>,
    ) {
        let mut keyboards: Vec<_> = agents
            .into_iter()
            .filter_map(|(row, live)| {
                let keys = gsp_agents::adapter(row.agent.as_ref()?.kind)
                    .ok()?
                    .stop_keys();
                let keyboard = self
                    .control()
                    .ok()?
                    .keyboard(&row.terminal, live.size)
                    .ok()?;
                Some((keyboard, keys))
            })
            .collect();
        let rounds = keyboards
            .iter()
            .map(|(_, keys)| keys.len())
            .max()
            .unwrap_or(0);
        for i in 0..rounds {
            if i > 0 {
                std::thread::sleep(Duration::from_millis(150));
            }
            for (viewer, keys) in &mut keyboards {
                if let Some(key) = keys.get(i) {
                    let _ = viewer.input(key);
                }
            }
        }
    }
}

const AGENT_ATTEMPTS: u32 = 120;

/// Whether all of them closed by themselves in time.
fn closed(rpc: &mut Connection, terminals: &[&String], attempts: u32) -> io::Result<bool> {
    for _ in 0..attempts {
        std::thread::sleep(Duration::from_millis(25));
        let live = rpc.live_terminals()?;
        if terminals
            .iter()
            .all(|terminal| !live.contains_key(*terminal))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Terminals for Backend {
    fn query(
        &self,
        adapter: &dyn gsp_agents::Adapter,
    ) -> io::Result<std::sync::mpsc::Receiver<Vec<u8>>> {
        use std::{
            io::{Read, Seek},
            process::{Command, Stdio},
            time::Instant,
        };
        if env::var_os("GSP_SMOKE").is_some() || env::var_os("GSP_TEST_ROOT").is_some() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let mut command = Command::new(adapter.launcher()?);
        command
            .args(adapter.query().ok_or(io::ErrorKind::Unsupported)?)
            .stdin(Stdio::null())
            .envs(gsp_agents::environment::late().iter().cloned())
            .stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
        let (tx, rx) = std::sync::mpsc::channel();
        // Never block the daemon on a CLI, including one stuck during startup.
        std::thread::Builder::new().spawn(move || -> io::Result<()> {
            let mut file = tempfile::tempfile()?;
            let mut child = command.stdout(file.try_clone()?).spawn()?;
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => break,
                    Ok(Some(_)) => return Ok(()),
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(25))
                    }
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Ok(());
                    }
                }
            }
            file.rewind()?;
            let mut bytes = vec![];
            file.take(4 * 1024 * 1024).read_to_end(&mut bytes)?;
            let _ = tx.send(bytes);
            Ok(())
        })?;
        Ok(rx)
    }
    fn live(&self) -> io::Result<Live> {
        Connection::connect(&self.socket)?.live_terminals()
    }

    fn launch(
        &self,
        session: &Session,
        selected: Option<&Path>,
        args: &[&str],
    ) -> io::Result<String> {
        let workspace = session.workspace.as_path();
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
        // herdr-core keeps the environment it started with. Its protocol carries UTF-8 only.
        let mut variables: Vec<_> = gsp_agents::environment::late()
            .iter()
            .filter_map(|(key, value)| Some((key.to_str()?, value.to_str()?.to_owned())))
            .filter(|(key, _)| !matches!(*key, "TERM" | "COLORTERM"))
            .collect();
        if let Some(agent) = &session.agent {
            let adapter = gsp_agents::adapter(agent.kind)?;
            let program = adapter.launcher()?;
            if agent.restricted {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            variables.extend(adapter.environment()?);
            return rpc.run_with_env(&program, args, workspace, &variables);
        }
        let program = selected.map_or_else(shell, |path| Ok(path.to_owned()))?;
        #[cfg(unix)]
        {
            rpc.run_with_env(&program, &["-l"], workspace, &variables)
        }
        #[cfg(windows)]
        rpc.run(&program, workspace)
    }

    fn follow(&self, terminal: &str) -> io::Result<Feed> {
        let mut viewer = Connection::connect(&self.socket)?.observe(terminal)?;
        Ok(Box::new(move || match viewer.poll()? {
            Some(Output::Bytes(data)) => Ok(Some(data)),
            Some(Output::Closed) => Err(io::ErrorKind::UnexpectedEof.into()),
            None => Ok(None),
        }))
    }

    fn accepted(&self) -> Accepted {
        Accepted::read(&self.instance).unwrap_or_default()
    }

    #[cfg(windows)]
    fn children(&self, shell: u32) -> Vec<(u32, String)> {
        awaited(shell)
    }

    fn argv(&self, pid: u32) -> Vec<String> {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let mut system = System::new();
        let id = Pid::from_u32(pid);
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[id]),
            ProcessRefreshKind::new().with_cmd(UpdateKind::Always),
        );
        system
            .process(id)
            .into_iter()
            .flat_map(|p| p.cmd())
            .map(|s| s.to_string_lossy().into_owned())
            .collect()
    }

    fn alive(&self, pid: u32) -> bool {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[Pid::from_u32(pid)]),
            ProcessRefreshKind::new(),
        ) > 0
    }

    fn runs_under(&self, pid: u32, ancestor: u32) -> bool {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        if pid == ancestor {
            return true;
        }
        let mut system = System::new();
        system.refresh_processes_specifics(ProcessesToUpdate::All, ProcessRefreshKind::new());
        let mut current = Pid::from_u32(pid);
        for _ in 0..32 {
            let Some(parent) = system.process(current).and_then(|p| p.parent()) else {
                return false;
            };
            if parent.as_u32() == ancestor {
                return true;
            }
            current = parent;
        }
        false
    }

    fn stop_session(
        &self,
        session: &Session,
        live: &LiveTerminal,
        foreground: Foreground,
    ) -> io::Result<()> {
        let terminal = &session.terminal;
        let mut rpc = self.control()?;
        let at_prompt = matches!(foreground, Foreground::Prompt);
        if session.agent.is_some() {
            drop(rpc);
            self.interrupt_agents([(session, live)]);
            rpc = self.control()?;
        } else if cfg!(windows) && at_prompt {
            // PowerShell can interpret Ctrl+D as command input instead of EOF.
            return rpc.kill(terminal);
        } else {
            // EOF must not submit a partially typed command.
            let exit = if at_prompt { "\x03\x04" } else { "\x03" };
            let _ = rpc.send(terminal, exit);
        }
        let attempts = if session.agent.is_some() {
            AGENT_ATTEMPTS
        } else {
            20
        };
        if closed(&mut rpc, &[terminal], attempts)? {
            return Ok(());
        }
        rpc.kill(terminal)
    }

    fn stop(&mut self, sessions: &[Session]) -> io::Result<()> {
        let mut rpc = self.control()?;
        // Give all agents the same grace period, even with hundreds of rows.
        let live = rpc.live_terminals()?;
        let agents: Vec<_> = sessions
            .iter()
            .filter(|s| s.agent.is_some() && live.contains_key(&s.terminal))
            .collect();
        if !agents.is_empty() {
            drop(rpc);
            self.interrupt_agents(agents.iter().map(|&row| (row, &live[&row.terminal])));
            rpc = self.control()?;
            let terminals: Vec<_> = agents.iter().map(|row| &row.terminal).collect();
            closed(&mut rpc, &terminals, AGENT_ATTEMPTS)?;
        }
        rpc.stop(self.pid)?;
        if let Some(child) = &mut self.child {
            child.wait()?;
        } else {
            // An adopted core replies before it finishes writing the screens.
            for _ in 0..200 {
                if Connection::connect(&self.socket).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
fn awaited(shell: u32) -> Vec<(u32, String)> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, ProcessRefreshKind::new());
    let mut shell = Pid::from_u32(shell);
    loop {
        let mut family = vec![shell];
        family.extend(
            system
                .processes()
                .values()
                .filter(|p| p.parent() == Some(shell))
                .map(|p| p.pid()),
        );
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&family),
            ProcessRefreshKind::new().with_exe(UpdateKind::Always),
        );
        let children: Vec<_> = family[1..]
            .iter()
            .filter_map(|pid| system.process(*pid))
            .filter(|p| !p.exe().is_some_and(windowed))
            .collect();
        // Git's bin\bash.exe only starts the real bash and waits for it.
        if let [child] = children[..]
            && let Some(launcher) = system.process(shell).and_then(|p| p.exe())
            && let Some(real) = child.exe()
            && launcher != real
            && launcher.file_name() == real.file_name()
        {
            shell = child.pid();
            continue;
        }
        return children
            .iter()
            .map(|p| (p.pid().as_u32(), p.name().to_string_lossy().into_owned()))
            .collect();
    }
}

/// Shells never wait on a program built for the GUI subsystem.
#[cfg(windows)]
fn windowed(exe: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let subsystem = || -> io::Result<u16> {
        let mut file = fs::File::open(exe)?;
        let mut header = [0; 4];
        file.seek(SeekFrom::Start(0x3c))?;
        file.read_exact(&mut header)?;
        let optional = u64::from(u32::from_le_bytes(header)) + 24;
        file.seek(SeekFrom::Start(optional + 68))?;
        let mut subsystem = [0; 2];
        file.read_exact(&mut subsystem)?;
        Ok(u16::from_le_bytes(subsystem))
    };
    subsystem().is_ok_and(|kind| kind == 2)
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };

    #[test]
    fn a_shell_waits_only_on_console_programs() {
        let system = PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32");
        assert!(windowed(&system.join("notepad.exe")));
        assert!(!windowed(&system.join("ping.exe")));
    }

    #[test]
    fn an_idle_git_bash_waits_on_nothing() {
        let git = PathBuf::from(env::var_os("ProgramFiles").unwrap()).join("Git");
        if !git.join("bin/bash.exe").is_file() {
            return;
        }
        let mut bash = Command::new(git.join("bin/bash.exe"))
            .args([
                "--noprofile",
                "--norc",
                "-c",
                "echo; read; ping -n 20 127.0.0.1; :",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let (mut input, output) = (bash.stdin.take().unwrap(), bash.stdout.take().unwrap());
        let mut lines = io::BufRead::lines(io::BufReader::new(output));
        lines.next();
        let idle = awaited(bash.id());
        io::Write::write_all(&mut input, b"\n").unwrap();
        // ping prints a blank line, then its heading.
        lines.nth(1);
        let busy = awaited(bash.id());
        for (pid, _) in &busy {
            let _ = Command::new("taskkill")
                .args(["/f", "/t", "/pid", &pid.to_string()])
                .creation_flags(0x08000000)
                .output();
        }
        let _ = bash.kill();
        let _ = bash.wait();
        assert!(idle.is_empty(), "{idle:?}");
        assert!(!busy.is_empty());
    }
}

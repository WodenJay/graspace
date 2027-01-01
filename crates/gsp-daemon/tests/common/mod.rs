use std::{
    env, io,
    process::{Command, Stdio},
    time::Duration,
};

fn hidden() -> io::Result<Command> {
    let mut command = Command::new(env::current_exe()?);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    Ok(command)
}

// The supervisor owns the files outside the test process tree. Its stdin reaches
// EOF even when the runner is forcibly terminated and no destructors run.
pub fn run() -> io::Result<()> {
    let mut command = hidden()?;
    command.arg("--gsp-supervise");
    // Cargo also forwards unrelated workspace filters and libtest flags here.
    let mut args = env::args().skip(1);
    if args.next().as_deref() == Some("--scenario") {
        if args.len() == 0 {
            return Err(io::Error::other("expected background scenario name"));
        }
        command.args(args);
    }
    let mut supervisor = command.stdin(Stdio::piped()).spawn()?;
    let _lease = supervisor.stdin.take();
    check(supervisor.wait()?)
}

fn check(status: std::process::ExitStatus) -> io::Result<()> {
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(status.to_string()))
    }
}

pub fn supervise() -> io::Result<()> {
    #[cfg(unix)]
    let root = tempfile::tempdir_in("/tmp")?;
    #[cfg(windows)]
    let root = tempfile::tempdir()?;
    let log = root.path().join("upgrade.log");
    std::fs::File::create(&log)?;
    let mut tests = hidden()?
        .arg("--gsp-tests")
        .args(env::args_os().skip(2))
        .env("GSP_TEST_ROOT", root.path())
        .env("OPENCODE_DB", root.path().join("opencode.db"))
        .env_remove("OPENCODE_CLI_CONFIG_CONTENT")
        .env("PI_CODING_AGENT_DIR", root.path().join("pi"))
        .env("CODEX_HOME", root.path().join("codex-home"))
        .env("CLAUDE_CONFIG_DIR", root.path().join("claude"))
        .env_remove("PI_CODING_AGENT_SESSION_DIR")
        .stdin(Stdio::null())
        .spawn()?;
    let interrupted = std::thread::spawn(|| io::copy(&mut io::stdin(), &mut io::sink()));
    while tests.try_wait()?.is_none() && !interrupted.is_finished() {
        std::thread::sleep(Duration::from_millis(25));
    }
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        // The worker leads a private process group, including restarted daemons.
        unsafe { kill(-(tests.id() as i32), 9) };
    }
    #[cfg(windows)]
    let _ = tests.kill();
    let status = tests.wait()?;
    if !status.success()
        && let Ok(bytes) = std::fs::read(log)
    {
        eprint!("{}", String::from_utf8_lossy(&bytes));
    }
    // Job termination can finish asynchronously while files are still open.
    for _ in 0..100 {
        if std::fs::remove_dir_all(root.path()).is_ok() {
            return check(status);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    root.close()?;
    check(status)
}

#[cfg(windows)]
pub fn contain() -> io::Result<()> {
    use std::mem::size_of_val;
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};

    // Keep the only job handle until process exit. All descendants inherit
    // membership, including herdr and the replacement launched by --upgrade.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if job.is_null()
            || SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            ) == 0
            || AssignProcessToJobObject(job, GetCurrentProcess()) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

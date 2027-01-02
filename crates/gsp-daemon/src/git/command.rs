use std::{
    io::{self, Read, Seek},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub struct Git(pub Instant);

impl Git {
    pub fn run(&self, directory: &Path, args: &[&str]) -> io::Result<String> {
        let mut bytes = Vec::new();
        self.output(directory, args)?.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn output(&self, directory: &Path, args: &[&str]) -> io::Result<std::fs::File> {
        self.with_input(directory, args, Stdio::null())
    }

    pub fn with_input(
        &self,
        directory: &Path,
        args: &[&str],
        input: Stdio,
    ) -> io::Result<std::fs::File> {
        let mut command = Command::new("git");
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
        // File-backed pipes keep large logs from blocking the timeout check.
        let mut out = tempfile::tempfile()?;
        let mut err = tempfile::tempfile()?;
        let mut child = command
            .current_dir(directory)
            .envs(gsp_agents::environment::late().iter().cloned())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("LC_ALL", "C")
            .args([
                "--no-optional-locks",
                "--no-pager",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "diff.relative=false",
                "-c",
                "log.showSignature=false",
            ])
            .args(args)
            .stdin(input)
            .stdout(out.try_clone()?)
            .stderr(err.try_clone()?)
            .spawn()?;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= self.0 {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::new(io::ErrorKind::TimedOut, "Git timed out"));
            }
            thread::sleep(Duration::from_millis(5));
        };
        if !status.success() {
            err.rewind()?;
            let mut bytes = Vec::new();
            err.read_to_end(&mut bytes)?;
            return Err(io::Error::other(
                String::from_utf8_lossy(&bytes).trim().to_owned(),
            ));
        }
        out.rewind()?;
        Ok(out)
    }
}

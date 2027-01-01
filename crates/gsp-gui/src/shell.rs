//! Finds the daemon, or starts it.
use anyhow::{Context, Result, bail};
use gsp_core::Sidebar;
use gsp_daemon::Client;
use std::{
    env,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

pub(crate) fn home() -> Result<PathBuf> {
    Ok(env::var_os("GSP_DATA_DIR").map(PathBuf::from).unwrap_or(
        env::home_dir()
            .context("missing home directory")?
            .join(".graspace"),
    ))
}

pub fn open() -> Result<(Client, Sidebar, PathBuf)> {
    let home = home()?;
    let connect = || {
        let client = Client::connect(&home).ok()?;
        let sessions = client.sidebar().ok()?;
        Some((client, sessions))
    };
    let (client, sessions) = if let Some(pair) = connect() {
        pair
    } else {
        let mut child = gsp_daemon::background_command(
            &env::current_exe()?.with_file_name(format!("gsp-daemon{}", env::consts::EXE_SUFFIX)),
        );
        // The daemon's stdio is detached even when we started in a terminal.
        #[cfg(unix)]
        child.env("GSP_LOGIN_READY", "1");
        let mut child = child.spawn()?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(pair) = connect() {
                thread::spawn(move || {
                    let _ = child.wait();
                });
                break pair;
            }
            if child.try_wait()?.is_some_and(|code| !code.success()) || Instant::now() >= deadline {
                bail!("Could not start Graspace daemon");
            }
            thread::sleep(Duration::from_millis(25));
        }
    };
    #[cfg(all(debug_assertions, feature = "ui-smoke"))]
    if env::var_os("GSP_SMOKE").is_some()
        && sessions.rows.is_empty()
        && sessions.archived.is_empty()
        && !home.join("empty").exists()
    {
        let workspace = client.add_workspace(&env::current_dir()?)?;
        let session = client.create(workspace.id)?;
        client.organize(gsp_core::Organize::Select(session.id))?;
        return Ok((client.clone(), client.sidebar()?, home));
    }
    Ok((client, sessions, home))
}

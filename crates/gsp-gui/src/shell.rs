//! Finds the daemon, or starts it.
use anyhow::{Context, Result, bail};
use gsp_core::Sidebar;
use gsp_daemon::Client;
use std::{
    env,
    path::PathBuf,
    process::Stdio,
    sync::mpsc,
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

pub fn open(reopening: bool) -> Result<(Client, Sidebar, PathBuf)> {
    let home = home()?;
    let connect = || {
        let client = Client::connect(&home).ok()?;
        let sessions = client.sidebar().ok()?;
        Some((client, sessions))
    };
    let (client, sessions) = if let Some(pair) = connect() {
        pair
    } else if reopening {
        bail!("The replacement service did not respond.");
    } else {
        let mut child = gsp_daemon::background_command(
            &env::current_exe()?.with_file_name(format!("gsp-daemon{}", env::consts::EXE_SUFFIX)),
        );
        #[cfg(unix)]
        {
            let (key, value) = gsp_daemon::login_ready();
            child.env(key, value);
        }
        let child = child
            .stderr(Stdio::piped())
            .spawn()
            .context("Could not start the background service. Try reinstalling Graspace.")?;
        // Drain errors while polling: a long path can fill a pipe before exit.
        let (send, exit) = mpsc::channel();
        thread::spawn(move || {
            let _ = send.send(child.wait_with_output());
        });
        let mut deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(pair) = connect() {
                break pair;
            }
            if let Ok(result) = exit.try_recv() {
                let output = result?;
                if !output.status.success() {
                    let message = String::from_utf8_lossy(&output.stderr);
                    if let Some(detail) = message
                        .lines()
                        .find_map(|line| line.strip_prefix("Error: "))
                    {
                        bail!("{detail}");
                    }
                    bail!("The background service stopped unexpectedly.");
                }
            }
            if gsp_daemon::upgrade::validating(&home) {
                deadline = Instant::now() + Duration::from_secs(10);
            } else if Instant::now() >= deadline {
                bail!("The background service did not respond. Try opening Graspace again.");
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

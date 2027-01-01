use super::{Client, Connection, Daemon, Home, connect, daemon_command, wait_for};
#[cfg(windows)]
use std::env;
use std::{fs, io, path::Path, thread, time::Duration};

pub fn assert_output(root: &Path, id: u64, expected: &str) -> io::Result<()> {
    assert_snapshot(&gsp_daemon::saved_output(root, id)?, expected)
}

fn assert_snapshot(bytes: &[u8], expected: &str) -> io::Result<()> {
    let mut screen = gsp_terminal::Screen::from_snapshot(bytes).map_err(io::Error::other)?;
    let frame = screen.frame().map_err(io::Error::other)?.unwrap();
    let text = frame
        .rows
        .iter()
        .flat_map(|row| row.iter())
        .map(|cell| cell.text.as_str())
        .collect::<String>();
    assert!(text.contains(expected), "missing {expected} in {text:?}");
    Ok(())
}

// A synthetic pi: like a TUI it takes raw keystrokes, and only restores
// primary-screen history on orderly shutdown.
#[cfg(windows)]
fn install(root: &Path) -> io::Result<()> {
    let pwsh = env::split_paths(&env::var_os("PATH").unwrap())
        .map(|dir| dir.join("pwsh.exe"))
        .find(|path| path.is_file())
        .unwrap();
    fs::write(
        root.join("pi.cmd"),
        format!(
            "@\"{}\" -NoProfile -NoLogo -File .\\agent.ps1\r\n",
            pwsh.display()
        ),
    )?;
    fs::write(
        root.join("agent.ps1"),
        r#"
if ((Test-Path Env:XDG_CONFIG_HOME) -or $env:APPDATA -ne $env:GSP_DATA_DIR) { exit 1 }
[Console]::TreatControlCAsInput = $true
$alt = Test-Path fullscreen
if ($alt) { [Console]::Write("$([char]27)[?1049h") }
[Console]::Write('READY')
for ($i = 0; $i -lt 2; $i++) {
    if ([int][Console]::ReadKey($true).KeyChar -ne 3) { exit 2 }
    if ($i -eq 0 -and [Console]::KeyAvailable) { exit 3 }
}
if ($alt) { [Console]::Write("$([char]27)[?1049l") }
[Console]::WriteLine("history restored")
if (Test-Path stubborn) { while ($true) { [void][Console]::ReadKey($true) } }
"#,
    )
}

#[cfg(unix)]
fn install(root: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let file = root.join("pi");
    fs::write(
        &file,
        r#"#!/bin/sh
test -z "${XDG_CONFIG_HOME+x}" || exit 1
/bin/stty raw -echo
test ! -f fullscreen || printf '\033[?1049h'
printf READY
test "$(/bin/dd bs=1 count=2 2>/dev/null)" = "$(printf '\003\003')" || exit 2
test ! -f fullscreen || printf '\033[?1049l'
printf 'history restored\r\n'
"#,
    )?;
    fs::set_permissions(file, fs::Permissions::from_mode(0o700))
}

pub fn check(binary: &Path) -> io::Result<()> {
    let home = Home::new()?;
    let root = home.path();
    install(root)?;
    let mut command = daemon_command(root, binary)?;
    // No other launcher can be found, even on a developer machine with pi.
    command.env("PATH", root).env_remove("XDG_CONFIG_HOME");
    let mut daemon = Daemon(command.spawn()?);
    let client = connect(root)?;
    let launch = |client: &Client| -> io::Result<_> {
        let session =
            client.create_agent(client.add_workspace(root)?.id, gsp_agents::DEFAULT.kind())?;
        let mut rpc = Connection::connect(&client.socket)?;
        for _ in 0..200 {
            if rpc.read(&session.terminal)?.contains("READY") {
                return Ok(session);
            }
            thread::sleep(Duration::from_millis(50));
        }
        Err(io::Error::other("synthetic agent not ready"))
    };
    #[cfg(windows)]
    {
        fs::write(root.join("stubborn"), [])?;
        let agent = launch(&client)?;
        assert!(client.archive(agent.id, true)?);
        assert_output(root, agent.id, "history restored")?;
        fs::remove_file(root.join("stubborn"))?;
    }
    let interrupted = launch(&client)?;
    let mut viewer = Connection::connect(&client.socket)?.attach(&interrupted.terminal, 80, 24)?;
    viewer.input(b"\x03")?;
    thread::sleep(Duration::from_millis(150));
    viewer.input(b"\x03")?;
    // The synthetic agent sent no message. Unix can launch /bin/sh, but the
    // isolated PATH on Windows deliberately contains no PowerShell.
    wait_for(&client, |rows| {
        let row = &rows[0];
        row.session.id == interrupted.id && row.session.agent.is_none() && row.live == cfg!(unix)
    })?;
    #[cfg(unix)]
    assert_snapshot(
        &gsp_daemon::previous_shells(root, interrupted.id)
            .next()
            .unwrap()?,
        "history restored",
    )?;
    #[cfg(windows)]
    assert_output(root, interrupted.id, "history restored")?;
    for fullscreen in [false, true] {
        if fullscreen {
            fs::write(root.join("fullscreen"), [])?;
        }
        let agent = launch(&client)?;
        assert!(client.archive(agent.id, true)?);
        assert_output(root, agent.id, "history restored")?;
    }
    let agent = launch(&client)?;
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());
    assert_output(root, agent.id, "history restored")
}

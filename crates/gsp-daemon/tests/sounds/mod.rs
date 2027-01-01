use super::{Daemon, Home, configured_command, connect, stub_pi, wait_for};
use gsp_core::Status;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

pub fn daemon() -> io::Result<()> {
    let home = PathBuf::from(env::var_os("GSP_DATA_DIR").unwrap());
    let start = Instant::now();
    let millis = || {
        fs::read_to_string(home.join("millis"))
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    gsp_daemon::serve(
        &home,
        || {},
        || start + Duration::from_millis(millis()),
        |clip, started| {
            assert_eq!(clip, include_bytes!("../../sounds/done.mp3"));
            let mut output = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(home.join("played"))
                .unwrap();
            writeln!(output, "{}", millis()).unwrap();
            if !home.join("no-device").exists() {
                started
                    .send(start + Duration::from_millis(millis()))
                    .unwrap();
            }
        },
    )
}

fn start(home: &Path) -> io::Result<Daemon> {
    let exe = env::current_exe()?;
    let mut command = configured_command(home, &exe, Command::new(&exe))?;
    Ok(Daemon(command.arg("sound-daemon").spawn()?))
}

pub fn check() -> io::Result<()> {
    let dir = Home::new()?;
    let home = dir.path();
    stub_pi(home)?;
    let daemon = start(home)?;
    let client = connect(home)?;
    let workspace = client.add_workspace(home)?.id;
    let first = client.create_agent(workspace, gsp_agents::DEFAULT.kind())?;
    let second = client.create(workspace)?;
    let report = |id, state: &str, expected| {
        fs::write(
            home.join(if id == first.id {
                "first-status"
            } else {
                "status"
            }),
            state,
        )?;
        wait_for(&client, |rows| {
            rows.iter()
                .any(|r| r.session.id == id && r.status == expected)
        })
    };
    let clock = |ms: u64| fs::write(home.join("millis"), ms.to_string());
    let played = || fs::read_to_string(home.join("played"));
    clock(0)?;
    super::emit(home, &second.terminal, "echo hello\r\nhello\r\n")?;
    report(first.id, "working", Status::Working)?;
    assert!(!home.join("played").exists());
    fs::write(home.join("child"), [])?;
    super::emit(home, &second.terminal, "\x1b]0;π - Review - api\x07")?;
    wait_for(&client, |rows| rows.iter().any(|r| r.title() == "Review"))?;
    report(first.id, "done", Status::Done)?;
    assert_eq!(played()?, "0\n");
    clock(999)?;
    report(second.id, "working", Status::Working)?;
    report(second.id, "blocked", Status::Blocked)?;
    clock(1000)?;
    report(first.id, "working", Status::Working)?;
    report(first.id, "blocked", Status::Blocked)?;
    assert_eq!(played()?, "0\n1000\n");
    for id in [first.id, second.id, first.id] {
        assert_eq!(client.take_notification()?.unwrap().session, id);
    }

    clock(2000)?;
    let view = client.viewing(second.id)?;
    report(second.id, "working", Status::Working)?;
    report(second.id, "done", Status::None)?;
    clock(3000)?;
    report(second.id, "working", Status::Working)?;
    report(second.id, "blocked", Status::Blocked)?;
    drop(view);
    assert!(client.take_notification()?.is_none());
    assert_eq!(played()?, "0\n1000\n2000\n3000\n");

    let mut settings = client.settings()?;
    for (ms, desktop, sound) in [
        (4000, false, true),
        (5000, true, false),
        (6000, false, false),
    ] {
        clock(ms)?;
        settings.notifications = desktop;
        settings.notification_sounds = sound;
        client.set_settings(&settings)?;
        report(first.id, "working", Status::Working)?;
        report(first.id, "blocked", Status::Blocked)?;
        assert_eq!(client.take_notification()?.is_some(), desktop);
    }
    clock(7000)?;
    settings.notifications = true;
    settings.notification_sounds = true;
    client.set_settings(&settings)?;
    report(first.id, "working", Status::Working)?;
    assert!(client.take_notification()?.is_none());
    assert_eq!(played()?, "0\n1000\n2000\n3000\n4000\n");

    fs::write(home.join("no-device"), [])?;
    report(first.id, "blocked", Status::Blocked)?;
    assert_eq!(client.take_notification()?.unwrap().session, first.id);
    fs::remove_file(home.join("no-device"))?;
    // Failed playback must not prevent a quick retry. The agent can
    // resume after approval and finish entirely between observations.
    clock(7100)?;
    fs::write(home.join("turn"), "2")?;
    report(first.id, "done", Status::Done)?;
    assert_eq!(client.take_notification()?.unwrap().session, first.id);
    clock(9000)?;
    // A short turn may finish entirely between two polls.
    fs::write(home.join("turn"), "3")?;
    wait_for(&client, |_| client.take_notification().unwrap().is_some())?;
    let expected = "0\n1000\n2000\n3000\n4000\n7000\n7100\n9000\n";
    assert_eq!(played()?, expected);

    drop(daemon);
    clock(10000)?;
    let _daemon = start(home)?;
    let client = connect(home)?;
    wait_for(&client, |rows| {
        rows.iter().any(|row| row.status == Status::Blocked)
    })?;
    assert_eq!(played()?, expected);
    client.quit_all()
}

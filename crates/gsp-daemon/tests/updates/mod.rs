use super::{Daemon, Home, connect, daemon_command, start};
use gsp_core::{NewButton, Scheme, Settings, Theme, UpdateStatus};
use gsp_daemon::Client;
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::Duration,
};

pub fn run() -> io::Result<()> {
    preferences()?;
    let home = Home::new()?;
    let server = TcpListener::bind("127.0.0.1:0")?;
    server.set_nonblocking(true)?;
    let mut command = daemon_command(home.path(), &env::current_exe()?)?;
    command.env("GSP_TEST_RELEASE_ADDR", server.local_addr()?.to_string());
    let mut daemon = Daemon(command.spawn()?);
    let client = connect(home.path())?;
    let request = accept(&server)?;
    assert_eq!(client.updates()?.status, UpdateStatus::Checking);
    assert_eq!(client.check_for_updates()?.status, UpdateStatus::Checking);
    assert!(client.sessions()?.is_empty());
    respond(
        request,
        200,
        r#"{"tag_name":"v9.0.0","draft":false,"prerelease":false}"#,
    )?;
    assert_eq!(result(&client)?, UpdateStatus::Available("9.0.0".into()));
    assert_eq!(
        server.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    for (tag, prerelease, draft) in [
        (format!("v{}", gsp_core::VERSION), false, false),
        (format!("v{}+rebuild", gsp_core::VERSION), false, false),
        ("v0.0.1".into(), false, false),
        ("v9.0.0-beta.1".into(), false, false),
        ("v9.0.0".into(), true, false),
        ("v9.0.0".into(), false, true),
    ] {
        assert_eq!(client.check_for_updates()?.status, UpdateStatus::Checking);
        let body = serde_json::json!({"tag_name": tag, "prerelease": prerelease, "draft": draft});
        respond(accept(&server)?, 200, &body.to_string())?;
        assert_eq!(result(&client)?, UpdateStatus::Current, "{body}");
    }
    client.check_for_updates()?;
    respond(accept(&server)?, 404, "{}")?;
    assert_eq!(result(&client)?, UpdateStatus::Current);
    client.set_automatic_updates(false)?;
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());

    let mut daemon = Daemon(command.spawn()?);
    let client = connect(home.path())?;
    assert_eq!(client.updates()?.status, UpdateStatus::Unchecked);
    assert_eq!(
        server.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    client.check_for_updates()?;
    respond(accept(&server)?, 503, "{}")?;
    assert!(
        matches!(result(&client)?, UpdateStatus::Failed(reason) if reason.contains("temporarily unavailable"))
    );
    client.check_for_updates()?;
    respond(accept(&server)?, 404, "{}")?;
    assert_eq!(result(&client)?, UpdateStatus::Current);
    client.set_automatic_updates(true)?;
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());

    drop(server);
    let _daemon = Daemon(command.spawn()?);
    let client = connect(home.path())?;
    assert!(matches!(result(&client)?, UpdateStatus::Failed(reason) if !reason.is_empty()));
    assert!(client.take_notification()?.is_none());
    client.quit_all()
}

fn accept(server: &TcpListener) -> io::Result<TcpStream> {
    for _ in 0..200 {
        match server.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                let mut lines = BufReader::new(&stream).lines();
                assert_eq!(
                    lines.next().unwrap()?,
                    "GET /repos/WodenJay/graspace/releases/latest HTTP/1.1"
                );
                for line in lines {
                    let line = line?.to_ascii_lowercase();
                    if line.is_empty() {
                        break;
                    }
                    assert!(!line.starts_with("authorization:") && !line.starts_with("cookie:"));
                }
                return Ok(stream);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(25))
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no release request"))
}

fn respond(mut stream: TcpStream, code: u16, body: &str) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {code} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn result(client: &Client) -> io::Result<UpdateStatus> {
    for _ in 0..200 {
        let status = client.updates()?.status;
        if status != UpdateStatus::Checking {
            return Ok(status);
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(io::Error::other("release check timed out"))
}

fn preferences() -> io::Result<()> {
    let binary = env::current_exe()?;
    // Positional postcard files ended after Theme, New button, or Notifications.
    for suffix in [&[][..], &[1], &[1, 0]] {
        let home = Home::new()?;
        let mut bytes =
            postcard::to_stdvec(&(Some(&binary), "Consolas", 18u8, Scheme::Dark, Theme::Light))
                .unwrap();
        bytes.extend_from_slice(suffix);
        fs::write(home.path().join("settings"), bytes)?;
        let mut daemon = start(home.path(), &binary)?;
        let client = connect(home.path())?;
        let mut settings = Settings {
            shell: Some(binary.clone()),
            font: "Consolas".into(),
            font_size: 18,
            scheme: Scheme::Dark,
            theme: Theme::Light,
            new_button: if suffix.is_empty() {
                NewButton::Agent
            } else {
                NewButton::Terminal
            },
            notifications: suffix.len() < 2,
        };
        assert_eq!(client.settings()?, settings);
        assert!(client.updates()?.automatic);
        client.set_automatic_updates(false)?;
        settings.font_size = 19;
        client.set_settings(&settings)?;
        client.quit_all()?;
        assert!(daemon.0.wait()?.success());
        let _daemon = start(home.path(), &binary)?;
        let client = connect(home.path())?;
        assert!(!client.updates()?.automatic);
        assert_eq!(client.settings()?, settings);
        client.quit_all()?;
    }
    Ok(())
}

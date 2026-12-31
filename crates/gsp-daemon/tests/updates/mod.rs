use super::{Daemon, Home, connect, daemon_command, start};
use gsp_core::{NewButton, Scheme, Settings, Theme, UpdateStatus};
use gsp_daemon::Client;
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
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
    assert!(
        matches!(result(&client)?, UpdateStatus::DownloadFailed { version, reason }
        if version == "9.0.0" && !reason.is_empty())
    );
    assert!(client.updates()?.ready.is_none());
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
    for (digest, data) in [(None, ""), (Some(SHA), "abd"), (Some(SHA), "ab")] {
        client.check_for_updates()?;
        release(&server, "9.0.0", digest)?;
        if digest.is_some() {
            drop(download(&server, "9.0.0", data)?);
        }
        assert!(
            matches!(result(&client)?, UpdateStatus::DownloadFailed { version, reason }
            if version == "9.0.0" && !reason.is_empty())
        );
        assert!(client.updates()?.ready.is_none());
        assert!(client.take_notification()?.is_none());
        let dir = home.path().join("updates");
        assert!(!dir.exists() || fs::read_dir(dir)?.next().is_none());
    }
    client.check_for_updates()?;
    release(&server, "9.0.0", Some(SHA))?;
    let mut stream = download(&server, "9.0.0", "a")?;
    progress(&client, "9.0.0")?;
    assert!(client.updates()?.ready.is_none());
    assert!(client.sessions()?.is_empty());
    assert!(matches!(
        client.check_for_updates()?.status,
        UpdateStatus::Downloading { .. }
    ));
    stream.write_all(b"bc")?;
    assert_eq!(result(&client)?, UpdateStatus::Ready);
    assert!(!client.updates()?.can_install);
    assert!(client.install_update("9.0.0").is_err());
    assert_eq!(client.updates()?.ready.as_deref(), Some("9.0.0"));
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());

    let dir = home.path().join("updates");
    let old = dir.join(package("9.0.0"));
    assert_eq!(fs::read(&old)?, b"abc");
    let orphan = dir.join(package("8.0.0"));
    let partial = dir.join(".tmpinterrupted");
    let unrelated = dir.join("install.log");
    fs::write(&orphan, b"abc")?;
    fs::write(&partial, b"ab")?;
    fs::write(&unrelated, b"log")?;
    let mut daemon = Daemon(command.spawn()?);
    let client = connect(home.path())?;
    assert_eq!(client.updates()?.status, UpdateStatus::Ready);
    assert_eq!(client.updates()?.ready.as_deref(), Some("9.0.0"));
    assert!(!orphan.exists() && !partial.exists());
    assert_eq!(fs::read(&unrelated)?, b"log");
    fs::remove_file(unrelated)?;
    for version in ["8.0.0", "9.0.0"] {
        client.check_for_updates()?;
        release(&server, version, Some(SHA))?;
        assert_eq!(result(&client)?, UpdateStatus::Ready);
        assert_eq!(client.updates()?.ready.as_deref(), Some("9.0.0"));
    }
    client.set_automatic_updates(true)?;
    release(&server, "10.0.0", Some(SHA))?;
    let mut stalled = download(&server, "10.0.0", "a")?;
    progress(&client, "10.0.0")?;
    assert_eq!(client.updates()?.ready.as_deref(), Some("9.0.0"));
    assert_eq!(
        client.set_automatic_updates(false)?.status,
        UpdateStatus::Ready
    );
    let mut bytes = [0; 1];
    match std::io::Read::read(&mut stalled, &mut bytes) {
        Ok(0) => (),
        Err(e) if e.kind() == io::ErrorKind::ConnectionReset => (),
        other => panic!("automatic download was not closed: {other:?}"),
    }
    assert_eq!(fs::read_dir(&dir)?.count(), 2);
    for data in ["ad", "bc"] {
        client.check_for_updates()?;
        release(&server, "10.0.0", Some(SHA))?;
        let mut stream = download(&server, "10.0.0", "a")?;
        progress(&client, "10.0.0")?;
        assert_eq!(client.updates()?.ready.as_deref(), Some("9.0.0"));
        assert_eq!(fs::read(&old)?, b"abc");
        stream.write_all(data.as_bytes())?;
        if data == "ad" {
            assert!(matches!(
                result(&client)?,
                UpdateStatus::DownloadFailed { .. }
            ));
            assert_eq!(client.updates()?.ready.as_deref(), Some("9.0.0"));
        } else {
            assert_eq!(result(&client)?, UpdateStatus::Ready);
            assert_eq!(client.updates()?.ready.as_deref(), Some("10.0.0"));
            assert!(!old.exists());
        }
    }
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());
    let new = dir.join(package("10.0.0"));
    fs::write(&new, b"xyz")?;
    let mut daemon = Daemon(command.spawn()?);
    let client = connect(home.path())?;
    assert!(client.updates()?.ready.is_none());
    assert!(!new.exists());
    client.quit_all()?;
    assert!(daemon.0.wait()?.success());

    let addr = server.local_addr()?;
    drop(server);
    let home = Home::new()?;
    let mut command = daemon_command(home.path(), &env::current_exe()?)?;
    command.env("GSP_TEST_RELEASE_ADDR", addr.to_string());
    let _daemon = Daemon(command.spawn()?);
    let client = connect(home.path())?;
    assert!(matches!(result(&client)?, UpdateStatus::Failed(reason) if !reason.is_empty()));
    assert!(client.take_notification()?.is_none());
    client.quit_all()
}

const SHA: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn package(version: &str) -> String {
    #[cfg(windows)]
    let suffix = "windows-x64.exe";
    #[cfg(target_os = "macos")]
    let suffix = "macos-arm64.tar.gz";
    #[cfg(target_os = "linux")]
    let suffix = "linux-x64.tar.gz";
    format!("Graspace-v{version}-{suffix}")
}

pub(super) fn serve_package(server: &TcpListener, path: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let name = path.file_name().unwrap().to_str().unwrap();
    let version = name
        .strip_prefix("Graspace-v")
        .unwrap()
        .split('-')
        .next()
        .unwrap();
    assert_eq!(name, package(version));
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let size = io::copy(&mut file, &mut hash)?;
    let body = serde_json::json!({
        "tag_name": format!("v{version}"), "draft": false, "prerelease": false,
        "assets": [{"name": name, "size": size, "digest": format!("sha256:{:x}", hash.finalize())}]
    });
    respond(accept(server)?, 200, &body.to_string())?;
    let mut stream = request(
        server,
        &format!("/WodenJay/graspace/releases/download/v{version}/{name}"),
    )?;
    stream.set_write_timeout(Some(Duration::from_secs(60)))?;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"
    )?;
    io::copy(&mut fs::File::open(path)?, &mut stream)?;
    Ok(version.into())
}

fn release(server: &TcpListener, version: &str, digest: Option<&str>) -> io::Result<()> {
    let body = serde_json::json!({
        "tag_name": format!("v{version}"), "draft": false, "prerelease": false,
        "assets": [
            {"name": "another-platform", "size": 3, "digest": SHA},
            {"name": package(version), "size": 3, "digest": digest}
        ]
    });
    respond(accept(server)?, 200, &body.to_string())
}

fn download(server: &TcpListener, version: &str, data: &str) -> io::Result<TcpStream> {
    let path = format!(
        "/WodenJay/graspace/releases/download/v{version}/{}",
        package(version)
    );
    let mut stream = request(server, &path)?;
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\n{data}"
    )?;
    Ok(stream)
}

fn progress(client: &Client, tag: &str) -> io::Result<()> {
    for _ in 0..200 {
        if matches!(client.updates()?.status, UpdateStatus::Downloading { version, percent: 33 } if version == tag)
        {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(io::Error::other("download progress timed out"))
}

fn accept(server: &TcpListener) -> io::Result<TcpStream> {
    request(server, "/repos/WodenJay/graspace/releases/latest")
}

fn request(server: &TcpListener, path: &str) -> io::Result<TcpStream> {
    for _ in 0..200 {
        match server.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                let mut lines = BufReader::new(&stream).lines();
                assert_eq!(lines.next().unwrap()?, format!("GET {path} HTTP/1.1"));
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
        if !matches!(
            status,
            UpdateStatus::Checking | UpdateStatus::Downloading { .. }
        ) {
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
        let mut settings = if suffix.len() < 2 {
            Settings::default()
        } else {
            Settings {
                shell: Some(binary.clone()),
                font: "Consolas".into(),
                font_size: 18,
                scheme: Scheme::Dark,
                theme: Theme::Light,
                new_button: NewButton::Terminal,
                notifications: false,
            }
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

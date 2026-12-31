use super::{Home, connect, start};
use std::{env, fs, io, thread, time::Duration};

pub fn check() -> io::Result<()> {
    let home = Home::new()?;
    let root = home.path().join("adapter/sessions/--test--");
    fs::create_dir_all(&root)?;
    let cwd = home.path().join("code");
    fs::create_dir(&cwd)?;
    let header = serde_json::json!({"type":"session","id":"one","cwd":cwd,"timestamp":"2026-01-02T03:04:05Z"});
    fs::write(root.join("one.jsonl"), format!("{header}\n"))?;
    let nested = root.join("subagents");
    fs::create_dir(&nested)?;
    fs::write(nested.join("child.jsonl"), format!("{header}\n"))?;
    let old = home.path().join("old");
    fs::create_dir(&old)?;
    for (id, dir) in [
        ("old", old.clone()),
        ("fork", cwd.clone()),
        ("missing", home.path().join("deleted")),
    ] {
        let row = serde_json::json!({"type":"session","id":id,"cwd":dir,"timestamp":"2026-01-01T00:00:00Z","parentSession":"original.jsonl"});
        fs::write(root.join(format!("{id}.jsonl")), format!("{row}\n"))?;
    }
    fs::write(root.join("broken.jsonl"), b"not json")?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    for _ in 0..200 {
        if let Some(folders) = client.history_folders()? {
            assert_eq!(folders.len(), 2);
            assert_eq!(folders[1].directory, old);
            assert_eq!(folders[0].directory, cwd);
            assert_eq!(folders[0].last_used, 1767323045000);
            assert_eq!(folders[0].count, 2);
            let message = serde_json::json!({"type":"message","timestamp":"2026-01-03T12:00:00Z","message":{"role":"user","content":"Hi"}});
            fs::write(
                root.join("old.jsonl"),
                format!(
                    "{}\ninvalid\n{message}\n{{",
                    serde_json::json!({"type":"session","id":"old","cwd":old,"timestamp":"2026-01-01T00:00:00Z"})
                ),
            )?;
            fs::remove_dir(&cwd)?;
            for _ in 0..200 {
                if let Some(changed) = client.history_folders()?
                    && changed.len() == 1
                {
                    assert_eq!(changed[0].directory, old);
                    assert_eq!(changed[0].last_used, 1767441600000);
                    break;
                }
                thread::sleep(Duration::from_millis(25));
            }
            assert_eq!(client.history_folders()?.unwrap().len(), 1);
            assert_eq!(client.sidebar()?.workspaces.len(), 1);
            assert!(client.sessions()?.is_empty());
            client.quit_all()?;
            return Ok(());
        }
        thread::sleep(Duration::from_millis(25));
    }
    Err(io::Error::other("history scan timed out"))
}

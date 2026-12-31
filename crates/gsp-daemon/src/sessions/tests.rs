use super::*;
use crate::backend::Live;
use std::fs;

struct Fake {
    screens: PathBuf,
    reject: bool,
}

impl Terminals for Fake {
    fn live(&self) -> io::Result<Live> {
        Ok(Live::new())
    }

    fn launch(&self, _: &Session, _: Option<&Path>) -> io::Result<String> {
        if self.reject {
            return Err(io::Error::other("launch rejected"));
        }
        Ok("next".into())
    }

    fn observe(&self, _: &mut Observers, _: &str) -> io::Result<()> {
        Ok(())
    }

    fn stop_session(&self, row: &Session, _: bool) -> io::Result<bool> {
        fs::write(
            self.screens.join(format!("{}.snap", row.terminal)),
            b"final",
        )?;
        Ok(true)
    }
}

fn fixture(home: &Path) -> io::Result<Sessions<Fake>> {
    let screens = home.join("screens");
    fs::create_dir(&screens)?;
    let mut records = Store::load(home)?;
    records.change(|r| {
        r.launched(Session {
            id: 1,
            workspace_id: gsp_core::PLAYGROUND,
            workspace: home.to_owned(),
            terminal: "first".into(),
            agent: None,
        })
    })?;
    Ok(Sessions {
        records,
        output: Output::new(home, Some(screens.clone())),
        backend: Fake {
            screens,
            reject: false,
        },
        observers: Observers::default(),
    })
}

#[test]
fn a_late_snapshot_survives_a_failed_reopen_and_retry() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let root = home.path();
    let mut sessions = fixture(root)?;
    assert!(!sessions.sidebar()?.rows[0].live);
    fs::write(root.join("screens/first.snap"), b"last line")?;
    sessions.backend.reject = true;
    assert!(sessions.reopen(1, true, None).is_err());
    assert_eq!(crate::saved_output(root, 1)?, b"last line");
    assert!(crate::previous_shells(root, 1).next().is_none());

    sessions.backend.reject = false;
    sessions.reopen(1, true, None)?.unwrap();
    assert_eq!(
        crate::previous_shells(root, 1).next().unwrap()?,
        b"last line"
    );
    Ok(())
}

#[test]
fn undo_retains_saved_output_until_the_deadline() -> io::Result<()> {
    use std::time::{Duration, Instant};
    let home = tempfile::tempdir()?;
    let root = home.path();
    let mut sessions = fixture(root)?;
    fs::write(root.join("screens/first.snap"), b"kept")?;
    sessions.sidebar()?;
    let mut records = sessions.records;
    let now = Instant::now();
    records.change(|r| r.remove(ListTarget::Session(1), Some(now)))?;
    records.expire_undo(now + Duration::from_secs(5))?;
    assert_eq!(crate::saved_output(root, 1)?, b"kept");
    records.expire_undo(now + Duration::from_secs(6))?;
    assert!(records.try_change(|r| r.undo_remove(1)).is_err());
    assert!(crate::saved_output(root, 1).is_err());
    Ok(())
}

#[test]
fn archive_keeps_the_snapshot_published_by_stop() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let mut sessions = fixture(home.path())?;
    assert!(sessions.archive(ListTarget::Session(1), true)?);
    assert!(sessions.sidebar()?.archived[0].session.is_dormant());
    assert_eq!(crate::saved_output(home.path(), 1)?, b"final");
    Ok(())
}

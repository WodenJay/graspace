//! Synthetic files written by the v0.3.0 tag's Store, settings, Checker, Output
//! and history Index. The Pi scan saw both conversations, then lost deleted.jsonl.
use super::{Home, connect, history, start, wait_for};
use gsp_core::{ColorMode, NewButton, Settings, Status, Theme};
use gsp_daemon::{Client, previous_shells, saved_output};
use std::{env, fs, io, path::Path};

// These are the formats written since then, including usage after conversion.
pub(super) fn current() -> io::Result<()> {
    use NewButton::{Agent, Terminal, Unset};
    let agent = Agent(gsp_agents::DEFAULT.kind());
    for (sample, buttons, sounds, copy_on_select) in [
        ("settings", [agent, Unset], true, true),
        ("settings-2", [agent, Unset], false, true),
        ("settings-3", [agent, Unset], true, false),
        ("settings-3-terminal", [Terminal, Unset], false, true),
        ("settings-3-unset", [Unset, Unset], false, false),
        ("settings-4", [agent, Terminal], true, false),
    ] {
        current_sample(sample, buttons, sounds, copy_on_select)?;
    }
    Ok(())
}

fn current_sample(
    sample: &str,
    new_buttons: [NewButton; 2],
    notification_sounds: bool,
    copy_on_select: bool,
) -> io::Result<()> {
    let home = Home::new()?;
    let root = home.path();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/preservation/current");
    fs::copy(samples.join(sample), root.join("settings"))?;
    for name in ["sessions", "automatic-updates", "history-v7"] {
        fs::copy(samples.join(name), root.join(name))?;
    }
    fs::create_dir(root.join("output"))?;
    fs::copy(samples.join("output.gz"), root.join("output/GSP11-3.gz"))?;
    let daemon = start(root, &env::current_exe()?)?;
    let client = connect(root)?;
    // Same synthetic records as v0.3.0, with Orchard folded and Playground moved last.
    let list = client.sidebar()?;
    assert_eq!(
        list.workspaces.iter().map(|w| w.id).collect::<Vec<_>>(),
        [1, 2, 0]
    );
    assert!(list.workspace(1).folded);
    assert!(list.workspace(2).archived);
    assert!(!list.workspace(0).folded);
    assert_eq!(list.selected, Some(1));
    assert!(list.rows[0].label.pinned);
    assert_eq!(
        client.settings()?,
        Settings {
            shell: None,
            font: "Synthetic".into(),
            font_size: 17,
            color_mode: ColorMode::System,
            dark_theme: Theme::Dark,
            light_theme: Theme::Light,
            new_buttons,
            notifications: true,
            notification_sounds,
            copy_on_select,
        }
    );
    assert!(!client.updates()?.automatic);
    let rows = history::totals(&client)?;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|r| r.model == "deleted" && r.tokens == 37));
    assert!(rows.iter().any(|r| r.model == "present" && r.tokens == 21));
    assert_eq!(saved_output(root, 3)?, b"before");
    disable_and_restart(root, daemon, client)
}

pub(super) fn check() -> io::Result<()> {
    let home = Home::new()?;
    let root = home.path();
    let binary = env::current_exe()?;
    // Leave the stub core running with t7 and t8, as during a daemon replacement.
    let mut old = start(root, &binary)?;
    drop(connect(root)?);
    old.0.kill()?;
    old.0.wait()?;
    install(root)?;
    let daemon = start(root, &binary)?;
    let client = connect(root)?;
    sidebar(&client)?;
    settings(&client)?;
    let workspace = client.add_workspace(root)?;
    assert_eq!(workspace.id, 3);
    usage(&client, workspace.id)?;
    assert_eq!(
        fs::read(root.join("history-v6"))?,
        include_bytes!("v0.3.0/history-v6")
    );
    assert!(root.join("history-v7").is_file());

    // Session 4 was removed. Neither it nor the archived shell owns the next id.
    let shell = client.create(workspace.id)?;
    assert_eq!(shell.id, 5);
    assert_eq!(
        saved_output(root, shell.id).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert!(previous_shells(root, shell.id).next().is_none());
    assert_eq!(saved_output(root, 3)?, b"Final shell");
    let earlier = previous_shells(root, 3).collect::<io::Result<Vec<_>>>()?;
    assert_eq!(earlier, [b"First shell".as_slice(), b"Second shell"]);
    disable_and_restart(root, daemon, client)
}

fn disable_and_restart(root: &Path, daemon: super::Daemon, client: Client) -> io::Result<()> {
    let mut settings = client.settings()?;
    settings.copy_on_select = false;
    client.set_settings(&settings)?;
    drop(daemon);
    let _restarted = start(root, &env::current_exe()?)?;
    let restored = connect(root)?;
    assert_eq!(restored.settings()?, settings);
    restored.quit_all()
}

fn install(root: &Path) -> io::Result<()> {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/preservation/v0.3.0");
    fs::create_dir_all(root.join("output/GSP11-3.shells"))?;
    for name in [
        "sessions",
        "settings",
        "automatic-updates",
        "history-v6",
        "output/GSP11-3.gz",
        "output/GSP11-3.shells/0",
        "output/GSP11-3.shells/1",
    ] {
        fs::copy(sample.join(name), root.join(name))?;
    }
    fs::write(root.join("turn"), "7")?;
    fs::write(root.join("status"), "done")?;
    // Put the transcripts in an existing workspace so the daemon can list them.
    let present = include_str!("v0.3.0/present.jsonl")
        .replace("\"C:/sample/project\"", &serde_json::to_string(root)?);
    let path = history(root, root, "present");
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(path, &present)?;
    fs::write(
        history(root, root, "hidden"),
        present.replace("present", "hidden"),
    )
}

fn sidebar(client: &Client) -> io::Result<()> {
    wait_for(client, |rows| rows.iter().any(|r| r.status == Status::Done))?;
    let list = client.sidebar()?;
    assert_eq!(list.selected, Some(1));
    assert!(list.workspaces.iter().all(|w| !w.folded));
    assert!(!list.temporary_playground);
    assert_eq!(list.workspaces.len(), 3);
    assert_eq!(list.workspaces[0].directory, Path::new("C:/sample/sandbox"));
    let project = &list.workspaces[1];
    assert_eq!(project.id, 1);
    assert_eq!(project.name, "Orchard");
    assert_eq!(project.directory, Path::new("C:/sample/project"));
    let archive = &list.workspaces[2];
    assert!(archive.archived);
    assert_eq!(archive.id, 2);
    assert_eq!(archive.name, "Retired");
    assert_eq!(archive.directory, Path::new("C:/sample/archive"));
    assert_eq!(list.archived.len(), 1);
    let ended = &list.archived[0];
    assert_eq!(ended.session.id, 3);
    assert_eq!(ended.session.workspace_id, archive.id);
    assert!(!ended.live);
    assert_eq!(ended.label.name.as_deref(), Some("First harvest"));
    assert_eq!(list.rows.len(), 2);
    assert!(
        list.rows
            .iter()
            .all(|r| r.live && r.session.workspace_id == project.id)
    );
    let shell = &list.rows[0];
    assert_eq!(shell.session.id, 1);
    assert_eq!(shell.session.terminal, "t7");
    assert!(shell.label.pinned);
    assert_eq!(shell.label.name.as_deref(), Some("Logs"));
    let row = &list.rows[1];
    assert_eq!(row.session.id, 2);
    assert_eq!(row.session.terminal, "t8");
    assert_eq!(row.status, Status::Done);
    // Forgetting the unread turn would record a new completion with today's time.
    assert_eq!(row.updated, 1_767_351_600_002);
    let agent = row.session.agent.as_ref().unwrap();
    assert_eq!(agent.kind, gsp_agents::DEFAULT.kind());
    assert_eq!(agent.title.as_deref(), Some("Prune trees"));
    assert_eq!(agent.conversation.as_deref(), Some("present"));
    Ok(())
}

fn settings(client: &Client) -> io::Result<()> {
    let mut settings = client.settings()?;
    assert_eq!(
        settings,
        Settings {
            shell: Some("C:/Windows/System32/cmd.exe".into()),
            font: "Cascadia Mono".into(),
            font_size: 19,
            color_mode: ColorMode::Dark,
            dark_theme: Theme::Nord,
            light_theme: Theme::GithubLight,
            new_buttons: [
                NewButton::Agent(gsp_agents::DEFAULT.kind()),
                NewButton::Unset
            ],
            notifications: false,
            notification_sounds: true,
            copy_on_select: true,
        }
    );
    assert!(!client.updates()?.automatic);
    // Launch the next shell with this platform's default.
    settings.shell = None;
    client.set_settings(&settings)
}

fn usage(client: &Client, workspace: u64) -> io::Result<()> {
    let rows = history::totals(client)?;
    assert_eq!(rows.len(), 3, "{rows:?}");
    for (model, tokens) in [("deleted", 37), ("present", 21), ("hidden", 21)] {
        let row = rows.iter().find(|r| r.model == model).unwrap();
        assert_eq!(row.kind, gsp_agents::DEFAULT.kind());
        assert_eq!((row.sessions, row.turns, row.tokens), (1, 1, tokens));
        assert_eq!(row.cost, Some(0.25));
    }
    // Both files were scanned, but the removed conversation must stay hidden.
    let past = client.conversations(workspace)?.unwrap();
    assert_eq!(past.len(), 1);
    assert_eq!(past[0].id, "present");
    Ok(())
}

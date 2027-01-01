use super::{Home, connect, folders};
use crate::{Daemon, daemon_command, stub_agent};
use rusqlite::Connection;
use std::{env, fs, io};

pub(super) fn check() -> io::Result<()> {
    let home = Home::new()?;
    let cwd = home.path();
    let root = cwd.join("external/opencode");
    fs::create_dir_all(&root)?;
    let program = stub_agent(cwd, "opencode")?;
    let db = Connection::open(root.join("custom.db")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE session_v2(id TEXT PRIMARY KEY, directory TEXT, title TEXT, parent_id TEXT,
             time_created INTEGER, time_updated INTEGER, time_archived INTEGER, fork_session_id TEXT);
         CREATE TABLE session AS SELECT * FROM session_v2;",
    ).unwrap();
    db.execute(
        "INSERT INTO session_v2 VALUES
          ('ses_main', ?1, 'Trace requests', NULL, 1000, 5000, 6000, NULL),
          ('ses_child', ?1, 'Child', 'ses_main', 2000, 4000, NULL, NULL)",
        [cwd.to_str().unwrap().replace('\\', "/")],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO session SELECT * FROM session_v2;
         UPDATE session SET title='Old';
         INSERT INTO session SELECT 'ses_old', directory, NULL, NULL, 100, 500, NULL, NULL FROM session LIMIT 1;
         INSERT INTO session_v2 SELECT 'ses_fork', directory, 'Fork', NULL, 3000, 4000, NULL, 'ses_main' FROM session LIMIT 1;
         CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, time_created INTEGER, data TEXT);
         CREATE TABLE message(id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);
         CREATE TABLE event(id TEXT PRIMARY KEY, aggregate_id TEXT, type TEXT, created INTEGER, data TEXT);
         ",
    ).unwrap();
    db.execute_batch(r#"
         INSERT INTO session_message VALUES
           ('u','ses_main','user',1100,'{}'),
           ('a','ses_main','assistant',1200,'{"model":{"id":"red","providerID":"test"},"tokens":{"input":10,"output":5,"reasoning":3,"cache":{"read":20,"write":2},"total":50},"cost":0.75}'),
           ('b','ses_child','assistant',2300,'{"model":{"id":"blue"},"tokens":{"input":4},"cost":0}'),
           ('copy','ses_fork','assistant',1200,'{"tokens":{"input":100},"cost":2}');
         INSERT INTO message VALUES
           ('old','ses_old',200,'{"role":"assistant","modelID":"green","providerID":"test","tokens":{"input":7},"cost":0.5}'),
           ('stale','ses_main',1300,'{"role":"assistant","tokens":{"input":100},"cost":2}');
         INSERT INTO event VALUES
           ('c','ses_main','session.usage.recorded.1',1400,'{"source":"compaction","tokens":{"output":2},"cost":0.25}');
         BEGIN IMMEDIATE;
         UPDATE session_v2 SET title='Uncommitted';"#,
    ).unwrap();
    let mut command = daemon_command(cwd, &env::current_exe()?)?;
    command
        .env("XDG_DATA_HOME", cwd.join("external"))
        .env("OPENCODE_DB", "custom.db");
    let mut daemon = Daemon(command.spawn()?);
    let client = connect(cwd)?;
    let ws = client.add_workspace(cwd)?;
    let first = folders(&client, 1)?;
    assert_eq!((first[0].count, first[0].last_used), (2, 5000));
    let rows = client.conversations(ws.id)?.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].id, "ses_fork");
    let usage = super::totals(&client)?;
    assert!(
        usage
            .iter()
            .all(|r| r.kind == gsp_core::AgentKind(3) && r.workspace == Some(ws.id))
    );
    assert_eq!(usage.iter().map(|r| r.tokens).sum::<u64>(), 53);
    assert_eq!(usage.iter().filter_map(|r| r.cost).sum::<f64>(), 1.5);
    assert_eq!(usage.iter().map(|r| r.turns).sum::<u64>(), 1);
    for (model, tokens, cost) in [("red", 40, 0.75), ("green", 7, 0.5), ("blue", 4, 0.)] {
        let row = usage.iter().find(|r| r.model == model).unwrap();
        assert_eq!((row.tokens, row.cost), (tokens, Some(cost)));
    }
    let row = &rows[0];
    assert_eq!(row.kind, gsp_core::AgentKind(3));
    assert_eq!(row.title, "Trace requests");
    client.open_conversation(ws.id, row.kind, &row.id)?;
    assert_eq!(
        fs::read(cwd.join("argv"))?,
        serde_json::to_vec(&serde_json::json!([program, "--session", "ses_main"]))?
    );
    client.quit_all()?;
    daemon.0.wait()?;
    db.execute_batch(r#"
        ROLLBACK;
        CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT);
        INSERT INTO kv VALUES ('migration.v1-v2','{"phase":"completed"}');
        DELETE FROM session_v2 WHERE id='ses_main';
        DELETE FROM session_message WHERE id='b';
        INSERT INTO session_message VALUES
          ('late','ses_fork','assistant',3500,'{"model":{"id":"claude-sonnet-4-6"},"tokens":{"input":1000}}'),
          ('unknown','ses_fork','assistant',3600,'{"model":{"id":"unknown"},"tokens":{"output":17}}');
    "#).unwrap();
    let mut daemon = Daemon(command.spawn()?);
    let client = connect(cwd)?;
    assert_eq!(folders(&client, 1)?[0].count, 1);
    assert_eq!(client.conversations(ws.id)?.unwrap()[0].id, "ses_fork");
    let rows = super::totals(&client)?;
    assert_eq!(rows.iter().map(|r| r.tokens).sum::<u64>(), 1070);
    assert_eq!(
        rows.iter()
            .find(|r| r.model == "claude-sonnet-4-6")
            .unwrap()
            .cost,
        Some(0.003)
    );
    assert_eq!(
        rows.iter().find(|r| r.model == "unknown").unwrap().cost,
        None
    );
    client.quit_all()?;
    daemon.0.wait()?;
    drop(db);
    fs::write(root.join("custom.db"), b"not sqlite")?;
    crate::saved(cwd, "pi", "Independent")?;
    let _daemon = Daemon(command.spawn()?);
    let client = connect(cwd)?;
    assert_eq!(folders(&client, 1)?[0].count, 1);
    assert_eq!(
        client.conversations(ws.id)?.unwrap()[0].title,
        "Independent"
    );
    assert_eq!(
        super::totals(&client)?
            .iter()
            .map(|r| r.tokens)
            .sum::<u64>(),
        1070
    );
    client.quit_all()
}

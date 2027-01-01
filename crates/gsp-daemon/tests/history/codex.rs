use super::folders;
use crate::{Daemon, Home, connect, daemon_command, stub_agent};
use serde_json::json;
use std::{env, fs, io};

const ID: &str = "01a2cfa8-21ff-76f0-b8a5-18b2aafaab5b";
const OTHER: &str = "01a2cfa8-3082-78e2-8778-6bc723fa5bf4";
const TIME: &str = "2026-12-01T11:00:00Z";

fn header(id: &str, cwd: &std::path::Path) -> String {
    json!({"type":"session_meta","timestamp":TIME,"payload":{"id":id,"cwd":cwd,"source":"cli"}})
        .to_string()
}

pub(super) fn check() -> io::Result<()> {
    let home = Home::new()?;
    // Match the stub's exact launch directory even under /tmp or a short Windows TEMP.
    let directory = dunce::canonicalize(home.path())?;
    let cwd = directory.as_path();
    let root = cwd.join("external");
    let dir = root.join("sessions/2026/12/01");
    fs::create_dir_all(&dir)?;
    let archive = root.join("archived_sessions");
    fs::create_dir(&archive)?;
    let path = dir.join(format!("rollout-2026-12-01T11-00-00-{ID}.jsonl"));
    let meta = header(ID, &cwd.canonicalize()?);
    let prompt = json!({"timestamp":TIME,"type":"event_msg","payload":{"type":"user_message","message":"Review code"}});
    let context = json!({"timestamp":TIME,"type":"turn_context","payload":{"model":"gpt-5.4"}});
    let snapshot = |n: u64| {
        json!({
            "timestamp":TIME,"type":"event_msg","payload":{"type":"token_count",
            "info":{"total_token_usage":{
                "input_tokens":200000*n,"cached_input_tokens":100000*n,
                "output_tokens":1000*n,"reasoning_output_tokens":200*n,"total_tokens":201000*n
            }}}
        })
    };
    let first = snapshot(1);
    let second = snapshot(2);
    fs::write(
        &path,
        format!("{meta}\n{context}\n{prompt}\n{first}\n{first}\n{second}\n"),
    )?;
    let child = json!({"type":"session_meta","timestamp":TIME,"payload":{"id":OTHER,"cwd":root,"source":{"subagent":"review"}}});
    let sample = json!({"input_tokens":300000,"cached_input_tokens":100000,"cache_write_input_tokens":100000,"output_tokens":1000});
    let record = |id, model, n: u64| {
        json!({
            "timestamp":TIME,"type":"token_usage_record","payload":{
                "thread_id":OTHER,"turn_id":"turn","response_id":id,"model":model,"usage":sample,
                "thread_token_usage":{"input_tokens":300000*n,"cached_input_tokens":100000*n,
                    "cache_write_input_tokens":100000*n,"output_tokens":1000*n}
            }
        })
    };
    let response = record("resp1", "gpt-6.2-sol", 1);
    let snapshot_child = json!({"timestamp":TIME,"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":sample}}});
    let unknown = record("resp2", "gpt-unknown", 2);
    let mut recorded = record("resp3", "gpt-5", 3);
    recorded["payload"]["cost_usd"] = json!(2.5);
    fs::write(
        archive.join(format!("rollout-2026-12-01T11-00-00-{OTHER}.jsonl")),
        format!("{child}\n{snapshot_child}\n{response}\n{response}\n{unknown}\n{recorded}\n"),
    )?;
    let archived = "01a2cfa8-3082-78e2-8778-6bc723fa5bf5";
    let saved = archive.join(format!("rollout-2026-12-01T11-00-00-{archived}.jsonl.zst"));
    let mut frames = zstd::encode_all(format!("{}\n", header(archived, cwd)).as_bytes(), 1)?;
    frames.extend(zstd::encode_all(
        format!("{prompt}\n{response}\n").as_bytes(),
        1,
    )?);
    fs::write(&saved, frames)?;
    fs::write(
        root.join("session_index.jsonl"),
        format!(
            "{}\n{}\n",
            json!({"id":archived, "thread_name":"First"}),
            json!({"id":archived, "thread_name":"Audit"})
        ),
    )?;
    fs::write(
        path.with_extension("jsonl.zst"),
        zstd::encode_all(meta.as_bytes(), 1)?,
    )?;
    let program = stub_agent(cwd, "codex")?;
    let mut command = daemon_command(cwd, &env::current_exe()?)?;
    let mut daemon = Daemon(command.env("CODEX_HOME", &root).spawn()?);
    let client = connect(cwd)?;
    let ws = client.add_workspace(cwd)?;
    let suggestions = folders(&client, 1)?;
    assert_eq!(suggestions[0].directory, cwd);
    let rows = client.conversations(ws.id)?.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].title, "Audit");
    assert_eq!(rows[0].kind, gsp_core::AgentKind(2));
    assert_eq!(rows[0].title, "Review code");
    let usage = super::totals(&client)?;
    assert_eq!(usage.iter().map(|r| r.tokens).sum::<u64>(), 1305000);
    assert_eq!(usage.iter().map(|r| r.turns).sum::<u64>(), 2);
    let known = usage.iter().find(|r| r.model == "gpt-5.4").unwrap();
    assert_eq!(known.workspace, Some(ws.id));
    assert_eq!(known.cost, Some(0.58));
    let child = usage.iter().find(|r| r.model == "gpt-6.2-sol").unwrap();
    assert_eq!(
        (child.tokens, child.cost, child.sessions),
        (301000, Some(0.935), 0)
    );
    let unknown = usage.iter().find(|r| r.model == "gpt-unknown").unwrap();
    assert_eq!((unknown.tokens, unknown.cost), (301000, None));
    assert_eq!(
        usage.iter().find(|r| r.model == "gpt-5").unwrap().cost,
        Some(2.5)
    );
    let opened = client.open_conversation(ws.id, rows[0].kind, ID)?;
    assert_eq!(opened.workspace, cwd);
    let expected = if cfg!(windows) {
        json!([program, "--no-daemon", "resume", "--cd", cwd, ID])
    } else {
        json!([program, "resume", "--cd", cwd, ID])
    };
    assert_eq!(fs::read(cwd.join("argv"))?, serde_json::to_vec(&expected)?);
    // Replacing the plain file, then deleting the archive, preserves the ledger.
    let compressed = path.with_extension("jsonl.zst");
    fs::write(&compressed, zstd::encode_all(fs::File::open(&path)?, 1)?)?;
    fs::remove_file(&path)?;
    fs::remove_file(saved)?;
    client.quit_all()?;
    daemon.0.wait()?;
    let _daemon = Daemon(command.spawn()?);
    let client = connect(cwd)?;
    assert_eq!(super::totals(&client)?, usage);
    let rows = client.conversations(ws.id)?.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Review code");
    client.quit_all()
}

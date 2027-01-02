mod accepted;
pub use accepted::Accepted;
mod viewer;
use serde_json::{Value, json};
#[cfg(windows)]
use std::fs::File as Transport;
#[cfg(unix)]
use std::os::unix::net::UnixStream as Transport;
use std::{
    io::{self, BufRead, BufReader, Write},
    path::Path,
};
pub use viewer::{Output, Viewer};

pub const VERSION: &str = include_str!("../version.txt").trim_ascii();

// Override an existing variable where possible so terminal.run can restore it.
pub fn config_variable() -> &'static str {
    #[cfg(windows)]
    if std::env::var_os("XDG_CONFIG_HOME").is_none() {
        return "APPDATA";
    }
    "XDG_CONFIG_HOME"
}

#[derive(Clone)]
pub struct LiveTerminal {
    pub size: (u16, u16),
    pub command: Option<String>,
    pub app: Option<String>,
    pub at_root: Option<bool>,
    pub foreground_pid: Option<u32>,
    pub status: Option<String>,
    pub since_ms: Option<u64>,
    pub kind: Option<String>,
    pub message: Option<String>,
    pub turn: u64,
}

pub struct Connection {
    stream: BufReader<Transport>,
    id: u64,
}

impl Connection {
    pub fn connect(socket: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        let stream = {
            let mut remaining = 20;
            loop {
                match Transport::options().read(true).write(true).open(socket) {
                    // Viewers may still be detaching when the window reopens.
                    Err(e) if e.raw_os_error() == Some(231) && remaining > 0 => {
                        remaining -= 1;
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    result => break result?,
                }
            }
        };
        #[cfg(unix)]
        let stream = Transport::connect(socket)?;
        Ok(Self {
            stream: BufReader::new(stream),
            id: 0,
        })
    }

    fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.id += 1;
        writeln!(
            self.stream.get_mut(),
            "{}",
            json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params})
        )?;
        let mut line = String::new();
        self.stream.read_line(&mut line)?;
        let mut reply: Value = serde_json::from_str(&line)?;
        if reply["id"] != self.id || reply["jsonrpc"] != "2.0" {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if let Some(error) = reply.get("error") {
            return Err(io::Error::other(error.to_string()));
        }
        Ok(reply["result"].take())
    }

    pub fn identity(&mut self) -> io::Result<(u32, String)> {
        let status = self.call("server.status", json!({}))?;
        Ok((
            serde_json::from_value(status["pid"].clone())?,
            serde_json::from_value(status["version"].clone())?,
        ))
    }

    /// Like `hc server restart`, hand off the environment and wait for the
    /// old server to close. The caller starts the new binary in the same session.
    pub fn restart_if_changed(&mut self, expected: u32) -> io::Result<bool> {
        let (pid, version) = self.identity()?;
        if pid != expected {
            return Err(io::Error::other("foreign herdr-core"));
        }
        if version == VERSION {
            return Ok(false);
        }
        self.call("server.restart", json!({}))?;
        std::io::copy(&mut self.stream, &mut std::io::sink())?;
        Ok(true)
    }

    pub fn pid(&mut self) -> io::Result<u32> {
        let (pid, version) = self.identity()?;
        if version != VERSION {
            return Err(io::Error::other("unexpected herdr-core version"));
        }
        Ok(pid)
    }

    pub fn stop(&mut self, expected: u32) -> io::Result<()> {
        if self.pid()? != expected {
            return Err(io::Error::other("foreign herdr-core"));
        }
        self.call("server.stop", json!({}))?;
        Ok(())
    }

    pub fn run(&mut self, shell: &Path, cwd: &Path) -> io::Result<String> {
        self.run_with_args(shell, &[], cwd)
    }

    pub fn run_with_args(&mut self, shell: &Path, args: &[&str], cwd: &Path) -> io::Result<String> {
        self.run_with_env(shell, args, cwd, &[])
    }

    pub fn run_with_env(
        &mut self,
        shell: &Path,
        args: &[&str],
        cwd: &Path,
        overrides: &[(&str, String)],
    ) -> io::Result<String> {
        let key = config_variable();
        let mut env = serde_json::Map::new();
        for (name, value) in overrides {
            env.insert((*name).to_owned(), json!(value));
        }
        let mut argv = Vec::new();
        if env.contains_key(key) {
            // The caller already replaces what herdr-core runs with.
        } else if let Some(value) = std::env::var_os(key) {
            env.insert(key.to_owned(), json!(Path::new(&value)));
        } else {
            // The RPC can set but not unset variables. env execs in place.
            #[cfg(unix)]
            argv.extend([json!("/usr/bin/env"), json!("-u"), json!(key)]);
        }
        argv.push(json!(shell));
        argv.extend(args.iter().map(|arg| json!(arg)));
        let result = self.call("terminal.run", json!({"argv":argv,"cwd":cwd,"env":env}))?;
        Ok(serde_json::from_value(result["address"].clone())?)
    }

    pub fn live_terminals(
        &mut self,
    ) -> io::Result<std::collections::HashMap<String, LiveTerminal>> {
        let list = self.call("terminal.list", json!({}))?;
        let terminals = list["terminals"]
            .as_array()
            .ok_or(io::ErrorKind::InvalidData)?;
        terminals
            .iter()
            .filter(|terminal| terminal["state"] == "live")
            .map(|t| {
                let foreground = &t["foreground"];
                let command = foreground["name"]
                    .as_str()
                    .filter(|name| !name.is_empty() && foreground["pid"] != t["pid"])
                    .map(str::to_owned);
                let at_root = foreground["pid"]
                    .as_u64()
                    .zip(t["pid"].as_u64())
                    .map(|(pid, root)| pid == root);
                Ok((
                    serde_json::from_value(t["address"].clone())?,
                    LiveTerminal {
                        size: (
                            serde_json::from_value(t["cols"].clone()).unwrap_or(80),
                            serde_json::from_value(t["rows"].clone()).unwrap_or(24),
                        ),
                        command,
                        app: t["status"]["app"].as_str().map(str::to_owned),
                        at_root,
                        foreground_pid: foreground["pid"]
                            .as_u64()
                            .or_else(|| t["pid"].as_u64())
                            .and_then(|pid| u32::try_from(pid).ok())
                            .filter(|pid| *pid != 0),
                        status: t["status"]["state"].as_str().map(str::to_owned),
                        since_ms: t["status_ms"].as_u64().or_else(|| t["created_ms"].as_u64()),
                        kind: t["status"]["kind"].as_str().map(str::to_owned),
                        message: t["status"]["msg"].as_str().map(str::to_owned),
                        turn: t["turn"].as_u64().unwrap_or_default(),
                    },
                ))
            })
            .collect()
    }

    pub fn send(&mut self, terminal: &str, text: &str) -> io::Result<()> {
        self.call("terminal.send", json!({"terminal":terminal,"text":text}))?;
        Ok(())
    }

    pub fn kill(&mut self, terminal: &str) -> io::Result<()> {
        self.call("terminal.kill", json!({"terminal": terminal}))?;
        Ok(())
    }

    pub fn read(&mut self, terminal: &str) -> io::Result<String> {
        let result = self.call("terminal.read", json!({"terminal":terminal,"lines":100}))?;
        Ok(serde_json::from_value(result["text"].clone())?)
    }
}

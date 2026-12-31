use super::{Connection, Transport};
use serde_json::{Value, json};
use std::io::{self, BufReader, Read, Write};

const DATA: u8 = 0;
const CREDIT: u8 = 1;
const CLOSE: u8 = 2;
const RESIZE: u8 = 3;

pub struct Viewer {
    stream: BufReader<Transport>,
    channel: u32,
}
pub enum Output {
    Bytes(Vec<u8>),
    Closed,
}

impl Connection {
    pub fn attach(self, terminal: &str, cols: u16, rows: u16) -> io::Result<Viewer> {
        self.viewer(json!({"terminal":terminal,"cols":cols,"rows":rows,"history":10000}))
    }
    pub fn keyboard(self, terminal: &str, (cols, rows): (u16, u16)) -> io::Result<Viewer> {
        self.viewer(json!({"terminal":terminal,"cols":cols,"rows":rows,"history":0}))
    }
    pub fn observe(self, terminal: &str) -> io::Result<Viewer> {
        self.viewer(json!({"terminal":terminal,"observe":true,"cols":80,"rows":24,"history":0}))
    }
    fn viewer(mut self, params: Value) -> io::Result<Viewer> {
        self.call("hello", json!({"framed":true}))?;
        let id = self.id + 1;
        let mut viewer = Viewer {
            stream: self.stream,
            channel: 0,
        };
        let request = json!({
            "jsonrpc":"2.0", "id":id, "method":"terminal.attach",
            "params":params
        });
        viewer.send(DATA, &serde_json::to_vec(&request)?)?;
        let (kind, bytes) = viewer.read()?;
        let reply: Value = serde_json::from_slice(&bytes)?;
        if kind != DATA || reply["id"] != id || reply["error"].is_object() {
            return Err(io::Error::other(format!("attach failed: {reply}")));
        }
        viewer.channel = serde_json::from_value(reply["result"]["channel"].clone())?;
        Ok(viewer)
    }
}
impl Viewer {
    fn send(&mut self, kind: u8, bytes: &[u8]) -> io::Result<()> {
        let mut frame = Vec::with_capacity(9 + bytes.len());
        frame.extend(self.channel.to_le_bytes());
        frame.push(kind);
        frame.extend((bytes.len() as u32).to_le_bytes());
        frame.extend_from_slice(bytes);
        self.stream.get_mut().write_all(&frame)
    }
    fn read(&mut self) -> io::Result<(u8, Vec<u8>)> {
        let mut header = [0; 9];
        self.stream.read_exact(&mut header)?;
        let len = u32::from_le_bytes(header[5..].try_into().unwrap()) as usize;
        if header[..4] != self.channel.to_le_bytes() || len > 16 * 1024 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = vec![0; len];
        self.stream.read_exact(&mut bytes)?;
        Ok((header[4], bytes))
    }
    pub fn input(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.send(DATA, bytes)
    }
    pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        self.send(RESIZE, &[cols.to_le_bytes(), rows.to_le_bytes()].concat())
    }
    pub fn detach(&mut self) -> io::Result<()> {
        self.send(CLOSE, &[])
    }
    pub fn poll(&mut self) -> io::Result<Option<Output>> {
        if self.stream.buffer().is_empty() && !ready(self.stream.get_ref())? {
            return Ok(None);
        }
        let (kind, data) = self.read()?;
        Ok(Some(match kind {
            DATA => {
                self.send(CREDIT, &(data.len() as u32).to_le_bytes())?;
                Output::Bytes(data)
            }
            CLOSE => Output::Closed,
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }))
    }
}

// A synchronous Windows pipe cannot service writes while blocked in read,
// even via a duplicated handle. Keep both directions on the parser thread.
#[cfg(windows)]
fn ready(stream: &Transport) -> io::Result<bool> {
    use std::{os::windows::io::AsRawHandle, ptr::null_mut};
    let mut available = 0;
    // SAFETY: the borrowed file lives through this call; only available is written.
    if unsafe {
        windows_sys::Win32::System::Pipes::PeekNamedPipe(
            stream.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut available,
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(available != 0)
}
#[cfg(unix)]
fn ready(stream: &Transport) -> io::Result<bool> {
    use std::os::fd::AsRawFd;
    let mut fd = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one initialized descriptor, borrowed for the duration of poll.
    match unsafe { libc::poll(&mut fd, 1, 0) } {
        -1 => Err(io::Error::last_os_error()),
        n => Ok(n > 0),
    }
}

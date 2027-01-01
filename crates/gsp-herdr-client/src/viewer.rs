use super::{Connection, Transport};
use serde_json::{Value, json};
use std::io::{self, BufReader, Read, Write};

const DATA: u8 = 0;
const CREDIT: u8 = 1;
const CLOSE: u8 = 2;
const RESIZE: u8 = 3;

// herdr-core 0.1.23 ends history with SGR reset + CRLF, then feeds a
// screenful of LFs to push it into scrollback. The CRLF already did one.
struct HistoryReplay {
    padding: Vec<u8>,
    matched: usize,
    tabs: usize,
}

impl HistoryReplay {
    fn new(rows: u16) -> Self {
        let mut padding = b"\x1b[0m\r\n".to_vec();
        padding.extend(std::iter::repeat_n(b'\n', usize::from(rows)));
        Self {
            padding,
            matched: 0,
            tabs: 0,
        }
    }

    fn apply(&mut self, data: &mut Vec<u8>) {
        // Tab-stop initialization starts the screen even when history was empty.
        // Both markers can span DATA packets. Never scan live output.
        const TABS: &[u8] = b"\x1b[3g";
        if self.padding.is_empty() {
            return;
        }
        for (i, &byte) in data.iter().enumerate() {
            if byte == 0x1b {
                self.matched = 0;
                self.tabs = 0;
            }
            self.tabs = if TABS[self.tabs] == byte {
                self.tabs + 1
            } else {
                0
            };
            if self.tabs == TABS.len() {
                self.padding.clear();
                break;
            }
            self.matched = if self.padding[self.matched] == byte {
                self.matched + 1
            } else {
                0
            };
            if self.matched == self.padding.len() {
                data.remove(i);
                self.padding.clear();
                break;
            }
        }
    }
}

pub struct Viewer {
    stream: BufReader<Transport>,
    channel: u32,
    history: Option<HistoryReplay>,
}
pub enum Output {
    Bytes(Vec<u8>),
    Closed,
}

impl Connection {
    pub fn attach(self, terminal: &str, cols: u16, rows: u16) -> io::Result<Viewer> {
        let mut viewer =
            self.viewer(json!({"terminal":terminal,"cols":cols,"rows":rows,"history":10000}))?;
        viewer.history = Some(HistoryReplay::new(rows));
        Ok(viewer)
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
            history: None,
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
        let (kind, mut data) = self.read()?;
        Ok(Some(match kind {
            DATA => {
                self.send(CREDIT, &(data.len() as u32).to_le_bytes())?;
                if let Some(history) = &mut self.history {
                    history.apply(&mut data);
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn check_replay(data: &[u8], expected: &[u8]) {
        for split in 0..=data.len() {
            let mut history = HistoryReplay::new(2);
            let mut output = Vec::new();
            for chunk in [&data[..split], &data[split..]] {
                let mut bytes = chunk.to_vec();
                history.apply(&mut bytes);
                output.extend(bytes);
            }
            assert_eq!(output, expected, "split at {split}");
        }
    }

    #[test]
    fn history_meets_the_first_screen_row_across_packet_boundaries() {
        check_replay(
            b"A\r\n\r\nB\x1b[0m\r\n\n\n\x1b[H\x1b[2J\x1b[3g\x1b[HC",
            b"A\r\n\r\nB\x1b[0m\r\n\n\x1b[H\x1b[2J\x1b[3g\x1b[HC",
        );
    }

    #[test]
    fn no_history_leaves_live_line_feeds_alone() {
        let data = b"\x1b[H\x1b[2J\x1b[3g\x1b[HA\x1b[0m\r\n\n\nB";
        check_replay(data, data);
    }

    #[test]
    fn already_aligned_history_keeps_its_padding() {
        let data = b"A\x1b[0m\r\n\n\x1b[H\x1b[2J\x1b[3g\x1b[HB";
        check_replay(data, data);
    }
}

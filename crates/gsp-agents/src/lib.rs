mod pi;
pub use pi::{Conversation, Event, HistoryRoots, Messages};
use std::{
    io,
    path::{Path, PathBuf},
};

pub enum Report {
    Title(Option<String>),
    Clear {
        pid: u32,
        time: u64,
    },
    Identity {
        id: String,
        title: Option<String>,
        restricted: bool,
        argv: Vec<String>,
        reported_cwd: PathBuf,
        resume_directory: PathBuf,
        pid: u32,
        time: u64,
    },
}

#[derive(Default)]
pub struct Parser {
    bytes: Vec<u8>,
}
impl Parser {
    pub fn feed(&mut self, data: &[u8], workspace: &Path, mut report: impl FnMut(Report)) {
        for &b in data {
            if b == 7 || (b == b'\\' && self.bytes.last() == Some(&27)) {
                if b != 7 {
                    self.bytes.pop();
                }
                if let Some(osc) = self.bytes.strip_prefix(b"\x1b]")
                    && let Ok(text) = str::from_utf8(osc)
                    && let Some(event) = DEFAULT.parse(text, workspace)
                {
                    report(event);
                }
                self.bytes.clear();
            } else if b == 27 && !self.bytes.starts_with(b"\x1b]") {
                self.bytes.clear();
                self.bytes.push(b);
            } else if self.bytes.len() >= 2048 || self.bytes == [27] && b != b']' {
                self.bytes.clear();
            } else if !self.bytes.is_empty() {
                self.bytes.push(b);
            }
        }
    }
}

pub trait Adapter {
    fn parse(&self, osc: &str, workspace: &Path) -> Option<Report>;
    fn status(&self, state: &str) -> gsp_core::Status;
    fn logo(&self) -> &'static [u8];
    fn name(&self) -> &'static str;
    fn resume<'a>(&self, workspace: &Path, id: &'a str) -> io::Result<[&'a str; 2]>;
    fn launcher(&self) -> io::Result<PathBuf>;
}

pub const DEFAULT: &dyn Adapter = &pi::Pi;

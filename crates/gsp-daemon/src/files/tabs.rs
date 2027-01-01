use super::{Files, Query, Stream, receive, send, write};
use crate::storage;
use gsp_core::Failure;
use gsp_core::{Document, FileTree};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
};

pub(crate) const RECORD: &str = "editor-tabs";
const VERSION: &[u8] = b"GSP1";

#[derive(Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tabs {
    pub current: usize,
    pub open: Vec<OpenTab>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenTab {
    pub workspace: u64,
    pub path: PathBuf,
    pub tree: Option<FileTree>,
    pub preview: bool,
    pub draft: Option<(Document, String)>,
}

pub(crate) fn load(home: &Path) -> io::Result<Tabs> {
    Ok(storage::load(&home.join(RECORD), decode)?.unwrap_or_default())
}

fn decode(bytes: &[u8]) -> io::Result<Tabs> {
    let data = bytes
        .strip_prefix(VERSION)
        .ok_or(io::ErrorKind::InvalidData)?;
    let tabs: Tabs = storage::decode(data)?;
    if tabs.current >= tabs.open.len().max(1)
        || tabs.open.iter().any(|t| {
            !t.path.is_absolute()
                || t.path.file_name().is_none()
                || (t.preview && t.draft.is_some())
        })
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(tabs)
}

// Several original documents and their edits need not fit in one 16 MiB frame.
fn transmit(stream: &mut Stream, bytes: &[u8]) -> io::Result<()> {
    for chunk in bytes.chunks(1024 * 1024) {
        send(stream, chunk.to_vec())?;
    }
    send(stream, Vec::new())
}

fn read(stream: &mut Stream) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    loop {
        let chunk = receive(stream)?;
        if chunk.is_empty() {
            return Ok(bytes);
        }
        bytes.extend(chunk);
    }
}

impl Files {
    pub fn tabs(&mut self) -> io::Result<Tabs> {
        self.ask::<()>(Query::Tabs)?;
        decode(&read(&mut self.0)?)
    }

    pub fn store_tabs(&mut self, tabs: &Tabs) -> io::Result<()> {
        let bytes = storage::encode(VERSION, tabs)?;
        write(&mut self.0, Query::StoreTabs)?;
        transmit(&mut self.0, &bytes)?;
        let result: Result<(), Failure> = storage::decode(&receive(&mut self.0)?)?;
        Ok(result?)
    }
}

pub(super) fn restore(home: &Path, stream: &mut Stream) -> io::Result<()> {
    match load(home) {
        Ok(mut tabs) => {
            for i in (0..tabs.open.len()).rev() {
                let tab = &tabs.open[i];
                if tab.draft.is_none() && matches!(tab.path.try_exists(), Ok(false)) {
                    tabs.open.remove(i);
                    if i < tabs.current || tabs.current == tabs.open.len() {
                        tabs.current = tabs.current.saturating_sub(1);
                    }
                }
            }
            write(stream, Ok::<_, Failure>(()))?;
            transmit(stream, &storage::encode(VERSION, &tabs)?)
        }
        Err(e) => write(stream, Err::<(), _>(Failure::from(e))),
    }
}

pub(super) fn store(home: &Path, stream: &mut Stream) -> io::Result<()> {
    let bytes = read(stream)?;
    let result = decode(&bytes).and_then(|_| {
        static COMMIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = COMMIT.lock().unwrap();
        load(home)?;
        crate::save(&home.join(RECORD), bytes)
    });
    write(stream, result.map_err(Failure::from))
}

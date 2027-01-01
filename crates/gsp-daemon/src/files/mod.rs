//! Each window holds one connection. Closing it also releases all watches.
mod save;
mod text;
use super::{Client, Stream, git::Git, receive, send};
use gsp_core::Revision;
use gsp_core::{Failure, FileContent, FileEntry, Reply, Request, Response, Workspace};
use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Seek, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

type Location = (u64, PathBuf);
#[derive(Serialize, Deserialize)]
enum Query {
    List(Location),
    Open(Location),
    Watch(Vec<Location>),
    Changed,
    Save(Location, Revision, Vec<u8>),
}

pub struct Files(Stream);

impl Client {
    pub fn files(&self) -> io::Result<Files> {
        self.exchange(Request::Files)
            .map(|(_, stream)| Files(stream))
    }
}

fn write<T: Serialize>(stream: &mut Stream, value: T) -> io::Result<()> {
    send(
        stream,
        postcard::to_stdvec(&value).map_err(io::Error::other)?,
    )
}
impl Files {
    fn ask<T: DeserializeOwned>(&mut self, query: Query) -> io::Result<T> {
        write(&mut self.0, query)?;
        let result: Result<T, Failure> =
            postcard::from_bytes(&receive(&mut self.0)?).map_err(io::Error::other)?;
        Ok(result?)
    }
    pub fn list(&mut self, id: u64, path: &Path) -> io::Result<Vec<FileEntry>> {
        self.ask(Query::List((id, path.to_owned())))
    }
    pub fn open(&mut self, id: u64, path: &Path) -> io::Result<FileContent> {
        self.ask(Query::Open((id, path.to_owned())))
    }
    pub fn watch(&mut self, paths: Vec<Location>) -> io::Result<()> {
        self.ask(Query::Watch(paths))
    }
    pub fn changed(&mut self) -> io::Result<bool> {
        self.ask(Query::Changed)
    }
}

pub(super) fn serve(mut stream: Stream, roots: Vec<Workspace>) -> io::Result<()> {
    write(&mut stream, Response::Ok(Reply::Files))?;
    let resolve = |(id, path): Location| -> io::Result<PathBuf> {
        if path
            .components()
            .any(|c| !matches!(c, Component::Normal(name) if name != ".git"))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let root = roots
            .iter()
            .find(|r| r.id == id)
            .ok_or(io::ErrorKind::NotFound)?;
        Ok(root.directory.join(path))
    };
    let dirty = Arc::new(AtomicBool::new(false));
    let mut watches;
    let mut retry = Instant::now();
    loop {
        let query = postcard::from_bytes(&receive(&mut stream)?).map_err(io::Error::other)?;
        match query {
            Query::List(loc) => write(
                &mut stream,
                resolve(loc).and_then(list).map_err(Failure::from),
            )?,
            Query::Open(loc) => write(
                &mut stream,
                resolve(loc).and_then(open).map_err(Failure::from),
            )?,
            Query::Save(loc, expected, bytes) => write(
                &mut stream,
                resolve(loc)
                    .and_then(|path| save::replace(path, expected, bytes))
                    .map_err(Failure::from),
            )?,
            Query::Watch(paths) => {
                let flag = dirty.clone();
                watches =
                    notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                        if !matches!(event, Ok(e) if e.kind.is_access()) {
                            flag.store(true, Ordering::Relaxed);
                        }
                    })
                    .ok();
                let mut complete = true;
                for path in paths.into_iter().filter_map(|loc| resolve(loc).ok()) {
                    if let Some(w) = &mut watches {
                        complete &= w.watch(&path, RecursiveMode::NonRecursive).is_ok();
                    }
                }
                // A missing folder or exhausted OS watch quota falls back to periodic reads.
                retry = Instant::now()
                    + Duration::from_secs(if complete && watches.is_some() { 60 } else { 2 });
                write(&mut stream, Ok::<_, Failure>(()))?;
            }
            Query::Changed => {
                let changed = dirty.swap(false, Ordering::Relaxed) || Instant::now() >= retry;
                write(&mut stream, Ok::<_, Failure>(changed))?;
            }
        }
    }
}

fn list(dir: PathBuf) -> io::Result<Vec<FileEntry>> {
    let mut rows = Vec::new();
    for entry in fs::read_dir(&dir)?.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == ".git" {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let folder = kind.is_dir() || (kind.is_symlink() && entry.path().is_dir());
        rows.push(FileEntry {
            name,
            folder,
            ignored: false,
        });
    }
    rows.sort_by_cached_key(|r| (!r.folder, r.name.to_lowercase()));
    if let Ok(ignored) = ignored(&dir, &rows) {
        for row in &mut rows {
            row.ignored = ignored.contains(&row.name);
        }
    }
    Ok(rows)
}

fn ignored(dir: &Path, rows: &[FileEntry]) -> io::Result<HashSet<String>> {
    let mut input = tempfile::tempfile()?;
    {
        let mut names = io::BufWriter::new(&mut input);
        for row in rows {
            names.write_all(row.name.as_bytes())?;
            names.write_all(&[0])?;
        }
        names.flush()?;
    }
    input.rewind()?;
    let git = Git(Instant::now() + Duration::from_secs(3));
    let mut out = git.with_input(dir, &["check-ignore", "--stdin", "-z"], input.into())?;
    let mut text = String::new();
    out.read_to_string(&mut text)?;
    Ok(text.split_terminator('\0').map(String::from).collect())
}

fn open(path: PathBuf) -> io::Result<FileContent> {
    let meta = match fs::metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(FileContent::Missing),
        result => result?,
    };
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if meta.len() > LIMIT {
        return Ok(FileContent::TooLarge);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Ok(FileContent::TooLarge);
    }
    if image::guess_format(&bytes).is_ok() {
        return Ok(FileContent::Image(bytes));
    }
    Ok(text::decode(bytes))
}

const LIMIT: u64 = 10 * 1024 * 1024;

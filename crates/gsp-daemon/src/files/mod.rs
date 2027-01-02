//! Each window holds one connection. Closing it also releases all watches.
mod manage;
mod save;
mod search;
pub(crate) mod tabs;
mod text;
use super::{Client, Stream, git::Git, receive, send};
use gsp_core::{
    Failure, FileContent, FileEntry, FileStatus, FileTree, Reply, Request, Response, Revision,
    Workspace,
};
use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read, Seek, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

type Location = (u64, PathBuf);
#[derive(Serialize, Deserialize)]
enum Query {
    Trees(u64),
    List(Location),
    Open(Location),
    Watch(Vec<Location>),
    Changed,
    Save(Location, Revision, Vec<u8>, bool),
    Create(Location, String, bool),
    Move(Location, String, Option<String>),
    Find(Vec<search::Scope>, String),
    Tabs,
    StoreTabs,
}

pub struct Files(Stream);

impl Client {
    pub fn files(&self) -> io::Result<Files> {
        self.exchange(Request::Files)
            .map(|(_, stream)| Files(stream))
    }
}

// Decoded text can reach three times its file size. Neither it nor a set of
// open tabs is guaranteed to fit in a single 16 MiB frame.
fn transmit(stream: &mut Stream, bytes: &[u8]) -> io::Result<()> {
    for chunk in bytes.chunks(1024 * 1024) {
        send(stream, chunk.to_vec())?;
    }
    send(stream, Vec::new())
}

fn read_chunks(stream: &mut Stream) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    loop {
        let chunk = receive(stream)?;
        if chunk.is_empty() {
            return Ok(bytes);
        }
        bytes.extend(chunk);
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
        write(&mut self.0, &query)?;
        let bytes = match query {
            Query::Open(_) => read_chunks(&mut self.0)?,
            _ => receive(&mut self.0)?,
        };
        let result: Result<T, Failure> = postcard::from_bytes(&bytes).map_err(io::Error::other)?;
        Ok(result?)
    }
    /// Register the returned directories for absolute list, open and watch requests.
    pub fn trees(&mut self, id: u64) -> io::Result<Vec<FileTree>> {
        self.ask(Query::Trees(id))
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
    /// A connection keeps one snapshot for the lifetime of Quick Search.
    pub fn find(&mut self, scope: &[search::Scope], query: &str) -> io::Result<Vec<search::Hit>> {
        self.ask(Query::Find(scope.to_vec(), query.to_owned()))
    }
    pub fn changed(&mut self) -> io::Result<bool> {
        self.ask(Query::Changed)
    }
}

pub(super) fn serve(mut stream: Stream, roots: Vec<Workspace>, home: &Path) -> io::Result<()> {
    write(&mut stream, Response::Ok(Reply::Files))?;
    let mut trees = HashMap::<u64, Vec<FileTree>>::new();
    let mut index = search::Index::default();
    let mut statuses = HashMap::new();
    let resolve =
        |(id, path): Location, trees: &HashMap<u64, Vec<FileTree>>| -> io::Result<PathBuf> {
            let root = roots
                .iter()
                .find(|r| r.id == id)
                .ok_or(io::ErrorKind::NotFound)?;
            let (base, path) = if path.is_absolute() {
                trees
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .find_map(|t| {
                        path.strip_prefix(&t.directory)
                            .ok()
                            .map(|p| (&t.directory, p))
                    })
                    .ok_or(io::ErrorKind::InvalidInput)?
            } else {
                (&root.directory, path.as_path())
            };
            if path
                .components()
                .any(|c| !matches!(c, Component::Normal(name) if name != ".git"))
            {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            Ok(base.join(path))
        };
    let file_path = |loc: Location, trees: &_| {
        if loc.0 == gsp_core::EXTERNAL_FILE && loc.1.is_absolute() {
            Ok(loc.1)
        } else {
            resolve(loc, trees)
        }
    };
    let dirty = Arc::new(AtomicBool::new(false));
    let mut watches;
    let mut retry = Instant::now();
    loop {
        let query = postcard::from_bytes(&receive(&mut stream)?).map_err(io::Error::other)?;
        match query {
            Query::Tabs => tabs::restore(home, &mut stream)?,
            Query::StoreTabs => tabs::store(home, &mut stream)?,
            Query::Find(scope, query) => {
                write(
                    &mut stream,
                    Ok::<_, Failure>(index.find(&roots, scope, &query)),
                )?;
            }
            Query::Trees(id) => {
                statuses.clear();
                trees.remove(&id);
                let result = resolve((id, PathBuf::new()), &trees)
                    .and_then(|dir| Git(Instant::now() + Duration::from_secs(3)).file_trees(&dir))
                    .inspect(|entries| {
                        trees.insert(id, entries.clone());
                    })
                    .map_err(Failure::from);
                write(&mut stream, result)?;
            }
            Query::List(loc) => {
                let result = resolve(loc.clone(), &trees).and_then(|dir| {
                    // Git reports physical paths even when the workspace is a directory link.
                    let dir = dunce::canonicalize(dir)?;
                    let Some(choices) = trees.get(&loc.0) else {
                        let git = Git(Instant::now() + Duration::from_secs(3));
                        let marks = git
                            .run(&dir, &["rev-parse", "--show-toplevel"])
                            .ok()
                            .map(|top| read_marks(Path::new(top.trim_end())));
                        return list(dir, marks.as_ref());
                    };
                    let root = choices
                        .iter()
                        .filter(|t| dir.starts_with(&t.directory))
                        .max_by_key(|t| t.directory.components().count());
                    let marks = root.map(|t| {
                        &*statuses
                            .entry(t.path.clone())
                            .or_insert_with(|| read_marks(&t.path))
                    });
                    list(dir, marks)
                });
                write(&mut stream, result.map_err(Failure::from))?;
            }
            Query::Open(loc) => {
                let result = file_path(loc, &trees).and_then(open).map_err(Failure::from);
                transmit(
                    &mut stream,
                    &postcard::to_stdvec(&result).map_err(io::Error::other)?,
                )?;
            }
            Query::Save(loc, expected, bytes, recreate) => write(
                &mut stream,
                file_path(loc, &trees)
                    .and_then(|path| save::replace(path, expected, bytes, recreate))
                    .map_err(Failure::from),
            )?,
            Query::Create(loc, name, folder) => write(
                &mut stream,
                resolve(loc, &trees)
                    .and_then(|dir| manage::create(dir, &name, folder))
                    .map_err(Failure::from),
            )?,
            Query::Move(loc, name, to) => write(
                &mut stream,
                resolve(loc, &trees)
                    .and_then(|dir| manage::move_entry(dir, &name, to))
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
                for path in paths
                    .into_iter()
                    .filter_map(|loc| file_path(loc, &trees).ok())
                {
                    if let Some(w) = &mut watches {
                        complete &= w.watch(&path, RecursiveMode::NonRecursive).is_ok();
                    }
                }
                // Shallow watches miss new checkouts and writes inside collapsed folders.
                retry = Instant::now()
                    + Duration::from_secs(
                        if trees.values().all(Vec::is_empty) && complete && watches.is_some() {
                            60
                        } else {
                            2
                        },
                    );
                write(&mut stream, Ok::<_, Failure>(()))?;
            }
            Query::Changed => {
                let changed = dirty.swap(false, Ordering::Relaxed) || Instant::now() >= retry;
                if changed {
                    statuses.clear();
                }
                write(&mut stream, Ok::<_, Failure>(changed))?;
            }
        }
    }
}

fn list(dir: PathBuf, marks: Option<&HashMap<PathBuf, FileStatus>>) -> io::Result<Vec<FileEntry>> {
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
            status: None,
        });
    }
    rows.sort_by_cached_key(|r| (!r.folder, r.name.to_lowercase()));
    if marks.is_some()
        && let Ok(ignored) = ignored(&dir, &rows)
    {
        for row in &mut rows {
            row.ignored = ignored.contains(&row.name);
        }
    }
    if let Some(marks) = marks {
        for row in &mut rows {
            row.status = marks.get(&dir.join(&row.name)).copied();
        }
    }
    Ok(rows)
}

fn read_marks(root: &Path) -> HashMap<PathBuf, FileStatus> {
    let git = Git(Instant::now() + Duration::from_secs(3));
    let status = git.status(root).unwrap_or_default();
    let mut marks = HashMap::new();
    for (code, name) in Git::status_entries(&status) {
        let mark = if code == "??" || code.starts_with('A') || code == " A" {
            FileStatus::New
        } else {
            FileStatus::Changed
        };
        for ancestor in Path::new(name).ancestors() {
            let entry = marks.entry(root.join(ancestor)).or_insert(mark);
            if mark == FileStatus::Changed {
                *entry = mark;
            }
        }
    }
    marks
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

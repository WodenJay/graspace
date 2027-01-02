//! herdr-core owns terminal addresses; only a Session id survives a fresh core.
use crate::backend::Live;
use flate2::{Compression, GzBuilder, bufread::GzDecoder};
use gsp_core::Session;
use std::{
    collections::HashSet,
    fs,
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

fn path(home: &Path, id: u64) -> PathBuf {
    // Keep the v0.3.0 output namespace even when the sessions format changes.
    home.join("output").join(format!("GSP11-{id}.gz"))
}

/// Read directly on the pane worker, outside the daemon's RPC and frame limits.
pub fn saved_output(home: &Path, id: u64) -> io::Result<Vec<u8>> {
    decode(path(home, id))
}

pub(crate) fn remove(home: &Path, id: u64) {
    let current = path(home, id);
    let _ = fs::remove_file(&current);
    let _ = fs::remove_dir_all(current.with_extension("shells"));
}

/// Stream earlier shells in launch order without loading all snapshots at once.
pub fn previous_shells(
    home: &Path,
    id: u64,
) -> impl DoubleEndedIterator<Item = io::Result<Vec<u8>>> {
    let dir = path(home, id).with_extension("shells");
    let count = (0u64..)
        .take_while(|n| dir.join(n.to_string()).is_file())
        .count();
    (0..count).map(move |n| decode(dir.join(n.to_string())))
}

const FORMAT: &[u8] = b"GSP-output-1";

fn decode(file: PathBuf) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    unpack(&file, &mut data)?;
    Ok(data)
}

fn unpack(file: &Path, dest: &mut impl io::Write) -> io::Result<()> {
    let mut decoder = GzDecoder::new(BufReader::new(fs::File::open(file)?));
    // v0.3.0 wrote a single gzip member without a comment.
    if decoder
        .header()
        .and_then(|h| h.comment())
        .is_some_and(|tag| tag != FORMAT)
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    io::copy(&mut decoder, dest)?;
    if !decoder.into_inner().fill_buf()?.is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

// An upgrade or window waits for progress, not for a fixed amount of
// scrollback. Only advance the timestamp while actually decoding bytes.
struct Progress<'a> {
    lock: &'a fs::File,
    next: Instant,
}

impl io::Write for Progress<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if Instant::now() >= self.next {
            self.lock.set_modified(SystemTime::now())?;
            self.next = Instant::now() + Duration::from_secs(1);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn validate(home: &Path, lock: &fs::File) -> io::Result<()> {
    let dir = home.join("output");
    if !dir
        .try_exists()
        .map_err(|e| crate::storage::unreadable(&dir, e))?
    {
        return Ok(());
    }
    validate_dir(
        &dir,
        false,
        &mut Progress {
            lock,
            next: Instant::now(),
        },
    )
}

fn validate_dir(dir: &Path, shells: bool, progress: &mut Progress<'_>) -> io::Result<()> {
    let error = |e| crate::storage::unreadable(dir, e);
    let mut numbers = Vec::new();
    for entry in fs::read_dir(dir).map_err(error)? {
        let file = entry.map_err(error)?.path();
        if shells {
            let n = file
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or_else(|| {
                    crate::storage::unreadable(&file, io::ErrorKind::InvalidData.into())
                })?;
            numbers.push(n);
        } else {
            // Earlier releases left unrelated, pre-v0.3.0 snapshots here.
            if !file
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with("GSP11-"))
            {
                continue;
            }
            if file.extension().is_some_and(|ext| ext == "shells") {
                validate_dir(&file, true, progress)?;
                continue;
            }
        }
        unpack(&file, progress).map_err(|e| crate::storage::unreadable(&file, e))?;
    }
    numbers.sort_unstable();
    if numbers.into_iter().enumerate().any(|(i, n)| i as u64 != n) {
        return Err(error(io::ErrorKind::InvalidData.into()));
    }
    Ok(())
}

pub struct Output {
    home: PathBuf,
    screens: Option<PathBuf>,
    copied: HashSet<String>,
    next: Instant,
}

impl Output {
    pub fn new(home: &Path, screens: Option<PathBuf>) -> Self {
        Self {
            home: home.into(),
            screens,
            copied: HashSet::new(),
            next: Instant::now(),
        }
    }

    // A new shell's PTY cannot see the history we put above its prompt.
    // Preserve it separately before the next exit replaces the latest snapshot.
    pub fn continue_shell(&self, id: u64) -> io::Result<Option<PathBuf>> {
        let current = path(&self.home, id);
        if current.try_exists()? {
            let dir = current.with_extension("shells");
            fs::create_dir_all(&dir)?;
            let mut n = 0u64;
            while dir.join(n.to_string()).try_exists()? {
                n += 1;
            }
            let moved = dir.join(n.to_string());
            fs::rename(current, &moved)?;
            return Ok(Some(moved));
        }
        Ok(None)
    }

    pub fn restore_shell(&self, id: u64, moved: PathBuf) -> io::Result<()> {
        fs::rename(moved, path(&self.home, id))
    }

    pub fn clear_scrollback(&self, id: u64) {
        let _ = fs::remove_dir_all(path(&self.home, id).with_extension("shells"));
    }

    // A viewer may disconnect before the final snapshot is published. Keep
    // looking even when there are no viewers (including a closed window).
    pub fn tick(&mut self, rows: &[Session], list: impl Fn() -> io::Result<Live>) {
        if self.next > Instant::now() {
            return;
        }
        self.next = Instant::now() + Duration::from_millis(500);
        if rows
            .iter()
            .all(|r| r.is_dormant() || self.copied.contains(&r.terminal))
        {
            return;
        }
        let Some(dir) = &self.screens else { return };
        let Ok(files) = fs::read_dir(dir) else { return };
        let mut live = None;
        for entry in files.flatten() {
            let name = entry.file_name();
            let Some(terminal) = name.to_str().and_then(|s| s.strip_suffix(".snap")) else {
                continue;
            };
            if self.copied.contains(terminal) {
                continue;
            }
            if let Some(row) = rows.iter().find(|r| r.terminal == terminal)
                && let Ok(current) = live.get_or_insert_with(&list)
                && !current.contains_key(terminal)
            {
                self.keep(row);
            }
        }
    }

    pub fn copied(&self, row: &Session) -> bool {
        self.copied.contains(&row.terminal)
    }

    pub fn keep(&mut self, row: &Session) {
        if row.is_dormant()
            || self.copied.contains(&row.terminal)
            || !row.terminal.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return;
        }
        if let Some(dir) = &self.screens
            && let Ok(mut source) = fs::File::open(dir.join(format!("{}.snap", row.terminal)))
            && self.save(row.id, &mut source).is_ok()
        {
            self.copied.insert(row.terminal.clone());
        }
    }

    fn save(&self, id: u64, source: &mut fs::File) -> io::Result<()> {
        let dest = path(&self.home, id);
        let dir = dest.parent().unwrap();
        fs::create_dir_all(dir)?;
        // NamedTempFile is 0600 on Unix. Restrict Windows inheritance before
        // writing even a single byte of potentially sensitive terminal data.
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        #[cfg(windows)]
        owner_only(temp.path())?;
        let mut encoder = GzBuilder::new()
            .comment(FORMAT)
            .write(&mut temp, Compression::fast());
        io::copy(source, &mut encoder)?;
        encoder.finish()?.as_file().sync_all()?;
        temp.persist(dest)?;
        Ok(())
    }
}

#[cfg(windows)]
fn owner_only(path: &Path) -> io::Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW,
            DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, SetFileSecurityW,
        },
    };
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut descriptor = null_mut();
    // SAFETY: both strings are terminated; the allocated descriptor lives
    // through SetFileSecurityW and is released once, including on error.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            windows_sys::w!("D:P(A;;FA;;;OW)"),
            1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let result = SetFileSecurityW(
            name.as_ptr(),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            descriptor,
        );
        let error = (result == 0).then(io::Error::last_os_error);
        LocalFree(descriptor);
        error.map_or(Ok(()), Err)
    }
}

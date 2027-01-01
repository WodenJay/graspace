//! herdr-core owns terminal addresses; only a Session id survives a fresh core.
use crate::backend::Live;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use gsp_core::Session;
use std::{
    collections::HashSet,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn path(home: &Path, id: u64) -> PathBuf {
    // Incompatible stores restart id allocation. Keep their output separate,
    // including during an upgrade that may still roll back.
    home.join("output")
        .join(format!("{}-{id}.gz", crate::records::CURRENT))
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
pub fn previous_shells(home: &Path, id: u64) -> impl Iterator<Item = io::Result<Vec<u8>>> {
    let dir = path(home, id).with_extension("shells");
    (0u64..)
        .map(move |n| dir.join(n.to_string()))
        .take_while(|p| p.is_file())
        .map(decode)
}

fn decode(file: PathBuf) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    GzDecoder::new(fs::File::open(file)?).read_to_end(&mut data)?;
    Ok(data)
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
        let mut encoder = GzEncoder::new(&mut temp, Compression::fast());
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

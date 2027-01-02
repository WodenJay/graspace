use super::command::Git;
use gsp_core::Changes;
use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::UNIX_EPOCH,
};

impl Git {
    pub fn status_entries(status: &str) -> impl Iterator<Item = (&str, &str)> {
        let mut rows = status.split_terminator('\0');
        std::iter::from_fn(move || {
            let row = rows.next()?;
            let name = row.get(3..)?;
            let code = &row[..2];
            // Porcelain -z follows a rename/copy destination with its source.
            if code.contains(['R', 'C']) {
                rows.next();
            }
            Some((code, name))
        })
    }

    pub fn status(&self, path: &Path) -> io::Result<String> {
        self.run(
            path,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignore-submodules=all",
            ],
        )
    }

    pub fn changes(&self, path: &Path, unborn: bool) -> io::Result<Option<Changes>> {
        let status = self.status(path)?;
        if status.is_empty() {
            return Ok(None);
        }
        let mut counts = Changes {
            files: 0,
            added: 0,
            removed: 0,
            changed_ms: 0,
        };
        let mut tracked = false;
        for (code, name) in Self::status_entries(&status) {
            counts.files += 1;
            let file = path.join(name);
            let metadata = regular_file(path, name);
            if let Ok(time) = metadata
                .as_ref()
                .ok()
                .and_then(|m| m.modified().ok())
                .or_else(|| path.metadata().ok()?.modified().ok())
                .unwrap_or(UNIX_EPOCH)
                .duration_since(UNIX_EPOCH)
            {
                counts.changed_ms = counts.changed_ms.max(time.as_millis() as u64);
            }
            if code == "??" || unborn {
                if metadata.is_ok() {
                    counts.added += known(lines(&file, self))?.unwrap_or_default();
                }
            } else {
                tracked = true;
            }
        }
        if tracked {
            let diff = self.run(
                path,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--ignore-submodules=all",
                    "--numstat",
                    "-z",
                    "-M",
                    "HEAD",
                    "--",
                ],
            )?;
            let mut records = diff.split_terminator('\0').peekable();
            while records.peek().is_some() {
                if let Some((added, removed)) = numstat(&mut records) {
                    counts.added += added;
                    counts.removed += removed;
                }
            }
        }
        Ok(Some(counts))
    }
}

pub(super) fn numstat<'a>(records: &mut impl Iterator<Item = &'a str>) -> Option<(usize, usize)> {
    let mut columns = records.next()?.splitn(3, '\t');
    let added = columns.next()?;
    let removed = columns.next()?;
    // With -z a rename has an empty name followed by two separate paths.
    if columns.next() == Some("") {
        records.next();
        records.next();
    }
    Some((added.parse().ok()?, removed.parse().ok()?))
}

fn regular_file(root: &Path, name: &str) -> io::Result<fs::Metadata> {
    let mut path = root.to_owned();
    for component in Path::new(name).components() {
        let std::path::Component::Normal(part) = component else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        path.push(part);
        let meta = fs::symlink_metadata(&path)?;
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if meta.is_symlink() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(meta)
}

pub(super) fn untracked(root: &Path, name: &str, git: &Git) -> io::Result<Option<(usize, usize)>> {
    if regular_file(root, name).is_err() {
        return Ok(None);
    }
    Ok(lines(&root.join(name), git)?.map(|n| (n, 0)))
}

/// One unreadable file must not hide the rest, but the deadline still applies to all of them.
pub(super) fn known<T>(count: io::Result<Option<T>>) -> io::Result<Option<T>> {
    match count {
        Err(error) if error.kind() != io::ErrorKind::TimedOut => Ok(None),
        count => count,
    }
}

pub(super) fn open_untracked(root: &Path, name: &str) -> io::Result<fs::File> {
    regular_file(root, name)?;
    open(&root.join(name))
}

fn open(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT keeps a replaced link from redirecting this open.
        options.custom_flags(0x0020_0000);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

fn lines(path: &Path, git: &Git) -> io::Result<Option<usize>> {
    let mut buf = [0; 8192];
    let mut file = open(path)?;
    let mut lines = 0;
    let mut partial = false;
    loop {
        if std::time::Instant::now() >= git.0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(Some(lines + usize::from(partial)));
        }
        if buf[..n].contains(&0) {
            return Ok(None);
        }
        lines += buf[..n].iter().filter(|&&b| b == b'\n').count();
        partial = buf[n - 1] != b'\n';
    }
}

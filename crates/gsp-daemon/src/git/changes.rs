use super::command::Git;
use gsp_core::Changes;
use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::UNIX_EPOCH,
};

impl Git {
    pub fn changes(&self, path: &Path, unborn: bool) -> io::Result<Option<Changes>> {
        let status = self.run(
            path,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignore-submodules=all",
            ],
        )?;
        if status.is_empty() {
            return Ok(None);
        }
        let mut counts = Changes {
            files: 0,
            added: 0,
            removed: 0,
            changed_ms: 0,
        };
        let mut rows = status.split_terminator('\0');
        let mut tracked = false;
        while let Some(row) = rows.next() {
            let Some(name) = row.get(3..) else { continue };
            if row[..2].contains(['R', 'C']) {
                rows.next();
            }
            counts.files += 1;
            let file = path.join(name);
            let metadata = fs::symlink_metadata(&file);
            if let Ok(time) = metadata
                .as_ref()
                .ok()
                .and_then(|m| m.modified().ok())
                .or_else(|| file.parent()?.metadata().ok()?.modified().ok())
                .unwrap_or(UNIX_EPOCH)
                .duration_since(UNIX_EPOCH)
            {
                counts.changed_ms = counts.changed_ms.max(time.as_millis() as u64);
            }
            if row.starts_with("??") || unborn {
                if metadata.is_ok_and(|m| m.is_file()) {
                    counts.added += lines(&file, self)?;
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
            let mut records = diff.split_terminator('\0');
            while let Some(record) = records.next() {
                let mut parts = record.splitn(3, '\t');
                counts.added += parts
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or_default();
                counts.removed += parts
                    .next()
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or_default();
                if parts.next() == Some("") {
                    records.next();
                    records.next();
                }
            }
        }
        Ok(Some(counts))
    }
}

fn lines(path: &Path, git: &Git) -> io::Result<usize> {
    let mut buf = [0; 8192];
    let mut file = fs::File::open(path)?;
    let mut lines = 0;
    let mut partial = false;
    loop {
        if std::time::Instant::now() >= git.0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(lines + usize::from(partial));
        }
        if buf[..n].contains(&0) {
            return Ok(0);
        }
        lines += buf[..n].iter().filter(|&&b| b == b'\n').count();
        partial = buf[n - 1] != b'\n';
    }
}

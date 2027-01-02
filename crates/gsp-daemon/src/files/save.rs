use super::{Files, LIMIT, Query};
use gsp_core::{Document, Revision, Save};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

impl Files {
    pub fn save(
        &mut self,
        id: u64,
        path: &Path,
        original: &Document,
        text: &str,
        expected: Revision,
    ) -> io::Result<Save> {
        self.write_text((id, path.to_owned()), original, text, expected, false)
    }

    pub fn auto_save(
        &mut self,
        id: u64,
        path: &Path,
        original: &Document,
        text: &str,
    ) -> io::Result<Save> {
        self.write_text(
            (id, path.to_owned()),
            original,
            text,
            original.revision,
            true,
        )
    }

    fn write_text(
        &mut self,
        location: super::Location,
        original: &Document,
        text: &str,
        expected: Revision,
        automatic: bool,
    ) -> io::Result<Save> {
        let text = super::text::restore(original, text);
        let bytes = super::text::encode(&original.encoding, &text)?;
        let revision = Sha256::digest(&bytes).into();
        // Overwrite confirms a specific revision, not a subsequent deletion.
        let recreate = !automatic && expected == original.revision;
        let conflict: Option<Revision> =
            self.ask(Query::Save(location, expected, bytes, recreate))?;
        Ok(match conflict {
            Some(actual) => Save::Changed(actual),
            None => Save::Saved(Document {
                text,
                revision,
                encoding: original.encoding.clone(),
            }),
        })
    }
}

// Only restore descendants of an existing root. Resolve each ancestor before
// creating its children so a directory link cannot redirect creation outside.
fn restore_path(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    // A nested drive prefix becomes rooted when pushed on its own.
    #[cfg(windows)]
    if relative
        .iter()
        .any(|name| name.as_encoded_bytes().contains(&b':'))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let parent = relative.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let root = root.canonicalize()?;
    let mut dir = root.clone();
    for name in parent {
        dir.push(name);
        if !dir.try_exists()? {
            match fs::create_dir(&dir) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                result => result?,
            }
        }
        dir = dir.canonicalize()?;
        if !dir.starts_with(&root) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(dir.join(relative.file_name().ok_or(io::ErrorKind::InvalidInput)?))
}

pub(super) fn replace(
    path: PathBuf,
    root: Option<&Path>,
    expected: Revision,
    bytes: Vec<u8>,
    recreate: bool,
) -> io::Result<Option<Revision>> {
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("File too large"));
    }
    // Follow the link, then stage on the target's volume. A dangling link
    // must never be replaced with a regular file.
    let target = match fs::symlink_metadata(&path) {
        Ok(_) => path.canonicalize()?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => match root {
            Some(root) if recreate => restore_path(root, &path)?,
            _ => path.clone(),
        },
        Err(e) => return Err(e),
    };
    let mut tmp =
        tempfile::NamedTempFile::new_in(target.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;

    // Serialize the final check and replacement across window connections.
    static COMMIT: Mutex<()> = Mutex::new(());
    let _guard = COMMIT.lock().unwrap();
    if recreate && !target.try_exists()? {
        tmp.persist_noclobber(target)?;
        return Ok(None);
    }
    let file = fs::File::open(&target)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > LIMIT || meta.permissions().readonly() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // Atomic replacement can't preserve multiple names for the same inode.
    if linked(&file)? {
        return Err(io::Error::other("Cannot replace a hard-linked file"));
    }
    let mut hash = Sha256::new();
    io::copy(&mut file.take(LIMIT + 1), &mut hash)?;
    let actual: Revision = hash.finalize().into();
    if actual != expected {
        return Ok(Some(actual));
    }
    if path.canonicalize()? != target {
        return Err(io::Error::other("File link changed"));
    }
    #[cfg(unix)]
    {
        tmp.as_file().set_permissions(meta.permissions())?;
        tmp.persist(target)?;
    }
    #[cfg(windows)]
    commit_windows(tmp, &target)?;
    Ok(None)
}

#[cfg(unix)]
fn linked(file: &fs::File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink() > 1)
}

#[cfg(windows)]
fn linked(file: &fs::File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file is live and info is writable for the duration of the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.nNumberOfLinks > 1)
}

#[cfg(windows)]
fn commit_windows(tmp: tempfile::NamedTempFile, target: &Path) -> io::Result<()> {
    use super::wide;
    use std::ptr::null;
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    let tmp = tmp.into_temp_path();
    let (to, from) = (wide(target), wide(&tmp));
    // ReplaceFile preserves the destination ACL, unlike MoveFileEx.
    // SAFETY: both paths are live, NUL-terminated UTF-16 buffers.
    if unsafe { ReplaceFileW(to.as_ptr(), from.as_ptr(), null(), 0, null(), null()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

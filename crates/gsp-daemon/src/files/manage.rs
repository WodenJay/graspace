use super::*;

impl Files {
    pub fn rename(&mut self, id: u64, path: &Path, name: &str) -> io::Result<()> {
        self.move_entry(id, path, Some(name.to_owned()))
    }

    pub fn delete(&mut self, id: u64, path: &Path) -> io::Result<()> {
        self.move_entry(id, path, None)
    }

    fn move_entry(&mut self, id: u64, path: &Path, to: Option<String>) -> io::Result<()> {
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(io::ErrorKind::InvalidInput)?;
        self.ask(Query::Move((id, parent.to_owned()), name.to_owned(), to))
    }

    pub fn create(&mut self, id: u64, dir: &Path, name: &str, folder: bool) -> io::Result<()> {
        self.ask(Query::Create((id, dir.to_owned()), name.to_owned(), folder))
    }
}

pub(super) fn move_entry(dir: PathBuf, name: &str, to: Option<String>) -> io::Result<()> {
    let source = child(&dir, name)?;
    if let Some(to) = to {
        return rename(&source, &child(&dir, &to)?);
    }
    if std::env::var_os("GSP_TEST_ROOT").is_some() || std::env::var_os("GSP_SMOKE").is_some() {
        // Never send a test deletion to the user's trash, even in a release test.
        #[cfg(debug_assertions)]
        {
            let home = std::env::var_os("GSP_DATA_DIR").ok_or(io::ErrorKind::NotFound)?;
            return rename(&source, &PathBuf::from(home).join("trash").join(name));
        }
        #[cfg(not(debug_assertions))]
        return Err(io::ErrorKind::Unsupported.into());
    }
    trash::delete(source).map_err(io::Error::other)
}

// std::fs::rename can replace the destination between a check and the move.
#[cfg(unix)]
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

#[cfg(windows)]
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    // SAFETY: the two NUL-terminated buffers live through the call.
    if unsafe { MoveFileW(wide(from).as_ptr(), wide(to).as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn child(dir: &Path, name: &str) -> io::Result<PathBuf> {
    if dir.as_os_str().as_encoded_bytes().contains(&0)
        || name.contains('\0')
        || Path::new(name).file_name() != Some(name.as_ref())
        || name.eq_ignore_ascii_case(".git")
        || cfg!(windows) && (name.contains(':') || name.ends_with(['.', ' ']))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(dir.join(name))
}

pub(super) fn create(dir: PathBuf, name: &str, folder: bool) -> io::Result<()> {
    let path = child(&dir, name)?;
    if folder {
        fs::create_dir(path)
    } else {
        fs::File::create_new(path).map(drop)
    }
}

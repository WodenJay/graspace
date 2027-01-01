use crate::{Attribution, Identity};
use gsp_core::Session;
use std::{
    fs::{self, File},
    os::windows::io::AsRawHandle,
    path::Path,
};
use windows_sys::Wdk::Storage::FileSystem::{
    FileProcessIdsUsingFileInformation, NtQueryInformationFile,
};

pub(super) fn held(root: &Path, row: &Session, owns: &dyn Fn(u32) -> bool) -> Attribution {
    let Ok(files) = fs::read_dir(root.join("thread-writer-locks")) else {
        return Attribution::Unknown;
    };
    let mut found = None;
    for entry in files {
        let Ok(entry) = entry else {
            return Attribution::Ambiguous;
        };
        let path = entry.path();
        let Some(id) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix(".lock"))
            .and_then(|s| uuid::Uuid::try_parse(s).ok())
        else {
            continue;
        };
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let file = match File::open(path) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Attribution::Ambiguous,
        };
        // A stale file or even an open handle is not proof of a writer.
        match file.try_lock_shared() {
            Ok(()) => continue,
            Err(fs::TryLockError::WouldBlock) => {}
            Err(_) => return Attribution::Ambiguous,
        }
        let Some(pid) = writer(&file) else {
            return Attribution::Ambiguous;
        };
        if !owns(pid) {
            continue;
        }
        if found.replace((pid, id)).is_some() {
            return Attribution::Ambiguous;
        }
    }
    let Some((pid, id)) = found else {
        return Attribution::Unknown;
    };
    Attribution::Known(
        pid,
        Identity {
            id: id.to_string(),
            directory: row.workspace.clone(),
            title: None,
            restricted: false,
        },
    )
}

fn writer(file: &File) -> Option<u32> {
    // FILE_PROCESS_IDS_USING_FILE_INFORMATION: ULONG count, then aligned ULONG_PTRs.
    let mut info = [0usize; 32];
    let mut status = Default::default();
    // SAFETY: the file lives through this synchronous call and both output
    // buffers are writable, aligned and sized for the requested information.
    let result = unsafe {
        NtQueryInformationFile(
            file.as_raw_handle(),
            &mut status,
            info.as_mut_ptr().cast(),
            size_of_val(&info) as u32,
            FileProcessIdsUsingFileInformation,
        )
    };
    if result != 0 {
        return None;
    }
    let users = info[1..].get(..info[0] as u32 as usize)?;
    // Our own reader appears in the list too. A second external handle
    // could be a contender rather than the holder, so don't choose between them.
    let me = std::process::id() as usize;
    match users {
        [pid] => Some(*pid as u32),
        [a, b] if *a == me => Some(*b as u32),
        [a, b] if *b == me => Some(*a as u32),
        _ => None,
    }
}

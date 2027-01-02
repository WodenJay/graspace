//! Missing data is a first run. Existing data must be understood in full.
use serde::{Serialize, de::DeserializeOwned};
use std::{fs, io, path::Path};

/// Every file with data to keep. An upgrade that fails puts these back.
pub const FILES: [&str; 6] = [
    crate::files::tabs::RECORD,
    "sessions",
    "settings",
    crate::updates::PREFERENCE,
    "history-v6",
    "history-v7",
];

pub fn unreadable(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!(
            "Could not read {}. The file was not changed.\n{error}",
            path.display()
        ),
    )
}

pub fn load<T>(path: &Path, decode: impl FnOnce(&[u8]) -> io::Result<T>) -> io::Result<Option<T>> {
    debug_assert!(
        FILES.iter().any(|name| path.ends_with(name)),
        "{} is missing from FILES",
        path.display()
    );
    match fs::read(path) {
        Ok(bytes) => decode(&bytes).map(Some).map_err(|e| unreadable(path, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(unreadable(path, e)),
    }
}

pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> io::Result<T> {
    let (value, rest) = postcard::take_from_bytes(bytes).map_err(io::Error::other)?;
    if !rest.is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(value)
}

pub fn encode(tag: &[u8], value: &impl Serialize) -> io::Result<Vec<u8>> {
    let bytes = postcard::to_stdvec(value).map_err(io::Error::other)?;
    Ok([tag, &bytes].concat())
}

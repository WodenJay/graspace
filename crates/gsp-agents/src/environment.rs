//! The environment agents run with. Exports read after startup are kept beside the process's
//! own, because changing those while other threads run is unsound.
use std::{
    env,
    ffi::{OsStr, OsString},
    sync::OnceLock,
};

pub type Variables = Vec<(OsString, OsString)>;

static LATE: OnceLock<Variables> = OnceLock::new();

/// The first complete environment stays for the life of the process.
pub fn adopt(variables: Variables) {
    let _ = LATE.set(variables);
}

/// What `adopt` added to this process's own environment.
pub fn late() -> &'static [(OsString, OsString)] {
    LATE.get().map_or(&[], Vec::as_slice)
}

pub fn var_os(key: impl AsRef<OsStr>) -> Option<OsString> {
    let key = key.as_ref();
    late()
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
        .or_else(|| env::var_os(key))
}

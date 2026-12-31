use gsp_core::VERSION;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub(super) fn newer_stable(candidate: &Version, current: &str) -> bool {
    let current = Version::parse(current).expect("verified version");
    candidate.pre.is_empty() && candidate.cmp_precedence(&current).is_gt()
}

pub(super) fn name(version: &str) -> String {
    #[cfg(windows)]
    let suffix = "windows-x64.exe";
    #[cfg(target_os = "macos")]
    let suffix = "macos-arm64.tar.gz";
    #[cfg(target_os = "linux")]
    let suffix = "linux-x64.tar.gz";
    format!("Graspace-v{version}-{suffix}")
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Package {
    pub version: String,
    pub digest: String,
}

impl Package {
    pub fn restore(dir: &Path) -> Option<Self> {
        let marker = dir.join("ready.json");
        let ready = fs::read(&marker)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|package| package.verified(dir));
        // A candidate daemon must not discard the old daemon's retry before
        // the installer commits the handoff (including a successful window start).
        if let Ok(lock) = fs::File::open(dir.join("install.lock"))
            && lock.try_lock_shared().is_err()
        {
            return ready;
        }
        let keep = ready.as_ref().map(|package| package.path(dir));
        // A crash may leave a partial file or both sides of a replacement.
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let filename = entry.file_name();
                let filename = filename.to_string_lossy();
                if filename.starts_with(".tmp")
                    || (filename.starts_with("Graspace-v") && keep.as_ref() != Some(&path))
                    || (path == marker && ready.is_none())
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
        ready
    }

    pub fn verified(&self, dir: &Path) -> bool {
        let Ok(version) = Version::parse(&self.version) else {
            return false;
        };
        if !newer_stable(&version, VERSION) {
            return false;
        }
        let Ok(mut file) = fs::File::open(self.path(dir)) else {
            return false;
        };
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash).is_ok_and(|size| size > 0)
            && self
                .digest
                .eq_ignore_ascii_case(&format!("{:x}", hash.finalize()))
    }

    pub fn path(&self, dir: &Path) -> PathBuf {
        dir.join(name(&self.version))
    }
}

pub(super) struct Download {
    pub package: Package,
    pub file: NamedTempFile,
}

impl Download {
    pub fn persist(self, dir: &Path) -> io::Result<Package> {
        let path = self.package.path(dir);
        let metadata = serde_json::to_vec(&self.package)?;
        self.file.persist(&path)?;
        // Switch the marker last so a crash cannot displace a verified package.
        if let Err(err) = crate::save(&dir.join("ready.json"), metadata) {
            let _ = fs::remove_file(path);
            return Err(err);
        }
        Ok(self.package)
    }
}

use super::{
    changes::{known, untracked},
    command::Git,
};
use gsp_core::{Details, Diff, FileChange};
use std::{
    collections::{BTreeSet, HashMap},
    io,
    path::Path,
};

pub(super) const GROUP: &str = "Conflicts";

/// Git leaves one side in place when it cannot merge a file, so comparing with that side shows
/// nothing. The first version that differs is the one worth reading.
const VERSIONS: [&str; 3] = ["--ours", "--theirs", "--base"];

impl Git {
    /// Git lists a conflicted file as both staged and unstaged, and twice when both sides have it.
    pub(super) fn group_conflicts(&self, root: &Path, data: &mut Details) -> io::Result<()> {
        let names: BTreeSet<_> = data
            .files
            .iter()
            .filter(|f| f.status == 'U')
            .map(|f| f.path.clone())
            .collect();
        if names.is_empty() {
            return Ok(());
        }
        data.files.retain(|f| !names.contains(&f.path));
        let mut counts = HashMap::new();
        for version in VERSIONS {
            if names.iter().all(|name| counts.contains_key(name)) {
                break;
            }
            let mut found = Details::default();
            self.diff(root, GROUP, &[version, "--no-renames"], &mut found)?;
            for file in found.files.into_iter().filter(|f| f.status != 'U') {
                counts.entry(file.path).or_insert(file.lines);
            }
        }
        let mut files = Vec::new();
        for path in names {
            let lines = match counts.remove(&path) {
                Some(lines) => lines,
                None => known(untracked(root, &path, self))?,
            };
            files.push(FileChange {
                previous: None,
                also: vec![],
                group: GROUP.into(),
                path,
                status: 'U',
                lines,
            });
        }
        data.files.splice(0..0, files);
        Ok(())
    }

    pub(super) fn conflict_patch(
        &self,
        root: &Path,
        file: &FileChange,
        options: &[&str],
        path: &str,
    ) -> io::Result<Diff> {
        for version in VERSIONS {
            let args = [options, &[version, "--no-renames", "--", path]].concat();
            let diff = self.preview(self.output(root, &args)?, false)?;
            if diff.binary || !diff.lines.is_empty() {
                return Ok(diff);
            }
        }
        self.whole(root, file)
    }
}

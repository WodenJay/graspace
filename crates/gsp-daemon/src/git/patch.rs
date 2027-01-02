use super::{
    changes::{open_untracked, untracked},
    command::Git,
};
use gsp_core::{Diff, FileChange, Repository, Selection};
use std::{
    io::{self, BufRead, BufReader, Read},
    path::Path,
    time::Instant,
};

const MAX_LINES: usize = 1000;
const MAX_BYTES: u64 = 1024;

impl Git {
    pub fn patch(
        &self,
        dir: &Path,
        repo: &Repository,
        key: &Selection,
        file: &FileChange,
    ) -> io::Result<Diff> {
        let mut args = vec![
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--ignore-submodules=all",
            "-M",
            "-p",
        ];
        let path = format!(":(top,literal){}", file.path);
        let root = match key {
            Selection::Tree(root) => {
                self.check_tree(dir, root)?;
                match file.group.as_str() {
                    "Untracked" => {
                        let names = self.run(
                            root,
                            &[
                                "ls-files",
                                "--others",
                                "--exclude-standard",
                                "-z",
                                "--",
                                &path,
                            ],
                        )?;
                        if names.split_terminator('\0').next() != Some(&file.path) {
                            return Err(io::ErrorKind::InvalidInput.into());
                        }
                        return self.whole(root, file);
                    }
                    "Staged" => args.push("--cached"),
                    // A conflict that starts after the list was read would print a combined
                    // diff, which the window cannot show. Other files ignore this option.
                    "Unstaged" => args.push("--ours"),
                    super::conflicts::GROUP => {
                        return self.conflict_patch(root, file, &args, &path);
                    }
                    _ => return Err(io::ErrorKind::InvalidInput.into()),
                }
                root.as_path()
            }
            Selection::Commit(id) => {
                let commit = repo
                    .commits
                    .iter()
                    .find(|c| c.id == *id)
                    .ok_or(io::ErrorKind::InvalidInput)?;
                if let Some(parent) = commit.parents.first() {
                    args.push(parent);
                } else {
                    args[0] = "diff-tree";
                    args.extend(["--root", "--no-commit-id", "-r"]);
                }
                args.push(&commit.id);
                dir
            }
        };
        args.extend(["--", &path]);
        let previous = file
            .previous
            .as_ref()
            .map(|name| format!(":(top,literal){name}"));
        if let Some(old) = &previous {
            args.push(old);
        }
        self.preview(self.output(root, &args)?, false)
    }

    /// Show every line of a file as added.
    pub(super) fn whole(&self, root: &Path, file: &FileChange) -> io::Result<Diff> {
        // The count is also missing when the file could not be read.
        if file.lines.is_none() && untracked(root, &file.path, self)?.is_none() {
            return Ok(binary());
        }
        self.preview(open_untracked(root, &file.path)?, true)
    }

    pub(super) fn preview(&self, file: std::fs::File, untracked: bool) -> io::Result<Diff> {
        let mut reader = BufReader::new(file);
        let mut result = Diff::default();
        let mut hunk = false;
        let mut buf = Vec::new();
        loop {
            if Instant::now() >= self.0 {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if result.lines.len() == MAX_LINES {
                if reader.skip_until(b'\n')? == 0 {
                    break;
                }
                result.more += 1;
                continue;
            }
            // Cap individual lines as well as the number of rows (e.g. minified bundles).
            buf.clear();
            if reader
                .by_ref()
                .take(MAX_BYTES)
                .read_until(b'\n', &mut buf)?
                == 0
            {
                break;
            }
            let clipped = !buf.ends_with(b"\n") && reader.skip_until(b'\n')? > 0;
            let text = String::from_utf8_lossy(&buf);
            let line = text.trim_end_matches(['\r', '\n']);
            hunk |= line.starts_with("@@");
            if !untracked && !hunk {
                if line.starts_with("Binary files ") {
                    return Ok(binary());
                }
                if !["rename from ", "rename to ", "old mode ", "new mode "]
                    .iter()
                    .any(|s| line.starts_with(s))
                {
                    continue;
                }
            }
            let prefix = if untracked { "+" } else { "" };
            let suffix = if clipped { "…" } else { "" };
            result.lines.push(format!("{prefix}{line}{suffix}"));
        }
        Ok(result)
    }
}

fn binary() -> Diff {
    Diff {
        binary: true,
        ..Diff::default()
    }
}

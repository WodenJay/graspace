use super::{changes::untracked, command::Git};
use gsp_core::{Details, FileChange, Repository, Selection};
use std::{collections::HashSet, io, path::Path};

impl Git {
    pub fn details(&self, dir: &Path, repo: &Repository, key: &Selection) -> io::Result<Details> {
        let mut data = Details::default();
        match key {
            Selection::Tree(path) => {
                let tree = repo
                    .trees
                    .iter()
                    .find(|t| t.path == *path)
                    .ok_or(io::ErrorKind::InvalidInput)?;
                let root = &tree.path;
                let list = self.run(dir, &["worktree", "list", "--porcelain", "-z"])?;
                if !list
                    .split('\0')
                    .filter_map(|s| s.strip_prefix("worktree "))
                    .any(|p| Path::new(p) == root)
                {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                self.diff(root, "Staged", &["--cached"], &mut data)?;
                self.diff(root, "Unstaged", &[], &mut data)?;
                for name in self
                    .run(root, &["ls-files", "--others", "--exclude-standard", "-z"])?
                    .split_terminator('\0')
                {
                    data.files.push(FileChange {
                        previous: None,
                        also: vec![],
                        path: name.into(),
                        status: 'A',
                        group: "Untracked".into(),
                        lines: untracked(root, name, self)?,
                    });
                }
            }
            Selection::Commit(id) => {
                let commit = repo
                    .commits
                    .iter()
                    .find(|c| c.id == *id)
                    .ok_or(io::ErrorKind::InvalidInput)?;
                if let Some(parent) = commit.parents.first() {
                    self.diff(dir, "", &[parent, &commit.id], &mut data)?;
                } else {
                    self.diff(dir, "", &["--root", &commit.id], &mut data)?;
                }
            }
        }
        let mut owners = Vec::new();
        for tree in &repo.trees {
            let base = repo.base.as_ref();
            if matches!(key,Selection::Tree(path) if *path==tree.path) {
                data.standing = self.standing(tree, base)?;
                continue;
            }
            let mut names = HashSet::new();
            if let Some(base) = base
                && !tree.head.is_empty()
                && tree.head != base.head
            {
                let range = format!("{}..{}", base.head, tree.head);
                if let Selection::Commit(id) = key
                    && self
                        .run(dir, &["rev-list", &range, "--"])?
                        .lines()
                        .any(|s| s == id)
                {
                    owners.push(tree.path.clone());
                    continue;
                }
                let log = self.run(
                    dir,
                    &[
                        "log",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--format=",
                        "--name-only",
                        "--no-renames",
                        "--diff-merges=first-parent",
                        "-z",
                        &range,
                        "--",
                    ],
                )?;
                names.extend(log.split_terminator('\0').map(String::from));
            }
            if tree.changes.is_some() {
                let status = self.run(
                    &tree.path,
                    &[
                        "status",
                        "--porcelain=v1",
                        "--no-renames",
                        "--untracked-files=all",
                        "--ignore-submodules=all",
                        "-z",
                    ],
                )?;
                names.extend(
                    status
                        .split_terminator('\0')
                        .filter_map(|row| row.get(3..))
                        .map(String::from),
                );
            }
            for file in &mut data.files {
                if names.contains(&file.path) {
                    file.also.push(tree.path.clone());
                }
            }
        }
        if owners.len() == 1 {
            data.owner = owners.pop();
        }
        Ok(data)
    }

    fn standing(
        &self,
        tree: &gsp_core::Worktree,
        base: Option<&gsp_core::Branch>,
    ) -> io::Result<String> {
        let Some(base) = base.filter(|_| !tree.head.is_empty()) else {
            return Ok("No commits".into());
        };
        if tree.name == base.name {
            return Ok(String::new());
        }
        let range = format!("{}...{}", tree.head, base.head);
        let counts = self.run(
            &tree.path,
            &["rev-list", "--left-right", "--count", &range, "--"],
        )?;
        let (ahead, behind) = counts
            .trim()
            .split_once('\t')
            .ok_or(io::ErrorKind::InvalidData)?;
        if ahead == "0" {
            // A newly created branch can point at the same commit as a merged one.
            let branch = format!("refs/heads/{}", tree.name);
            let own = self
                .run(
                    &tree.path,
                    &["reflog", "show", "--format=%gs", &branch, "--"],
                )
                .unwrap_or_default();
            return Ok(if own
                .lines()
                .any(|s| s.starts_with("commit") || s.starts_with("merge "))
            {
                "Merged"
            } else {
                "No commits"
            }
            .into());
        }
        Ok(format!(
            "{ahead} commit{} ahead    {behind} behind",
            if ahead == "1" { "" } else { "s" }
        ))
    }

    fn diff(
        &self,
        dir: &Path,
        group: &str,
        revisions: &[&str],
        data: &mut Details,
    ) -> io::Result<()> {
        let command = if revisions.first() == Some(&"--root") {
            "diff-tree"
        } else {
            "diff"
        };
        let mut args = vec![
            command,
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            "--raw",
            "--numstat",
            "-z",
            "-M",
        ];
        if command == "diff-tree" {
            args.extend(["--no-commit-id", "-r"]);
        }
        args.extend_from_slice(revisions);
        args.push("--");
        let output = self.run(dir, &args)?;
        // With -z Git emits all raw headers and names, then numstat in the same order.
        let mut records = output.split_terminator('\0').peekable();
        let start = data.files.len();
        while records.peek().is_some_and(|s| s.starts_with(':')) {
            let row = records.next().unwrap();
            let status = row
                .split_whitespace()
                .last()
                .and_then(|s| s.chars().next())
                .ok_or(io::ErrorKind::InvalidData)?;
            let previous = if matches!(status, 'R' | 'C') {
                Some(records.next().ok_or(io::ErrorKind::InvalidData)?.into())
            } else {
                None
            };
            let path = records.next().ok_or(io::ErrorKind::InvalidData)?;
            data.files.push(FileChange {
                previous,
                also: vec![],
                group: group.into(),
                path: path.into(),
                status,
                lines: None,
            });
        }
        for file in &mut data.files[start..] {
            let Some(row) = records.next() else { break };
            let mut columns = row.splitn(3, '\t');
            file.lines = columns
                .next()
                .and_then(|s| s.parse().ok())
                .zip(columns.next().and_then(|s| s.parse().ok()));
            if columns.next() == Some("") {
                records.next();
                records.next();
            }
        }
        Ok(())
    }
}

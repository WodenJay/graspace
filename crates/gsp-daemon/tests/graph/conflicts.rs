use super::*;
use std::fs;

fn text(name: &str, last: &str) -> String {
    (1..=12)
        .map(|n| format!("{name} {n}\n"))
        .chain([format!("{last}\n")])
        .collect()
}

pub(super) fn check(client: &Client, root: &Path) -> io::Result<()> {
    let dir = root.join("conflicts");
    fs::create_dir(&dir)?;
    let run = |args: &[&str]| git(&dir, args);
    let write = |name: &str, last: &str| fs::write(dir.join(name), text(name, last));
    run(&["init", "-b", "main"]);
    run(&["config", "core.autocrlf", "false"]);
    for name in ["both", "by-them", "by-us", "moved", "old"] {
        write(name, "base")?;
    }
    fs::write(dir.join("binary"), b"\0base")?;
    run(&["add", "."]);
    run(&["commit", "-m", "Base"]);

    run(&["switch", "-c", "other"]);
    for name in ["added", "both", "by-us", "clean"] {
        write(name, "other")?;
    }
    fs::write(dir.join("binary"), b"\0other")?;
    run(&["rm", "by-them", "moved"]);
    run(&["mv", "old", "theirs"]);
    run(&["add", "."]);
    run(&["commit", "-m", "Other"]);

    run(&["switch", "main"]);
    for name in ["added", "both", "by-them"] {
        write(name, "main")?;
    }
    fs::write(dir.join("binary"), b"\0main")?;
    run(&["rm", "by-us"]);
    run(&["mv", "moved", "moved-here"]);
    run(&["mv", "old", "ours"]);
    run(&["add", "."]);
    run(&["commit", "-m", "Main"]);

    let id = client.add_workspace(&dir)?.id;
    for (limit, operation) in [
        &["merge", "other"][..],
        &["cherry-pick", "other"],
        &["rebase", "main", "other"],
    ]
    .into_iter()
    .enumerate()
    {
        let tree = root.join(format!("conflicts-{}", operation[0]));
        run(&[
            "worktree",
            "add",
            "--detach",
            tree.to_str().unwrap(),
            "main",
        ]);
        let stopped = command(&tree, operation).output()?;
        assert!(!stopped.status.success(), "{operation:?} must conflict");

        let Graph::Ready(repo) = read(client, id, 100 + limit)? else {
            panic!("expected a repository")
        };
        let key = Selection::Tree(tree.clone());
        let files = details(client, id, key.clone())?.files;
        assert_eq!(
            files
                .iter()
                .map(|f| (f.group.as_str(), f.status, f.path.as_str(), f.lines))
                .collect::<Vec<_>>(),
            [
                ("Conflicts", 'U', "added", Some((4, 0))),
                ("Conflicts", 'U', "binary", None),
                ("Conflicts", 'U', "both", Some((4, 0))),
                ("Conflicts", 'U', "by-them", Some((1, 1))),
                ("Conflicts", 'U', "by-us", Some((1, 1))),
                ("Conflicts", 'U', "moved-here", Some((13, 0))),
                ("Conflicts", 'U', "old", Some((0, 13))),
                ("Conflicts", 'U', "ours", Some((13, 0))),
                ("Conflicts", 'U', "theirs", Some((13, 0))),
                ("Staged", 'A', "clean", Some((13, 0))),
            ],
            "{operation:?}"
        );
        let changed = repo.trees.iter().find(|t| t.path == tree).unwrap();
        assert_eq!(changed.changes.as_ref().unwrap().files, files.len());

        for file in &files {
            let patch = diff(client, id, key.clone(), &file.group, &file.path)?;
            assert_eq!(patch.binary, file.path == "binary", "{}", file.path);
            let count = |sign| patch.lines.iter().filter(|l| l.starts_with(sign)).count();
            assert_eq!(
                (count('+'), count('-')),
                file.lines.unwrap_or_default(),
                "{operation:?} {}",
                file.path
            );
        }
        let both = diff(client, id, key.clone(), "Conflicts", "both")?.lines;
        assert_eq!(both[0], "@@ -10,4 +10,8 @@ both 9");
        assert!(both.iter().any(|l| l == " main") && both.iter().any(|l| l == "+other"));
    }
    Ok(())
}

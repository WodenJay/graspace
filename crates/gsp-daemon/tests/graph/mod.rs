mod conflicts;

use super::*;
use gsp_core::{Details, Graph, Selection};

fn wait<T>(mut request: impl FnMut() -> io::Result<Option<T>>) -> io::Result<T> {
    for _ in 0..300 {
        if let Some(data) = request()? {
            return Ok(data);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err(io::ErrorKind::TimedOut.into())
}

fn details(client: &Client, id: u64, key: Selection) -> io::Result<Details> {
    wait(|| client.details(id, key.clone()))
}

fn diff(
    client: &Client,
    id: u64,
    key: Selection,
    group: &str,
    path: &str,
) -> io::Result<gsp_core::Diff> {
    wait(|| client.diff(id, key.clone(), group.into(), path.into()))
}

fn read(client: &Client, id: u64, limit: usize) -> io::Result<Graph> {
    wait(|| client.graph(id, limit))
}

fn command(path: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    command
        .current_dir(path)
        .args([
            "-c",
            "user.name=Graph",
            "-c",
            "user.email=test@example.org",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args);
    command
}

pub(super) fn git(path: &Path, args: &[&str]) -> String {
    let output = command(path, args).output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

pub fn check() -> io::Result<()> {
    let home = Home::new()?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    let id = client.add_workspace(home.path())?.id;
    assert_eq!(read(&client, id, 100)?, Graph::Outside);
    // Git reports resolved paths even when /tmp is a symlink.
    let root = dunce::canonicalize(home.path())?;
    let dir = root.join("repo");
    std::fs::create_dir(&dir)?;
    let run = |args: &[&str]| git(&dir, args);
    run(&["init", "-b", "main"]);
    // A real repository must still look like an ordinary folder without git.
    let isolated = Home::new()?;
    let mut command = daemon_command(isolated.path(), &env::current_exe()?)?;
    command.env("PATH", isolated.path());
    let _without_git = Daemon(command.spawn()?);
    let other = connect(isolated.path())?;
    let workspace = other.add_workspace(&dir)?;
    assert_eq!(read(&other, workspace.id, 100)?, Graph::Outside);
    other.quit_all()?;

    let unborn = client.add_workspace(&dir)?.id;
    let Graph::Ready(empty) = read(&client, unborn, 1)? else {
        panic!("expected an empty repository")
    };
    assert_eq!(empty.trees[0].name, "main");
    assert_eq!(
        details(&client, unborn, Selection::Tree(dir.clone()))?.standing,
        "No commits"
    );
    std::fs::write(dir.join("first"), "first\n")?;
    // A Workspace in a subdirectory must still see the whole merge and file overlaps.
    run(&["config", "diff.relative", "true"]);
    let subdir = dir.join("src");
    std::fs::create_dir(&subdir)?;
    let id = client.add_workspace(&subdir)?.id;
    let Graph::Ready(initial) = read(&client, id, 1)? else {
        panic!("expected a repository before the first commit")
    };
    assert_eq!(initial.base.unwrap().name, "main");
    assert!(initial.commits.is_empty());
    assert_eq!(initial.trees[0].changes.as_ref().unwrap().added, 1);
    let first = details(&client, id, Selection::Tree(dir.clone()))?;
    assert_eq!(first.standing, "No commits");
    assert_eq!(first.files[0].lines, Some((1, 0)));
    std::fs::remove_file(dir.join("first"))?;

    run(&["commit", "--allow-empty", "-m", "Start"]);
    run(&["tag", "v1"]);
    run(&["worktree", "add", "../merged", "-b", "merged"]);
    let merged = root.join("merged");
    std::fs::write(merged.join("merged.txt"), "merged")?;
    git(&merged, &["add", "."]);
    git(&merged, &["commit", "--allow-empty", "-m", "Feature"]);
    std::fs::write(merged.join("new"), "other")?;
    run(&["merge", "--no-ff", "merged", "-m", "Merge"]);
    run(&["worktree", "add", "../ahead", "-b", "ahead", "v1"]);
    let ahead = root.join("ahead");
    std::fs::write(ahead.join("new"), "committed")?;
    git(&ahead, &["add", "."]);
    git(&ahead, &["commit", "-m", "Ahead"]);
    std::fs::write(ahead.join("work"), "work")?;
    run(&["worktree", "add", "--detach", "../detached", "v1"]);
    run(&["worktree", "add", "../missing", "-b", "missing"]);
    std::fs::remove_dir_all(root.join("missing"))?;
    let graph = read(&client, id, 2)?;
    let Graph::Ready(short) = graph else {
        panic!("{graph:?}")
    };
    assert_eq!(short.trees.len(), 4);
    // A partially deleted worktree can leave a directory but no Git link.
    std::fs::create_dir(root.join("missing"))?;
    assert!(short.more);
    assert_eq!(short.commits.len(), 2);
    let Graph::Ready(full) = read(&client, id, 100)? else {
        panic!()
    };
    assert_eq!(full.base.as_ref().unwrap().name, "main");
    assert_eq!(full.trees.len(), 4);
    assert!(full.trees.iter().any(|tree| tree.name == "ahead"));
    let start = full.commits.last().unwrap();
    assert_eq!(start.tags, ["v1"]);
    assert!(full.trees.iter().any(|tree| tree.name == start.id[..7]));
    assert_eq!(full.commits.len(), 4);
    let merge = full.commits.iter().find(|c| c.subject == "Merge").unwrap();
    assert_eq!(merge.parents.len(), 2);
    assert_eq!(merge.parents[0], start.id);
    // A broken linked checkout isn't evidence that the Workspace is outside git.
    let link = root.join("detached/.git");
    let original = std::fs::read(&link)?;
    std::fs::write(&link, "gitdir: ../notfound\n")?;
    assert!(matches!(read(&client, id, 99)?, Graph::Failed(_)));
    std::fs::write(link, original)?;
    // The previous rows must still be selectable after a failed refresh.
    assert_eq!(
        details(&client, id, Selection::Commit(merge.id.clone()))?.files[0].path,
        "merged.txt"
    );

    run(&["worktree", "add", "../dirty", "-b", "dirty"]);
    let dirty = root.join("dirty");
    run(&["branch", "release"]);
    run(&["update-ref", "refs/remotes/origin/release", "HEAD"]);
    run(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/release",
    ]);
    std::fs::write(dirty.join("文件 name"), "one\n")?;
    git(&dirty, &["add", "."]);
    std::fs::write(dirty.join("文件 name"), "one\ntwo\n")?;
    std::fs::write(dirty.join("new"), "three")?;
    std::fs::write(dirty.join("binary"), b"a\0b\n")?;
    std::fs::write(dir.join("old"), "old\n")?;
    std::fs::write(dir.join("deleted"), "deleted\n")?;
    run(&["add", "."]);
    run(&["commit", "-m", "Files"]);
    run(&["mv", "old", "renamed"]);
    std::fs::remove_file(dir.join("deleted"))?;
    let index = dir.join(".git/index");
    let before = std::fs::read(&index)?;
    let Graph::Ready(changed) = read(&client, id, 101)? else {
        panic!()
    };
    assert_eq!(changed.base.unwrap().name, "release");
    let stats = |name: &str| {
        let counts = changed
            .trees
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .changes
            .as_ref()
            .unwrap();
        (counts.files, counts.added, counts.removed)
    };
    assert_eq!(stats("main"), (2, 0, 1));
    assert_eq!(stats("dirty"), (3, 3, 0));
    assert_eq!(before, std::fs::read(index)?);
    assert_eq!(std::fs::read(dirty.join("文件 name"))?, b"one\ntwo\n");
    let files = details(&client, id, Selection::Tree(dirty.clone()))?.files;
    assert_eq!(
        files
            .iter()
            .map(|f| (f.group.as_str(), f.status, f.path.as_str(), f.lines))
            .collect::<Vec<_>>(),
        [
            ("Staged", 'A', "文件 name", Some((1, 0))),
            ("Unstaged", 'M', "文件 name", Some((1, 0))),
            ("Untracked", 'A', "binary", None),
            ("Untracked", 'A', "new", Some((1, 0))),
        ]
    );
    assert_eq!(files[3].also.len(), 2);
    let change = |group, path| diff(&client, id, Selection::Tree(dirty.clone()), group, path);
    assert_eq!(
        change("Staged", "文件 name")?.lines,
        ["@@ -0,0 +1 @@", "+one"]
    );
    assert_eq!(
        change("Unstaged", "文件 name")?.lines,
        ["@@ -1 +1,2 @@", " one", "+two"]
    );
    assert!(change("Untracked", "../private").is_err());
    assert!(change("Staged", "new").is_err());
    let tree = |name: &str| details(&client, id, Selection::Tree(root.join(name)));
    assert_eq!(tree("merged")?.standing, "Merged");
    assert_eq!(tree("dirty")?.standing, "No commits");
    assert_eq!(tree("ahead")?.standing, "1 commit ahead    2 behind");
    let main = details(&client, id, Selection::Tree(dir.clone()))?;
    assert_eq!(main.files[0].status, 'R');
    assert_eq!(main.files[0].path, "renamed");
    assert_eq!(main.files[1].status, 'D');
    let renamed = diff(
        &client,
        id,
        Selection::Tree(dir.clone()),
        "Staged",
        "renamed",
    )?;
    assert!(
        diff(
            &client,
            id,
            Selection::Tree(dir.clone()),
            "Unstaged",
            "deleted"
        )?
        .current
        .is_none()
    );
    assert_eq!(renamed.lines, ["rename from old", "rename to renamed"]);
    let files = details(&client, id, Selection::Commit(merge.id.clone()))?.files;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "merged.txt");
    assert!(files[0].also.is_empty());
    let merged_patch = diff(
        &client,
        id,
        Selection::Commit(merge.id.clone()),
        "",
        "merged.txt",
    )?;
    assert_eq!(merged_patch.lines[1], "+merged");
    assert_eq!(merged_patch.current.unwrap().path, dir);
    let ahead_commit = full.commits.iter().find(|c| c.subject == "Ahead").unwrap();
    let key = Selection::Commit(ahead_commit.id.clone());
    details(&client, id, key.clone())?;
    let patch = diff(&client, id, key, "", "new")?;
    assert_eq!(patch.current.unwrap().path, ahead);
    std::fs::remove_file(ahead.join("new"))?;
    let _ = read(&client, id, 102)?;
    let key = Selection::Commit(ahead_commit.id.clone());
    details(&client, id, key.clone())?;
    assert!(diff(&client, id, key, "", "new")?.current.is_none());
    assert!(
        client
            .details(id, Selection::Tree(home.path().into()))
            .is_err()
    );
    assert!(
        client
            .details(id, Selection::Commit("--all".into()))
            .is_err()
    );
    // A new snapshot must not serve the previous file list for the same row.
    std::fs::write(dirty.join("extra"), "more\nlines")?;
    let _ = read(&client, id, 102)?;
    assert!(
        tree("dirty")?
            .files
            .iter()
            .any(|f| f.path == "extra" && f.lines == Some((2, 0)))
    );
    let outside = root.join("private");
    std::fs::write(&outside, "secret\nsecret\nsecret")?;
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&outside, dirty.join("link"));
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&outside, dirty.join("link"));
    if linked.is_ok() {
        let Graph::Ready(updated) = read(&client, id, 103)? else {
            panic!()
        };
        let counts = updated
            .trees
            .iter()
            .find(|t| t.name == "dirty")
            .unwrap()
            .changes
            .as_ref()
            .unwrap();
        assert_eq!((counts.files, counts.added), (5, 5));
        assert!(
            tree("dirty")?
                .files
                .iter()
                .any(|f| f.path == "link" && f.lines.is_none())
        );
    }
    std::fs::write(dirty.join("long"), "abc\n".repeat(100_000))?;
    std::fs::write(dirty.join("wide"), "z".repeat(4_000_000))?;
    let _ = read(&client, id, 104)?;
    let _ = tree("dirty")?;
    assert!(change("Untracked", "binary")?.binary);
    assert_eq!(change("Untracked", "new")?.lines, ["+three"]);
    let long = change("Untracked", "long")?;
    assert!(long.more > 0);
    assert_eq!(long.lines.len() + long.more, 100_000);
    assert!(change("Untracked", "wide")?.lines[0].ends_with('…'));

    let root = root.join("root");
    std::fs::create_dir(&root)?;
    git(&root, &["init", "-b", "main"]);
    for name in ["[a]", "a"] {
        std::fs::write(root.join(name), format!("{name}\n"))?;
    }
    std::fs::write(root.join("binary"), [0, 1])?;
    std::fs::write(root.join(".gitattributes"), "* diff=custom\nbinary -diff\n")?;
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "Root"]);
    git(&root, &["config", "diff.external", "touch external"]);
    git(&root, &["config", "diff.custom.textconv", "touch textconv"]);
    let id = client.add_workspace(&root)?.id;
    let _ = read(&client, id, 100)?;
    let key = Selection::Commit(git(&root, &["rev-parse", "HEAD"]));
    let _ = details(&client, id, key.clone())?;
    assert!(diff(&client, id, key.clone(), "", "binary")?.binary);
    assert_eq!(
        diff(&client, id, key, "", "[a]")?.lines,
        ["@@ -0,0 +1 @@", "+[a]"]
    );
    assert!(!root.join("external").exists() && !root.join("textconv").exists());
    // Fast-forwarding to the base creates a reflog entry but no work of our own.
    let fresh = root.with_file_name("fresh");
    git(&root, &["worktree", "add", "-b", "fresh", "../fresh"]);
    git(&root, &["commit", "--allow-empty", "-m", "Advance"]);
    git(&fresh, &["merge", "--ff-only", "main"]);
    std::fs::write(fresh.join("pending"), "pending")?;
    let _ = read(&client, id, 101)?;
    assert_eq!(
        details(&client, id, Selection::Tree(fresh))?.standing,
        "No commits"
    );
    check_unreadable(&client, &root.with_file_name("unreadable"))?;
    conflicts::check(&client, root.parent().unwrap())?;
    client.quit_all()
}

fn check_unreadable(client: &Client, dir: &Path) -> io::Result<()> {
    std::fs::create_dir(dir)?;
    git(dir, &["init", "-b", "main"]);
    git(dir, &["commit", "--allow-empty", "-m", "Start"]);
    std::fs::write(dir.join("readable"), "one\ntwo\n")?;
    std::fs::write(dir.join("secret"), "secret\n")?;
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    let _locked = options.open(dir.join("secret"))?;
    #[cfg(unix)]
    std::fs::set_permissions(
        dir.join("secret"),
        std::os::unix::fs::PermissionsExt::from_mode(0o000),
    )?;
    assert!(std::fs::File::open(dir.join("secret")).is_err());

    let id = client.add_workspace(dir)?.id;
    let graph = read(client, id, 100)?;
    let Graph::Ready(repo) = graph else {
        panic!("{graph:?}")
    };
    let changes = repo.trees[0].changes.as_ref().unwrap();
    assert_eq!((changes.files, changes.added), (2, 2));
    let key = Selection::Tree(dir.into());
    let files = details(client, id, key.clone())?.files;
    assert_eq!(
        files
            .iter()
            .map(|f| (f.path.as_str(), f.lines))
            .collect::<Vec<_>>(),
        [("readable", Some((2, 0))), ("secret", None)]
    );
    // An unknown line count must not present the file as binary.
    assert!(diff(client, id, key, "Untracked", "secret").is_err());
    Ok(())
}

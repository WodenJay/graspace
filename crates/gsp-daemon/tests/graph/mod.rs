use super::*;
use gsp_core::Graph;

fn read(client: &Client, id: u64, limit: usize) -> io::Result<Graph> {
    for _ in 0..300 {
        if let Some(graph) = client.graph(id, limit)? {
            return Ok(graph);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err(io::Error::other("graph not ready"))
}

fn git(path: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
    let output = command
        .current_dir(path)
        .args([
            "-c",
            "user.name=Graph",
            "-c",
            "user.email=test@example.org",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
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
    let dir = home.path().join("repo");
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

    std::fs::write(dir.join("first"), "first\n")?;
    let id = client.add_workspace(&dir)?.id;
    let Graph::Ready(initial) = read(&client, id, 1)? else {
        panic!("expected a repository before the first commit")
    };
    assert_eq!(initial.base.unwrap().name, "main");
    assert!(initial.commits.is_empty());
    assert_eq!(initial.trees[0].changes.as_ref().unwrap().added, 1);
    std::fs::remove_file(dir.join("first"))?;

    run(&["commit", "--allow-empty", "-m", "Start"]);
    run(&["tag", "v1"]);
    run(&["worktree", "add", "../merged", "-b", "merged"]);
    git(
        &home.path().join("merged"),
        &["commit", "--allow-empty", "-m", "Feature"],
    );
    run(&["merge", "--no-ff", "merged", "-m", "Merge"]);
    run(&["worktree", "add", "../ahead", "-b", "ahead", "v1"]);
    git(
        &home.path().join("ahead"),
        &["commit", "--allow-empty", "-m", "Ahead"],
    );
    run(&["worktree", "add", "--detach", "../detached", "v1"]);
    run(&["worktree", "add", "../missing", "-b", "missing"]);
    std::fs::remove_dir_all(home.path().join("missing"))?;
    let graph = read(&client, id, 2)?;
    let Graph::Ready(short) = graph else {
        panic!("{graph:?}")
    };
    assert_eq!(short.trees.len(), 4);
    // A partially deleted worktree can leave a directory but no Git link.
    std::fs::create_dir(home.path().join("missing"))?;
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
    run(&["worktree", "add", "../dirty", "-b", "dirty"]);
    let dirty = home.path().join("dirty");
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
    client.quit_all()
}

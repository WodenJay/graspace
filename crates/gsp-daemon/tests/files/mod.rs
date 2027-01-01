use super::*;
use gsp_core::FileContent;
use std::fs;

fn wait(files: &mut gsp_daemon::Files) -> io::Result<()> {
    for _ in 0..100 {
        if files.changed()? {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err(io::ErrorKind::TimedOut.into())
}

pub fn check() -> io::Result<()> {
    let home = Home::new()?;
    let _daemon = start(home.path(), &env::current_exe()?)?;
    let client = connect(home.path())?;
    let root = home.path().join("repo");
    fs::create_dir(&root)?;
    graph::git(&root, &["init"]);
    fs::create_dir(root.join("Z"))?;
    fs::write(root.join(".gitignore"), "cache\n")?;
    fs::write(root.join("cache"), [0, 1])?;
    fs::write(root.join("文"), "你好")?;
    fs::hard_link(root.join("文"), root.join("Alias"))?;
    let id = client.add_workspace(&root)?.id;
    let mut files = client.files()?;
    files.watch(vec![(id, "".into())])?;
    let own = files.trees(id)?;
    assert_eq!(own.len(), 1);
    assert!(own[0].own);
    let rows = files.list(id, Path::new(""))?;
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["Z", ".gitignore", "Alias", "cache", "文"]
    );
    assert!(rows[0].folder && rows[3].ignored && !rows[4].ignored);
    assert_eq!(
        files.open(id, Path::new("Alias"))?,
        FileContent::Text("你好".into())
    );
    assert_eq!(files.open(id, Path::new("cache"))?, FileContent::Binary);
    assert!(files.list(id, Path::new("..")).is_err());
    fs::File::create(root.join("large"))?.set_len(10 * 1024 * 1024 + 1)?;
    assert_eq!(files.open(id, Path::new("large"))?, FileContent::TooLarge);
    wait(&mut files)?;
    let contains = |files: &mut gsp_daemon::Files, name: &str| -> io::Result<bool> {
        Ok(files
            .list(id, Path::new(""))?
            .iter()
            .any(|r| r.name == name))
    };
    assert!(contains(&mut files, "large")?);
    fs::rename(root.join("large"), root.join("moved"))?;
    wait(&mut files)?;
    assert!(!contains(&mut files, "large")? && contains(&mut files, "moved")?);
    fs::remove_file(root.join("moved"))?;
    wait(&mut files)?;
    assert!(!contains(&mut files, "moved")?);
    files.watch(vec![(id, "Z".into())])?;
    let image = include_bytes!("../../../../icons/graspace.png");
    fs::write(root.join("Z/icon"), image)?;
    wait(&mut files)?;
    assert_eq!(
        files.open(id, Path::new("Z/icon"))?,
        FileContent::Image(image.to_vec())
    );
    fs::write(root.join("Z/icon"), "revised")?;
    wait(&mut files)?;
    assert_eq!(
        files.open(id, Path::new("Z/icon"))?,
        FileContent::Text("revised".into())
    );
    assert_eq!(rows[4].status, Some(gsp_core::FileStatus::New));
    assert_eq!(rows[3].status, None);
    graph::git(&root, &["add", "Z"]);
    graph::git(&root, &["commit", "-m", "tracked"]);
    fs::write(root.join("Z/icon"), "changed")?;
    wait(&mut files)?;
    let rows = files.list(id, Path::new(""))?;
    assert_eq!(rows[0].status, Some(gsp_core::FileStatus::Changed));
    assert_eq!(
        files.list(id, Path::new("Z"))?[0].status,
        Some(gsp_core::FileStatus::Changed)
    );
    fs::create_dir(root.join("icon"))?;
    fs::write(root.join("icon/a"), "")?;
    fs::write(root.join("Z/iconic.txt"), "")?;
    let scope = [(id, None)];
    let found = files.find(&scope, "IC")?;
    assert_eq!(
        found.iter().map(|hit| hit.2.as_path()).collect::<Vec<_>>(),
        [
            Path::new("Z/icon"),
            Path::new("Z/iconic.txt"),
            Path::new("icon/a")
        ]
    );
    assert!(files.find(&scope, "cache")?.is_empty());
    assert_eq!(
        files.find(&scope, "Z/iconic")?[0].2,
        Path::new("Z/iconic.txt")
    );
    drop(files);
    let run = |args: &[&str]| graph::git(&root, args);
    run(&["branch", "unused"]);
    run(&["worktree", "add", "-b", "feature/test", "../other"]);
    run(&["worktree", "add", "--detach", "../detached"]);
    let other = dunce::canonicalize(home.path().join("other"))?;
    let detached = dunce::canonicalize(home.path().join("detached"))?;
    fs::remove_dir_all(detached.join("Z"))?;
    fs::write(other.join("Z/only"), "other tree")?;
    let nested = client.add_workspace(&root.join("Z"))?.id;
    let mut files = client.files()?;
    assert!(files.open(nested, &other.join("Z/only")).is_err());
    let trees = files.trees(nested)?;
    assert_eq!(trees.len(), 3);
    assert_eq!(
        trees.iter().find(|t| t.own).unwrap().directory,
        dunce::canonicalize(root.join("Z"))?
    );
    let selected = trees.iter().find(|t| t.name == "feature/test").unwrap();
    assert_eq!(selected.directory, other.join("Z"));
    let plain = home.path().join("plain");
    fs::create_dir(&plain)?;
    fs::write(plain.join("only.txt"), "")?;
    let plain_id = client.add_workspace(&plain)?.id;
    let results = client.files()?.find(
        &[(nested, Some(selected.path.clone())), (plain_id, None)],
        "only",
    )?;
    assert_eq!(
        results,
        [
            (nested, Some(selected.clone()), "only".into()),
            (plain_id, None, "only.txt".into())
        ]
    );
    let detached_tree = trees.iter().find(|t| t.path == detached).unwrap();
    assert_eq!(detached_tree.directory, detached);
    assert_eq!(detached_tree.name, run(&["rev-parse", "HEAD"])[..7]);
    assert_eq!(
        files.open(nested, &other.join("Z/only"))?,
        FileContent::Text("other tree".into())
    );
    assert!(files.list(nested, &other.join("Z/..")).is_err());
    assert!(files.list(nested, &other).is_err());
    assert_eq!(
        files.list(nested, &selected.directory)?[1].status,
        Some(gsp_core::FileStatus::New)
    );
    files.watch(vec![(nested, selected.directory.clone())])?;
    fs::write(other.join("Z/icon"), "agent")?;
    wait(&mut files)?;
    assert_eq!(
        files.list(nested, &selected.directory)?[0].status,
        Some(gsp_core::FileStatus::Changed)
    );
    run(&["worktree", "remove", "--force", "../other"]);
    assert_eq!(files.trees(nested)?.len(), 2);
    assert!(files.open(nested, &other.join("Z/only")).is_err());
    drop(files);
    let outside = home.path().join("outside");
    fs::create_dir(&outside)?;
    fs::write(outside.join("plain"), "plain")?;
    let plain = client.add_workspace(&outside)?.id;
    let mut files = client.files()?;
    assert!(files.trees(plain)?.is_empty());
    assert_eq!(files.list(plain, Path::new(""))?[0].status, None);
    drop(files);
    client.quit_all()
}

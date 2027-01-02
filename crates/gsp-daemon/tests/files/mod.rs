use super::*;
use gsp_core::{FileContent, Save};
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

fn terminal_paths() -> io::Result<()> {
    let home = Home::new()?;
    // Git resolves directory links, but the session keeps the user's path.
    let alias = Home::new()?;
    let root = &alias.path().join("checkout");
    link_directory(home.path(), root)?;
    let _daemon = start(root, &env::current_exe()?)?;
    let client = connect(root)?;
    let sub = root.join("Experiments");
    fs::create_dir(&sub)?;
    fs::write(sub.join("icon"), "nested")?;
    let id = client.add_workspace(root)?.id;
    let nested = client.add_workspace(&sub)?.id;
    let mut files = client.files()?;
    let session = client.create(nested)?;
    let link = client
        .terminal_path(session.id, vec!["icon".into()])?
        .unwrap();
    assert_eq!(link.place.workspace, nested);
    assert_eq!(link.place.path, Path::new("icon"));

    graph::git(root, &["init"]);
    graph::git(root, &["add", "Experiments"]);
    graph::git(root, &["commit", "-m", "nested"]);
    fs::write(root.join("icon"), "from tree")?;
    fs::write(root.join(".gitignore"), "cache\n")?;
    fs::write(root.join("cache"), "")?;
    files.trees(id)?;
    let rows = files.list(id, Path::new(""))?;
    assert!(rows.iter().any(|r| r.name == "cache" && r.ignored));
    assert!(
        rows.iter()
            .any(|r| r.name == "icon" && r.status == Some(gsp_core::FileStatus::New))
    );
    let link = client
        .terminal_path(session.id, vec!["icon:2:3".into()])?
        .unwrap();
    assert_eq!(link.place.workspace, id);
    assert_eq!(link.place.path, Path::new("icon"));
    assert_eq!(link.position, Some((2, 3)));
    fs::remove_file(root.join("icon"))?;
    let link = client
        .terminal_path(session.id, vec!["icon:8".into()])?
        .unwrap();
    assert_eq!(link.place.workspace, nested);
    assert_eq!(link.position, Some((8, 1)));
    // On Windows the first path names a network share, which must not stop the lookup.
    let paths = ["//server/share", "see icon for", "icon:10-20", "icon:8"];
    let link = client
        .terminal_path(session.id, paths.map(Into::into).into())?
        .unwrap();
    assert_eq!(link.position, Some((10, 1)));
    assert!(
        client
            .terminal_path(session.id, vec!["Experiments".into()])?
            .is_none()
    );
    assert!(
        client
            .terminal_path(session.id, vec!["missing".into()])?
            .is_none()
    );
    let outside = Home::new()?;
    let other = dunce::canonicalize(outside.path())?.join("peer");
    graph::git(
        root,
        &["worktree", "add", "--detach", other.to_str().unwrap()],
    );
    let link = client
        .terminal_path(
            session.id,
            vec![other.join("Experiments/icon").to_str().unwrap().into()],
        )?
        .unwrap();
    assert_eq!(link.place.tree.unwrap().path, other);
    let external = dunce::canonicalize(outside.path())?.join("文.txt");
    fs::write(&external, "external")?;
    let link = client
        .terminal_path(session.id, vec![external.to_str().unwrap().into()])?
        .unwrap();
    assert!(
        matches!(files.open(link.place.workspace, &link.place.path)?, FileContent::Text(doc) if doc.normalized() == "external")
    );

    client.quit_all()
}

// Antivirus and indexers briefly open files without allowing their removal.
#[cfg(windows)]
fn busy_file(files: &mut gsp_daemon::Files, id: u64, root: &Path) -> io::Result<()> {
    use std::{io::Write, os::windows::fs::OpenOptionsExt};
    let path = Path::new("busy.txt");
    for external in [None, Some("agent")] {
        fs::write(root.join(path), "original")?;
        let FileContent::Text(doc) = files.open(id, path)? else {
            panic!("expected text")
        };
        let mut reader = fs::OpenOptions::new()
            .write(true)
            .share_mode(3) // FILE_SHARE_READ | FILE_SHARE_WRITE
            .open(root.join(path))?;
        let saved = std::thread::scope(|scope| {
            let holder = scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(150));
                external.map_or(Ok(()), |text| reader.write_all(text.as_bytes()))
            });
            let saved = files.save(id, path, &doc, "mine", doc.revision);
            holder.join().unwrap().and(saved)
        })?;
        // A retry must not overwrite what the other program wrote meanwhile.
        assert_eq!(matches!(saved, Save::Changed(_)), external.is_some());
        let expected = external.map_or("mine", |_| "agentnal");
        assert_eq!(fs::read_to_string(root.join(path))?, expected);
    }
    fs::remove_file(root.join(path))
}

pub fn check() -> io::Result<()> {
    terminal_paths()?;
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
    assert!(
        matches!(files.open(id, Path::new("Alias"))?, FileContent::Text(d) if d.text == "你好")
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
    assert!(
        matches!(files.open(id, Path::new("Z/icon"))?, FileContent::Text(d) if d.text == "revised")
    );
    let sample = Path::new("sample");
    for text in [
        "P1: fix login",
        "P1 2 3 tasks",
        "P2,open,high",
        "P7",
        "BM25 notes",
        "BMW",
        "GIF89a is a format",
    ] {
        fs::write(root.join(sample), text)?;
        let content = files.open(id, sample)?;
        assert!(
            matches!(&content, FileContent::Text(d) if d.text == text),
            "{text}: {content:?}"
        );
    }
    let gbk = b"BM \xc4\xe3\xba\xc3";
    fs::write(root.join(sample), gbk)?;
    assert!(
        matches!(files.open(id, sample)?, FileContent::ReadOnly(text, ..) if text == "BM 你好")
    );
    let bmp = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18\0\
        \0\0\0\0\x04\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xff\xff\xff\0";
    for image in [
        &b"P1\n# made by hand\n2 2\n1 0\n0 1\n"[..],
        b"P1 2 2 1001",
        b"P2 2 1 255 0 255\n",
        b"P3\n1 1\n255\n255 0 0\n",
        b"P4 8 1\n\xaa",
        b"P5 2 1 255\nAB",
        b"P6 1 1 255\nABC",
        b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 3\nMAXVAL 255\nTUPLTYPE RGB\nENDHDR\nABC",
        bmp,
    ] {
        fs::write(root.join(sample), image)?;
        assert_eq!(files.open(id, sample)?, FileContent::Image(image.to_vec()));
    }
    fs::remove_file(root.join(sample))?;
    let path = Path::new("Z/icon");
    let FileContent::Text(original) = files.open(id, path)? else {
        panic!("expected text")
    };
    let permissions = fs::metadata(root.join(path))?.permissions();
    let mut locked = permissions.clone();
    locked.set_readonly(true);
    fs::set_permissions(root.join(path), locked)?;
    let refused = files.save(id, path, &original, "refused", original.revision);
    fs::set_permissions(root.join(path), permissions)?;
    assert!(refused.is_err());
    assert_eq!(fs::read(root.join(path))?, b"revised");
    let saved = files.save(id, path, &original, "mine", original.revision)?;
    assert!(matches!(saved, Save::Saved(_)));
    assert_eq!(fs::read(root.join(path))?, b"mine");
    fs::write(root.join(path), "revised")?;
    // Two windows race from one revision. Exactly one may commit.
    let mut other = client.files()?;
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| other.auto_save(id, path, &original, "first"));
        let second = files.auto_save(id, path, &original, "second");
        (first.join().unwrap(), second)
    });
    let winner = match (first?, second?) {
        (Save::Saved(_), Save::Changed(_)) => "first",
        (Save::Changed(_), Save::Saved(_)) => "second",
        _ => panic!("expected one successful auto save and one conflict"),
    };
    assert_eq!(fs::read_to_string(root.join(path))?, winner);
    fs::write(root.join(path), "agent")?;
    assert!(matches!(
        files.save(id, path, &original, "stale", original.revision)?,
        Save::Changed(_)
    ));
    assert!(matches!(
        files.auto_save(id, path, &original, "stale")?,
        Save::Changed(_)
    ));
    assert_eq!(fs::read(root.join(path))?, b"agent");
    let Save::Changed(actual) = files.save(id, path, &original, "mine", original.revision)? else {
        panic!("expected conflict")
    };
    assert!(matches!(
        files.save(id, path, &original, "mine", actual)?,
        Save::Saved(_)
    ));
    fs::remove_file(root.join(path))?;
    assert_eq!(files.open(id, path)?, FileContent::Missing);
    assert!(files.auto_save(id, path, &original, "deleted").is_err());
    assert!(
        files
            .save(id, path, &original, "stale confirmation", actual)
            .is_err()
    );
    assert!(!root.join(path).exists());
    files.save(id, path, &original, "restored", original.revision)?;
    assert_eq!(fs::read(root.join(path))?, b"restored");
    #[cfg(windows)]
    busy_file(&mut files, id, &root)?;

    let nested = Path::new("feature/src/a.ts");
    fs::create_dir_all(root.join("feature/src"))?;
    fs::write(root.join(nested), "original")?;
    let FileContent::Text(doc) = files.open(id, nested)? else {
        panic!("expected text")
    };
    fs::remove_dir_all(root.join("feature"))?;
    assert!(files.auto_save(id, nested, &doc, "automatic").is_err());
    assert!(files.save(id, nested, &doc, "stale", actual).is_err());
    // Detached tabs have no root under which it is safe to recreate folders.
    let error = files
        .save(
            gsp_core::EXTERNAL_FILE,
            &root.join(nested),
            &doc,
            "outside",
            doc.revision,
        )
        .err()
        .unwrap();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(!root.join("feature").exists());
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| other.save(id, nested, &doc, "first", doc.revision));
        let second = files.save(id, nested, &doc, "second", doc.revision);
        (first.join().unwrap(), second)
    });
    let winner = match (first?, second?) {
        (Save::Saved(_), Save::Changed(_)) => "first",
        (Save::Changed(_), Save::Saved(_)) => "second",
        _ => panic!("expected one successful restoration and one conflict"),
    };
    assert_eq!(fs::read_to_string(root.join(nested))?, winner);
    fs::remove_dir_all(root.join("feature"))?;

    let outside = Home::new()?;
    link_directory(outside.path(), &root.join("feature"))?;
    assert!(
        files
            .save(id, nested, &doc, "outside", doc.revision)
            .is_err()
    );
    assert!(!outside.path().join("src").exists());
    #[cfg(windows)]
    fs::remove_dir(root.join("feature"))?;
    #[cfg(unix)]
    fs::remove_file(root.join("feature"))?;

    assert!(
        files
            .save(id, Path::new("Alias"), &original, "bad", actual)
            .is_err()
    );
    assert_eq!(fs::read(root.join("文"))?, fs::read(root.join("Alias"))?);
    for (before, after) in [
        (
            &b"\xef\xbb\xbfA\r\nB\nC\r\n"[..],
            &b"\xef\xbb\xbfA\r\nx\r\nB\nC\r\n"[..],
        ),
        (b"A\rB\rC\r", b"A\rx\rB\rC\r"),
        (
            b"\xff\xfeA\0\n\0B\0\n\0C\0\n\0",
            b"\xff\xfeA\0\n\0x\0\n\0B\0\n\0C\0\n\0",
        ),
        (
            b"\xfe\xff\0A\0\n\0B\0\n\0C\0\n",
            b"\xfe\xff\0A\0\n\0x\0\n\0B\0\n\0C\0\n",
        ),
    ] {
        fs::write(root.join(path), before)?;
        let FileContent::Text(doc) = files.open(id, path)? else {
            panic!("expected text")
        };
        assert_eq!(doc.normalized(), "A\nB\nC\n");
        files.save(id, path, &doc, "A\nx\nB\nC\n", doc.revision)?;
        assert_eq!(fs::read(root.join(path))?, after);
    }
    let gbk = b"\xc4\xe3\xba\xc3\xa3\xac\xd5\xe2\xca\xc7\xd2\xbb\xb8\xf6\xb2\xe2\xca\xd4\xce\xc4\xbc\xfe\r\n";
    fs::write(root.join(path), gbk)?;
    let FileContent::Text(doc) = files.open(id, path)? else {
        panic!("expected GBK")
    };
    assert_eq!(doc.normalized(), "你好，这是一个测试文件\n");
    assert!(
        files
            .save(id, path, &doc, "\u{1f331}", doc.revision)
            .is_err()
    );
    assert_eq!(fs::read(root.join(path))?, gbk);
    files.save(id, path, &doc, "你好，这是一个测试文件\nx\n", doc.revision)?;
    assert_eq!(
        fs::read(root.join(path))?,
        [gbk.as_slice(), b"x\r\n"].concat()
    );
    for (bytes, text) in [
        (&b"// f\xfcr die Gr\xf6\xdfe\n"[..], "// für die Größe\n"),
        (b"cr\xe9\xe9e", "créée"),
        (b"se\xf1or\xeda", "señoría"),
        (b"\x90\xdd\x92\xe8\x83t\x83@\x83C\x83\x8b", "設定ファイル"),
        // Short GBK fragments can also be plausible in another encoding.
        (b"\xc4\xe3\xba\xc3\r\n", "你好\r\n"),
        (b"// \xd6\xd0", "// 中"),
        (b"\xb5\xc7\xc2\xbc", "登录"),
    ] {
        fs::write(root.join(path), bytes)?;
        let content = files.open(id, path)?;
        assert!(
            matches!(&content, FileContent::ReadOnly(shown, ..) if shown == text),
            "{text}: {content:?}"
        );
    }
    // Half-width katakana can also look like common Chinese characters in GBK.
    for bytes in [
        &b"\xbf\xc9\xcb\xc4"[..],
        b"\xb6\xc0\xb6\xc5 \xca\xdd\xb6\xb8",
    ] {
        fs::write(root.join(path), bytes)?;
        assert!(matches!(files.open(id, path)?, FileContent::ReadOnly(..)));
    }
    // Replacement characters expand past the normal IPC frame limit.
    let broken = [b"\xef\xbb\xbf".to_vec(), vec![0xff; 6 * 1024 * 1024]].concat();
    fs::write(root.join(path), broken)?;
    assert!(
        matches!(files.open(id, path)?, FileContent::ReadOnly(text, ..) if text.len() > 16 * 1024 * 1024)
    );
    fs::write(root.join(path), b"abc\xff")?;
    assert!(matches!(files.open(id, path)?, FileContent::ReadOnly(..)));
    fs::write(root.join(path), "revised")?;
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
        found
            .iter()
            .map(|hit| hit.path.as_path())
            .collect::<Vec<_>>(),
        [
            Path::new("Z/icon"),
            Path::new("Z/iconic.txt"),
            Path::new("icon/a")
        ]
    );
    assert!(files.find(&scope, "cache")?.is_empty());
    assert_eq!(
        files.find(&scope, "Z/iconic")?[0].path,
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
            gsp_core::Place {
                workspace: nested,
                tree: Some(selected.clone()),
                path: "only".into(),
            },
            gsp_core::Place {
                workspace: plain_id,
                tree: None,
                path: "only.txt".into(),
            }
        ]
    );
    let detached_tree = trees.iter().find(|t| t.path == detached).unwrap();
    assert_eq!(detached_tree.directory, detached);
    assert_eq!(detached_tree.name, run(&["rev-parse", "HEAD"])[..7]);
    let alternate = other.join("Z/only");
    let FileContent::Text(doc) = files.open(nested, &alternate)? else {
        panic!("expected text")
    };
    assert_eq!(doc.text, "other tree");
    files.save(nested, &alternate, &doc, "alternate", doc.revision)?;
    assert_eq!(fs::read(&alternate)?, b"alternate");
    assert!(!root.join("Z/only").exists());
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
    // Even a connection with a cached tree must not recreate its root.
    assert!(
        files
            .save(nested, &alternate, &doc, "stale", doc.revision)
            .is_err()
    );
    assert!(!other.exists());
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
    let mut files = client.files()?;
    files.create(plain, Path::new(""), "folder", true)?;
    files.create(plain, Path::new("folder"), "new", false)?;
    assert_eq!(fs::read(outside.join("folder/new"))?, b"");
    for name in ["plain", "", "..", "../escape", "a/b", ".git"] {
        assert!(files.create(plain, Path::new(""), name, false).is_err());
    }
    assert_eq!(fs::read(outside.join("plain"))?, b"plain");
    let folder = Path::new("folder");
    assert!(files.rename(plain, folder, "plain").is_err());
    assert!(files.rename(plain, folder, "../escape").is_err());
    files.rename(plain, folder, "moved")?;
    files.rename(plain, Path::new("moved/new"), "note")?;
    assert!(outside.join("moved/note").exists());
    assert!(files.delete(plain, Path::new("")).is_err());
    assert!(files.delete(plain, Path::new("plain")).is_err());
    assert_eq!(fs::read(outside.join("plain"))?, b"plain");
    let bin = home.path().join("trash");
    fs::create_dir(&bin)?;
    assert!(files.delete(plain, Path::new("plain\0/name")).is_err());
    assert_eq!(fs::read(outside.join("plain"))?, b"plain");
    if cfg!(debug_assertions) {
        files.delete(plain, Path::new("moved"))?;
        assert!(!outside.join("moved").exists());
        assert!(bin.join("moved/note").exists());
    }
    client.quit_all()
}

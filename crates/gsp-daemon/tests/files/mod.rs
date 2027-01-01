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
    let path = Path::new("Z/icon");
    let FileContent::Text(original) = files.open(id, path)? else {
        panic!("expected text")
    };
    let saved = files.save(id, path, &original, "mine", original.revision)?;
    assert!(matches!(saved, Save::Saved(_)));
    assert_eq!(fs::read(root.join(path))?, b"mine");
    fs::write(root.join(path), "agent")?;
    assert!(matches!(
        files.save(id, path, &original, "stale", original.revision)?,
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
    files.save(id, path, &original, "restored", original.revision)?;
    assert_eq!(fs::read(root.join(path))?, b"restored");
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
    fs::write(root.join(path), b"\xc4\xe3\xba\xc3\r\n")?;
    let FileContent::Text(doc) = files.open(id, path)? else {
        panic!("expected GBK")
    };
    assert_eq!(doc.normalized(), "你好\n");
    assert!(
        files
            .save(id, path, &doc, "\u{1f331}", doc.revision)
            .is_err()
    );
    assert_eq!(fs::read(root.join(path))?, b"\xc4\xe3\xba\xc3\r\n");
    files.save(id, path, &doc, "你好\nx\n", doc.revision)?;
    assert_eq!(fs::read(root.join(path))?, b"\xc4\xe3\xba\xc3\r\nx\r\n");
    fs::write(root.join(path), b"abc\xff")?;
    assert!(matches!(files.open(id, path)?, FileContent::ReadOnly(_)));
    drop(files);
    client.quit_all()
}

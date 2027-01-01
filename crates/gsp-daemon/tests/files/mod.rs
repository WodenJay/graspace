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
    drop(files);
    client.quit_all()
}

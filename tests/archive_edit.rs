use anyhow::Result;
use std::{fs, path::Path, sync::atomic::AtomicBool};
use ziplit::archive::{
    self, BuildOptions, Index, Method,
    edit::{Edit, edit_zip, revision},
};

fn create(path: &Path, items: &[std::path::PathBuf], pass: Option<&str>) -> Result<()> {
    archive::create_with_options(
        path,
        items,
        Method::Fast,
        &false.into(),
        Default::default(),
        pass,
        |_, _, _| {},
    )?;
    Ok(())
}
fn change(path: &Path, action: Edit, pass: Option<&str>) -> Result<()> {
    edit_zip(
        path,
        &revision(path)?,
        &action,
        pass,
        &false.into(),
        |_, _, _| {},
    )?;
    Ok(())
}
#[test]
fn edits_roundtrip_preserve_content_and_reject_conflicts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let archive = dir.path().join("자료.zip");
    let first = dir.path().join("기존.txt");
    fs::write(&first, b"original")?;
    create(&archive, &[first.clone()], None)?;
    let rev = revision(&archive)?;
    change(
        &archive,
        Edit::Folder {
            folder: "".into(),
            name: "모음".into(),
        },
        None,
    )?;
    let add = || Edit::Add {
        folder: "모음".into(),
        sources: vec![first.clone()],
    };
    change(&archive, add(), None)?;
    let before = fs::read(&archive)?;
    assert!(change(&archive, add(), None).is_err());
    assert!(
        edit_zip(
            &archive,
            &rev,
            &Edit::Delete {
                members: vec!["기존.txt".into()]
            },
            None,
            &false.into(),
            |_, _, _| {}
        )
        .is_err()
    );
    assert!(
        edit_zip(
            &archive,
            &revision(&archive)?,
            &add(),
            None,
            &AtomicBool::new(true),
            |_, _, _| {}
        )
        .is_err()
    );
    assert_eq!(fs::read(&archive)?, before);
    change(
        &archive,
        Edit::Rename {
            member: "모음".into(),
            name: "새이름".into(),
        },
        None,
    )?;
    change(
        &archive,
        Edit::Delete {
            members: vec!["기존.txt".into()],
        },
        None,
    )?;
    change(
        &archive,
        Edit::Comment {
            text: "한글 코멘트".into(),
        },
        None,
    )?;
    let index = Index::read(&archive)?;
    assert_eq!(index.comment().as_deref(), Some("한글 코멘트"));
    assert_eq!(index.descendants("").count(), 2);
    assert_eq!(index.descendants("새이름").count(), 1);
    assert_eq!(index.counts(), (1, 1, Some(8), false));
    let extracted = archive::extract(
        &archive,
        &[],
        archive::Destination::Named(dir.path()),
        &false.into(),
        |_, _| {},
    )?;
    assert_eq!(
        fs::read(extracted.path.join("새이름/기존.txt"))?,
        b"original"
    );
    change(
        &archive,
        Edit::Delete {
            members: vec!["새이름".into()],
        },
        None,
    )?;
    let empty = Index::read(&archive)?;
    assert_eq!(empty.counts(), (0, 0, Some(0), false));
    assert_eq!(empty.comment().as_deref(), Some("한글 코멘트"));
    Ok(())
}
#[test]
fn protected_replacement_and_conversion() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("locked.zip");
    let f = dir.path().join("doc.txt");
    fs::write(&f, b"first")?;
    create(&p, &[f.clone()], Some("open"))?;
    fs::write(&f, b"edited outside")?;
    let action = || Edit::Replace {
        member: "doc.txt".into(),
        file: f.clone(),
    };
    let before = fs::read(&p)?;
    assert!(change(&p, action(), Some("incorrect")).is_err());
    assert_eq!(fs::read(&p)?, before);
    change(&p, action(), Some("open"))?;
    assert!(Index::read(&p)?.counts().3);
    let output = dir.path().join("result.7z");
    let opts: BuildOptions = serde_json::from_str(r#"{"format":"7z"}"#)?;
    assert!(archive::convert(&p, &output, &opts, None, &false.into(), |_, _, _| {}).is_err());
    assert!(!output.exists());
    archive::convert(
        &p,
        &output,
        &opts,
        Some("open"),
        &false.into(),
        |_, _, _| {},
    )?;
    let out = archive::extract_configured(
        &output,
        &[],
        archive::Destination::Named(dir.path()),
        &false.into(),
        Default::default(),
        Some("open"),
        |_, _, _| {},
    )?;
    assert_eq!(fs::read(out.path.join("doc.txt"))?, b"edited outside");
    Ok(())
}

#[test]
fn dropped_files_and_folder_preserve_originals_and_reject_self() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let zip = dir.path().join("대상.ZIP");
    let original = dir.path().join("기존.txt");
    let file = dir.path().join("다른 자료.txt");
    let folder = dir.path().join("새 폴더");
    fs::create_dir(&folder)?;
    fs::write(&original, b"old")?;
    fs::write(&file, b"new")?;
    fs::write(folder.join("child.txt"), b"child")?;
    create(&zip, &[original], None)?;
    let index = Index::read(&zip)?;
    let add = |sources| Edit::Add {
        folder: String::new(),
        sources,
    };
    edit_zip(
        &zip,
        &index.revision,
        &add(vec![file.clone(), folder.clone()]),
        None,
        &false.into(),
        |_, _, _| {},
    )?;
    let after = fs::read(&zip)?;
    for source in [zip.clone(), file.clone(), dir.path().to_owned()] {
        assert!(change(&zip, add(vec![source]), None).is_err());
        assert_eq!(fs::read(&zip)?, after);
    }
    assert_eq!(fs::read(file)?, b"new");
    assert_eq!(fs::read(folder.join("child.txt"))?, b"child");
    let out = archive::extract(
        &zip,
        &[],
        archive::Destination::Named(dir.path()),
        &false.into(),
        |_, _| {},
    )?;
    assert_eq!(fs::read(out.path.join("기존.txt"))?, b"old");
    assert_eq!(fs::read(out.path.join("다른 자료.txt"))?, b"new");
    assert_eq!(fs::read(out.path.join("새 폴더/child.txt"))?, b"child");
    Ok(())
}

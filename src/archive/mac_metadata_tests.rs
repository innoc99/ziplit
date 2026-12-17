use super::*;

fn fixture(path: &Path, entries: &[(&str, &[u8])]) -> Result<()> {
    let mut zip = ZipWriter::new(File::create(path)?);
    for &(name, data) in entries {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(data)?;
    }
    zip.finish()?;
    Ok(())
}

#[test]
fn names_and_mac_metadata_roundtrip() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("한.zip");
    fixture(
        &source,
        &[
            ("__MACOSX/._한", b"meta"),
            ("한/글.txt", b"document"),
            ("한/__MACOSX/._other", b"nested"),
            ("__MACOSX-notes.txt", b"keep"),
        ],
    )?;
    let cancel = AtomicBool::new(false);
    for include in [false, true] {
        let index = Index::read_for_view(&source, None, include)?;
        assert_eq!(index.descendants("").any(|i| i.name == "__MACOSX"), include);
        let doc = index
            .children("한")
            .iter()
            .find(|i| i.name == "글.txt")
            .unwrap();
        assert_eq!(
            index.preview_bytes(doc.ordinal.unwrap(), &doc.path, None, &cancel)?,
            b"document"
        );
        let output = tempfile::tempdir()?;
        let result = extract_members(
            &source,
            &[],
            Destination::Named(output.path()),
            &cancel,
            Default::default(),
            None,
            include,
            None,
            |_, _, _| {},
        )?;
        assert_eq!(result.path.file_name().unwrap(), "한");
        assert_eq!(fs::read(result.path.join("한/글.txt"))?, b"document");
        assert_eq!(fs::read(result.path.join("__MACOSX-notes.txt"))?, b"keep");
        for metadata in ["__MACOSX/._한", "한/__MACOSX/._other"] {
            assert_eq!(result.path.join(metadata).exists(), include);
        }
    }
    edit::edit_zip(
        &source,
        &edit::revision(&source)?,
        &edit::Edit::Comment {
            text: "메모".into(),
        },
        None,
        &cancel,
        |_, _, _| {},
    )?;
    let converted = temp.path().join("변환.zip");
    convert(
        &source,
        &converted,
        &BuildOptions::default(),
        None,
        &cancel,
        |_, _, _| {},
    )?;
    for path in [&source, &converted] {
        let output = tempfile::tempdir()?;
        extract_members(
            path,
            &["__MACOSX".into()],
            Destination::Directory(output.path()),
            &cancel,
            Default::default(),
            None,
            true,
            None,
            |_, _, _| {},
        )?;
        assert_eq!(fs::read(output.path().join("__MACOSX/._한"))?, b"meta");
    }
    Ok(())
}

#[test]
fn composed_names_on_creation_and_collision_before_writing() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("글.txt");
    fs::write(&source, b"one")?;
    let cancel = AtomicBool::new(false);
    let packed = create_beside(&[source.clone()], &cancel, |_, _, _| {})?;
    assert_eq!(packed.path.file_name().unwrap(), "글.zip");
    let reader = open(&packed.path)?;
    assert_eq!(reader.metadata().entry(0)?.name_raw(), "글.txt".as_bytes());
    let conflict = temp.path().join("conflict.zip");
    fixture(&conflict, &[("글.txt", b"one"), ("글.txt", b"two")])?;
    let out = tempfile::tempdir()?;
    assert!(
        extract(
            &conflict,
            &[],
            Destination::Directory(out.path()),
            &cancel,
            |_, _| {}
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(out.path())?.count(), 0);
    Ok(())
}

#[test]
fn legacy_korean_filename_matches_extracted_path() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let archive = temp.path().join("legacy.zip");
    fixture(&archive, &[("XXXXXX.txt", b"old")])?;
    let mut bytes = fs::read(&archive)?;
    let (name, _, bad) = EUC_KR.encode("보고서");
    assert!(!bad);
    let offsets: Vec<_> = bytes
        .windows(6)
        .enumerate()
        .filter_map(|(i, b)| (b == b"XXXXXX").then_some(i))
        .collect();
    assert_eq!(offsets.len(), 2);
    for start in offsets {
        bytes[start..start + 6].copy_from_slice(&name);
    }
    fs::write(&archive, bytes)?;
    let index = Index::read(&archive)?;
    assert_eq!(index.children("")[0].name, "보고서.txt");
    let out = tempfile::tempdir()?;
    extract(
        &archive,
        &["보고서.txt".into()],
        Destination::Directory(out.path()),
        &AtomicBool::new(false),
        |_, _| {},
    )?;
    assert_eq!(fs::read(out.path().join("보고서.txt"))?, b"old");
    Ok(())
}

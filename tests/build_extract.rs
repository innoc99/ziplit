use anyhow::Result;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use ziplit::archive::{self, BuildOptions, Conflict, Destination, Method, ZipCreation};
fn options(pass: Option<&str>) -> ZipCreation<'_> {
    ZipCreation {
        method: Method::Fast,
        policy: Default::default(),
        password: pass,
        verify_after: true,
    }
}
fn make(
    target: &Path,
    sources: &[PathBuf],
    json: serde_json::Value,
    pass: Option<&str>,
) -> Result<archive::Summary> {
    let config: BuildOptions = serde_json::from_value(json)?;
    archive::build_archives(
        target,
        sources,
        &config,
        options(pass),
        &AtomicBool::new(false),
        |_, _, _| {},
    )
}
#[test]
fn new_formats_roundtrip() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("문서.txt");
    let data = b"roundtrip".repeat(180000);
    fs::write(&src, &data)?;
    for (name, format, volume, pass) in [
        ("test.7z", "7z", 0, Some("test")),
        ("split.7z", "7z", 1, Some("test")),
        ("split.zip", "zip", 1, None),
        ("files.exe", "sfx", 0, None),
    ] {
        let result = make(
            &dir.path().join(name),
            std::slice::from_ref(&src),
            serde_json::json!({"format":format,"volumeMib":volume,"level":0}),
            pass,
        )?;
        let path = if volume > 0 {
            let second = result.path.with_extension("002");
            assert!(second.is_file());
            second
        } else {
            result.path
        };
        if format == "sfx" {
            assert!(ziplit::format_name::is_self_extracting(&path));
        }
        let out = tempfile::tempdir()?;
        let unpacked = archive::extract_configured(
            &path,
            &[],
            Destination::Named(out.path()),
            &AtomicBool::new(false),
            Default::default(),
            pass,
            |_, _, _| {},
        )?;
        assert_eq!(fs::read(unpacked.path.join("문서.txt"))?, data);
    }
    Ok(())
}
#[test]
fn separate_compression_levels_and_existing_outputs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("a.txt");
    fs::write(&src, vec![65; 80000])?;
    let second = dir.path().join("b");
    fs::create_dir(&second)?;
    fs::write(second.join("file"), b"hi")?;
    let out = tempfile::tempdir()?;
    make(
        out.path(),
        &[src.clone(), second.clone()],
        serde_json::json!({"separate":true,"level":9}),
        None,
    )?;
    assert!(out.path().join("a.txt.zip").is_file() && out.path().join("b.zip").is_file());
    assert!(
        make(
            out.path(),
            &[second, src.clone()],
            serde_json::json!({"separate":true,"level":0}),
            None
        )
        .is_err()
    );
    make(
        &out.path().join("store.zip"),
        &[src],
        serde_json::json!({"level":0}),
        None,
    )?;
    assert!(
        fs::metadata(out.path().join("store.zip"))?.len()
            > fs::metadata(out.path().join("a.txt.zip"))?.len()
    );
    Ok(())
}
#[test]
fn merge_policies_preserve_original_and_skip_or_replace_only_requested_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("a.txt");
    fs::write(&input, b"new")?;
    let original = dir.path().join("test.zip");
    make(&original, &[input], serde_json::json!({}), None)?;
    let before = fs::read(&original)?;
    let out = tempfile::tempdir()?;
    for (policy, skipped, expected) in [
        (Conflict::Skip, 1, b"old"),
        (Conflict::Rename, 0, b"old"),
        (Conflict::Overwrite, 0, b"new"),
    ] {
        fs::write(out.path().join("a.txt"), b"old")?;
        let (result, n) = archive::extract_into(
            &original,
            &[],
            out.path(),
            policy,
            &AtomicBool::new(false),
            Default::default(),
            None,
            |_, _, _| {},
        )?;
        assert_eq!(n, skipped);
        assert_eq!(fs::read(result.path.join("a.txt"))?, expected);
    }
    assert_eq!(fs::read(out.path().join("a (2).txt"))?, b"new");
    assert_eq!(fs::read(original)?, before);
    Ok(())
}

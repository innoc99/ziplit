use anyhow::Result;
use std::{
    fs,
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::tempdir;
use ziplit::archive::{self, Destination, Method};

#[test]
fn large_fast_zip_round_trip_and_cancel() -> Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("자료.bin");
    let zip = dir.path().join("자료.zip");
    let mut content = vec![0; 16 * 1024 * 1024 + 73];
    let mut state = 479u32;
    for v in &mut content {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *v = state as u8;
    }
    fs::write(&source, &content)?;
    let small = dir.path().join("메모.txt");
    fs::write(&small, "내용")?;
    let empty = dir.path().join("빈 폴더");
    fs::create_dir(&empty)?;
    let cancel = AtomicBool::new(false);
    let inputs = [source.clone(), small, empty];
    archive::create_with_progress(&zip, &inputs, Method::Fast, &cancel, |_, _, p| {
        if p > 0 {
            cancel.store(true, Ordering::Relaxed);
        }
    })
    .unwrap_err();
    assert!(!zip.exists());
    cancel.store(false, Ordering::Relaxed);
    let mut points = Vec::new();
    archive::create_with_progress(&zip, &inputs, Method::Fast, &cancel, |_, _, p| {
        points.push(p)
    })?;
    assert!(points.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(points.last(), Some(&100));
    let output = tempdir()?;
    archive::extract(
        &zip,
        &[],
        Destination::Directory(output.path()),
        &cancel,
        |_, _| {},
    )?;
    assert_eq!(fs::read(output.path().join("자료.bin"))?, content);
    assert_eq!(fs::read_to_string(output.path().join("메모.txt"))?, "내용");
    assert!(output.path().join("빈 폴더").is_dir());
    Ok(())
}

#[test]
fn many_selected_entries_preserve_selection_progress_and_collisions() -> Result<()> {
    let dir = tempdir()?;
    let mut inputs = Vec::new();
    for n in 0..100 {
        let path = dir.path().join(format!("{n:03}.bin"));
        fs::write(&path, [n])?;
        inputs.push(path);
    }
    let cancel = AtomicBool::new(false);
    let zip = dir.path().join("many.zip");
    archive::create(&zip, &inputs, Method::Fast, &cancel, |_, _| {})?;
    let names: Vec<_> = (0..80).map(|n| format!("{n:03}.bin")).collect();
    let out = tempdir()?;
    let mut points = Vec::new();
    archive::extract_with_progress(
        &zip,
        &names,
        Destination::Directory(out.path()),
        &cancel,
        |_, _, p| points.push(p),
    )?;
    assert!(points.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(points.last(), Some(&100));
    assert_eq!(fs::read_dir(out.path())?.count(), 80);
    for n in 0..80 {
        assert_eq!(fs::read(out.path().join(&names[n]))?, [n as u8]);
    }
    fs::write(out.path().join(&names[0]), "보존")?;
    assert!(
        archive::extract(
            &zip,
            &names,
            Destination::Directory(out.path()),
            &cancel,
            |_, _| {}
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(out.path().join(&names[0]))?, "보존");
    Ok(())
}

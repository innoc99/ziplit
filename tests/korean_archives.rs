use anyhow::{Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tempfile::tempdir;
use ziplit::archive::{self, Destination, Index};

const NOTE: &[u8] = b"ZipLit preview.\n";
const ALZ: [&str; 3] = ["split.alz", "split.a00", "split.a01"];
const EGG: [&str; 3] = ["split.vol1.egg", "split.vol2.egg", "split.vol3.egg"];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/korean")
        .join(name)
}

fn verify_one(path: &Path, member: &str, expected: &[u8]) -> Result<()> {
    assert!(archive::verify_archive(path, None, &AtomicBool::new(false), |_, _, _| {})?.count > 0);
    let index = Index::read(path)?;
    let note = index
        .children("")
        .iter()
        .find(|row| row.name == member)
        .context("목록에서 파일을 찾을 수 없어요.")?;
    let cancel = AtomicBool::new(false);
    let file = index.prepare_preview(note.ordinal.unwrap(), &note.path, false, &cancel)?;
    assert_eq!(fs::read(&file.path)?, expected);
    let dest = tempdir()?;
    archive::extract(
        path,
        &[note.path.clone()],
        Destination::Directory(dest.path()),
        &cancel,
        |_, _| {},
    )?;
    assert_eq!(fs::read(dest.path().join(member))?, expected);
    assert_eq!(fs::read_dir(dest.path())?.count(), 1);
    Ok(())
}

#[test]
fn every_part_supports_preview_selection_and_smart_extract() -> Result<()> {
    for parts in [
        &ALZ[..],
        &EGG[..],
        &["single.alz"],
        &["single.egg"],
        &["solid.egg"],
    ] {
        let folder = tempdir()?;
        for name in parts {
            fs::copy(fixture(name), folder.path().join(name))?;
        }
        for name in parts {
            verify_one(&folder.path().join(name), "note.txt", NOTE)?;
        }
        let result = archive::extract(
            &folder.path().join(parts.last().unwrap()),
            &[],
            Destination::Smart,
            &AtomicBool::new(false),
            |_, _| {},
        )?;
        assert_eq!(result.count, 2);
        assert_eq!(fs::read(result.path.join("note.txt"))?, NOTE);
        assert_eq!(fs::read(result.path.join("skip.txt"))?, b"other\n");
    }
    Ok(())
}

#[test]
fn missing_part_or_bad_crc_does_not_publish_a_file() -> Result<()> {
    for parts in [ALZ, EGG] {
        for missing in 0..parts.len() {
            let dir = tempdir()?;
            for (n, name) in parts.iter().enumerate() {
                if n != missing {
                    fs::copy(fixture(name), dir.path().join(name))?;
                }
            }
            let entry = dir.path().join(parts[if missing == 0 { 2 } else { 0 }]);
            let out = tempdir()?;
            assert!(Index::read(&entry).is_err());
            assert!(
                archive::extract(
                    &entry,
                    &[],
                    Destination::Directory(out.path()),
                    &AtomicBool::new(false),
                    |_, _| {}
                )
                .is_err()
            );
            assert_eq!(fs::read_dir(out.path())?.count(), 0);
        }
    }
    for name in ["single.alz", "single.egg", "solid.egg"] {
        let dir = tempdir()?;
        let path = dir.path().join(name);
        let mut data = fs::read(fixture(name))?;
        let offset = data.windows(NOTE.len()).position(|s| s == NOTE).unwrap();
        data[offset] ^= 1;
        fs::write(&path, data)?;
        assert!(
            archive::verify_archive(&path, None, &AtomicBool::new(false), |_, _, _| {}).is_err()
        );
        let index = Index::read(&path)?;
        let row = index
            .children("")
            .iter()
            .find(|r| r.name == "note.txt")
            .unwrap();
        let cancel = AtomicBool::new(false);
        assert!(
            index
                .prepare_preview(row.ordinal.unwrap(), &row.path, false, &cancel)
                .is_err()
        );
        let out = tempdir()?;
        assert!(
            archive::extract(
                &path,
                &[row.path.clone()],
                Destination::Directory(out.path()),
                &cancel,
                |_, _| {}
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(out.path())?.count(), 0);
    }
    Ok(())
}

#[test]
fn renamed_egg_continuation_uses_header_links() -> Result<()> {
    let dir = tempdir()?;
    for (name, renamed) in EGG.iter().zip(["시작.egg", "중간.egg", "마지막.egg"]) {
        fs::copy(fixture(name), dir.path().join(renamed))?;
    }
    verify_one(&dir.path().join("마지막.egg"), "note.txt", NOTE)
}

#[test]
#[ignore = "다른 해제기로 복원한 원본과 제작기 샘플을 지정해 비교한다."]
fn producer_split_samples_match_reference_bytes() -> Result<()> {
    let root = PathBuf::from(
        std::env::var_os("ZIPLIT_KOREAN_FIXTURES").context("검증 샘플 폴더가 필요해요.")?,
    );
    for (name, expected) in [
        ("alz/split.a00", "alz/data.txt"),
        ("egg/split.high.vol2.egg", "egg/data.txt"),
    ] {
        verify_one(
            &root.join(name),
            "data.txt",
            &fs::read(root.join(expected))?,
        )?;
    }
    Ok(())
}

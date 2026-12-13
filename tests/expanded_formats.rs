use std::{fs, io::Write, path::Path, sync::atomic::AtomicBool};

use anyhow::{Context, Result};
use tempfile::tempdir;
use zip::{ZipWriter, write::SimpleFileOptions};
use ziplit::archive::{self, Destination, Index};

const CONTENT: &[u8] = b"ZipLit preview.\n";

fn check_member(path: &Path, member: &str) -> Result<()> {
    let index = Index::read(path)?;
    let row = index
        .children("")
        .iter()
        .find(|i| i.name == member)
        .with_context(|| format!("목록에 {member} 항목이 없어요."))?;
    let cancel = AtomicBool::new(false);
    let verified = archive::verify_archive(path, None, &cancel, |_, _, _| {})?;
    assert!(verified.count >= 1 && verified.bytes >= CONTENT.len() as u64);
    let preview = index.prepare_preview(row.ordinal.unwrap(), &row.path, false, &cancel)?;
    assert_eq!(fs::read(&preview.path)?, CONTENT);
    let out = tempdir()?;
    let summary = archive::extract(
        path,
        &[row.path.clone()],
        Destination::Directory(out.path()),
        &cancel,
        |_, _| {},
    )?;
    assert_eq!(summary.count, 1);
    assert_eq!(fs::read(out.path().join(member))?, CONTENT);
    assert_eq!(fs::read_dir(out.path())?.count(), 1);
    let smart = archive::extract(path, &[], Destination::Smart, &cancel, |_, _| {})?;
    assert_eq!(fs::read(smart.path.join(member))?, CONTENT);
    Ok(())
}

#[test]
fn expanded_formats_list_preview_and_extract() -> Result<()> {
    let tmp = tempdir()?;
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/expanded");
    for (fixture, name) in [
        ("member.7z", "comic.CB7"),
        ("member.rar", "comic.CBR"),
        ("member.Z", "note.txt.Z"),
        ("member.zst", "note.txt.zst"),
        ("member.tar.zst", "bundle.tar.zst"),
        ("member.tar.zst", "bundle.tzst"),
        ("member.tar.Z", "bundle.tar.Z"),
        ("member.lzh", "bundle.LHA"),
        ("member.lzh", "bundle.lzh"),
        ("member.arj", "bundle.arj"),
        ("member.cab", "bundle.cab"),
    ] {
        let path = tmp.path().join(name);
        fs::copy(fixtures.join(fixture), &path)?;
        check_member(&path, "note.txt").with_context(|| name.to_owned())?;
    }
    Ok(())
}

#[test]
fn zip_containers_keep_their_own_name_and_ignore_split_neighbors() -> Result<()> {
    let tmp = tempdir()?;
    let source = tmp.path().join("demo.zip");
    let mut archive = ZipWriter::new(fs::File::create(&source)?);
    archive.start_file("note.txt", SimpleFileOptions::default())?;
    archive.write_all(CONTENT)?;
    archive.start_file("other.txt", SimpleFileOptions::default())?;
    archive.write_all(b"other")?;
    archive.finish()?;
    fs::write(tmp.path().join("demo.z01"), b"")?;
    for ext in ["cbz", "JAR", "apk", "epub"] {
        let path = source.with_extension(ext);
        fs::copy(&source, &path)?;
        check_member(&path, "note.txt")?;
    }
    Ok(())
}

#[test]
fn unknown_length_text_preview_and_full_copy_use_separate_cache_entries() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("notes.txt.zst");
    // 두 개의 반복 블록과 마지막 블록으로 만든 300 KiB Zstandard 프레임.
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0xa0];
    let size = 300 * 1024u32;
    frame.extend_from_slice(&size.to_le_bytes());
    for (count, last) in [(128 * 1024, 0), (128 * 1024, 0), (44 * 1024, 1)] {
        let header: u32 = (count << 3) | 2 | last;
        frame.extend_from_slice(&header.to_le_bytes()[..3]);
        frame.push(b'A');
    }
    fs::write(&path, frame)?;
    let index = Index::read(&path)?;
    let row = &index.children("")[0];
    assert_eq!(row.size, None);
    let cancel = AtomicBool::new(false);
    let ordinal = row.ordinal.unwrap();
    let preview = index.prepare_preview(ordinal, &row.path, false, &cancel)?;
    assert_eq!(preview.bytes, 256 * 1024);
    let full = index.prepare_preview(ordinal, &row.path, true, &cancel)?;
    assert_eq!(full.bytes, u64::from(size));
    Ok(())
}

#[test]
fn manifest_advertises_all_regular_archive_extensions() {
    let xml = include_str!("../package/AppxManifest.xml");
    for (_, group) in ziplit::format_name::EXTENSIONS {
        for ext in *group {
            assert!(xml.contains(&format!("<uap:FileType>.{ext}</uap:FileType>")));
        }
    }
}

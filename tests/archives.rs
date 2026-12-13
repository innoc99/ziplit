use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use anyhow::Result;
use tempfile::tempdir;
use zip::{ZipWriter, write::SimpleFileOptions};
use ziplit::archive::{self, Destination, Index, Method};
use ziplit::formats::ArchiveSet;

fn file(root: &Path, name: &str, contents: &[u8]) -> Result<PathBuf> {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, contents)?;
    Ok(path)
}

#[test]
fn progress_tracks_selected_bytes_and_only_finishes_after_success() -> Result<()> {
    let dir = tempdir()?;
    let archive = dir.path().join("자료.zip");
    let chosen = file(dir.path(), "선택.bin", &vec![1; 5 * 1024 * 1024])?;
    let other = file(dir.path(), "기타.bin", &vec![2; 5 * 1024 * 1024])?;
    let cancel = AtomicBool::new(false);
    let mut points = Vec::new();
    archive::create_with_progress(
        &archive,
        &[chosen, other],
        Method::Stored,
        &cancel,
        |_, _, p| {
            if p == 100 {
                assert!(archive.is_file());
            }
            points.push(p);
        },
    )?;
    let check = |points: &[u8]| {
        assert_eq!(points.first(), Some(&0));
        assert!(points.iter().any(|p| (1..99).contains(p)));
        assert!(points.windows(2).all(|p| p[0] <= p[1]));
        assert_eq!(points.last(), Some(&100));
        assert_eq!(points.iter().filter(|&&p| p == 100).count(), 1);
    };
    check(&points);
    points.clear();
    let out = tempdir()?;
    archive::extract_with_progress(
        &archive,
        &["선택.bin".into()],
        Destination::Directory(out.path()),
        &cancel,
        |_, bytes, p| {
            if p == 100 {
                assert!(out.path().join("선택.bin").is_file());
            } else {
                assert_eq!(p, ((bytes * 100 / (5 * 1024 * 1024)).min(99)) as u8);
            }
            points.push(p);
        },
    )?;
    check(&points);
    points.clear();
    let out = tempdir()?;
    assert!(
        archive::extract_with_progress(
            &archive,
            &[],
            Destination::Directory(out.path()),
            &cancel,
            |_, _, p| {
                points.push(p);
                if p > 0 {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        )
        .is_err()
    );
    assert!(!points.contains(&100));
    Ok(())
}

#[test]
fn preview_reads_one_member_and_reuses_its_output() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("preview.zip");
    let mut writer = ZipWriter::new(fs::File::create(&path)?);
    let options = SimpleFileOptions::default();
    writer.start_file("notes/긴 글.txt", options)?;
    writer.write_all(&vec![b'A'; 300 * 1024])?;
    writer.start_file("fonts/한글.TTF", options)?;
    writer.write_all(b"font fixture")?;
    writer.start_file("other.txt", options)?;
    writer.write_all(b"other")?;
    writer.finish()?;
    let index = Index::read(&path)?;
    let item = &index.children("notes")[0];
    let n = item.ordinal.unwrap();
    let cancel = AtomicBool::new(false);
    let partial = index.prepare_preview(n, &item.path, false, &cancel)?;
    assert_eq!(partial.bytes, 256 * 1024);
    assert_eq!(fs::read_dir(partial.path.parent().unwrap())?.count(), 1);
    let again = index.prepare_preview(n, &item.path, false, &cancel)?;
    assert!(std::sync::Arc::ptr_eq(&partial, &again));
    let full = index.prepare_preview(n, &item.path, true, &cancel)?;
    assert_eq!(full.bytes, 300 * 1024);
    assert!(
        index
            .prepare_preview(n, "other.txt", false, &cancel)
            .is_err()
    );
    assert!(
        index
            .prepare_preview(n, &item.path, false, &AtomicBool::new(true))
            .is_err()
    );
    let font = &index.children("fonts")[0];
    let full = index.prepare_preview(font.ordinal.unwrap(), &font.path, true, &cancel)?;
    assert_eq!(fs::read(&full.path)?, b"font fixture");
    assert_eq!(fs::read_dir(full.path.parent().unwrap())?.count(), 1);
    for name in ["notes.txt", "font.OTF", "drawing.ziplitunknown", "README"] {
        assert!(archive::external_allowed(name), "{name}");
    }
    for name in [
        "tool.js",
        "notes.txt.LNK",
        "script.py",
        "folder/tool.EXE",
        ".ziplit-copy",
    ] {
        assert!(!archive::external_allowed(name), "{name}");
    }
    Ok(())
}

#[test]
fn explorer_compresses_mixed_inputs_beside_first_and_preserves_existing_zip() -> Result<()> {
    let dir = tempdir()?;
    let text = file(dir.path(), "메모.txt", b"note")?;
    let folder = dir.path().join("자료.zip");
    file(&folder, "내용.txt", b"folder")?;
    let old = file(dir.path(), "메모 외 1개.zip", b"keep")?;
    let result = archive::create_beside(&[text, folder], &AtomicBool::new(false), |_, _, _| {})?;
    assert_eq!(result.path, dir.path().join("메모 외 1개 (2).zip"));
    assert_eq!(fs::read(old)?, b"keep");
    let index = Index::read(&result.path)?;
    assert_eq!(index.children("").len(), 2);
    assert_eq!(index.children("자료.zip")[0].name, "내용.txt");
    Ok(())
}

#[test]
fn localized_archive_suffix_preserves_source_name() -> Result<()> {
    let dir = tempdir()?;
    let paths = [
        file(dir.path(), "여행.txt", b"a")?,
        file(dir.path(), "자료.txt", b"b")?,
    ];
    let result = archive::create_beside_with_suffix(
        &paths,
        &AtomicBool::new(false),
        |_, _, _| {},
        |n| format!(" and {n} more"),
    )?;
    assert_eq!(result.path, dir.path().join("여행 and 1 more.zip"));
    assert!(
        archive::create_beside_with_suffix(
            &paths,
            &AtomicBool::new(false),
            |_, _, _| {},
            |_| "/../x".into()
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn unzip_selected_folder_keeps_names_and_sizes() -> Result<()> {
    let root = tempdir()?;
    let source = file(root.path(), "사진/첫 장.txt", b"first")?;
    file(root.path(), "사진/둘째 장.txt", b"second")?;
    let note = file(root.path(), "memo.txt", b"notes")?;
    let zip = root.path().join("문서.zip");
    let stop = AtomicBool::new(false);
    archive::create(
        &zip,
        &[source.parent().unwrap().to_owned(), note],
        Method::Fast,
        &stop,
        |_, _| {},
    )?;
    let index = Index::read(&zip)?;
    assert_eq!(index.children("").len(), 2);
    assert_eq!(index.children("사진")[0].size, Some(6));
    let output = root.path().join("out");
    fs::create_dir(&output)?;
    let summary = archive::extract(
        &zip,
        &["사진".to_owned()],
        Destination::Directory(&output),
        &stop,
        |_, _| {},
    )?;
    assert_eq!(summary.count, 2);
    assert!(!output.join("memo.txt").exists());
    assert_eq!(fs::read(output.join("사진/첫 장.txt"))?, b"first");
    assert_eq!(fs::read(output.join("사진/둘째 장.txt"))?, b"second");
    Ok(())
}

#[test]
fn writes_never_replace_and_cancellation_removes_incomplete_files() -> Result<()> {
    let root = tempdir()?;
    let source = file(root.path(), "note.txt", &[7; 512 * 1024])?;
    let zip = root.path().join("docs.zip");
    let stop = AtomicBool::new(false);
    assert!(
        archive::create(
            &zip,
            std::slice::from_ref(&source),
            Method::Stored,
            &stop,
            |_, _| {
                stop.store(true, Ordering::Relaxed);
            }
        )
        .is_err()
    );
    assert!(!zip.exists());
    stop.store(false, Ordering::Relaxed);
    archive::create(
        &zip,
        std::slice::from_ref(&source),
        Method::Stored,
        &stop,
        |_, _| {},
    )?;
    let before = fs::read(&source)?;
    let first = archive::extract(&zip, &[], Destination::Smart, &stop, |_, _| {})?;
    let second = archive::extract(&zip, &[], Destination::Smart, &stop, |_, _| {})?;
    assert_eq!(
        second.path.file_name().unwrap(),
        format!("{} (2)", zip.file_stem().unwrap().to_string_lossy()).as_str()
    );
    assert_eq!(
        fs::read(first.path.join(source.file_name().unwrap()))?,
        before
    );
    assert_eq!(
        fs::read(second.path.join(source.file_name().unwrap()))?,
        before
    );
    assert_eq!(fs::read(&source)?, before);
    let output = root.path().join("target");
    fs::create_dir(&output)?;
    assert!(
        archive::extract(&zip, &[], Destination::Directory(&output), &stop, |_, _| {
            stop.store(true, Ordering::Relaxed);
        })
        .is_err()
    );
    assert_eq!(fs::read_dir(&output)?.count(), 0);
    Ok(())
}

#[test]
fn smart_extract_reserves_a_new_sibling_for_an_existing_top_level_folder() -> Result<()> {
    let root = tempdir()?;
    let folder = root.path().join("자료");
    file(&folder, "원본.txt", b"original")?;
    let stop = AtomicBool::new(false);
    let zip = root.path().join("보관.zip");
    archive::create(
        &zip,
        std::slice::from_ref(&folder),
        Method::Fast,
        &stop,
        |_, _| {},
    )?;
    fs::write(folder.join("원본.txt"), b"edited")?;

    let second = archive::extract(&zip, &[], Destination::Smart, &stop, |_, _| {})?;
    let third = archive::extract(&zip, &[], Destination::Smart, &stop, |_, _| {})?;
    assert_eq!(second.path.file_name().unwrap(), "자료 (2)");
    assert_eq!(third.path.file_name().unwrap(), "자료 (3)");
    assert_eq!(fs::read(second.path.join("원본.txt"))?, b"original");
    assert_eq!(fs::read(third.path.join("원본.txt"))?, b"original");
    assert_eq!(fs::read(folder.join("원본.txt"))?, b"edited");
    Ok(())
}

#[test]
fn smart_extract_uses_archive_folder_for_multiple_roots() -> Result<()> {
    let root = tempdir()?;
    let input_root = root.path().join("input");
    let first = file(&input_root, "one.txt", b"one")?;
    let second = file(&input_root, "two.txt", b"two")?;
    let zip = root.path().join("packed.zip");
    let stop = AtomicBool::new(false);
    archive::create(&zip, &[first, second], Method::Fast, &stop, |_, _| {})?;
    let summary = archive::extract(&zip, &[], Destination::Smart, &stop, |_, _| {})?;
    assert_eq!(summary.path, root.path().join("packed").canonicalize()?);
    assert_eq!(fs::read(summary.path.join("one.txt"))?, b"one");
    assert_eq!(fs::read(summary.path.join("two.txt"))?, b"two");
    Ok(())
}

#[test]
fn split_zip_opens_from_any_part_and_detects_missing_middle_part() -> Result<()> {
    let root = tempdir()?;
    let original = vec![42; 1024];
    let input = file(root.path(), "one.bin", &original)?;
    let zip = root.path().join("chunked.zip");
    archive::create(
        &zip,
        &[input],
        Method::Stored,
        &AtomicBool::new(false),
        |_, _| {},
    )?;
    let bytes = fs::read(zip)?;
    let logical = root.path().join("parts");
    for (index, chunk) in bytes.chunks(325).enumerate() {
        file(&logical, &format!("자료.zip.{:03}", index + 1), chunk)?;
    }
    let other_part = logical.join("자료.zip.002");
    let set = ArchiveSet::identify(&other_part)?;
    assert_eq!(set.first, logical.join("자료.zip.001"));
    let output = root.path().join("out");
    fs::create_dir(&output)?;
    let list = Index::read(&other_part)?;
    assert_eq!(list.children("")[0].name, "one.bin");
    let result = archive::extract(
        &other_part,
        &[],
        Destination::Directory(&output),
        &AtomicBool::new(false),
        |_, _| {},
    )?;
    assert_eq!(result.count, 1);
    assert_eq!(fs::read(output.join("one.bin"))?, original);
    fs::remove_file(other_part)?;
    let error = ArchiveSet::identify(&logical.join("자료.zip.001")).unwrap_err();
    assert!(format!("{error:#}").contains("2번 분할 파일"));
    Ok(())
}

#[test]
fn reads_and_extracts_large_format_fixtures_when_supplied() -> Result<()> {
    // 개발 시 반디집·RAR 제작기가 만든 실제 형식 샘플을 함께 검사한다.
    let Some(fixture_path) = std::env::var_os("ZIPLIT_FORMAT_FIXTURES") else {
        return Ok(());
    };
    let fixture = PathBuf::from(fixture_path);
    for case in ["bandizip-z01", "bandizip-7z001", "rar-volumes", "tar-gzip"] {
        let source = fixture.join(case);
        if !source.is_dir() {
            continue;
        }
        let expected = fs::read(source.join("expected.bin"))?;
        let first = fs::read_to_string(source.join("archive-name.txt"))?;
        let archive = source.join(first.trim());
        let target = tempdir()?;
        let index = Index::read(&archive).map_err(|error| anyhow::anyhow!("{case}: {error:#}"))?;
        assert_eq!(
            ziplit::archive::verify_archive(&archive, None, &AtomicBool::new(false), |_, _, _| {})?
                .bytes,
            expected.len() as u64,
            "{case}"
        );
        let member = if case == "rar-volumes" {
            "split.bin"
        } else {
            "fixture.bin"
        };
        assert_eq!(index.children("")[0].name, member, "{case}");
        let result = ziplit::archive::extract(
            &archive,
            &[],
            Destination::Directory(target.path()),
            &AtomicBool::new(false),
            |_, _| {},
        )
        .map_err(|error| anyhow::anyhow!("{case}: {error:#}"))?;
        assert_eq!(result.count, 1, "{case}");
        assert_eq!(fs::read(target.path().join(member))?, expected, "{case}");
        println!("형식 확인: {case}");
    }
    Ok(())
}

#[test]
#[ignore = "release에서 합성 입력 처리량을 측정할 때 실행"]
fn release_baseline() -> Result<()> {
    let source_set = tempdir()?;
    let output_set = tempdir()?;
    let small = (0..3000)
        .map(|index| {
            let bytes = [index as u8; 4096];
            file(source_set.path(), &format!("small/{index:05}.bin"), &bytes)
        })
        .collect::<Result<Vec<_>>>()?;
    let big_path = source_set.path().join("large.bin");
    let mut big = fs::File::create(&big_path)?;
    let block: Vec<u8> = (0..1024 * 1024)
        .map(|i| ((i * 73) ^ (i >> 7)) as u8)
        .collect();
    for _ in 0..128 {
        big.write_all(&block)?;
    }
    drop(big);
    let cancel = AtomicBool::new(false);
    for (label, files) in [
        ("작은 파일 3000개", small),
        ("큰 파일 128 MiB", vec![big_path]),
    ] {
        let archive_path = output_set.path().join(format!("{}.zip", files.len()));
        let target = output_set.path().join(format!("out-{}", files.len()));
        fs::create_dir(&target)?;
        let started = Instant::now();
        let created = archive::create(&archive_path, &files, Method::Fast, &cancel, |_, _| {})?;
        let create = started.elapsed();
        let started = Instant::now();
        assert_eq!(Index::read(&archive_path)?.children("").len(), files.len());
        let listed = started.elapsed();
        let started = Instant::now();
        let extracted = archive::extract(
            &archive_path,
            &[],
            Destination::Directory(&target),
            &cancel,
            |_, _| {},
        )?;
        let extract = started.elapsed();
        assert_eq!(created.bytes, extracted.bytes);
        let mb = created.bytes as f64 / 1024.0 / 1024.0;
        println!(
            "{label}: 목록 {:.2} ms · 생성 {:.1} MiB/s · 해제 {:.1} MiB/s",
            listed.as_secs_f64() * 1000.0,
            mb / create.as_secs_f64(),
            mb / extract.as_secs_f64()
        );
    }
    Ok(())
}

#[test]
fn unsafe_windows_destination_is_rejected_before_writing() -> Result<()> {
    let root = tempdir()?;
    let zip = root.path().join("paths.zip");
    let mut writer = ZipWriter::new(fs::File::create(&zip)?);
    for name in ["good.txt", "dir/CON.txt"] {
        writer.start_file(name, SimpleFileOptions::default())?;
        writer.write_all(b"fixture")?;
    }
    writer.finish()?;
    let output = root.path().join("out");
    fs::create_dir(&output)?;
    assert!(
        archive::extract(
            &zip,
            &[],
            Destination::Directory(&output),
            &AtomicBool::new(false),
            |_, _| {}
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(output)?.count(), 0);
    Ok(())
}

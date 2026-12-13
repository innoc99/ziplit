use anyhow::Result;
use std::{
    fs::{self, File},
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};
use ziplit::archive::{
    Method, PasswordRequired, Performance, create_with_options, invalid_password, verify_archive,
};

#[test]
fn checks_payload_and_reports_member_without_extracting() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("자료.zip");
    let mut zip = ZipWriter::new(File::create(&path)?);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.add_directory("자료/", options)?;
    zip.start_file("자료/빈.txt", options)?;
    zip.start_file("자료/본문.txt", options)?;
    let payload = b"unique zip verify payload";
    zip.write_all(payload)?;
    drop(zip.finish()?);
    let cancel = AtomicBool::new(false);
    let mut events = vec![];
    let report = verify_archive(&path, None, &cancel, |_, _, p| events.push(p))?;
    assert_eq!((report.count, report.bytes), (2, payload.len() as u64));
    assert_eq!((events.first(), events.last()), (Some(&0), Some(&100)));
    assert!(
        verify_archive(&path, None, &cancel, |_, bytes, _| {
            if bytes > 0 {
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .is_err()
    );
    cancel.store(false, Ordering::Relaxed);
    let mut data = fs::read(&path)?;
    let pos = data
        .windows(payload.len())
        .position(|w| w == payload)
        .unwrap();
    data[pos] ^= 1;
    fs::write(&path, &data)?;
    let error = verify_archive(&path, None, &cancel, |_, _, p| assert_ne!(p, 100)).unwrap_err();
    assert!(error.to_string().contains("자료/본문.txt"));
    assert_eq!(fs::read(&path)?, data);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn validates_password_and_aes_authentication() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("protected.zip");
    let input = dir.path().join("본문.txt");
    fs::write(&input, b"ziplit test data")?;
    let cancel = AtomicBool::new(false);
    create_with_options(
        &path,
        &[input],
        Method::Stored,
        &cancel,
        Performance::default(),
        Some("test"),
        |_, _, _| {},
    )?;
    let verify = |pass| verify_archive(&path, pass, &cancel, |_, _, _| {});
    assert!(verify(None).unwrap_err().is::<PasswordRequired>());
    assert!(invalid_password(&verify(Some("wrong")).unwrap_err()));
    assert_eq!(verify(Some("test"))?.count, 1);
    let mut data = fs::read(&path)?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&data))?;
    let file = archive.by_index_raw(0)?;
    let end = file.data_start().unwrap() + file.compressed_size();
    drop(file);
    drop(archive);
    data[end as usize - 1] ^= 1;
    fs::write(&path, &data)?;
    assert!(verify(Some("test")).is_err());
    Ok(())
}

#[test]
fn verifies_new_zip_before_publishing() -> Result<()> {
    use ziplit::archive::ZipCreation;
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("본문.txt");
    let target = dir.path().join("새 파일.zip");
    fs::write(&input, b"test payload")?;
    for password in [None, Some("test")] {
        let mut events = Vec::new();
        let result = ZipCreation {
            method: Method::Fast,
            policy: Performance::default(),
            password,
            verify_after: true,
        }
        .create(
            &target,
            std::slice::from_ref(&input),
            &AtomicBool::new(false),
            |_, _, percent| {
                events.push(percent);
                assert_eq!(target.exists(), percent == 100);
            },
        )?;
        assert_eq!(result.count, 1);
        assert!(events.contains(&50) && events.windows(2).all(|pair| pair[0] <= pair[1]));
        assert_eq!(events.last(), Some(&100));
        fs::remove_file(&target)?;
    }
    Ok(())
}

#[test]
fn failed_or_cancelled_auto_test_leaves_no_output() -> Result<()> {
    use ziplit::archive::ZipCreation;
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("input.txt");
    let target = dir.path().join("output.zip");
    fs::write(&input, b"test")?;
    for corrupt in [true, false] {
        let cancel = AtomicBool::new(false);
        let mut entered = false;
        let result = ZipCreation {
            method: Method::Stored,
            policy: Performance::default(),
            password: None,
            verify_after: true,
        }
        .create(&target, std::slice::from_ref(&input), &cancel, |_, _, p| {
            assert_ne!(p, 100);
            if p == 50 && !entered {
                entered = true;
                if corrupt {
                    let temp = fs::read_dir(dir.path())
                        .unwrap()
                        .map(|e| e.unwrap().path())
                        .find(|p| p != &input)
                        .unwrap();
                    fs::write(temp, b"incomplete").unwrap();
                } else {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        });
        assert!(entered && result.is_err());
        assert!(!target.exists());
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    }
    Ok(())
}

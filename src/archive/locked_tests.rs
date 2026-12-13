use super::*;

fn check(path: &Path, hidden: bool, expected: Option<&[u8]>) -> Result<()> {
    if hidden {
        assert!(Index::read(path).err().unwrap().is::<PasswordRequired>());
        assert!(invalid_password(
            &Index::read_with_password(path, Some("wrong"))
                .err()
                .unwrap()
        ));
    } else {
        Index::read(path)?;
    }
    let index = Index::read_with_password(path, Some("password"))?;
    let name = index.children("")[0].path.clone();
    let out = tempfile::tempdir()?;
    let run = |pass: Option<&str>, selected: &[String]| {
        extract_configured(
            path,
            selected,
            Destination::Named(out.path()),
            &AtomicBool::new(false),
            Performance::default(),
            pass,
            |_, _, _| {},
        )
    };
    assert!(run(None, &[]).err().unwrap().is::<PasswordRequired>());
    let err = run(Some("wrong"), &[]).err().unwrap();
    assert!(invalid_password(&err), "{err:?}");
    assert_eq!(out.path().read_dir()?.count(), 0);
    for selected in [vec![name.clone()], vec![]] {
        let result = run(Some("password"), &selected)?;
        let bytes = fs::read(result.path.join(&name))?;
        assert_eq!(result.count, 1);
        if let Some(data) = expected {
            assert_eq!(bytes, data)
        } else {
            assert_eq!(bytes.len(), 30)
        }
    }
    Ok(())
}

#[test]
fn encrypted_seven_zip() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    for (hidden, data) in [
        (true, include_bytes!("fixtures/header.7z").as_slice()),
        (false, include_bytes!("fixtures/body.7z").as_slice()),
    ] {
        let path = tmp.path().join("test.7z");
        fs::write(&path, data)?;
        check(&path, hidden, Some(b"hello world"))?;
    }
    Ok(())
}

#[test]
#[ignore = "rars 테스트 자료의 rar15_40/encrypted 폴더가 필요해요"]
fn encrypted_rar() -> Result<()> {
    let base = PathBuf::from(std::env::var_os("ZIPLIT_RAR_FIXTURES").unwrap());
    check(&base.join("header_rar420_password.rar"), true, None)?;
    check(&base.join("per_file_rar300_password.rar"), false, None)
}

#[test]
fn create_protected_zip_round_trip() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let folder = tmp.path().join("자료");
    fs::create_dir(&folder)?;
    let cancel = AtomicBool::new(false);
    let password = " 공백 포함 ";
    let create = |name: &str, method, pass| {
        create_with_options(
            &tmp.path().join(name),
            std::slice::from_ref(&folder),
            method,
            &cancel,
            Performance::default(),
            pass,
            |_, _, _| {},
        )
    };
    assert!(create("empty.zip", Method::Fast, Some(password)).is_err());
    assert!(!tmp.path().join("empty.zip").exists());
    fs::write(folder.join("빈 파일"), [])?;
    let content = vec![42u8; 16 * 1024 * 1024];
    fs::write(folder.join("큰 파일"), &content)?;
    for (name, method) in [("fast.zip", Method::Fast), ("stored.zip", Method::Stored)] {
        let result = create(name, method, Some(password))?;
        let mut zip = open(&result.path)?;
        for (name, expected) in [
            ("자료/빈 파일", &[][..]),
            ("자료/큰 파일", content.as_slice()),
        ] {
            assert!(zip.by_name(name).is_err());
            assert!(zip.by_name_decrypt(name, b"wrong").is_err());
            let mut data = Vec::new();
            zip.by_name_decrypt(name, password.as_bytes())?
                .read_to_end(&mut data)?;
            assert_eq!(data.as_slice(), expected);
        }
    }
    let quick = create_beside(std::slice::from_ref(&folder), &cancel, |_, _, _| {})?;
    assert!(!open(&quick.path)?.by_name("자료/큰 파일")?.encrypted());
    Ok(())
}

#![cfg(windows)]

use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};
use ziplit::archive::{self, Destination, Method, Performance};

fn run(dir: &Path, program: &str, args: &[&str]) -> Result<()> {
    let output = Command::new(program)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("{program} 실행 실패"))?;
    ensure!(
        output.status.success(),
        "{program} 실패 ({}) {} {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

// ZIP 중앙 디렉터리의 WinZip AES 필드에서 공급자와 키 강도를 확인해요.
fn has_aes256_field(mut fields: &[u8]) -> bool {
    while fields.len() >= 4 {
        let id = u16::from_le_bytes([fields[0], fields[1]]);
        let size = usize::from(u16::from_le_bytes([fields[2], fields[3]]));
        let Some(data) = fields.get(4..4 + size) else {
            return false;
        };
        if id == 0x9901 {
            return size == 7 && &data[2..4] == b"AE" && data[4] == 3;
        }
        fields = &fields[4 + size..];
    }
    false
}

fn check_files(source: &Path, output: &Path) -> Result<()> {
    for name in ["한글 문서.txt", "빈 파일.bin"] {
        ensure!(
            fs::read(source.join(name))? == fs::read(output.join(name))?,
            "복원한 내용이 달라요. {name}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "반디집 콘솔과 AES 지원 Windows bsdtar가 필요해요"]
fn aes256_zip_interoperability() -> Result<()> {
    // 외부 명령에는 이 테스트에서만 쓰는 공개 예시 암호를 전달해요.
    const PASS: &str = "Public test-519";
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let source = root.join("자료");
    fs::create_dir(&source)?;
    fs::write(
        source.join("한글 문서.txt"),
        [0, 13, 10, 255, 42].repeat(1000),
    )?;
    fs::write(source.join("빈 파일.bin"), [])?;
    let cancel = AtomicBool::new(false);
    for (method, name) in [(Method::Fast, "fast.zip"), (Method::Stored, "store.zip")] {
        archive::create_with_options(
            &root.join(name),
            std::slice::from_ref(&source),
            method,
            &cancel,
            Performance::default(),
            Some(PASS),
            |_, _, _| {},
        )?;
        let mut archive = zip::ZipArchive::new(fs::File::open(root.join(name))?)?;
        for i in 0..archive.len() {
            let entry = archive.by_index_raw(i)?;
            if !entry.is_dir() {
                ensure!(
                    entry.encrypted() && has_aes256_field(entry.extra_data().as_deref().unwrap_or_default()),
                    "AES-256 필드 누락"
                );
            }
        }
        for (tool, dest) in [("bz.exe", "bz"), ("tar.exe", "tar")] {
            let target = format!("{dest}-{name}");
            fs::create_dir(root.join(&target))?;
            if tool == "bz.exe" {
                run(
                    root,
                    tool,
                    &[
                        "x",
                        "-y",
                        &format!("-p:{PASS}"),
                        &format!("-o:{target}"),
                        name,
                    ],
                )?;
            } else {
                run(
                    root,
                    tool,
                    &["--passphrase", PASS, "-xf", name, "-C", &target],
                )?;
            }
            check_files(&source, &root.join(target).join("자료"))?;
        }
    }
    run(
        root,
        "tar.exe",
        &[
            "--format",
            "zip",
            "--options",
            "zip:encryption=aes256",
            "--passphrase",
            PASS,
            "-cf",
            "external.zip",
            "자료",
        ],
    )?;
    let extract = |pass| {
        archive::extract_configured(
            &root.join("external.zip"),
            &[],
            Destination::Named(root),
            &cancel,
            Performance::default(),
            pass,
            |_, _, _| {},
        )
    };
    ensure!(
        extract(None).is_err() && extract(Some("wrong")).is_err(),
        "암호 검증 실패"
    );
    check_files(&source, &extract(Some(PASS))?.path.join("자료"))
}

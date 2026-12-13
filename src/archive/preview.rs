use super::*;
use serde::Serialize;
use std::{collections::VecDeque, sync::Arc};
use tempfile::TempDir;

const TEXT_LIMIT: u64 = 256 * 1024;
const MEDIA_LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PreviewKind {
    Image,
    Text,
    Pdf,
    Unsupported,
}

pub fn preview_kind(name: &str) -> PreviewKind {
    let ext = Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "avif" | "ico" => PreviewKind::Image,
        "pdf" => PreviewKind::Pdf,
        "txt" | "log" | "md" | "csv" | "tsv" | "json" | "yaml" | "yml" | "toml" | "ini" | "xml"
        | "rs" | "java" | "c" | "cpp" | "h" | "css" | "html" | "js" | "ts" | "py" => {
            PreviewKind::Text
        }
        _ => PreviewKind::Unsupported,
    }
}

pub fn external_allowed(name: &str) -> bool {
    let leaf = name.rsplit(['/', '\\']).next().unwrap_or("");
    if leaf.eq_ignore_ascii_case(".ziplit-copy") || checked_relative(leaf).is_err() {
        return false;
    }
    let Some((_, extension)) = leaf.rsplit_once('.') else {
        return true;
    };
    let ext = extension.to_ascii_lowercase();
    // Windows의 기본 위험 형식과 별도로 설치 프로그램·스크립트·바로가기를 걸러요.
    !matches!(
        ext.as_str(),
        "exe"
            | "com"
            | "scr"
            | "dll"
            | "cpl"
            | "msi"
            | "msp"
            | "msix"
            | "msixbundle"
            | "appx"
            | "appxbundle"
            | "appinstaller"
            | "application"
            | "appref-ms"
            | "reg"
            | "bat"
            | "cmd"
            | "ps1"
            | "psm1"
            | "psd1"
            | "js"
            | "jse"
            | "mjs"
            | "cjs"
            | "vbs"
            | "vbe"
            | "wsf"
            | "wsh"
            | "wsc"
            | "hta"
            | "lnk"
            | "url"
            | "jar"
            | "py"
            | "pyw"
            | "pyz"
            | "sh"
            | "bash"
            | "pl"
            | "rb"
            | "ahk"
            | "scf"
            | "search-ms"
            | "library-ms"
            | "settingcontent-ms"
    ) && !ext.starts_with('{')
}

pub struct PreviewFile {
    _dir: TempDir,
    pub path: PathBuf,
    pub bytes: u64,
}
#[derive(Default)]
pub(super) struct Cache(VecDeque<(usize, Option<u64>, Arc<PreviewFile>)>);

impl Index {
    fn locked_zip_member(&self, ordinal: usize, name: &str) -> Result<Option<&Member>> {
        let m = self
            .members
            .get(ordinal)
            .filter(|m| m.name == name)
            .context("파일 목록이 바뀌었어요. 새로 고침해 주세요.")?;
        if !m.encrypted || self.zip.is_none() {
            return Ok(None);
        }
        checked_relative(name)?;
        ensure!(
            m.regular && !m.directory,
            "일반 파일만 열 수 있어요. 링크·폴더·암호화 항목은 열 수 없어요."
        );
        Ok(Some(m))
    }

    fn decrypt_member(
        &self,
        ordinal: usize,
        member: &Member,
        password: Option<&str>,
        cancel: &AtomicBool,
        output: &mut impl Write,
    ) -> Result<()> {
        check_cancel(cancel)?;
        let password = password.ok_or(PasswordRequired)?;
        let mut zip = self
            .zip
            .as_ref()
            .context("목록을 새로 고쳐 주세요.")?
            .lock()
            .unwrap();
        let entry = zip.by_index_decrypt(ordinal, password.as_bytes())?;
        let n = copy(
            &mut entry.take(member.size.saturating_add(1)),
            output,
            &mut vec![0; BUFFER],
            cancel,
            |_| {},
        )?;
        ensure!(n == member.size, "ZIP의 파일 크기가 기록과 달라요.");
        check_cancel(cancel)
    }

    pub fn preview_bytes(
        &self,
        ordinal: usize,
        name: &str,
        password: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>> {
        let Some(m) = self.locked_zip_member(ordinal, name)? else {
            let file = self.prepare_preview(ordinal, name, false, cancel)?;
            return Ok(fs::read(&file.path)?);
        };
        let kind = preview_kind(name);
        ensure!(
            kind != PreviewKind::Unsupported,
            "이 형식은 앱 안에서 미리 볼 수 없어요."
        );
        ensure!(
            m.size <= MEDIA_LIMIT,
            "64MB를 넘는 파일이에요. 기본 앱에서 열어 주세요."
        );
        // 텍스트도 끝까지 인증한 다음 표시할 부분만 넘겨요. 평문 캐시는 만들지 않아요.
        let mut data = Vec::new();
        self.decrypt_member(ordinal, m, password, cancel, &mut data)?;
        if kind == PreviewKind::Text {
            data.truncate(TEXT_LIMIT as usize);
        }
        Ok(data)
    }

    pub fn copy_for_open(
        &self,
        ordinal: usize,
        name: &str,
        password: Option<&str>,
        dir: &TempDir,
    ) -> Result<(PathBuf, bool)> {
        let relative = checked_relative(name)?;
        ensure!(
            external_allowed(name),
            "이 파일 형식은 기본 앱으로 바로 열 수 없어요. 필요하면 압축 해제를 이용해 주세요."
        );
        let path = dir
            .path()
            .join(relative.file_name().context("파일 이름이 비어 있어요.")?);
        let cancel = AtomicBool::new(false);
        if let Some(m) = self.locked_zip_member(ordinal, name)? {
            self.decrypt_member(ordinal, m, password, &cancel, &mut File::create_new(&path)?)?;
            Ok((path, true))
        } else {
            let file = self.prepare_preview(ordinal, name, true, &cancel)?;
            fs::copy(&file.path, &path)?;
            Ok((path, false))
        }
    }

    pub fn prepare_preview(
        &self,
        ordinal: usize,
        name: &str,
        external: bool,
        cancel: &AtomicBool,
    ) -> Result<Arc<PreviewFile>> {
        let m = self
            .members
            .get(ordinal)
            .filter(|m| m.name == name)
            .context("파일 목록이 바뀌었어요. 새로 고침해 주세요.")?;
        let relative = checked_relative(name)?;
        ensure!(
            m.regular && !m.directory && !m.encrypted,
            "일반 파일만 열 수 있어요. 링크·폴더·암호화 항목은 열 수 없어요."
        );
        let size = if external {
            ensure!(
                external_allowed(name),
                "이 파일 형식은 기본 앱으로 바로 열 수 없어요. 필요하면 압축 해제를 이용해 주세요."
            );
            m.size
        } else {
            match preview_kind(name) {
                PreviewKind::Text => m.size.min(TEXT_LIMIT),
                PreviewKind::Image | PreviewKind::Pdf => {
                    ensure!(
                        m.size <= MEDIA_LIMIT,
                        "64MB를 넘는 파일이에요. 기본 앱에서 열어 주세요."
                    );
                    m.size
                }
                _ => bail!("이 형식은 앱 안에서 미리 볼 수 없어요."),
            }
        };
        let unknown_preview = !external && self.set.reported_size(m.size).is_none();
        let cache_size = (!unknown_preview).then_some(size);
        let mut cache = self.previews.lock().unwrap();
        check_cancel(cancel)?;
        if let Some(i) = cache
            .0
            .iter()
            .position(|(n, len, _)| *n == ordinal && *len == cache_size)
        {
            let hit = cache.0.remove(i).unwrap();
            let file = Arc::clone(&hit.2);
            cache.0.push_front(hit);
            return Ok(file);
        }
        let dir = tempfile::Builder::new().prefix("ziplit-view-").tempdir()?;
        let leaf = relative.file_name().context("파일 이름이 비어 있어요.")?;
        let path = dir.path().join(leaf);
        let mut buf = vec![0; BUFFER];
        if let Some(reader) = &self.zip {
            let mut reader = reader.lock().unwrap();
            let mut entry = reader.by_index(ordinal)?;
            let mut out = File::create_new(&path)?;
            let limit = if size < m.size {
                size
            } else {
                size.saturating_add(1)
            };
            let n = copy(
                &mut (&mut entry).take(limit),
                &mut out,
                &mut buf,
                cancel,
                |_| {},
            )?;
            ensure!(n == size, "ZIP의 파일 크기가 기록과 달라요.");
        } else {
            if !external {
                ensure!(
                    m.size <= MEDIA_LIMIT,
                    "큰 파일이에요. 기본 앱에서 열어 주세요."
                );
            }
            let mut archive = OpenArchive::read_with_password(&self.set, None)?;
            let members = archive.members()?;
            let current = members.get(ordinal).context("목록을 새로 고쳐 주세요.")?;
            ensure!(
                current.name == name
                    && current.size == m.size
                    && current.regular
                    && !current.directory
                    && !current.encrypted,
                "원본이 바뀌었어요. 목록을 새로 고쳐 주세요."
            );
            if let OpenArchive::Spanned(a) = &archive {
                let mut sink = SpanSink {
                    root: dir.path().into(),
                    members: [(ordinal, PathBuf::from(leaf))].into(),
                    cancel,
                    progress: |_, _| {},
                    next_index: 0,
                    current: None,
                    count: 0,
                    bytes: 0,
                };
                a.extract(&mut sink)?;
                ensure!(sink.count == 1, "선택한 파일을 읽을 수 없어요.");
            } else if unknown_preview
                && let OpenArchive::Other(OtherArchive::File(reader), entries) = &mut archive
            {
                let options = unarc_rs::unified::ArchiveOptions::new()
                    .with_verify_crc(true)
                    .with_max_entry_size(Some(MEDIA_LIMIT));
                let data = reader.read_with_options(&entries[ordinal], &options)?;
                check_cancel(cancel)?;
                let count = if matches!(preview_kind(name), PreviewKind::Text) {
                    data.len().min(TEXT_LIMIT as usize)
                } else {
                    data.len()
                };
                File::create_new(&path)?.write_all(&data[..count])?;
            } else {
                let mut out = File::create_new(&path)?;
                archive.copy_member(ordinal, m.size, &mut out, &mut buf, cancel, |_| {})?;
            }
            if size < m.size {
                File::options().write(true).open(&path)?.set_len(size)?;
            }
        }
        check_cancel(cancel)?;
        let bytes = fs::metadata(&path)?.len();
        if !external {
            ensure!(bytes <= MEDIA_LIMIT, "미리보기 크기를 초과했어요.");
        }
        let result = Arc::new(PreviewFile {
            _dir: dir,
            path,
            bytes,
        });
        cache
            .0
            .push_front((ordinal, cache_size, Arc::clone(&result)));
        while cache.0.len() > 1
            && (cache.0.len() > 8
                || cache
                    .0
                    .iter()
                    .map(|(_, _, f)| f.bytes as u128)
                    .sum::<u128>()
                    > 128 * 1024 * 1024)
        {
            cache.0.pop_back();
        }
        Ok(result)
    }
}

#[cfg(test)]
#[test]
fn protected_preview_and_external_copy() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sample.zip");
    let mut writer = ZipWriter::new(File::create(&path)?);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .with_aes_encryption(zip::AesMode::Aes256, "문서");
    writer.start_file("stop.exe", opts)?;
    writer.write_all(b"blocked")?;
    writer.start_file("note.txt", opts)?;
    writer.write_all(&vec![42; TEXT_LIMIT as usize + 10])?;
    writer.finish()?;
    let cancel = AtomicBool::new(false);
    {
        let index = Index::read(&path)?;
        let read = |pass: Option<&str>| index.preview_bytes(1, "note.txt", pass, &cancel);
        assert!(read(None).unwrap_err().is::<PasswordRequired>());
        assert!(read(Some("wrong")).is_err());
        assert_eq!(read(Some("문서"))?, vec![42; TEXT_LIMIT as usize]);
        assert!(read(None).unwrap_err().is::<PasswordRequired>());
        assert!(index.previews.lock().unwrap().0.is_empty());
        let tmp = tempfile::tempdir()?;
        assert!(
            index
                .copy_for_open(0, "stop.exe", Some("문서"), &tmp)
                .is_err()
        );
        let (copy, protected) = index.copy_for_open(1, "note.txt", Some("문서"), &tmp)?;
        assert!(protected);
        assert_eq!(fs::metadata(&copy)?.len(), TEXT_LIMIT + 10);
        drop(tmp);
        assert!(!copy.exists());
        assert!(
            index
                .preview_bytes(1, "note.txt", Some("문서"), &AtomicBool::new(true))
                .is_err()
        );
    }
    let mut data = fs::read(&path)?;
    let central = data.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    data[central - 1] ^= 1;
    fs::write(&path, data)?;
    assert!(
        Index::read(&path)?
            .preview_bytes(1, "note.txt", Some("문서"), &cancel)
            .is_err()
    );
    Ok(())
}

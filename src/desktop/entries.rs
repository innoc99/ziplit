use super::*;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{fs, io};
use tauri::ipc::Response;

pub(super) fn item(i: &archive::Item) -> Entry {
    Entry {
        ordinal: i.ordinal,
        view: i.ordinal.map(|_| archive::preview_kind(&i.name)),
        external: i.ordinal.is_some() && archive::external_allowed(&i.name) && can_open(&i.name),
        name: i.name.clone(),
        target: i.path.clone(),
        directory: i.directory,
        archive: false,
        size: i.size,
        packed: i.packed,
        modified: i.modified.and_then(date_label),
    }
}

#[tauri::command]
pub(super) async fn archive_entries(
    app: AppHandle,
    source: PathBuf,
    folder: String,
) -> Result<Vec<Entry>, String> {
    let index =
        preview::current_index(&app.state::<Desktop>(), &source).map_err(crate::messages::error)?;
    tauri::async_runtime::spawn_blocking(move || index.descendants(&folder).map(item).collect())
        .await
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
#[tauri::command]
pub(super) fn normalize_zip_filename(source: PathBuf) -> Result<PathBuf, String> {
    rename_zip_leaf(&source).map_err(crate::messages::error)
}

#[cfg(windows)]
fn rename_zip_leaf(source: &Path) -> Result<PathBuf> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    ensure!(
        source.is_absolute()
            && source
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
            && fs::symlink_metadata(source)?.file_type().is_file()
            && ziplit::formats::ArchiveSet::identify(source)?.plain_zip(),
        "단일 ZIP에서만 편집할 수 있어요."
    );
    let leaf = source.file_name().context("파일 이름이 비어 있어요.")?;
    let corrected = archive::normalized_leaf(leaf);
    ensure!(corrected != leaf, "이름이 이미 같아요.");
    let target = source.with_file_name(corrected);
    ensure!(
        !target.with_extension("z01").try_exists()? && !target.try_exists()?,
        "같은 이름의 파일이 있어요."
    );
    fn wide(path: &Path) -> Result<Vec<u16>> {
        let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
        ensure!(!name.contains(&0), "파일 이름을 확인할 수 없어요.");
        name.push(0);
        Ok(name)
    }
    let from = wide(source)?;
    let to = wide(&target)?;
    // MoveFileW는 확인 직후 대상이 생겨도 덮어쓰지 않아요.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(target)
}

#[derive(Serialize)]
pub(super) struct Properties {
    format: String,
    files: usize,
    folders: usize,
    bytes: Option<u64>,
    packed: Option<u64>,
    encrypted: bool,
    comment: Option<String>,
}
#[tauri::command]
pub(super) fn archive_properties(
    state: State<'_, Desktop>,
    source: PathBuf,
) -> Result<Properties, String> {
    let run = || -> Result<_> {
        let index = preview::current_index(&state, &source)?;
        let (files, folders, bytes, encrypted) = index.counts();
        let set = ziplit::formats::ArchiveSet::identify(&source)?;
        let packed = if set.tracks_all_sources() {
            Some(
                set.sources()
                    .iter()
                    .try_fold(0u64, |n, p| -> Result<_> { Ok(n + fs::metadata(p)?.len()) })?,
            )
        } else {
            None
        };
        Ok(Properties {
            format: index.format_label(),
            files,
            folders,
            bytes,
            packed,
            encrypted,
            comment: index.comment(),
        })
    };
    run().map_err(crate::messages::error)
}

#[tauri::command]
pub(super) async fn thumbnail(
    app: AppHandle,
    source: PathBuf,
    member: String,
    ordinal: usize,
) -> Result<Response, String> {
    let index =
        preview::current_index(&app.state::<Desktop>(), &source).map_err(crate::messages::error)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<Response> {
        ensure!(
            matches!(archive::preview_kind(&member), archive::PreviewKind::Image),
            "이미지 파일을 선택해 주세요."
        );
        let bytes = index.preview_bytes(ordinal, &member, None, &AtomicBool::new(false))?;
        Ok(Response::new(bytes))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(archive_error)
}

pub(super) fn digest(p: &Path) -> Result<String> {
    use std::fmt::Write as _;
    let meta = fs::symlink_metadata(p)?;
    #[cfg(windows)]
    use std::os::windows::fs::MetadataExt;
    #[cfg(windows)]
    ensure!(
        meta.is_file()
            && meta.file_attributes()
                & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                == 0,
        "일반 파일이나 폴더를 선택해 주세요."
    );
    #[cfg(target_os = "macos")]
    ensure!(meta.is_file(), "일반 파일이나 폴더를 선택해 주세요.");
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(p)?, &mut hash)?;
    let mut value = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(value, "{byte:02x}")?;
    }
    Ok(value)
}
#[derive(Clone)]
pub(super) struct OpenCopy {
    pub source: PathBuf,
    pub path: PathBuf,
    pub member: String,
    pub revision: String,
    pub digest: String,
}
#[derive(Serialize)]
pub(super) struct Change {
    member: String,
    digest: String,
    token: String,
}
#[tauri::command]
pub(super) async fn external_changes(
    app: AppHandle,
    source: PathBuf,
) -> Result<Vec<Change>, String> {
    let copies = app.state::<Desktop>().copies.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || {
        copies
            .into_iter()
            .filter(|(_, c)| c.source == source)
            .filter_map(|(token, c)| {
                let current = digest(&c.path).ok()?;
                (current != c.digest).then_some(Change {
                    member: c.member,
                    digest: current,
                    token,
                })
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}
#[derive(serde::Deserialize)]
pub(super) struct Apply {
    token: String,
    digest: String,
}
pub(super) fn apply_copy(
    state: &Desktop,
    source: &Path,
    apply: &Apply,
    password: Option<&str>,
    cancel: &AtomicBool,
    progress: impl FnMut(usize, u64, u8),
) -> Result<archive::Summary> {
    let copy = state
        .copies
        .lock()
        .unwrap()
        .get(&apply.token)
        .cloned()
        .filter(|c| c.source == source)
        .context("외부 수정본을 찾을 수 없어요.")?;
    let snapshot = tempfile::NamedTempFile::new()?;
    fs::copy(&copy.path, snapshot.path())?;
    ensure!(
        digest(snapshot.path())? == apply.digest,
        "외부 수정본이 다시 바뀌었어요."
    );
    let mut expected = copy.revision.clone();
    if archive::edit::revision(source)? != expected {
        // 다른 항목만 편집된 동안에도 이 문서의 원래 내용이 같은지 대조해요.
        let index = Index::read_with_password(source, password)?;
        let parent = copy.member.rsplit_once('/').map_or("", |(p, _)| p);
        let ordinal = index
            .children(parent)
            .iter()
            .find(|r| r.path == copy.member)
            .and_then(|r| r.ordinal);
        let conflict = || {
            anyhow::anyhow!(
                "압축 안의 원본이 바뀌었어요. 수정본 위치: {}",
                copy.path.display()
            )
        };
        let scratch = tempfile::tempdir()?;
        let (original, _) = index.copy_for_open(
            ordinal.ok_or_else(conflict)?,
            &copy.member,
            password,
            &scratch,
        )?;
        if digest(&original)? != copy.digest {
            return Err(conflict());
        }
        expected = index.revision.clone();
    }
    let action = archive::edit::Edit::Replace {
        member: copy.member,
        file: snapshot.path().to_owned(),
    };
    let summary = archive::edit::edit_zip(source, &expected, &action, password, cancel, progress)?;
    if let Some(entry) = state.copies.lock().unwrap().get_mut(&apply.token) {
        // 다음 저장 때에는 방금 반영한 내용과 ZIP 안의 문서를 다시 대조해요.
        entry.revision.clear();
        entry.digest = apply.digest.clone();
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn rename_decomposed_zip_keeps_original_on_collision() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("2026 김_1020.zip");
        let target = temp.path().join("2026 김_1020.zip");
        fs::write(&source, b"original")?;
        fs::write(&target, b"other")?;
        assert!(rename_zip_leaf(&source).is_err());
        assert_eq!(fs::read(&target)?, b"other");
        fs::remove_file(&target)?;
        assert_eq!(rename_zip_leaf(&source)?, target);
        assert_eq!(fs::read(&target)?, b"original");
        assert!(!source.exists());
        Ok(())
    }

    #[test]
    fn only_confirmed_external_bytes_replace_the_opened_member() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let doc = temp.path().join("doc.txt");
        let source = temp.path().join("source.zip");
        fs::write(&doc, b"original")?;
        let cancel = AtomicBool::new(false);
        archive::create_with_options(
            &source,
            std::slice::from_ref(&doc),
            Method::Fast,
            &cancel,
            Default::default(),
            None,
            |_, _, _| {},
        )?;
        let state = Desktop::default();
        let index = Arc::new(Index::read(&source)?);
        *state.index.lock().unwrap() = Some((source.clone(), index.clone()));
        state.copies.lock().unwrap().insert(
            "watch".into(),
            OpenCopy {
                source: source.clone(),
                path: doc.clone(),
                member: "doc.txt".into(),
                revision: index.revision.clone(),
                digest: digest(&doc)?,
            },
        );
        fs::write(&doc, b"first edit")?;
        let original = fs::read(&source)?;
        let mut confirmation = Apply {
            token: "watch".into(),
            digest: digest(&doc)?,
        };
        fs::write(&doc, b"second edit")?;
        assert!(apply_copy(&state, &source, &confirmation, None, &cancel, |_, _, _| {}).is_err());
        assert_eq!(fs::read(&source)?, original);
        archive::edit::edit_zip(
            &source,
            &archive::edit::revision(&source)?,
            &archive::edit::Edit::Comment {
                text: "보존".into(),
            },
            None,
            &cancel,
            |_, _, _| {},
        )?;
        confirmation.digest = digest(&doc)?;
        apply_copy(&state, &source, &confirmation, None, &cancel, |_, _, _| {})?;
        let latest = Index::read(&source)?;
        assert_eq!(latest.comment().as_deref(), Some("보존"));
        assert_eq!(
            latest.preview_bytes(0, "doc.txt", None, &cancel)?,
            b"second edit"
        );
        assert_eq!(
            state.copies.lock().unwrap()["watch"].digest,
            confirmation.digest
        );
        let other = temp.path().join("other.txt");
        fs::write(&other, b"other editor")?;
        archive::edit::edit_zip(
            &source,
            &latest.revision,
            &archive::edit::Edit::Replace {
                member: "doc.txt".into(),
                file: other,
            },
            None,
            &cancel,
            |_, _, _| {},
        )?;
        fs::write(&doc, b"third edit")?;
        confirmation.digest = digest(&doc)?;
        let changed = fs::read(&source)?;
        assert!(apply_copy(&state, &source, &confirmation, None, &cancel, |_, _, _| {}).is_err());
        assert_eq!(fs::read(&source)?, changed);
        Ok(())
    }
}

fn can_open(_name: &str) -> bool {
    #[cfg(windows)]
    {
        true
    }
    #[cfg(target_os = "macos")]
    {
        crate::macos::document_allowed(Path::new(_name))
    }
}

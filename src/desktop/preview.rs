use super::*;
use anyhow::{Context, Result, ensure};
use std::fs;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use tauri::ipc::Response;

pub(super) fn current_index(state: &Desktop, source: &Path) -> Result<Arc<Index>> {
    state
        .index
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(p, _)| p == source)
        .map(|(_, index)| Arc::clone(index))
        .context("현재 열린 압축 파일에서 선택해 주세요.")
}

#[tauri::command]
pub(super) async fn preview_entry(
    app: AppHandle,
    source: PathBuf,
    member: String,
    ordinal: usize,
    password: Option<String>,
    request: u32,
) -> Result<Response, String> {
    let state = app.state::<Desktop>();
    let index = current_index(&state, &source).map_err(crate::messages::error)?;
    let cancel = Arc::new(AtomicBool::new(false));
    if let Some((_, old)) = state
        .preview_request
        .lock()
        .unwrap()
        .replace((request, cancel.clone()))
    {
        old.store(true, Ordering::Relaxed);
    }
    let result = tauri::async_runtime::spawn_blocking(move || -> Result<Response> {
        let bytes = index.preview_bytes(ordinal, &member, password.as_deref(), &cancel)?;
        ensure!(!cancel.load(Ordering::Relaxed), "선택이 바뀌었어요.");
        Ok(Response::new(bytes))
    })
    .await;
    let mut active = state.preview_request.lock().unwrap();
    if active.as_ref().is_some_and(|(id, _)| *id == request) {
        active.take();
    }
    result.map_err(|e| e.to_string())?.map_err(archive_error)
}

#[tauri::command]
pub(super) fn cancel_preview(state: State<'_, Desktop>, request: u32) {
    if let Some((id, cancel)) = state.preview_request.lock().unwrap().as_ref()
        && *id == request
    {
        cancel.store(true, Ordering::Relaxed);
    }
}

// 외부 앱이 ZipLit 종료 뒤에도 읽을 수 있게 별도 복사본을 둔다.
fn prune_copies(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        if !e.file_name().to_string_lossy().starts_with("open-") {
            continue;
        }
        prune_copy(&path, true);
    }
}

pub(super) fn clear_protected(state: &Desktop) {
    for path in state.protected_copies.lock().unwrap().drain(..) {
        prune_copy(&path, false);
    }
}

// 잠긴 복사본은 표식을 유지해 다음 정리 때 다시 시도해요.
fn prune_copy(path: &Path, expired_only: bool) {
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return;
    };
    #[cfg(windows)]
    use std::os::windows::fs::MetadataExt;
    #[cfg(windows)]
    let special = |m: &fs::Metadata| m.file_attributes() & 0x400 != 0;
    #[cfg(target_os = "macos")]
    let special = |m: &fs::Metadata| m.file_type().is_symlink();
    if !meta.is_dir()
        || special(&meta)
        || expired_only
            && !meta
                .modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() > 7 * 86400)
    {
        return;
    }
    let marker = path.join(".ziplit-copy");
    let Ok(name) = fs::read_to_string(&marker) else {
        return;
    };
    if Path::new(&name).file_name().and_then(|n| n.to_str()) != Some(&name)
        || !archive::external_allowed(&name)
    {
        return;
    }
    let copy = path.join(name);
    if let Ok(meta) = fs::symlink_metadata(&copy) {
        if !meta.is_file()
            || special(&meta)
            || expired_only
                && !meta
                    .modified()
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age.as_secs() > 7 * 86400)
        {
            return;
        }
        if fs::remove_file(&copy).is_err() {
            return;
        }
    }
    let _ = fs::remove_file(marker);
    let _ = fs::remove_dir(path);
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) enum OpenResult {
    Opened,
    Cancelled,
    ExtractOnly,
}

#[cfg(windows)]
fn requires_extraction(path: &Path, wide: &[u16]) -> bool {
    use windows_sys::Win32::UI::Shell::AssocIsDangerous;
    if let Some(ext) = path.extension() {
        let association: Vec<u16> = std::iter::once(b'.' as u16)
            .chain(ext.encode_wide())
            .chain([0])
            .collect();
        if unsafe { AssocIsDangerous(association.as_ptr()) } != 0 {
            return true;
        }
    }
    let mut binary_type = 0;
    unsafe {
        windows_sys::Win32::Storage::FileSystem::GetBinaryTypeW(wide.as_ptr(), &mut binary_type)
            != 0
    }
}

#[cfg(windows)]
fn launch_document(path: &Path, wide: &[u16]) -> Result<OpenResult> {
    use windows_sys::Win32::UI::{
        Shell::{OAIF_EXEC, OPENASINFO, SE_ERR_NOASSOC, SHOpenWithDialog, ShellExecuteW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    };
    if requires_extraction(path, wide) {
        return Ok(OpenResult::ExtractOnly);
    }
    let code = if path.extension().is_none() {
        SE_ERR_NOASSOC as isize
    } else {
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                // 글꼴처럼 기본 동작 이름이 preview인 형식도 탐색기의 연결을 따라요.
                std::ptr::null(),
                wide.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            ) as isize
        }
    };
    if code == SE_ERR_NOASSOC as isize {
        let options = OPENASINFO {
            pcszFile: wide.as_ptr(),
            pcszClass: std::ptr::null(),
            oaifInFlags: OAIF_EXEC,
        };
        let hr = unsafe { SHOpenWithDialog(std::ptr::null_mut(), &options) };
        if hr == 0x800704C7u32 as i32 || hr == windows_sys::Win32::Foundation::E_ABORT {
            return Ok(OpenResult::Cancelled);
        }
        ensure!(hr >= 0, "연결 프로그램 선택 창을 열 수 없어요. ({hr:#x})");
    } else {
        ensure!(code > 32, "기본 앱으로 열 수 없어요. ({code})");
    }
    Ok(OpenResult::Opened)
}

#[tauri::command]
pub(super) async fn open_entry(
    app: AppHandle,
    source: PathBuf,
    member: String,
    ordinal: usize,
    password: Option<String>,
) -> Result<OpenResult, String> {
    let index = current_index(&app.state::<Desktop>(), &source).map_err(crate::messages::error)?;
    let root = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("opened-members");
    tauri::async_runtime::spawn_blocking(move || -> Result<OpenResult> {
        fs::create_dir_all(&root)?;
        static PRUNE: std::sync::Once = std::sync::Once::new();
        PRUNE.call_once(|| prune_copies(&root));
        let dir = tempfile::Builder::new().prefix("open-").tempdir_in(&root)?;
        let (path, protected) = index.copy_for_open(ordinal, &member, password.as_deref(), &dir)?;
        fs::write(
            dir.path().join(".ziplit-copy"),
            path.file_name().unwrap().to_string_lossy().as_bytes(),
        )?;
        let tracking = if index.editable() {
            Some(entries::OpenCopy {
                source,
                member,
                revision: index.revision.clone(),
                path: path.clone(),
                digest: entries::digest(&path)?,
            })
        } else {
            None
        };
        #[cfg(windows)]
        let result = {
            let mut zone = path.as_os_str().to_owned();
            zone.push(":Zone.Identifier");
            fs::write(&zone, b"[ZoneTransfer]\r\nZoneId=3\r\n")?;
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            use windows_sys::Win32::System::Com::{
                COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
            };
            let com = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
            ensure!(
                com >= 0 || com == windows_sys::Win32::Foundation::RPC_E_CHANGED_MODE,
                "Windows 연결 프로그램을 준비할 수 없어요. ({com:#x})"
            );
            let launched = launch_document(&path, &wide);
            if com >= 0 {
                unsafe { CoUninitialize() };
            }
            launched?
        };

        #[cfg(target_os = "macos")]
        let result = if crate::macos::open_document(&path)? {
            OpenResult::Opened
        } else {
            OpenResult::ExtractOnly
        };
        if result == OpenResult::Opened {
            if let Some(copy) = tracking {
                let token = dir
                    .path()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                app.state::<Desktop>()
                    .copies
                    .lock()
                    .unwrap()
                    .insert(token, copy);
            }
            if protected {
                app.state::<Desktop>()
                    .protected_copies
                    .lock()
                    .unwrap()
                    .push(dir.keep());
            } else {
                let _retained = dir.keep();
            }
        }
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(archive_error)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn windows_checks_only_the_selected_file_before_launch() {
        let dir = tempfile::tempdir().unwrap();
        for (name, expected) in [
            ("글꼴.ttf", false),
            ("자료.ziplitunknown", false),
            ("도구.lnk", true),
        ] {
            let path = dir.path().join(name);
            fs::write(&path, b"fixture").unwrap();
            let wide = path
                .as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>();
            assert_eq!(requires_extraction(&path, &wide), expected, "{name}");
        }
    }
}

#[cfg(windows)]
#[test]
fn protected_cleanup_only_removes_marked_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    for name in [".ziplit-copy", "note.txt", "extra.txt"] {
        fs::write(path.join(name), b"note.txt").unwrap();
    }
    prune_copy(path, true);
    assert!(path.join("note.txt").exists());
    prune_copy(path, false);
    assert!(!path.join("note.txt").exists());
    assert!(path.join("extra.txt").exists());
}

use super::*;
use anyhow::{Context, Result, ensure};
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use tempfile::TempDir;
#[cfg(windows)]
use windows::{
    Win32::{
        System::{Com::IDataObject, Ole::DROPEFFECT_COPY},
        UI::Shell::{
            BHID_DataObject, Common::ITEMIDLIST, IDataObjectAsyncCapability, ILCreateFromPathW,
            ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
        },
    },
    core::{Interface, PCWSTR},
};

pub(super) struct Prepared {
    id: String,
    _folder: TempDir,
    paths: Vec<PathBuf>,
}

fn stage(
    source: &Path,
    folder: &str,
    items: &[String],
    password: Option<&str>,
    cancel: &AtomicBool,
) -> Result<Prepared> {
    ensure!(
        source.is_absolute() && !items.is_empty(),
        "압축 파일에서 꺼낼 항목을 선택해 주세요."
    );
    let index = Index::read_with_password(source, password)?;
    let visible: std::collections::HashSet<_> =
        index.descendants(folder).map(|r| r.path.as_str()).collect();
    ensure!(
        items.iter().all(|p| visible.contains(p.as_str())),
        "현재 폴더의 항목을 선택해 주세요."
    );
    let temp = tempfile::tempdir()?;
    let result = archive::extract_configured(
        source,
        items,
        Destination::Named(temp.path()),
        cancel,
        Default::default(),
        password,
        |_, _, _| {},
    )?;
    let root = result.path.canonicalize()?;
    let mut paths = Vec::new();
    for item in items {
        let path = root.join(item).canonicalize()?;
        ensure!(
            path.starts_with(&root) && path != root,
            "꺼낼 파일을 찾을 수 없어요."
        );
        paths.push(path);
    }
    Ok(Prepared {
        id: String::new(),
        _folder: temp,
        paths,
    })
}

#[tauri::command]
pub(super) async fn prepare_drag(
    app: AppHandle,
    source: PathBuf,
    folder: String,
    items: Vec<String>,
    password: Option<String>,
    id: String,
) -> Result<(), String> {
    let state = app.state::<Desktop>();
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut job = state.job.lock().unwrap();
        if job.is_some() {
            return Err(crate::messages::t("다른 작업이 진행 중이에요.").into());
        }
        *job = Some(cancel.clone());
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        stage(&source, &folder, &items, password.as_deref(), &cancel)
    })
    .await;
    *state.job.lock().unwrap() = None;
    let mut prepared = result.map_err(|e| e.to_string())?.map_err(archive_error)?;
    prepared.id = id;
    *state.prepared_drag.lock().unwrap() = Some(prepared);
    Ok(())
}

#[tauri::command]
pub(super) fn discard_drag(state: State<'_, Desktop>, id: String) {
    let mut slot = state.prepared_drag.lock().unwrap();
    if slot.as_ref().is_some_and(|p| p.id == id) {
        slot.take();
    }
}

#[cfg(windows)]
struct Pidl(*mut ITEMIDLIST);
#[cfg(windows)]
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0)) };
    }
}

#[cfg(windows)]
fn shell_data(paths: &[PathBuf]) -> Result<IDataObject> {
    let mut ids = Vec::new();
    for path in paths {
        // Shell 파서는 일반 드라이브·UNC 표기를 받아요.
        let path = path.to_string_lossy();
        let path = if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else {
            path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
        };
        let wide = std::ffi::OsStr::new(&path)
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        let id = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
        ensure!(!id.is_null(), "꺼낼 파일을 찾을 수 없어요.");
        ids.push(Pidl(id));
    }
    let pointers: Vec<_> = ids.iter().map(|id| id.0.cast_const()).collect();
    let data: IDataObject = unsafe {
        SHCreateShellItemArrayFromIDLists(&pointers)?.BindToHandler(None, &BHID_DataObject)?
    };
    if let Ok(mode) = data.cast::<IDataObjectAsyncCapability>() {
        unsafe { mode.SetAsyncMode(false)? };
    }
    Ok(data)
}

// 동기 Tauri 명령은 OLE가 초기화된 창 스레드에서 드래그 루프를 실행해요.
#[cfg(windows)]
#[tauri::command]
pub(super) fn start_drag(
    window: tauri::WebviewWindow,
    state: State<'_, Desktop>,
    id: String,
) -> Result<&'static str, String> {
    let mut slot = state.prepared_drag.lock().unwrap();
    if !slot.as_ref().is_some_and(|p| p.id == id) {
        return Err(crate::messages::t("꺼낼 파일을 찾을 수 없어요.").into());
    }
    if unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1) } >= 0 {
        return Ok("ready");
    }
    let prepared = slot.take().unwrap();
    drop(slot);
    let run = || -> Result<_> {
        let data = shell_data(&prepared.paths)?;
        let effect = unsafe { SHDoDragDrop(Some(window.hwnd()?), &data, None, DROPEFFECT_COPY) }
            .context("탐색기로 복사하지 못했어요.")?;
        Ok(if effect == DROPEFFECT_COPY {
            "copied"
        } else {
            "cancelled"
        })
    };
    run().map_err(crate::messages::error)
}

#[cfg(target_os = "macos")]
#[tauri::command]
pub(super) fn start_drag(state: State<'_, Desktop>, id: String) -> Result<&'static str, String> {
    let mut slot = state.prepared_drag.lock().unwrap();
    let prepared = slot
        .take()
        .filter(|p| p.id == id)
        .ok_or_else(|| crate::messages::t("꺼낼 파일을 찾을 수 없어요.").to_owned())?;
    let paths = prepared.paths.clone();
    match crate::macos::begin_drag(&paths, prepared).map_err(crate::messages::error)? {
        Some(p) => {
            *slot = Some(p);
            Ok("ready")
        }
        None => Ok("started"),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;
    use windows::Win32::System::{
        Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
        Ole::{CF_HDROP, OleInitialize, OleUninitialize},
    };

    #[test]
    fn shell_offers_selected_nested_file_and_folder() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let data = scratch.path().join("폴더");
        fs::create_dir_all(data.join("하위"))?;
        fs::write(data.join("하위/안.txt"), b"inside")?;
        fs::write(data.join("문서.txt"), b"document")?;
        let archive = scratch.path().join("test.zip");
        let cancel = AtomicBool::new(false);
        archive::create_with_options(
            &archive,
            &[data],
            Method::Fast,
            &cancel,
            Default::default(),
            Some("test"),
            |_, _, _| {},
        )?;
        let selected = ["폴더/문서.txt".into(), "폴더/하위".into()];
        let prepared = stage(&archive, "폴더", &selected, Some("test"), &cancel)?;
        assert_eq!(fs::read(&prepared.paths[0])?, b"document");
        assert_eq!(fs::read(prepared.paths[1].join("안.txt"))?, b"inside");
        unsafe {
            OleInitialize(None)?;
        }
        let result = shell_data(&prepared.paths).and_then(|data| unsafe {
            let format = FORMATETC {
                cfFormat: CF_HDROP.0,
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
                ..Default::default()
            };
            data.QueryGetData(&format).ok()?;
            Ok(())
        });
        unsafe {
            OleUninitialize();
        }
        result
    }
}

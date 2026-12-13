use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde::Serialize;
mod preview;
use tauri::{AppHandle, Emitter, Manager, State};
use ziplit::{
    archive::{self, Destination, Index, Method},
    browser::{Location, Row, Target},
    format_name::format,
};

#[derive(Default)]
struct Desktop {
    protected_copies: Mutex<Vec<PathBuf>>,
    startup: Option<PathBuf>,
    index: Mutex<Option<(PathBuf, Arc<Index>)>>,
    job: Mutex<Option<Arc<AtomicBool>>>,
    preview_request: Mutex<Option<(u32, Arc<AtomicBool>)>>,
}

#[derive(Serialize)]
struct Entry {
    ordinal: Option<usize>,
    view: Option<archive::PreviewKind>,
    external: bool,
    name: String,
    target: String,
    directory: bool,
    archive: bool,
    size: Option<u64>,
    packed: Option<u64>,
    modified: Option<String>,
}

#[derive(Serialize)]
struct Listing {
    path: PathBuf,
    parent: Option<PathBuf>,
    member: String,
    archive: bool,
    rows: Vec<Entry>,
}

#[tauri::command]
fn build_timestamp() -> &'static str {
    env!("ZIPLIT_BUILT_AT")
}

#[tauri::command]
fn initial_path(state: State<'_, Desktop>) -> Option<PathBuf> {
    state.startup.clone()
}

#[tauri::command]
async fn browse(
    app: AppHandle,
    path: Option<PathBuf>,
    place: Option<String>,
    member: String,
    refresh: bool,
    password: Option<String>,
) -> Result<Listing, String> {
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Listing> {
        let state = app.state::<Desktop>();
        let path = match place.as_deref() {
            Some("home" | "downloads") => app.path().download_dir()?,
            Some("documents") => app.path().document_dir()?,
            _ => path.ok_or_else(|| anyhow::anyhow!("경로를 입력해 주세요."))?,
        };
        anyhow::ensure!(path.is_absolute(), "전체 경로를 입력해 주세요.");
        let is_archive = !path.is_dir();
        let mut rows = if is_archive {
            let cached = state
                .index
                .lock()
                .unwrap()
                .as_ref()
                .filter(|(p, _)| p == &path && !refresh)
                .map(|(_, i)| Arc::clone(i));
            let index = if let Some(index) = cached {
                index
            } else {
                let index = Arc::new(Index::read_with_password(&path, password.as_deref())?);
                *state.index.lock().unwrap() = Some((path.clone(), Arc::clone(&index)));
                index
            };
            index
                .children(&member)
                .iter()
                .map(|i| Entry {
                    ordinal: i.ordinal,
                    view: i.ordinal.map(|_| archive::preview_kind(&i.name)),
                    external: i.ordinal.is_some() && archive::external_allowed(&i.name),
                    name: i.name.clone(),
                    target: i.path.clone(),
                    directory: i.directory,
                    archive: false,
                    size: i.size,
                    packed: i.packed,
                    modified: i.modified.and_then(super::app::date_label),
                })
                .collect::<Vec<_>>()
        } else {
            let rows = Location::Local(path.clone()).rows()?;
            rows.into_iter()
                .filter_map(
                    |Row {
                         name,
                         target,
                         directory,
                         size,
                         packed,
                         modified,
                     }| {
                        let Target::Local(target) = target else {
                            return None;
                        };
                        let archive = !directory && format(&target).is_some();
                        Some(Entry {
                            ordinal: None,
                            view: None,
                            external: false,
                            name,
                            target: target.to_string_lossy().into_owned(),
                            directory,
                            archive,
                            size,
                            packed,
                            modified: modified.and_then(super::app::date_label),
                        })
                    },
                )
                .collect()
        };
        if place.as_deref() == Some("home") {
            rows.retain(|r| r.archive);
        }
        Ok(Listing {
            parent: path.parent().map(Path::to_path_buf),
            path,
            member,
            archive: is_archive,
            rows,
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(archive_error)
}

#[derive(Serialize, Clone)]
struct Progress {
    percent: u8,
    files: usize,
    bytes: u64,
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct JobOptions {
    password: Option<String>,
    stored: bool,
    reveal: bool,
    performance: archive::Performance,
}

#[tauri::command]
async fn perform_job(
    app: AppHandle,
    kind: String,
    source: Option<PathBuf>,
    destination: PathBuf,
    items: Vec<String>,
    options: Option<JobOptions>,
) -> Result<PathBuf, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<Desktop>();
        let mut job = state.job.lock().unwrap();
        if job.is_some() {
            return Err(crate::messages::t("다른 작업이 진행 중이에요.").into());
        }
        *job = Some(cancel.clone());
    }
    let handle = app.clone();
    let result = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<PathBuf> {
        anyhow::ensure!(destination.is_absolute(), "저장 위치를 확인해 주세요.");
        let mut last = Instant::now();
        let progress = move |files, bytes, percent| {
            if percent == 100 || last.elapsed() >= Duration::from_millis(80) {
                let _ = handle.emit(
                    "archive-progress",
                    Progress {
                        files,
                        bytes,
                        percent,
                    },
                );
                last = Instant::now();
            }
        };
        let options = options.unwrap_or_default();
        let summary = match kind.as_str() {
            "create" => archive::create_with_options(
                &destination,
                &items.into_iter().map(PathBuf::from).collect::<Vec<_>>(),
                if options.stored {
                    Method::Stored
                } else {
                    Method::Fast
                },
                &cancel,
                options.performance,
                options.password.as_deref(),
                progress,
            )?,
            "extract" => archive::extract_configured(
                source
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("압축 파일을 선택해 주세요."))?,
                &items,
                Destination::Named(&destination),
                &cancel,
                options.performance,
                options.password.as_deref(),
                progress,
            )?,
            _ => anyhow::bail!("알 수 없는 작업이에요."),
        };
        if options.reveal && kind == "extract" && summary.path.is_dir() {
            // 폴더 열기 실패가 완료된 압축 풀기를 실패로 바꾸지 않아요.
            if let Some(root) = std::env::var_os("SystemRoot") {
                let _ = std::process::Command::new(PathBuf::from(root).join("explorer.exe"))
                    .arg(&summary.path)
                    .spawn();
            }
        }
        Ok(summary.path)
    })
    .await;
    *app.state::<Desktop>().job.lock().unwrap() = None;
    result.map_err(|e| e.to_string())?.map_err(archive_error)
}

fn archive_error(e: anyhow::Error) -> String {
    if e.is::<archive::PasswordRequired>() {
        return "ZIP_PASSWORD_REQUIRED".into();
    }
    if archive::invalid_password(&e) {
        return "ZIP_PASSWORD_INVALID".into();
    }
    crate::messages::error(e)
}

#[tauri::command]
fn cancel_job(state: State<'_, Desktop>) {
    if let Some(job) = &*state.job.lock().unwrap() {
        job.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
fn archive_extensions() -> Vec<&'static str> {
    ziplit::format_name::EXTENSIONS
        .iter()
        .flat_map(|(_, group)| group.iter().copied())
        .chain(ziplit::formats::ALZ_PART_FILTERS.iter().copied())
        .chain(["001", "z01", "r00"])
        .collect()
}

#[tauri::command]
fn drop_opens(path: &Path, home: bool) -> bool {
    if path.is_dir() {
        !home
    } else {
        format(path).is_some()
    }
}

#[tauri::command]
fn language_settings() -> (String, String) {
    (crate::language::preference(), crate::language::current())
}

#[tauri::command]
fn set_language(code: String) -> Result<(String, String), String> {
    crate::language::save(&code)?;
    Ok(language_settings())
}

pub fn run(startup: Option<PathBuf>) {
    tauri::Builder::default()
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                crate::app::set_window_icons(window.hwnd()?.0);
            }
            Ok(())
        })
        .manage(Desktop {
            startup,
            ..Default::default()
        })
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            language_settings,
            set_language,
            build_timestamp,
            initial_path,
            browse,
            drop_opens,
            archive_extensions,
            perform_job,
            preview::preview_entry,
            preview::cancel_preview,
            preview::open_entry,
            cancel_job
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                preview::clear_protected(&window.state::<Desktop>());
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.state::<Desktop>().job.lock().unwrap().is_some() {
                    api.prevent_close();
                    let _ = window.emit("job-active", ());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect(crate::messages::t("ZipLit 창을 열 수 없어요."));
}

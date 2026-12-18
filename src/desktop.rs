use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(windows)]
use crate::app::date_label;
#[cfg(target_os = "macos")]
use crate::macos::date_label;
use serde::Serialize;
mod drag;
mod entries;
mod preview;
mod recycle;
use tauri::{AppHandle, Emitter, Manager, State};
use ziplit::{
    archive::{self, Destination, Index, Method},
    browser::{Location, Row, Target},
    format_name::format,
};

#[tauri::command]
fn mac_metadata_setting() -> bool {
    archive::mac_metadata::included()
}

#[tauri::command]
fn save_mac_metadata_setting(include: bool) -> Result<(), String> {
    archive::mac_metadata::save(include).map_err(|e| e.to_string())
}

#[derive(Default)]
struct Desktop {
    completed_extract: Mutex<Option<recycle::Receipt>>,
    prepared_drag: Mutex<Option<drag::Prepared>>,
    protected_copies: Mutex<Vec<PathBuf>>,
    copies: Mutex<std::collections::BTreeMap<String, entries::OpenCopy>>,
    startup: Mutex<Option<PathBuf>>,
    ready: AtomicBool,
    additions: Mutex<Vec<PathBuf>>,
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
    editable: bool,
    revision: Option<String>,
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
fn initial_path(state: State<'_, Desktop>) -> (Option<PathBuf>, Vec<PathBuf>) {
    let initial = state.startup.lock().unwrap();
    state.ready.store(true, Ordering::Release);
    (
        initial.clone(),
        std::mem::take(&mut *state.additions.lock().unwrap()),
    )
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
        let mut revision = None;
        let mut editable = false;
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
            revision = Some(index.revision.clone());
            editable = index.editable();
            index
                .children(&member)
                .iter()
                .map(entries::item)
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
                            modified: modified.and_then(date_label),
                        })
                    },
                )
                .collect()
        };
        if place.as_deref() == Some("home") {
            rows.retain(|r| r.archive);
        }
        Ok(Listing {
            editable,
            revision,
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
    verifying: bool,
    percent: u8,
    files: usize,
    bytes: u64,
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct JobOptions {
    edit: Option<archive::edit::Edit>,
    apply: Option<entries::Apply>,
    revision: Option<String>,
    password: Option<String>,
    stored: bool,
    place: Option<String>,
    conflict: archive::Conflict,
    build: archive::BuildOptions,
    #[serde(rename = "verifyAfter")]
    verify_after: bool,
    reveal: bool,
    performance: archive::Performance,
}

#[derive(Serialize)]
struct JobResult {
    path: PathBuf,
    skipped: usize,
    receipt: Option<String>,
}

#[tauri::command]
async fn perform_job(
    app: AppHandle,
    kind: String,
    source: Option<PathBuf>,
    destination: Option<PathBuf>,
    items: Vec<String>,
    options: Option<JobOptions>,
) -> Result<JobResult, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<Desktop>();
        let mut job = state.job.lock().unwrap();
        if job.is_some() {
            return Err(crate::messages::t("다른 작업이 진행 중이에요.").into());
        }
        *job = Some(cancel.clone());
        state.completed_extract.lock().unwrap().take();
    }
    let handle = app.clone();
    let creating = kind == "create";
    let result = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<JobResult> {
        let output = || {
            destination
                .as_deref()
                .filter(|path| path.is_absolute())
                .ok_or_else(|| anyhow::anyhow!("저장 위치를 확인해 주세요."))
        };
        let input = || {
            source
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("압축 파일을 선택해 주세요."))
        };
        let options = options.unwrap_or_default();
        let auto_verify = kind == "create" && options.verify_after;
        let state_app = handle.clone();
        let mut last = Instant::now();
        let mut was_verifying = false;
        let progress = move |files, bytes, percent| {
            let verifying = auto_verify && percent >= 50;
            if percent == 100
                || verifying != was_verifying
                || last.elapsed() >= Duration::from_millis(80)
            {
                let _ = handle.emit(
                    "archive-progress",
                    Progress {
                        verifying,
                        files,
                        bytes,
                        percent,
                    },
                );
                was_verifying = verifying;
                last = Instant::now();
            }
        };
        let mut skipped = 0;
        let mut receipt = None;
        let summary = match kind.as_str() {
            "edit" => archive::edit::edit_zip(
                input()?,
                options.revision.as_deref().unwrap_or_default(),
                options
                    .edit
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("편집 내용을 확인해 주세요."))?,
                options.password.as_deref(),
                &cancel,
                progress,
            )?,
            "apply" => entries::apply_copy(
                &state_app.state::<Desktop>(),
                input()?,
                options
                    .apply
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("외부 수정본을 찾을 수 없어요."))?,
                options.password.as_deref(),
                &cancel,
                progress,
            )?,
            "convert" => archive::convert(
                input()?,
                output()?,
                &options.build,
                options.password.as_deref(),
                &cancel,
                progress,
            )?,
            "create" => archive::build_archives(
                output()?,
                &items.into_iter().map(PathBuf::from).collect::<Vec<_>>(),
                &options.build,
                archive::ZipCreation {
                    method: if options.stored {
                        Method::Stored
                    } else {
                        Method::Fast
                    },
                    policy: options.performance,
                    password: options.password.as_deref(),
                    verify_after: options.verify_after,
                },
                &cancel,
                progress,
            )?,
            "extract" => {
                let source = input()?;
                let candidate = if items.is_empty() {
                    recycle::Receipt::capture(source).ok()
                } else {
                    None
                };
                let location = match options.place.as_deref() {
                    None | Some("named") | Some("chosen") => output()?.to_owned(),
                    Some("beside") => source
                        .parent()
                        .ok_or_else(|| anyhow::anyhow!("저장 위치를 확인해 주세요."))?
                        .to_owned(),
                    Some("desktop") => state_app.path().desktop_dir()?,
                    Some("downloads") => state_app.path().download_dir()?,
                    _ => anyhow::bail!("저장 위치를 확인해 주세요."),
                };
                let result = if options.place.as_deref().is_none_or(|p| p == "named") {
                    archive::extract_configured(
                        source,
                        &items,
                        Destination::Named(&location),
                        &cancel,
                        options.performance,
                        options.password.as_deref(),
                        progress,
                    )?
                } else {
                    let (result, omitted) = archive::extract_into(
                        source,
                        &items,
                        &location,
                        options.conflict,
                        &cancel,
                        options.performance,
                        options.password.as_deref(),
                        progress,
                    )?;
                    skipped = omitted;
                    result
                };
                skipped += result.skipped;
                {
                    let eligible = candidate.filter(|r| skipped == 0 && r.unchanged());
                    receipt = eligible.as_ref().map(|r| r.id.clone());
                    *state_app
                        .state::<Desktop>()
                        .completed_extract
                        .lock()
                        .unwrap() = eligible;
                }
                result
            }
            "verify" => {
                archive::verify_archive(input()?, options.password.as_deref(), &cancel, progress)?
            }
            _ => anyhow::bail!("알 수 없는 작업이에요."),
        };
        if matches!(kind.as_str(), "edit" | "apply") {
            let state = state_app.state::<Desktop>();
            let mut cache = state.index.lock().unwrap();
            if cache.as_ref().is_some_and(|(p, _)| p == &summary.path) {
                cache.take();
            }
        }
        if options.reveal && kind == "extract" && summary.path.is_dir() {
            // 폴더 열기 실패가 완료된 압축 풀기를 실패로 바꾸지 않아요.
            #[cfg(target_os = "macos")]
            let _ = std::process::Command::new("/usr/bin/open")
                .arg(&summary.path)
                .spawn();
            #[cfg(windows)]
            if let Some(root) = std::env::var_os("SystemRoot") {
                let _ = std::process::Command::new(PathBuf::from(root).join("explorer.exe"))
                    .arg(&summary.path)
                    .spawn();
            }
        }
        Ok(JobResult {
            path: summary.path,
            skipped,
            receipt,
        })
    })
    .await;
    *app.state::<Desktop>().job.lock().unwrap() = None;
    result.map_err(|e| e.to_string())?.map_err(|e| {
        if creating {
            crate::messages::error(e)
        } else {
            archive_error(e)
        }
    })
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
async fn zip_revision(source: PathBuf) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || archive::edit::revision(&source))
        .await
        .map_err(|e| e.to_string())?
        .map_err(archive_error)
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
fn color_mode() -> crate::theme::Preference {
    crate::theme::Preference::load()
}

#[tauri::command]
fn set_color_mode(mode: crate::theme::Preference) -> Result<(), String> {
    mode.save().map_err(|error| error.to_string())
}

#[tauri::command]
fn language_settings() -> (String, String) {
    let code = crate::language::load();
    let current = crate::language::resolve(code.clone());
    (code, current)
}

#[tauri::command]
fn set_language(code: String) -> Result<(String, String), String> {
    crate::language::save(&code)?;
    Ok(language_settings())
}

pub fn run(startup: Option<PathBuf>, additions: Vec<PathBuf>) {
    let context = tauri::generate_context!();
    #[cfg(target_os = "macos")]
    let context = {
        let mut context = context;
        for window in &mut context.config_mut().app.windows {
            window.decorations = true;
        }
        context
    };
    let app = tauri::Builder::default()
        .setup(|_app| {
            #[cfg(windows)]
            if let Some(window) = _app.get_webview_window("main") {
                crate::app::set_window_icons(window.hwnd()?.0);
            }
            Ok(())
        })
        .manage(Desktop {
            startup: Mutex::new(startup),
            additions: Mutex::new(additions),
            ..Default::default()
        })
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            color_mode,
            set_color_mode,
            language_settings,
            set_language,
            build_timestamp,
            initial_path,
            browse,
            drop_opens,
            zip_revision,
            recycle::recycle_original,
            drag::prepare_drag,
            drag::start_drag,
            drag::discard_drag,
            entries::archive_entries,
            #[cfg(windows)]
            entries::normalize_zip_filename,
            mac_metadata_setting,
            save_mac_metadata_setting,
            entries::archive_properties,
            entries::thumbnail,
            entries::external_changes,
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
        .build(context)
        .expect(crate::messages::t("ZipLit 창을 열 수 없어요."));
    app.run(|_app, _event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::ExitRequested { ref api, .. } = _event {
            if _app.state::<Desktop>().job.lock().unwrap().is_some() {
                api.prevent_exit();
                let _ = _app.emit("job-active", ());
            }
        }
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = _event {
            let state = _app.state::<Desktop>();
            for (index, path) in urls
                .into_iter()
                .filter_map(|url| url.to_file_path().ok())
                .filter(|path| path.is_file() && format(path).is_some())
                .enumerate()
            {
                let mut startup = state.startup.lock().unwrap();
                if index > 0
                    || (startup.is_some() && !state.ready.load(Ordering::Acquire))
                    || state.job.lock().unwrap().is_some()
                {
                    drop(startup);
                    if std::env::current_exe()
                        .and_then(|exe| std::process::Command::new(exe).arg(&path).spawn())
                        .is_err()
                    {
                        use tauri_plugin_dialog::DialogExt;
                        _app.dialog()
                            .message(format!(
                                "{} {}",
                                crate::messages::t("압축 파일을 열 수 없어요."),
                                path.display()
                            ))
                            .show(|_| {});
                    }
                } else if !state.ready.load(Ordering::Acquire) {
                    *startup = Some(path);
                } else {
                    drop(startup);
                    let _ = _app.emit("open-document", path);
                }
            }
        }
    });
}

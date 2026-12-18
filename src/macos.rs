use ziplit::archive::Modified;

pub(crate) fn date_label(modified: Modified) -> Option<String> {
    Some(match modified {
        Modified::Local {
            year,
            month,
            day,
            hour,
            minute,
        } => format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}"),
        Modified::System(time) => chrono::DateTime::<chrono::Local>::from(time)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
    })
}

pub(crate) mod theme {
    use serde::{Deserialize, Serialize};
    use std::{fs, io, path::PathBuf};

    #[derive(Deserialize, Serialize, Default)]
    #[serde(rename_all = "lowercase")]
    pub(crate) enum Preference {
        Light,
        #[default]
        System,
        Dark,
    }

    fn path() -> io::Result<PathBuf> {
        Ok(std::env::home_dir()
            .ok_or_else(|| io::Error::other("설정 경로를 찾을 수 없어요."))?
            .join("Library/Application Support/net.agentlit.ziplit/theme.json"))
    }

    impl Preference {
        pub(crate) fn load() -> Self {
            path()
                .and_then(fs::read)
                .ok()
                .and_then(|data| serde_json::from_slice(&data).ok())
                .unwrap_or_default()
        }

        pub(crate) fn save(self) -> io::Result<()> {
            let path = path()?;
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, serde_json::to_vec(&self)?)
        }
    }
}

use std::{
    ffi::{CString, c_char, c_void},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

unsafe extern "C" {
    fn zl_trash(path: *const c_char) -> bool;
    fn zl_drag(
        paths: *const *const c_char,
        count: usize,
        context: *mut c_void,
        release: extern "C" fn(*mut c_void),
    ) -> bool;
}

pub(crate) fn trash(path: &Path) -> anyhow::Result<()> {
    let name = CString::new(path.as_os_str().as_bytes())?;
    anyhow::ensure!(
        unsafe { zl_trash(name.as_ptr()) },
        "일부 원본이 휴지통으로 이동하지 않았어요."
    );
    Ok(())
}

// 연결된 앱으로 넘길 수 있는 문서만 허용해요. 실행 파일과 번들은 추출만 제공해요.
pub(crate) fn document_allowed(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "txt"
            | "md"
            | "json"
            | "xml"
            | "yaml"
            | "yml"
            | "csv"
            | "log"
            | "rtf"
            | "pdf"
            | "doc"
            | "docx"
            | "ppt"
            | "pptx"
            | "xls"
            | "xlsx"
            | "odt"
            | "ods"
            | "png"
            | "jpg"
            | "jpeg"
            | "heic"
            | "gif"
            | "webp"
            | "bmp"
            | "tiff"
            | "mp3"
            | "m4a"
            | "wav"
            | "flac"
            | "mp4"
            | "mov"
            | "mkv"
    )
}

pub(crate) fn open_document(path: &Path) -> anyhow::Result<bool> {
    if !document_allowed(path) {
        return Ok(false);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let marked = std::process::Command::new("/usr/bin/xattr")
        .args([
            "-w",
            "com.apple.quarantine",
            &format!("0081;{stamp:x};ZipLit;"),
        ])
        .arg(path)
        .status()?;
    if !marked.success() {
        return Ok(false);
    }
    Ok(std::process::Command::new("/usr/bin/open")
        .arg(path)
        .status()?
        .success())
}

pub(crate) fn begin_drag<T: Send + 'static>(
    paths: &[PathBuf],
    value: T,
) -> anyhow::Result<Option<T>> {
    extern "C" fn release<T: Send + 'static>(context: *mut c_void) {
        // Finder가 비동기로 복사를 마칠 시간 동안 준비 폴더를 보존해요.
        let value = unsafe { Box::from_raw(context.cast::<T>()) };
        let _ = std::thread::Builder::new().spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(60));
            drop(value);
        });
    }
    let strings = paths
        .iter()
        .map(|v| CString::new(v.as_os_str().as_bytes()))
        .collect::<Result<Vec<_>, _>>()?;
    let pointers: Vec<_> = strings.iter().map(|s| s.as_ptr()).collect();
    let ptr = Box::into_raw(Box::new(value));
    // 세션이 시작된 경우에만 AppKit 종료 콜백으로 소유권을 넘겨요.
    unsafe {
        if zl_drag(pointers.as_ptr(), pointers.len(), ptr.cast(), release::<T>) {
            Ok(None)
        } else {
            Ok(Some(*Box::from_raw(ptr)))
        }
    }
}

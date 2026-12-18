use super::*;
use anyhow::{Result, ensure};
use std::sync::atomic::AtomicU64;
#[cfg(windows)]
use std::{fs::File, os::windows::io::AsRawHandle};
#[cfg(windows)]
use windows::{
    Win32::{
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::Shell::{
            FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IShellItem,
            SHCreateItemFromParsingName,
        },
    },
    core::HSTRING,
};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
};

static NEXT: AtomicU64 = AtomicU64::new(1);
#[cfg(windows)]
#[derive(PartialEq)]
struct Stamp(u32, u64, u64, u64);
#[cfg(windows)]
fn stamp(path: &Path) -> Result<Stamp> {
    let f = File::open(path)?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let pair = |hi: u32, lo: u32| (u64::from(hi) << 32) | u64::from(lo);
    Ok(Stamp(
        info.dwVolumeSerialNumber,
        pair(info.nFileIndexHigh, info.nFileIndexLow),
        pair(info.nFileSizeHigh, info.nFileSizeLow),
        pair(
            info.ftLastWriteTime.dwHighDateTime,
            info.ftLastWriteTime.dwLowDateTime,
        ),
    ))
}
#[cfg(target_os = "macos")]
#[derive(PartialEq)]
struct Stamp(u64, u64, u64, i64, i64);
#[cfg(target_os = "macos")]
fn stamp(path: &Path) -> Result<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::symlink_metadata(path)?;
    ensure!(m.is_file(), "일반 파일만 선택해 주세요.");
    Ok(Stamp(m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
}
pub(super) struct Receipt {
    pub id: String,
    files: Vec<(PathBuf, Stamp)>,
}
impl Receipt {
    pub(super) fn capture(source: &Path) -> Result<Self> {
        let set = ziplit::formats::ArchiveSet::identify(source)?;
        ensure!(set.tracks_all_sources(), "분할 원본을 확인할 수 없어요.");
        let mut files = Vec::new();
        for path in set.sources() {
            files.push((path.clone(), stamp(path)?));
        }
        Ok(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed).to_string(),
            files,
        })
    }
    pub(super) fn unchanged(&self) -> bool {
        self.files
            .iter()
            .all(|(p, s)| stamp(p).ok().as_ref() == Some(s))
    }
}
#[tauri::command]
pub(super) fn recycle_original(state: State<'_, Desktop>, id: String) -> Result<(), String> {
    let run = || -> Result<()> {
        let mut slot = state.completed_extract.lock().unwrap();
        let receipt = slot
            .as_ref()
            .filter(|r| r.id == id && r.unchanged())
            .ok_or_else(|| anyhow::anyhow!("원본이 바뀌어 휴지통으로 옮길 수 없어요."))?;
        #[cfg(target_os = "macos")]
        for (path, original) in &receipt.files {
            ensure!(
                &stamp(path)? == original,
                "원본이 바뀌어 휴지통으로 옮길 수 없어요."
            );
            crate::macos::trash(path)?;
        }
        #[cfg(windows)]
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
            op.SetOperationFlags(FOFX_RECYCLEONDELETE)?;
            for (path, _) in &receipt.files {
                let item: IShellItem =
                    SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
                op.DeleteItem(&item, None)?;
            }
            op.PerformOperations()?;
            ensure!(
                !op.GetAnyOperationsAborted()?.as_bool(),
                "작업을 취소했어요."
            );
        }
        for (path, _) in &receipt.files {
            ensure!(
                !path.try_exists()?,
                "일부 원본이 휴지통으로 이동하지 않았어요."
            );
        }
        slot.take();
        Ok(())
    };
    run().map_err(crate::messages::error)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_or_missing_original_invalidates_confirmation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("원본.zip");
        std::fs::write(&file, b"original")?;
        let receipt = Receipt::capture(&file)?;
        assert!(receipt.unchanged());
        std::fs::write(&file, b"longer replacement")?;
        assert!(!receipt.unchanged());
        let current = Receipt::capture(&file)?;
        assert_ne!(receipt.id, current.id);
        std::fs::remove_file(file)?;
        assert!(!current.unchanged());
        Ok(())
    }
}

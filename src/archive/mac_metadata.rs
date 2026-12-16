use std::path::Path;

pub(super) fn hidden(name: &str, directory: bool) -> bool {
    let path = Path::new(name);
    (directory && path.file_name().is_some_and(|part| part == "__MACOSX"))
        || path
            .parent()
            .is_some_and(|parent| parent.iter().any(|part| part == "__MACOSX"))
}

#[cfg(windows)]
mod preference {
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::core::w;

    pub fn included() -> bool {
        let mut value = 0u32;
        let mut size = 4;
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\AgentLit\\ZipLit"),
                w!("IncludeMacMetadata"),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&raw mut value).cast(),
                &mut size,
            )
        };
        rc == 0 && value == 1
    }

    pub fn save(include: bool) -> std::io::Result<()> {
        let value = u32::from(include);
        let rc = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                w!("Software\\AgentLit\\ZipLit"),
                w!("IncludeMacMetadata"),
                REG_DWORD,
                (&raw const value).cast(),
                4,
            )
        };
        if rc != 0 {
            return Err(std::io::Error::from_raw_os_error(rc as i32));
        }
        Ok(())
    }
}

#[cfg(windows)]
pub use preference::{included, save};

#[cfg(target_os = "macos")]
fn setting() -> std::io::Result<std::path::PathBuf> {
    Ok(std::env::home_dir()
        .ok_or_else(|| std::io::Error::other("설정 경로를 찾을 수 없어요."))?
        .join("Library/Application Support/net.agentlit.ziplit/include-mac"))
}

#[cfg(target_os = "macos")]
pub fn save(include: bool) -> std::io::Result<()> {
    let path = setting()?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, [u8::from(include)])
}

#[cfg(target_os = "macos")]
pub fn included() -> bool {
    setting()
        .and_then(std::fs::read)
        .is_ok_and(|bytes| bytes == [1])
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn included() -> bool {
    false
}

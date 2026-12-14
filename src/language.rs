mod reader;
pub use reader::{current, preference, resolve, translate};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

pub fn load() -> String {
    let Some(path) = reader::shared_path() else {
        return reader::preference();
    };
    load_or_migrate(&path, reader::legacy_preference)
}

fn load_or_migrate(path: &Path, previous: impl FnOnce() -> String) -> String {
    if let Some(code) = reader::read_shared(path) {
        return code;
    }
    // 기존 설치에서 처음 설정을 읽는 메인 창만 이전 값을 옮긴다.
    let code = previous();
    if matches!(path.try_exists(), Ok(false)) {
        let _ = write(path, &code, false);
        return reader::read_shared(path).unwrap_or(code);
    }
    code
}

pub fn save(code: &str) -> Result<(), String> {
    let path = reader::shared_path().ok_or_else(|| "설정 경로를 찾을 수 없어요.")?;
    write(&path, code, true).map_err(|e| e.to_string())
}

fn write(path: &Path, code: &str, replace: bool) -> io::Result<()> {
    if !reader::valid(code) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "지원하지 않는 언어예요.",
        ));
    }
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("설정 경로를 찾을 수 없어요."))?;
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(code.as_bytes())?;
    if replace {
        temp.persist(path)?;
    } else {
        temp.persist_noclobber(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_selection_overrides_conflicting_legacy_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("LocalState/language.txt");
        assert_eq!(load_or_migrate(&path, || "en".into()), "en");
        for code in ["ko", "auto", "ja", "zh-Hans", "zh-Hant", "en", "ko"] {
            write(&path, code, true).unwrap();
            assert_eq!(load_or_migrate(&path, || "en".into()), code);
            assert_eq!(reader::read_shared(&path).as_deref(), Some(code));
        }
        assert!(write(&path, "bad", true).is_err());
        assert!(write(&path, "en", false).is_err());
        assert_eq!(reader::read_shared(&path).as_deref(), Some("ko"));
    }
}

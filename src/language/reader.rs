//! 앱과 탐색기 확장은 같은 사용자 설정을 읽는다. 탐색기는 메뉴를 열 때마다 다시 읽는다.
use std::{collections::HashMap, sync::LazyLock};
#[cfg(windows)]
use windows_sys::Win32::{Globalization::GetUserDefaultUILanguage, System::Registry::*};
#[cfg(windows)]
use windows_sys::core::w;

type Catalog = HashMap<String, HashMap<String, String>>;
static TEXT: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../locales.json")).expect("locales.json")
});
#[cfg(windows)]
const KEY: *const u16 = w!("Software\\AgentLit\\ZipLit");
#[cfg(windows)]
const VALUE: *const u16 = w!("Language");

#[cfg(windows)]
fn system(id: u16) -> &'static str {
    // 정확한 LANGID를 먼저 찾고, 지역 구분이 없는 기본 언어로 넘어간다.
    for wanted in [format!("{id:04x}"), format!("{:02x}", id & 0x3ff)] {
        for (code, catalog) in TEXT.iter() {
            if catalog["_windows"]
                .split_whitespace()
                .any(|part| part == wanted)
            {
                return code.as_str();
            }
        }
    }
    "en"
}

#[cfg(windows)]
pub(super) fn legacy_preference() -> String {
    let mut buf = [0u16; 32];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            KEY,
            VALUE,
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if result == 0 {
        let code = String::from_utf16_lossy(&buf)
            .trim_end_matches('\0')
            .to_owned();
        if TEXT.contains_key(&code) {
            return code;
        }
    }
    "auto".into()
}

// 패키지 가상화로 레지스트리가 갈리므로 앱과 탐색기가 같은 사용자 파일을 읽는다.
#[cfg(windows)]
pub(super) fn shared_path() -> Option<std::path::PathBuf> {
    let local = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    if !local.is_absolute() {
        return None;
    }
    Some(local.join(r"Packages\ZipLit.Desktop_mzrkq01nsw0fe\LocalState\language.txt"))
}

pub(super) fn valid(code: &str) -> bool {
    code == "auto" || TEXT.contains_key(code)
}

pub(super) fn read_shared(path: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let mut code = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(64)
        .read_to_string(&mut code)
        .ok()?;
    valid(&code).then_some(code)
}

pub fn preference() -> String {
    shared_path()
        .and_then(|path| read_shared(&path))
        .unwrap_or_else(legacy_preference)
}

pub fn current() -> String {
    resolve(preference())
}

pub fn resolve(code: String) -> String {
    if code == "auto" {
        #[cfg(windows)]
        {
            system(unsafe { GetUserDefaultUILanguage() }).into()
        }
        #[cfg(target_os = "macos")]
        {
            let locale = std::env::var("LANG").unwrap_or_default();
            match locale.split(['_', '-', '.']).next().unwrap_or("") {
                "zh" if locale.contains("TW") || locale.contains("HK") => "zh-Hant".into(),
                "zh" => "zh-Hans".into(),
                lang if TEXT.contains_key(lang) => lang.into(),
                _ => "en".into(),
            }
        }
    } else {
        code
    }
}

pub fn translate<'a>(code: &str, key: &'a str) -> &'a str {
    TEXT.get(code)
        .and_then(|m| m.get(key))
        .or_else(|| TEXT["en"].get(key))
        .map_or(key, String::as_str)
}

#[cfg(target_os = "macos")]
pub(super) fn shared_path() -> Option<std::path::PathBuf> {
    Some(std::env::home_dir()?.join("Library/Application Support/net.agentlit.ziplit/language.txt"))
}

#[cfg(target_os = "macos")]
pub(super) fn legacy_preference() -> String {
    "auto".into()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn display_languages() {
        for (id, expected) in [
            (0x0412, "ko"),
            (0x0411, "ja"),
            (0x0804, "zh-Hans"),
            (0x1004, "zh-Hans"),
            (0x0404, "zh-Hant"),
            (0x0c04, "zh-Hant"),
            (0x1404, "zh-Hant"),
            (0x03ff, "en"),
        ] {
            assert_eq!(system(id), expected);
        }
        let mut seen = std::collections::HashSet::new();
        for map in TEXT.values() {
            for id in map["_windows"].split_whitespace() {
                assert!(seen.insert(id));
                assert!(u16::from_str_radix(id, 16).is_ok())
            }
            assert_eq!(map.len(), TEXT["en"].len());
            for key in TEXT["en"].keys() {
                assert!(!map[key].is_empty());
                assert_eq!(map[key].matches("{n}").count(), key.matches("{n}").count())
            }
        }
        assert_eq!(translate("xx", "알아서 풀기"), "Smart Extract");
    }
}

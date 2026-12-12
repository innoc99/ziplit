//! 앱과 탐색기 확장은 같은 사용자 설정을 읽는다. 탐색기는 메뉴를 열 때마다 다시 읽는다.
use std::{collections::HashMap, sync::LazyLock};
use windows_sys::Win32::{Globalization::GetUserDefaultUILanguage, System::Registry::*};
use windows_sys::core::w;

type Catalog = HashMap<String, HashMap<String, String>>;
static TEXT: LazyLock<Catalog> =
    LazyLock::new(|| serde_json::from_str(include_str!("../locales.json")).expect("locales.json"));
const KEY: *const u16 = w!("Software\\AgentLit\\ZipLit");
const VALUE: *const u16 = w!("Language");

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

pub fn preference() -> String {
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

pub fn current() -> String {
    let code = preference();
    if code == "auto" {
        system(unsafe { GetUserDefaultUILanguage() }).into()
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

#[cfg(test)]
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
#[allow(dead_code)]
pub fn save(code: &str) -> Result<(), String> {
    if code != "auto" && !TEXT.contains_key(code) {
        return Err("Invalid language".into());
    }
    let data: Vec<u16> = code.encode_utf16().chain([0]).collect();
    let rc = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            KEY,
            VALUE,
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    if rc != 0 {
        return Err(std::io::Error::from_raw_os_error(rc as i32).to_string());
    }
    Ok(())
}

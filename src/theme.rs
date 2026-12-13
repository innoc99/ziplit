use serde::{Deserialize, Serialize};
use std::io;
use windows_sys::{
    Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW,
    },
    core::{PCWSTR, w},
};

const SETTINGS: PCWSTR = w!("Software\\AgentLit\\ZipLit");
const VALUE: PCWSTR = w!("ColorMode");

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
#[repr(u32)]
pub(crate) enum Preference {
    #[default]
    Light = 0,
    System = 1,
    Dark = 2,
}

fn read_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut bytes,
        )
    };
    (status == 0).then_some(value)
}

impl Preference {
    fn from_saved(value: Option<u32>) -> Self {
        match value {
            Some(1) => Self::System,
            Some(2) => Self::Dark,
            _ => Self::Light,
        }
    }

    pub(crate) fn load() -> Self {
        Self::from_saved(read_dword(SETTINGS, VALUE))
    }

    pub(crate) fn save(self) -> io::Result<()> {
        self.save_to(SETTINGS)
    }

    fn save_to(self, key: PCWSTR) -> io::Result<()> {
        let value = self as u32;
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                VALUE,
                REG_DWORD,
                (&raw const value).cast(),
                size_of::<u32>() as u32,
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        Ok(())
    }

    pub(crate) fn is_dark(self) -> bool {
        match self {
            Self::Light => false,
            Self::Dark => true,
            Self::System => {
                read_dword(
                    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                    w!("AppsUseLightTheme"),
                ) == Some(0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_in_isolated_key() {
        use windows_sys::Win32::System::Registry::RegDeleteKeyW;

        let path = format!(r"Software\ZipLit-theme-test-{}", std::process::id());
        let key: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let key = key.as_ptr();
        assert_eq!(read_dword(key, VALUE), None);
        for mode in [Preference::Dark, Preference::System, Preference::Light] {
            mode.save_to(key).unwrap();
            assert_eq!(Preference::from_saved(read_dword(key, VALUE)), mode);
        }
        assert_eq!(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, key) }, 0);
    }

    #[test]
    fn missing_or_unknown_uses_light_and_saved_choices_roundtrip() {
        assert_eq!(Preference::from_saved(None), Preference::Light);
        assert_eq!(Preference::from_saved(Some(99)), Preference::Light);
        for mode in [Preference::System, Preference::Light, Preference::Dark] {
            assert_eq!(Preference::from_saved(Some(mode as u32)), mode);
        }
        assert!(Preference::Dark.is_dark());
        assert!(!Preference::Light.is_dark());
    }
}

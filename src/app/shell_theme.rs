use super::*;
use std::cell::Cell;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};

thread_local! { static DARK: Cell<bool> = const { Cell::new(false) }; }

pub(super) fn dark() -> bool {
    DARK.get()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Palette {
    Light,
    Dark,
    HighContrast,
}

pub(super) fn apply(owner: HWND, controls: &[i32]) {
    if appearance::high_contrast() {
        apply_palette(owner, controls, Palette::HighContrast);
        return;
    }
    let palette = if crate::theme::Preference::load().is_dark() {
        Palette::Dark
    } else {
        Palette::Light
    };
    apply_palette(owner, controls, palette);
}

pub(super) fn apply_palette(owner: HWND, controls: &[i32], palette: Palette) {
    let dark = palette == Palette::Dark;
    let high = palette == Palette::HighContrast;
    DARK.set(dark);
    let enabled = i32::from(dark);
    unsafe {
        DwmSetWindowAttribute(
            owner,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const enabled).cast(),
            size_of::<i32>() as u32,
        );
        for &id in controls {
            let child = GetDlgItem(owner, id);
            if !child.is_null() {
                SetWindowTheme(
                    child,
                    if dark {
                        w!("DarkMode_Explorer")
                    } else {
                        null()
                    },
                    null(),
                );
            }
        }
        let bar = GetDlgItem(owner, PROGRESS as i32);
        if !bar.is_null() {
            let theme = if high { null() } else { w!("") };
            SetWindowTheme(bar, theme, theme);
            let (fill, track) = if high {
                (CLR_DEFAULT, CLR_DEFAULT)
            } else if dark {
                (0xffc28a, 0x4c4543)
            } else {
                (0xd66b09, 0xede8e8)
            };
            SendMessageW(bar, PBM_SETBARCOLOR, 0, fill as isize);
            SendMessageW(bar, PBM_SETBKCOLOR, 0, track as isize);
        }
        RedrawWindow(
            owner,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
        );
    }
}

pub(super) fn brush(dc: HDC, field: bool) -> HBRUSH {
    let background = if field { 0x363130 } else { 0x292524 };
    unsafe {
        SetTextColor(dc, 0xf5f2f2);
        SetBkColor(dc, background);
        SetDCBrushColor(dc, background);
        GetStockObject(DC_BRUSH)
    }
}

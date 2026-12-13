use super::*;
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};

pub(super) const TITLE_H: i32 = 40;
pub(super) const TOOL_H: i32 = 46;
pub(super) const SIDEBAR_W: i32 = 176;
pub(super) const STATUS_H: i32 = 31;
pub(super) const BRAND_ICON: u16 = 32512;

const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16)
}

const NAVY: u32 = rgb(21, 43, 62);
const BLUE: u32 = rgb(0, 87, 132);
const WHITE: u32 = rgb(255, 255, 255);
const INK: u32 = rgb(23, 33, 43);
const SECONDARY: u32 = rgb(70, 87, 100);
const RULE: u32 = rgb(223, 230, 235);
const CHROME: u32 = rgb(247, 249, 250);
const SIDE: u32 = rgb(241, 245, 248);
const ACTIVE: u32 = rgb(222, 238, 250);
const BUTTON: u32 = rgb(232, 238, 242);

pub(super) fn icon(id: u16, size: i32) -> HICON {
    unsafe {
        LoadImageW(
            GetModuleHandleW(null()),
            id as usize as *const u16,
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
    }
}

pub(super) fn high_contrast() -> bool {
    let mut settings = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            settings.cbSize,
            (&mut settings as *mut HIGHCONTRASTW).cast(),
            0,
        ) != 0
            && settings.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

pub(super) fn font(owner: HWND, large: bool) -> HFONT {
    unsafe {
        CreateFontW(
            -scaled(owner, if large { 16 } else { 14 }),
            0,
            0,
            0,
            if large {
                FW_SEMIBOLD as i32
            } else {
                FW_NORMAL as i32
            },
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            w!("Segoe UI"),
        )
    }
}

pub(super) fn attach_list_images(owner: HWND, list: HWND) {
    let pixels = scaled(owner, 16);
    let images = unsafe { ImageList_Create(pixels, pixels, ILC_COLOR32 | ILC_MASK, 3, 0) };
    if images != 0 {
        for id in [103, 102, 104] {
            let glyph = icon(id, pixels);
            if !glyph.is_null() {
                unsafe { ImageList_ReplaceIcon(images, -1, glyph) };
            } else {
                unsafe {
                    ImageList_SetImageCount(images, ImageList_GetImageCount(images) as u32 + 1)
                };
            }
        }
        unsafe {
            ImageList_SetBkColor(images, CLR_NONE as u32);
            SendMessageW(
                list,
                LVM_SETIMAGELIST,
                LVSIL_SMALL as usize,
                images as isize,
            )
        };
    }
}

fn fill(dc: HDC, area: &RECT, color: u32) {
    let brush = unsafe { CreateSolidBrush(color) };
    if !brush.is_null() {
        unsafe {
            FillRect(dc, area, brush);
            DeleteObject(brush);
        }
    }
}

pub(super) fn paint(owner: HWND, dc: HDC, sidebar: i32) {
    let mut extent = RECT::default();
    unsafe { GetClientRect(owner, &mut extent) };
    if high_contrast() {
        unsafe { FillRect(dc, &extent, GetSysColorBrush(COLOR_WINDOW)) };
        return;
    }
    let title = scaled(owner, TITLE_H);
    let bar = title + scaled(owner, TOOL_H);
    let status = extent.bottom - scaled(owner, STATUS_H);
    fill(dc, &extent, WHITE);
    fill(
        dc,
        &RECT {
            bottom: title,
            ..extent
        },
        NAVY,
    );
    fill(
        dc,
        &RECT {
            top: title,
            bottom: bar,
            ..extent
        },
        CHROME,
    );
    fill(
        dc,
        &RECT {
            top: bar,
            bottom: status,
            right: sidebar,
            ..extent
        },
        SIDE,
    );
    for top in [bar - 1, status] {
        fill(
            dc,
            &RECT {
                top,
                bottom: top + 1,
                ..extent
            },
            RULE,
        );
    }
    if sidebar > 0 {
        fill(
            dc,
            &RECT {
                left: sidebar - 1,
                right: sidebar,
                top: bar,
                bottom: status,
            },
            RULE,
        );
    }
    let pixels = scaled(owner, 20);
    let glyph = icon(BRAND_ICON, pixels);
    if !glyph.is_null() {
        unsafe {
            DrawIconEx(
                dc,
                scaled(owner, 12),
                (title - pixels) / 2,
                glyph,
                pixels,
                pixels,
                0,
                null_mut(),
                DI_NORMAL,
            );
        }
    }
}

pub(super) fn static_color(dc: HDC, branded: bool) -> isize {
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(
            dc,
            if high_contrast() {
                GetSysColor(COLOR_WINDOWTEXT)
            } else if branded {
                WHITE
            } else {
                SECONDARY
            },
        );
        GetStockObject(NULL_BRUSH) as isize
    }
}

pub(super) fn button(owner: HWND, d: &DRAWITEMSTRUCT, main: bool, active: bool) {
    let disabled = d.itemState & ODS_DISABLED != 0;
    let pressed = d.itemState & ODS_SELECTED != 0;
    let focused = !disabled && d.itemState & (ODS_FOCUS | ODS_NOFOCUSRECT) == ODS_FOCUS;
    let navigation = matches!(d.CtlID as usize, HOME | DOWNLOADS | DOCUMENTS);
    let high = high_contrast();
    let (wash, paper, ink) = if high {
        unsafe {
            let selected = (pressed || active) && !disabled;
            (
                GetSysColor(COLOR_WINDOW),
                GetSysColor(if selected {
                    COLOR_HIGHLIGHT
                } else {
                    COLOR_BTNFACE
                }),
                GetSysColor(if disabled {
                    COLOR_GRAYTEXT
                } else if selected {
                    COLOR_HIGHLIGHTTEXT
                } else {
                    COLOR_BTNTEXT
                }),
            )
        }
    } else {
        let wash = if navigation {
            SIDE
        } else if d.CtlID as usize == UP {
            WHITE
        } else {
            CHROME
        };
        let paper = if disabled && navigation {
            SIDE
        } else if main && !disabled {
            if pressed || focused { NAVY } else { BLUE }
        } else if focused {
            rgb(185, 217, 239)
        } else if pressed || active {
            ACTIVE
        } else if navigation {
            SIDE
        } else {
            BUTTON
        };
        let ink = if disabled {
            SECONDARY
        } else if main {
            WHITE
        } else {
            INK
        };
        (wash, paper, ink)
    };
    let mut inside = d.rcItem;
    fill(d.hDC, &inside, wash);
    unsafe {
        let brush = CreateSolidBrush(paper);
        if !brush.is_null() {
            let old_brush = SelectObject(d.hDC, brush);
            let old_pen = SelectObject(d.hDC, GetStockObject(NULL_PEN));
            let radius = scaled(owner, 8);
            RoundRect(
                d.hDC,
                inside.left,
                inside.top,
                inside.right,
                inside.bottom,
                radius,
                radius,
            );
            SelectObject(d.hDC, old_pen);
            SelectObject(d.hDC, old_brush);
            DeleteObject(brush);
        }
        let mut value = [0u16; 48];
        let len = GetWindowTextW(d.hwndItem, value.as_mut_ptr(), value.len() as i32);
        let font = SendMessageW(d.hwndItem, WM_GETFONT, 0, 0) as HFONT;
        let old_font = SelectObject(d.hDC, font);
        let size = scaled(owner, 16);
        let icon_id = match d.CtlID as usize {
            OPEN => {
                if main && !disabled {
                    111
                } else {
                    107
                }
            }
            UP => 109,
            CREATE => 108,
            EXTRACT => {
                if main && !disabled {
                    112
                } else {
                    110
                }
            }
            HOME => 105,
            DOWNLOADS => 106,
            DOCUMENTS => 103,
            _ => 0,
        };
        let mut label = inside;
        let glyph = if high || disabled || icon_id == 0 {
            null_mut()
        } else {
            icon(icon_id, size)
        };
        if !glyph.is_null() {
            DrawIconEx(
                d.hDC,
                inside.left + scaled(owner, 9),
                (inside.top + inside.bottom - size) / 2,
                glyph,
                size,
                size,
                0,
                null_mut(),
                DI_NORMAL,
            );
            label.left += scaled(owner, 30);
        } else {
            label.left += scaled(owner, 9);
        }
        label.right -= scaled(owner, 6);
        SetBkMode(d.hDC, TRANSPARENT as i32);
        SetTextColor(d.hDC, ink);
        let align = if glyph.is_null() && !navigation {
            DT_CENTER
        } else {
            DT_LEFT
        };
        DrawTextW(
            d.hDC,
            value.as_mut_ptr(),
            len,
            &mut label,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | align,
        );
        SelectObject(d.hDC, old_font);
        if high && focused {
            InflateRect(&mut inside, -2, -2);
            DrawFocusRect(d.hDC, &inside);
        }
    }
}

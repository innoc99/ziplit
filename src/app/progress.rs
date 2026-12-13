use super::*;
use windows_sys::Win32::System::SystemServices::SS_RIGHT;

const PERCENT: usize = 116;

pub(super) fn create(owner: HWND) -> LRESULT {
    unsafe {
        let mut area = RECT::default();
        GetClientRect(owner, &mut area);
        let fonts = [
            appearance::font(owner, false),
            appearance::font(owner, true),
        ];
        APP.with_borrow_mut(|app| app.layout.fonts = fonts);
        let dip = |v| scaled(owner, v);
        let x = dip(18);
        let width = area.right - 2 * x;
        let button = dip(84);
        let bottom = area.bottom - dip(42);
        let label = SS_CENTERIMAGE | SS_ENDELLIPSIS;
        for (id, class, name, style, left, top, w, h, bold) in [
            (
                BRAND,
                w!("STATIC"),
                w!(""),
                label,
                x,
                dip(11),
                width - dip(70),
                dip(26),
                true,
            ),
            (
                PERCENT,
                w!("STATIC"),
                w!("0%"),
                label | SS_RIGHT,
                x + width - dip(68),
                dip(11),
                dip(68),
                dip(26),
                true,
            ),
            (
                PROGRESS,
                PROGRESS_CLASSW,
                tw!("작업 중"),
                PBS_SMOOTH,
                x,
                dip(46),
                width,
                dip(8),
                false,
            ),
            (
                STATUS,
                w!("STATIC"),
                w!(""),
                label,
                x,
                bottom,
                width - button - dip(10),
                dip(28),
                false,
            ),
            (
                IDCANCEL as usize,
                w!("BUTTON"),
                tw!("취소"),
                WS_TABSTOP,
                x + width - button,
                bottom,
                button,
                dip(28),
                false,
            ),
        ] {
            let child = CreateWindowExW(
                0,
                class,
                name,
                WS_CHILD | WS_VISIBLE | style,
                left,
                top,
                w.max(0),
                h,
                owner,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            if child.is_null() {
                release_fonts();
                return -1;
            }
            SendMessageW(child, WM_SETFONT, fonts[usize::from(bold)] as usize, 0);
            if id == PROGRESS {
                SendMessageW(child, PBM_SETRANGE32, 0, 100);
            }
        }
    }
    0
}

pub(super) fn release_fonts() {
    let fonts = APP.with_borrow_mut(|app| std::mem::take(&mut app.layout.fonts));
    for font in fonts {
        if !font.is_null() {
            unsafe {
                DeleteObject(font);
            }
        }
    }
}

pub(super) fn cancelling(owner: HWND) {
    unsafe {
        EnableWindow(GetDlgItem(owner, IDCANCEL), 0);
        SetDlgItemTextW(owner, BRAND as i32, tw!("취소하는 중…"));
    }
}

pub(super) fn finish(owner: HWND, label: &str, counts: &Counts) {
    update(
        owner,
        label,
        100,
        counts.files.load(Relaxed),
        counts.bytes.load(Relaxed),
        false,
    );
    unsafe {
        EnableWindow(GetDlgItem(owner, IDCANCEL), 0);
    }
}

pub(super) fn update(
    owner: HWND,
    label: &str,
    percent: u8,
    count: usize,
    bytes: u64,
    cancelling: bool,
) {
    static UNIT: std::sync::LazyLock<&str> =
        std::sync::LazyLock::new(|| crate::messages::t("개 항목"));
    if !cancelling && read_text(unsafe { GetDlgItem(owner, BRAND as i32) }) != label {
        text(owner, BRAND, label);
    }
    text(owner, PERCENT, &format!("{percent}%"));
    let unit = if count == 1 && *UNIT == " items" {
        " item"
    } else {
        *UNIT
    };
    text(
        owner,
        STATUS,
        &format!("{count}{unit}  ·  {}", size_label(bytes)),
    );
}

#[test]
fn hidden_progress_controls() {
    unsafe {
        let init = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        InitCommonControlsEx(&init);
        let owner = CreateWindowExW(
            0,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            400,
            120,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!owner.is_null());
        assert_eq!(create(owner), 0);
        use shell_theme::Palette;
        for (palette, fill) in [
            (Palette::Dark, 0xffc28a),
            (Palette::Light, 0xd66b09),
            (Palette::HighContrast, CLR_DEFAULT as u32),
        ] {
            shell_theme::apply_palette(owner, &[IDCANCEL], palette);
            assert_eq!(
                SendDlgItemMessageW(owner, PROGRESS as i32, PBM_GETBARCOLOR, 0, 0) as u32,
                fill
            );
            assert_eq!(shell_theme::dark(), palette == Palette::Dark);
        }
        let value = |id: usize| read_text(GetDlgItem(owner, id as i32));
        update(owner, "ZIP", 42, 3, 1024, false);
        assert_eq!(value(BRAND), "ZIP");
        assert_eq!(value(PERCENT), "42%");
        assert!(value(STATUS).to_string_lossy().starts_with('3'));
        assert_eq!(
            SendDlgItemMessageW(owner, PROGRESS as i32, PBM_GETRANGE, 0, 0),
            100
        );
        cancelling(owner);
        assert_eq!(value(BRAND), crate::messages::t("취소하는 중…"));
        assert_eq!(
            windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(GetDlgItem(
                owner, IDCANCEL
            )),
            0
        );
        DestroyWindow(owner);
        release_fonts();
    }
}

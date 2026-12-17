mod appearance;
// Win32 컨트롤이 참조하는 동안 UTF-16 문자열을 유지한다.
macro_rules! tw {
    ($key:literal $(, $suffix:literal)?) => {{
        static VALUE: std::sync::LazyLock<Vec<u16>> = std::sync::LazyLock::new(|| {
            let label = crate::messages::t($key);
            label.encode_utf16().chain(concat!($($suffix)?).encode_utf16()).chain([0]).collect()
        });
        VALUE.as_ptr()
    }};
}
mod password;
mod progress;
mod shell_theme;
mod task_form;

use std::cell::RefCell;
use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::{SS_CENTERIMAGE, SS_ENDELLIPSIS};
use windows_sys::Win32::System::Time::FileTimeToSystemTime;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE,
    GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetKeyState, SetFocus, VK_BACK, VK_CONTROL, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;
use ziplit::archive::{self, Destination, Method, Modified};
use ziplit::browser::{Location, Row, Target};
use ziplit::format_name::format;
use ziplit::formats::ArchiveSet;

const OPEN: usize = 101;
const UP: usize = 102;
const CREATE: usize = 103;
const EXTRACT: usize = 104;
const CANCEL: usize = 105;
const LIST: usize = 106;
const ADDRESS: usize = 107;
const STATUS: usize = 108;
const SEARCH: usize = 109;
const BRAND: usize = 110;
const HOME: usize = 111;
const DOWNLOADS: usize = 112;
const DOCUMENTS: usize = 113;
const HINT: usize = 114;
const PROGRESS: usize = 115;
const TIMER: usize = 1;
const SHOW_PROGRESS: usize = 2;
const CLOSE_PROGRESS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Home,
    Downloads,
    Documents,
}

type LoadedLocation = (Location, Vec<Row>, Option<Place>);

#[derive(Default)]
struct App {
    location: Option<Location>,
    rows: Vec<Row>,
    visible: Vec<usize>,
    place: Option<Place>,
    layout: LayoutState,
    loading: Option<Receiver<Result<LoadedLocation>>>,
    operation: Option<Operation>,
    closing: bool,
}

struct Operation {
    done: Receiver<Result<String>>,
    counts: Arc<Counts>,
    cancel: Arc<AtomicBool>,
    auto_close: bool,
    label: &'static str,
}

#[derive(Default)]
struct Counts {
    prompt: std::sync::Mutex<Option<password::Prompt>>,
    percent: std::sync::atomic::AtomicU8,
    files: std::sync::atomic::AtomicUsize,
    bytes: std::sync::atomic::AtomicU64,
}

thread_local! {
    static APP: RefCell<App> = RefCell::new(App::default());
}

pub fn is_shell_job(args: &[OsString]) -> bool {
    args.first()
        .is_some_and(|arg| arg == "--extract-smart" || arg == "--create-zip")
        && args.iter().skip(1).any(|arg| arg != "--")
}

pub(crate) fn set_window_icons(owner: HWND) {
    use windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi;

    // 작업표시줄과 제목 표시줄 모두 실행 파일의 같은 아이콘 그룹을 사용해요.
    unsafe {
        let dpi = GetDpiForWindow(owner);
        for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let size = GetSystemMetricsForDpi(metric, dpi);
            let icon = appearance::icon(appearance::BRAND_ICON, size);
            if !icon.is_null() {
                SendMessageW(owner, WM_SETICON, kind as usize, icon as isize);
            }
        }
    }
}

pub fn run(args: Vec<OsString>) {
    unsafe {
        let smart = is_shell_job(&args);
        SetProcessDpiAwarenessContext(if smart {
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
        } else {
            DPI_AWARENESS_CONTEXT_SYSTEM_AWARE
        });
        let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_PROGRESS_CLASS,
        };
        InitCommonControlsEx(&controls);
        let module = GetModuleHandleW(null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(if smart { progress_proc } else { window_proc }),
            hInstance: module,
            hIcon: {
                let icon = appearance::icon(appearance::BRAND_ICON, GetSystemMetrics(SM_CXICON));
                if icon.is_null() {
                    LoadIconW(null_mut(), IDI_APPLICATION)
                } else {
                    icon
                }
            },
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: w!("ZipLit.Window"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let (x, y, width, height) = if smart {
            progress_window_bounds()
        } else {
            (CW_USEDEFAULT, CW_USEDEFAULT, 980, 570)
        };
        let owner = CreateWindowExW(
            0,
            class.lpszClassName,
            if args.first().is_some_and(|arg| arg == "--create-zip") {
                tw!("ZipLit · ZIP 압축")
            } else if smart {
                tw!("ZipLit · 알아서 풀기")
            } else {
                w!("ZipLit")
            },
            if smart {
                WS_CAPTION | WS_SYSMENU
            } else {
                WS_OVERLAPPEDWINDOW
            },
            x,
            y,
            width,
            height,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if owner.is_null() {
            MessageBoxW(
                null_mut(),
                tw!("ZipLit 창을 만들 수 없어요."),
                w!("ZipLit"),
                MB_ICONERROR,
            );
        } else {
            set_window_icons(owner);
            if smart {
                SetTimer(owner, SHOW_PROGRESS, 250, None);
            } else {
                ShowWindow(owner, SW_SHOW);
                UpdateWindow(owner);
                SetFocus(GetDlgItem(owner, LIST as i32));
            }
            apply_startup(owner, args);
            let mut message = MSG::default();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                if (!smart && keyboard(owner, &message)) || IsDialogMessageW(owner, &message) != 0 {
                    continue;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if com >= 0 {
            CoUninitialize();
        }
    }
}

fn progress_window_bounds() -> (i32, i32, i32, i32) {
    unsafe {
        let mut cursor = POINT::default();
        let monitor = if GetCursorPos(&mut cursor) != 0 {
            MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY)
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return (CW_USEDEFAULT, CW_USEDEFAULT, 366, 93);
        }
        let (mut dpi_x, mut dpi_y) = (96, 96);
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) < 0 {
            dpi_x = 96;
        }
        centered_progress_bounds(info.rcWork, dpi_x)
    }
}

fn centered_progress_bounds(work: RECT, dpi: u32) -> (i32, i32, i32, i32) {
    let scaled = |value| ((value * dpi + 48) / 96) as i32;
    let available_width = work.right - work.left;
    let available_height = work.bottom - work.top;
    let width = scaled(400u32).min(available_width);
    let height = scaled(156u32).min(available_height);
    (
        work.left + (available_width - width) / 2,
        work.top + (available_height - height) / 2,
        width,
        height,
    )
}

fn apply_startup(owner: HWND, mut args: Vec<OsString>) {
    let smart = is_shell_job(&args);
    let compress = args.first().is_some_and(|arg| arg == "--create-zip");
    if smart {
        args.remove(0);
    }
    if args.first().is_some_and(|arg| arg == "--") {
        args.remove(0);
    }
    let paths: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    if compress && !paths.is_empty() {
        start_job(
            owner,
            crate::messages::t("ZIP 압축"),
            true,
            move |cancel, counts| {
                let result = archive::create_beside_with_suffix(
                    &paths,
                    &cancel,
                    |count, bytes, percent| {
                        counts.files.store(count, Relaxed);
                        counts.bytes.store(bytes, Relaxed);
                        counts.percent.store(percent, Relaxed);
                    },
                    |n| crate::messages::t(" 외 {n}개").replace("{n}", &n.to_string()),
                )?;
                Ok(format!(
                    "{} · {} · {}",
                    crate::messages::t("압축 완료"),
                    result.count,
                    result.path.display()
                ))
            },
        );
        return;
    }
    if smart && !paths.is_empty() {
        start_job(
            owner,
            crate::messages::t("압축을 푸는 중"),
            true,
            move |cancel, counts| {
                let mut total = 0;
                let mut bytes = 0;
                let mut seen = std::collections::HashSet::new();
                let mut output = None;
                let mut archives = Vec::new();
                for path in paths {
                    anyhow::ensure!(!cancel.load(Relaxed), "작업을 취소했어요.");
                    let set = ArchiveSet::identify(&path)?;
                    if !seen.insert(set.first.canonicalize()?) {
                        continue;
                    }
                    archives.push(path);
                }
                let archive_count = archives.len();
                let mut skipped = 0;
                for (i, path) in archives.into_iter().enumerate() {
                    let result = password::extract(
                        &path,
                        &cancel,
                        |invalid| password::request(&counts, &path, invalid, &cancel),
                        |count, current, percent| {
                            counts.percent.store(
                                ((i * 100 + usize::from(percent)) / archive_count).min(99) as u8,
                                Relaxed,
                            );
                            counts.files.store(total + count, Relaxed);
                            counts.bytes.store(bytes + current, Relaxed);
                        },
                    )
                    .with_context(|| {
                        format!(
                            "{} · 앞선 압축 파일에서 완료한 파일 {total}개",
                            path.display()
                        )
                    })?;
                    skipped += result.skipped;
                    total += result.count;
                    bytes += result.bytes;
                    output = Some(result.path);
                }
                Ok(format!(
                    "{} · {total}{} · {}",
                    crate::messages::t("풀기 완료"),
                    if skipped > 0 {
                        format!(" · {} {skipped}", crate::messages::t("건너뛴 항목"))
                    } else {
                        String::new()
                    },
                    output.context("압축 파일을 선택해 주세요.")?.display()
                ))
            },
        );
        return;
    }
    if let Some(path) = paths.into_iter().next() {
        navigate(owner, path);
    } else {
        open_place(owner, Place::Home);
    }
}

fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    unsafe {
        let mut buffer = null_mut();
        if SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY as u32, null_mut(), &mut buffer) < 0
            || buffer.is_null()
        {
            return None;
        }
        let count = (0..).take_while(|&offset| *buffer.add(offset) != 0).count();
        let path = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(
            buffer, count,
        )));
        CoTaskMemFree(buffer.cast());
        Some(path)
    }
}

fn default_folder() -> PathBuf {
    known_folder(&FOLDERID_Downloads)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

fn open_place(owner: HWND, place: Place) {
    let path = match place {
        Place::Home => default_folder(),
        Place::Downloads => match known_folder(&FOLDERID_Downloads) {
            Some(path) => path,
            None => {
                text(
                    owner,
                    STATUS,
                    crate::messages::t("다운로드 폴더를 찾을 수 없어요."),
                );
                return;
            }
        },
        Place::Documents => match known_folder(&FOLDERID_Documents) {
            Some(path) => path,
            None => {
                text(
                    owner,
                    STATUS,
                    crate::messages::t("문서 폴더를 찾을 수 없어요."),
                );
                return;
            }
        },
    };
    navigate_to(owner, path, Some(place));
}

unsafe extern "system" fn progress_proc(owner: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                let result = progress::create(owner);
                if result == 0 {
                    shell_theme::apply(owner, &[IDCANCEL]);
                }
                result
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_ACTIVATE if msg != WM_ACTIVATE || wp & 0xffff != 0 => {
                shell_theme::apply(owner, &[IDCANCEL]);
                DefWindowProcW(owner, msg, wp, lp)
            }
            WM_ERASEBKGND if shell_theme::dark() => {
                let dc = wp as HDC;
                let mut rect = RECT::default();
                GetClientRect(owner, &mut rect);
                FillRect(dc, &rect, shell_theme::brush(dc, false));
                1
            }
            WM_CTLCOLORSTATIC if shell_theme::dark() => shell_theme::brush(wp as HDC, false) as isize,
            WM_CTLCOLORSTATIC => {
                SetBkColor(wp as HDC, GetSysColor(COLOR_WINDOW));
                SetTextColor(wp as HDC, GetSysColor(COLOR_WINDOWTEXT));
                GetSysColorBrush(COLOR_WINDOW) as isize
            }
            WM_TIMER if wp == CLOSE_PROGRESS => {
                DestroyWindow(owner);
                0
            }
            WM_TIMER if wp == SHOW_PROGRESS => {
                KillTimer(owner, SHOW_PROGRESS);
                tick(owner);
                if IsWindow(owner) != 0 {
                    ShowWindow(owner, SW_SHOWNOACTIVATE);
                }
                0
            }
            WM_TIMER if wp == TIMER => {
                tick(owner);
                0
            }
            WM_CLOSE | WM_COMMAND if msg == WM_CLOSE || wp & 0xffff == IDCANCEL as usize => {
                let pending = APP.with_borrow_mut(|app| {
                    app.closing = true;
                    if let Some(job) = &app.operation {
                        job.cancel.store(true, Relaxed);
                        true
                    } else {
                        false
                    }
                });
                if pending {
                    progress::cancelling(owner);
                } else {
                    DestroyWindow(owner);
                }
                0
            }
            WM_DESTROY => {
                progress::release_fonts();
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(owner, msg, wp, lp),
        }
    }
}

unsafe extern "system" fn window_proc(
    owner: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            if build_controls(owner) {
                0
            } else {
                -1
            }
        }
        WM_SIZE => {
            layout(owner);
            0
        }
        WM_GETMINMAXINFO => {
            let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
            info.ptMinTrackSize.x = scaled(owner, 535);
            info.ptMinTrackSize.y = scaled(owner, 320);
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xffff;
            if id == SEARCH {
                if (wparam >> 16) as u32 == EN_CHANGE {
                    update_list(owner, false);
                }
            } else {
                command(owner, id);
            }
            0
        }
        WM_ERASEBKGND => {
            let sidebar = APP.with_borrow(|app| app.layout.sidebar);
            appearance::paint(owner, wparam as HDC, sidebar);
            1
        }
        WM_CTLCOLORSTATIC => appearance::static_color(
            wparam as HDC,
            unsafe { GetDlgCtrlID(lparam as HWND) } == BRAND as i32,
        ),
        WM_DRAWITEM => {
            let drawing = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
            let (archive, place) = APP.with_borrow(|app| {
                (
                    matches!(app.location, Some(Location::Archive { .. })),
                    app.place,
                )
            });
            let id = drawing.CtlID as usize;
            appearance::button(
                owner,
                drawing,
                id == if archive { EXTRACT } else { OPEN },
                matches!(
                    (id, place),
                    (HOME, Some(Place::Home))
                        | (DOWNLOADS, Some(Place::Downloads))
                        | (DOCUMENTS, Some(Place::Documents))
                ),
            );
            1
        }
        WM_NOTIFY => {
            let info = unsafe { &*(lparam as *const NMHDR) };
            match info.code {
                LVN_GETDISPINFOW => display_row(unsafe { &mut *(lparam as *mut NMLVDISPINFOW) }),
                NM_DBLCLK => activate(owner),
                LVN_ITEMCHANGED | LVN_ODSTATECHANGED => update_selection(owner),
                _ => {}
            }
            0
        }
        WM_DROPFILES => {
            let drop = wparam as HDROP;
            let paths = dropped(drop);
            if !busy() {
                let home = APP.with_borrow(|app| app.place == Some(Place::Home));
                if paths.len() == 1 && ((!home && paths[0].is_dir()) || format(&paths[0]).is_some())
                {
                    navigate(owner, paths[0].clone());
                } else if !paths.is_empty() {
                    create_archive(owner, paths);
                }
            }
            0
        }
        WM_TIMER if wparam == TIMER => {
            tick(owner);
            0
        }
        WM_CLOSE => {
            let waiting = APP.with_borrow_mut(|app| {
                if let Some(job) = &app.operation {
                    job.cancel.store(true, Relaxed);
                    app.closing = true;
                    true
                } else {
                    false
                }
            });
            if !waiting {
                unsafe { DestroyWindow(owner) };
            }
            0
        }
        WM_DESTROY => {
            unsafe {
                let list = GetDlgItem(owner, LIST as i32);
                let images =
                    SendMessageW(list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, 0) as HIMAGELIST;
                if images != 0 {
                    ImageList_Destroy(images);
                }
                PostQuitMessage(0);
            }
            0
        }
        WM_NCDESTROY => {
            APP.with_borrow_mut(|app| {
                for font in std::mem::take(&mut app.layout.fonts) {
                    if !font.is_null() {
                        unsafe { DeleteObject(font) };
                    }
                }
            });
            unsafe { DefWindowProcW(owner, msg, wparam, lparam) }
        }
        _ => unsafe { DefWindowProcW(owner, msg, wparam, lparam) },
    }
}

fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

fn text(owner: HWND, id: usize, value: &str) {
    let name = wide(value.as_ref());
    unsafe { SetWindowTextW(GetDlgItem(owner, id as i32), name.as_ptr()) };
}

#[derive(Default)]
struct LayoutState {
    sidebar: i32,
    fonts: [HFONT; 2],
}

fn build_controls(owner: HWND) -> bool {
    const BUTTON: u32 = WS_TABSTOP | BS_OWNERDRAW as u32;
    let controls = [
        (BRAND, w!("STATIC"), w!("ZipLit"), SS_CENTERIMAGE),
        (OPEN, w!("BUTTON"), tw!("압축 파일 열기"), BUTTON),
        (CREATE, w!("BUTTON"), tw!("새 압축"), BUTTON),
        (EXTRACT, w!("BUTTON"), tw!("압축 풀기"), BUTTON),
        (CANCEL, w!("BUTTON"), tw!("취소"), BUTTON),
        (HOME, w!("BUTTON"), tw!("작업 홈"), BUTTON),
        (DOWNLOADS, w!("BUTTON"), tw!("다운로드"), BUTTON),
        (DOCUMENTS, w!("BUTTON"), tw!("문서"), BUTTON),
        (UP, w!("BUTTON"), tw!("상위"), BUTTON),
        (
            ADDRESS,
            w!("EDIT"),
            w!(""),
            WS_TABSTOP | ES_AUTOHSCROLL as u32 | WS_BORDER,
        ),
        (
            SEARCH,
            w!("EDIT"),
            w!(""),
            WS_TABSTOP | ES_AUTOHSCROLL as u32 | WS_BORDER,
        ),
        (
            LIST,
            WC_LISTVIEWW,
            w!(""),
            WS_TABSTOP | LVS_REPORT | LVS_OWNERDATA | LVS_SHOWSELALWAYS,
        ),
        (
            STATUS,
            w!("STATIC"),
            w!(""),
            SS_CENTERIMAGE | SS_ENDELLIPSIS,
        ),
        (
            HINT,
            w!("STATIC"),
            tw!("파일이나 폴더를 끌어다 놓으세요"),
            SS_CENTERIMAGE | SS_ENDELLIPSIS,
        ),
        (PROGRESS, PROGRESS_CLASSW, w!(""), PBS_SMOOTH),
    ];
    unsafe {
        let fonts = [
            appearance::font(owner, false),
            appearance::font(owner, true),
        ];
        APP.with_borrow_mut(|app| app.layout.fonts = fonts);
        for (id, class, label, style) in controls {
            let child = CreateWindowExW(
                0,
                class,
                label,
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                0,
                0,
                owner,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            if child.is_null() {
                return false;
            }
            let font = fonts[usize::from(id == BRAND)];
            let font = if font.is_null() {
                GetStockObject(DEFAULT_GUI_FONT)
            } else {
                font
            };
            SendMessageW(child, WM_SETFONT, font as usize, 0);
        }
        SendMessageW(
            GetDlgItem(owner, SEARCH as i32),
            EM_SETCUEBANNER,
            1,
            tw!("이름 검색") as isize,
        );
        let list = GetDlgItem(owner, LIST as i32);
        SendMessageW(list, CCM_SETUNICODEFORMAT, 1, 0);
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize,
        );
        appearance::attach_list_images(owner, list);
        for (index, label) in [
            crate::messages::t("이름"),
            crate::messages::t("크기"),
            crate::messages::t("압축 크기"),
            crate::messages::t("수정한 날짜"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut title = wide(label.as_ref());
            let col = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
                cx: 100,
                pszText: title.as_mut_ptr(),
                fmt: if index == 1 || index == 2 {
                    LVCFMT_RIGHT
                } else {
                    LVCFMT_LEFT
                },
                ..Default::default()
            };
            SendMessageW(list, LVM_INSERTCOLUMNW, index, &col as *const _ as LPARAM);
        }
        DragAcceptFiles(owner, 1);
    }
    update_controls(owner);
    true
}

fn scaled(owner: HWND, value: i32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as i32;
    (value * dpi + 48) / 96
}

fn position(owner: HWND, id: usize, x: i32, y: i32, width: i32, height: i32) {
    unsafe {
        MoveWindow(
            GetDlgItem(owner, id as i32),
            x,
            y,
            width.max(0),
            height.max(0),
            1,
        )
    };
}

fn button_width(owner: HWND, id: usize, minimum: i32) -> i32 {
    unsafe {
        let child = GetDlgItem(owner, id as i32);
        let dc = GetDC(child);
        if dc.is_null() {
            return scaled(owner, minimum);
        }
        let old_font = SelectObject(dc, SendMessageW(child, WM_GETFONT, 0, 0) as HFONT);
        let mut caption = [0u16; 48];
        let len = GetWindowTextW(child, caption.as_mut_ptr(), caption.len() as i32);
        let mut bounds = RECT::default();
        DrawTextW(
            dc,
            caption.as_mut_ptr(),
            len,
            &mut bounds,
            DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT,
        );
        SelectObject(dc, old_font);
        ReleaseDC(child, dc);
        (bounds.right + scaled(owner, 42)).max(scaled(owner, minimum))
    }
}

fn layout(owner: HWND) {
    let mut rect = RECT::default();
    unsafe { GetClientRect(owner, &mut rect) };
    let dip = |value| scaled(owner, value);
    let title_end = dip(appearance::TITLE_H);
    let chrome_end = title_end + dip(appearance::TOOL_H);
    let narrow = rect.right < dip(686);
    let sidebar = if narrow {
        0
    } else {
        dip(appearance::SIDEBAR_W)
    };
    let (archive, running) = APP.with_borrow_mut(|app| {
        app.layout.sidebar = sidebar;
        (
            matches!(app.location, Some(Location::Archive { .. })),
            app.operation.is_some(),
        )
    });
    position(owner, BRAND, dip(38), 0, dip(88), title_end);
    let mut x = dip(12);
    let mut buttons = vec![(OPEN, 126), (CREATE, 92)];
    if archive {
        buttons.push((EXTRACT, 101));
    }
    if running {
        buttons.push((CANCEL, 65));
    }
    for (id, width) in buttons {
        let width = button_width(owner, id, width);
        position(owner, id, x, title_end + dip(8), width, dip(30));
        x += width + dip(6);
    }
    for (index, id) in [HOME, DOWNLOADS, DOCUMENTS].into_iter().enumerate() {
        let (x, y, width) = if narrow {
            (dip(12 + 113 * index as i32), chrome_end + dip(5), dip(107))
        } else {
            (
                dip(8),
                chrome_end + dip(8 + 36 * index as i32),
                sidebar - dip(16),
            )
        };
        position(owner, id, x, y, width, dip(32));
    }

    let bar = chrome_end + if narrow { dip(42) } else { 0 };
    let address_y = bar + dip(8);
    let list_top = bar + dip(45);
    let status_y = rect.bottom - dip(appearance::STATUS_H);
    let pane_width = (rect.right - sidebar).max(0);
    let search_width = dip(if narrow { 110 } else { 165 });
    let up_width = button_width(owner, UP, 60);
    let address_x = sidebar + dip(16) + up_width;
    let search_x = rect.right - search_width - dip(10);
    position(owner, UP, sidebar + dip(8), address_y, up_width, dip(28));
    position(
        owner,
        ADDRESS,
        address_x,
        address_y,
        search_x - address_x - dip(8),
        dip(28),
    );
    position(owner, SEARCH, search_x, address_y, search_width, dip(28));
    position(
        owner,
        LIST,
        sidebar,
        list_top,
        pane_width,
        status_y - list_top,
    );
    let hint = if narrow || running { 0 } else { dip(218) };
    position(
        owner,
        STATUS,
        dip(12),
        status_y + 1,
        rect.right - hint - dip(24),
        dip(29),
    );
    position(owner, HINT, rect.right - hint, status_y + 1, hint, dip(29));
    position(owner, PROGRESS, 0, status_y - dip(4), rect.right, dip(4));

    let list = unsafe { GetDlgItem(owner, LIST as i32) };
    let size = dip(90);
    let packed = if archive { dip(94) } else { 0 };
    let date = if pane_width >= dip(530) { dip(160) } else { 0 };
    let scroll = unsafe { GetSystemMetrics(SM_CXVSCROLL) };
    for (column, width) in [
        (pane_width - size - packed - date - scroll).max(dip(100)),
        size,
        packed,
        date,
    ]
    .into_iter()
    .enumerate()
    {
        unsafe { SendMessageW(list, LVM_SETCOLUMNWIDTH, column, width as isize) };
    }
    unsafe {
        RedrawWindow(
            owner,
            null(),
            null_mut(),
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
        );
    }
}

fn selected(owner: HWND) -> Vec<usize> {
    let list = unsafe { GetDlgItem(owner, LIST as i32) };
    let mut result = Vec::new();
    let mut previous = -1isize;
    loop {
        let next = unsafe {
            SendMessageW(
                list,
                LVM_GETNEXTITEM,
                previous as WPARAM,
                LVNI_SELECTED as LPARAM,
            )
        };
        if next < 0 {
            break;
        }
        if let Some(index) = APP.with_borrow(|app| app.visible.get(next as usize).copied()) {
            result.push(index);
        }
        previous = next;
    }
    result
}

fn read_text(control: HWND) -> OsString {
    let length = unsafe { GetWindowTextLengthW(control) }.max(0) as usize;
    let mut buffer = vec![0; length + 1];
    let copied = unsafe { GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32) };
    OsString::from_wide(&buffer[..copied.max(0) as usize])
}

fn display_row(info: &mut NMLVDISPINFOW) {
    APP.with_borrow(|app| {
        let row = app.visible.get(info.item.iItem as usize).and_then(|&i| app.rows.get(i));
        if info.item.mask & LVIF_IMAGE != 0 {
            info.item.iImage = match row {
                Some(row) if row.directory => 0,
                Some(row) if matches!(&row.target, Target::Local(path) if format(path).is_some()) => 1,
                Some(_) => 2,
                None => -1,
            };
        }
        if info.item.mask & LVIF_TEXT == 0 || info.item.pszText.is_null() || info.item.cchTextMax <= 0 {
            return;
        }
        let size = match info.item.iSubItem {
            1 => row.and_then(|row| row.size).map(size_label),
            2 => row.and_then(|row| row.packed).map(size_label),
            3 => row.and_then(|row| row.modified).and_then(date_label),
            _ => None,
        };
        let label = if info.item.iSubItem == 0 {
            row.map_or("", |row| row.name.as_str())
        } else {
            size.as_deref().unwrap_or("—")
        };
        let limit = info.item.cchTextMax as usize;
        let output = unsafe { std::slice::from_raw_parts_mut(info.item.pszText, limit) };
        let mut count = 0;
        for (index, unit) in label.encode_utf16().take(limit - 1).enumerate() {
            output[index] = unit;
            count = index + 1;
        }
        if count > 0 && (0xd800..=0xdbff).contains(&output[count - 1]) {
            count -= 1;
        }
        output[count] = 0;
    });
}

pub(crate) fn date_label(modified: Modified) -> Option<String> {
    let (year, month, day, hour, minute) = match modified {
        Modified::Local {
            year,
            month,
            day,
            hour,
            minute,
        } => (year, month.into(), day.into(), hour.into(), minute.into()),
        Modified::System(time) => {
            let raw = match time.duration_since(UNIX_EPOCH) {
                Ok(duration) => 116444736000000000u64
                    .checked_add(u64::try_from(duration.as_nanos() / 100).ok()?)?,
                Err(error) => 116444736000000000u64
                    .checked_sub(u64::try_from(error.duration().as_nanos() / 100).ok()?)?,
            };
            let instant = FILETIME {
                dwLowDateTime: raw as u32,
                dwHighDateTime: (raw >> 32) as u32,
            };
            let mut local = FILETIME::default();
            let mut stamp = SYSTEMTIME::default();
            if unsafe {
                FileTimeToLocalFileTime(&instant, &mut local) == 0
                    || FileTimeToSystemTime(&local, &mut stamp) == 0
            } {
                return None;
            }
            (
                stamp.wYear,
                stamp.wMonth,
                stamp.wDay,
                stamp.wHour,
                stamp.wMinute,
            )
        }
    };
    Some(format!(
        "{year:04}.{month:02}.{day:02}  {hour:02}:{minute:02}"
    ))
}

fn size_label(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut amount = bytes as f64;
    let mut index = 0;
    while amount >= 1024.0 && index + 1 < units.len() {
        amount /= 1024.0;
        index += 1;
    }
    if index == 0 {
        format!("{bytes} B")
    } else {
        format!("{amount:.1} {}", units[index])
    }
}

fn update_selection(owner: HWND) {
    if !busy() {
        let list = unsafe { GetDlgItem(owner, LIST as i32) };
        let count = unsafe { SendMessageW(list, LVM_GETSELECTEDCOUNT, 0, 0) };
        let total = APP.with_borrow(|app| app.visible.len());
        text(
            owner,
            STATUS,
            &if count > 0 {
                format!(
                    "{count}{} · {} {total}",
                    crate::messages::t("개 선택"),
                    crate::messages::t("전체")
                )
            } else {
                format!("{total}{}", crate::messages::t("개 항목"))
            },
        );
    }
}

fn update_controls(owner: HWND) {
    let (loading, running, location, archive) = APP.with_borrow(|app| {
        (
            app.loading.is_some(),
            app.operation.is_some(),
            app.location.is_some(),
            matches!(app.location, Some(Location::Archive { .. })),
        )
    });
    unsafe {
        let ready = !loading && !running;
        for (id, enabled) in [
            (OPEN, ready),
            (UP, ready && location),
            (CREATE, ready),
            (EXTRACT, ready && archive),
            (CANCEL, running),
            (ADDRESS, ready),
            (SEARCH, ready),
            (HOME, ready),
            (DOWNLOADS, ready),
            (DOCUMENTS, ready),
        ] {
            let control = GetDlgItem(owner, id as i32);
            EnableWindow(control, i32::from(enabled));
            InvalidateRect(control, null(), 0);
        }
        for (id, show) in [
            (EXTRACT, archive),
            (CANCEL, running),
            (PROGRESS, running),
            (HINT, !running),
        ] {
            let control = GetDlgItem(owner, id as i32);
            if id == PROGRESS
                && (GetWindowLongW(control, GWL_STYLE) as u32 & WS_VISIBLE != 0) != show
            {
                SendMessageW(control, PBM_SETPOS, 0, 0);
            }
            ShowWindow(control, if show { SW_SHOWNA } else { SW_HIDE });
        }
    }
    layout(owner);
}

fn busy() -> bool {
    APP.with_borrow(|app| app.loading.is_some() || app.operation.is_some())
}

fn navigate(owner: HWND, path: PathBuf) {
    navigate_to(owner, path, None);
}

fn navigate_to(owner: HWND, path: PathBuf, place: Option<Place>) {
    let (send, receive) = channel();
    APP.with_borrow_mut(|app| app.loading = Some(receive));
    text(owner, STATUS, crate::messages::t("목록을 읽는 중…"));
    update_controls(owner);
    unsafe { SetTimer(owner, TIMER, 25, None) };
    std::thread::spawn(move || {
        let result = Location::load(path).and_then(|location| {
            let mut rows = location.rows()?;
            if place == Some(Place::Home) {
                rows.retain(|row| matches!(&row.target, Target::Local(path) if !row.directory && format(path).is_some()));
            }
            Ok((location, rows, place))
        });
        let _ = send.send(result);
    });
}

fn update_list(owner: HWND, update_layout: bool) {
    let query = read_text(unsafe { GetDlgItem(owner, SEARCH as i32) });
    let query = query.to_string_lossy();
    let query = query.trim().to_lowercase();
    let count = APP.with_borrow_mut(|app| {
        app.visible = if query.is_empty() {
            (0..app.rows.len()).collect()
        } else {
            app.rows
                .iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    row.name.to_lowercase().contains(&query).then_some(index)
                })
                .collect()
        };
        app.visible.len()
    });
    let list = unsafe { GetDlgItem(owner, LIST as i32) };
    unsafe {
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        SendMessageW(list, LVM_SETITEMCOUNT, 0, 0);
        SendMessageW(list, LVM_SETITEMCOUNT, count, 0);
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        InvalidateRect(list, null(), 1);
    }
    update_selection(owner);
    if update_layout {
        update_controls(owner);
    }
}

fn refresh(owner: HWND) {
    let label = APP.with_borrow(|app| app.location.as_ref().map(Location::label));
    if let Some(label) = label {
        text(owner, ADDRESS, &label);
    }
    if unsafe { GetWindowTextLengthW(GetDlgItem(owner, SEARCH as i32)) } > 0 {
        text(owner, SEARCH, "");
        // EN_CHANGE에서 목록을 갱신한다.
        update_controls(owner);
    } else {
        update_list(owner, true);
    }
}

fn up(owner: HWND) {
    let local = APP.with_borrow_mut(|app| match app.location.as_mut() {
        Some(Location::Local(path)) => path.parent().map(Path::to_owned),
        Some(Location::Archive { path, folder, .. }) if folder.is_empty() => {
            path.parent().map(Path::to_owned)
        }
        Some(Location::Archive { folder, .. }) => {
            folder.truncate(folder.rfind('/').unwrap_or(0));
            None
        }
        None => None,
    });
    if let Some(path) = local {
        navigate(owner, path);
    } else {
        refresh_inner(owner);
    }
}

fn refresh_inner(owner: HWND) {
    let result = APP.with_borrow_mut(|app| {
        if let Some(Location::Archive { .. }) = app.location {
            app.rows = app.location.as_ref().expect("ZIP 탐색 위치").rows()?;
        }
        Ok::<(), anyhow::Error>(())
    });
    match result {
        Ok(()) => refresh(owner),
        Err(error) => text(owner, STATUS, &crate::messages::error(error)),
    }
}

fn activate(owner: HWND) {
    if busy() {
        return;
    }
    let Some(index) = selected(owner).first().copied() else {
        return;
    };
    let local = APP.with_borrow_mut(|app| {
        let row = app.rows.get(index)?;
        match (&row.target, &mut app.location) {
            (Target::Local(path), _) if row.directory || format(path).is_some() => {
                Some(path.clone())
            }
            (Target::Member(path), Some(Location::Archive { folder, .. })) if row.directory => {
                folder.clone_from(path);
                None
            }
            _ => None,
        }
    });
    if let Some(path) = local {
        navigate(owner, path);
    } else if APP.with_borrow(|app| app.rows.get(index).is_some_and(|row| row.directory)) {
        refresh_inner(owner);
    }
}

fn command(owner: HWND, id: usize) {
    if id == CANCEL {
        let cancel =
            APP.with_borrow(|app| app.operation.as_ref().map(|job| Arc::clone(&job.cancel)));
        if let Some(cancel) = cancel {
            cancel.store(true, Relaxed);
            text(owner, STATUS, crate::messages::t("취소하는 중…"));
        }
        return;
    }
    if busy() {
        return;
    }
    match id {
        OPEN => {
            if let Some(path) = file_dialog(owner) {
                navigate(owner, path);
            }
        }
        UP => up(owner),
        HOME => open_place(owner, Place::Home),
        DOWNLOADS => open_place(owner, Place::Downloads),
        DOCUMENTS => open_place(owner, Place::Documents),
        CREATE => {
            let indices = selected(owner);
            let paths = APP.with_borrow(|app| {
                indices
                    .iter()
                    .filter_map(|&index| match &app.rows.get(index)?.target {
                        Target::Local(path) => Some(path.clone()),
                        Target::Member(_) => None,
                    })
                    .collect()
            });
            create_archive(owner, paths);
        }
        EXTRACT => {
            let indices = selected(owner);
            let request = APP.with_borrow(|app| {
                let Some(Location::Archive { path, .. }) = &app.location else {
                    return None;
                };
                let members = indices
                    .iter()
                    .filter_map(|&index| match &app.rows.get(index)?.target {
                        Target::Member(member) => Some(member.clone()),
                        Target::Local(_) => None,
                    })
                    .collect::<Vec<_>>();
                Some((path.clone(), members))
            });
            if let Some((path, members)) = request
                && let Some(output) = task_form::ask(
                    owner,
                    task_form::Request::Extract {
                        archive: path.clone(),
                        count: members.len(),
                        folder: path
                            .parent()
                            .filter(|p| !p.as_os_str().is_empty())
                            .map(Path::to_owned)
                            .unwrap_or_else(default_folder),
                    },
                )
            {
                let folder = output.destination;
                start_job(
                    owner,
                    crate::messages::t("압축을 푸는 중"),
                    false,
                    move |cancel, counts| {
                        let result = archive::extract_with_progress(
                            &path,
                            &members,
                            Destination::Named(&folder),
                            &cancel,
                            |count, bytes, percent| {
                                counts.percent.store(percent, Relaxed);
                                counts.files.store(count, Relaxed);
                                counts.bytes.store(bytes, Relaxed);
                            },
                        )?;
                        Ok(format!(
                            "{} · {} · {}",
                            crate::messages::t("풀기 완료"),
                            result.count,
                            result.path.display()
                        ))
                    },
                );
            }
        }
        _ => {}
    }
}

fn create_archive(owner: HWND, paths: Vec<PathBuf>) {
    let folder = paths
        .first()
        .and_then(|path| path.parent())
        .filter(|path| !path.as_os_str().is_empty())
        .map(Path::to_owned)
        .or_else(|| {
            APP.with_borrow(|app| {
                app.location
                    .as_ref()
                    .map(|location| location.local_dir().to_owned())
            })
        })
        .unwrap_or_else(default_folder);
    let source_name = paths
        .first()
        .and_then(|path| path.file_name())
        .map(ziplit::archive::normalized_leaf);
    let mut name = source_name.unwrap_or_else(|| crate::messages::t("새 압축").into());
    name.push(".zip");
    if let Some(output) = task_form::ask(
        owner,
        task_form::Request::Create {
            paths,
            folder,
            name,
        },
    ) {
        start_job(
            owner,
            crate::messages::t("ZIP을 만드는 중"),
            false,
            move |cancel, counts| {
                let result = archive::create_with_progress(
                    &output.destination,
                    &output.paths,
                    Method::Fast,
                    &cancel,
                    |count, bytes, percent| {
                        counts.percent.store(percent, Relaxed);
                        counts.files.store(count, Relaxed);
                        counts.bytes.store(bytes, Relaxed);
                    },
                )?;
                Ok(format!(
                    "{} · {} · {}",
                    crate::messages::t("압축 완료"),
                    result.count,
                    result.path.display()
                ))
            },
        );
    }
}

fn start_job(
    owner: HWND,
    label: &'static str,
    auto_close: bool,
    work: impl FnOnce(Arc<AtomicBool>, Arc<Counts>) -> Result<String> + Send + 'static,
) {
    let (send, done) = channel();
    let counts = Arc::new(Counts::default());
    let cancel = Arc::new(AtomicBool::new(false));
    APP.with_borrow_mut(|app| {
        app.operation = Some(Operation {
            done,
            counts: Arc::clone(&counts),
            cancel: Arc::clone(&cancel),
            auto_close,
            label,
        })
    });
    if !auto_close {
        text(owner, STATUS, label);
        update_controls(owner);
    }
    unsafe { SetTimer(owner, TIMER, 25, None) };
    std::thread::spawn(move || {
        let _ = send.send(work(cancel, counts));
    });
}

fn tick(owner: HWND) {
    // 암호창에서도 타이머가 실행되므로 창을 띄우기 전에 상태와 잠금을 놓아요.
    let prompt = APP.with_borrow(|app| {
        let job = app.operation.as_ref()?;
        if job.cancel.load(Relaxed) {
            return None;
        }
        job.counts.prompt.lock().unwrap().take()
    });
    if let Some(prompt) = prompt {
        prompt.show(owner);
        return;
    }
    let loaded = APP.with_borrow_mut(|app| {
        let result = app.loading.as_ref()?.try_recv();
        match result {
            Ok(result) => {
                app.loading = None;
                Some(result)
            }
            Err(TryRecvError::Disconnected) => {
                app.loading = None;
                Some(Err(anyhow::anyhow!("목록을 읽던 작업이 끝났어요.")))
            }
            Err(TryRecvError::Empty) => None,
        }
    });
    match loaded {
        Some(Ok((location, rows, place))) => {
            APP.with_borrow_mut(|app| {
                app.location = Some(location);
                app.rows = rows;
                app.place = place;
            });
            refresh(owner);
        }
        Some(Err(error)) => {
            text(owner, STATUS, &crate::messages::error(error));
            update_controls(owner);
        }
        None => {}
    }
    let done = APP.with_borrow_mut(|app| {
        let job = app.operation.as_ref()?;
        let result = match job.done.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("파일 작업이 중단됐어요.")),
            Err(TryRecvError::Empty) => return None,
        };
        let close = app.closing || (job.auto_close && result.is_ok());
        let compact = job.auto_close;
        let label = job.label;
        let cancelled = job.cancel.load(Relaxed);
        let counts = Arc::clone(&job.counts);
        app.operation = None;
        Some((result, close, cancelled, compact, label, counts))
    });
    if let Some((result, close, cancelled, compact, label, counts)) = done {
        if close {
            unsafe {
                if compact && result.is_ok() && !cancelled && IsWindowVisible(owner) != 0 {
                    KillTimer(owner, TIMER);
                    KillTimer(owner, SHOW_PROGRESS);
                    SendDlgItemMessageW(owner, PROGRESS as i32, PBM_SETPOS, 100, 0);
                    progress::finish(owner, label, &counts);
                    let title = format!("{label} 100% — ZipLit");
                    SetWindowTextW(owner, wide(title.as_ref()).as_ptr());
                    if SetTimer(owner, CLOSE_PROGRESS, 200, None) == 0 {
                        DestroyWindow(owner);
                    }
                } else {
                    DestroyWindow(owner);
                }
            }
            return;
        }
        let failed = result.is_err() && !cancelled;
        let message = result.unwrap_or_else(crate::messages::error);
        if compact {
            unsafe {
                KillTimer(owner, TIMER);
                KillTimer(owner, SHOW_PROGRESS);
                if failed {
                    MessageBoxW(
                        owner,
                        wide(message.as_ref()).as_ptr(),
                        tw!("ZipLit 작업 오류"),
                        MB_OK | MB_ICONERROR,
                    );
                }
                DestroyWindow(owner);
            }
            return;
        }
        update_controls(owner);
        text(owner, STATUS, &message);
        if failed {
            unsafe {
                MessageBoxW(
                    owner,
                    wide(message.as_ref()).as_ptr(),
                    tw!("ZipLit 작업 오류"),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
    } else if let Some((count, bytes, percent, compact, cancelling, label)) =
        APP.with_borrow(|app| {
            let job = app.operation.as_ref()?;
            Some((
                job.counts.files.load(Relaxed),
                job.counts.bytes.load(Relaxed),
                job.counts.percent.load(Relaxed),
                job.auto_close,
                job.cancel.load(Relaxed),
                job.label,
            ))
        })
    {
        unsafe {
            SendDlgItemMessageW(owner, PROGRESS as i32, PBM_SETPOS, usize::from(percent), 0);
            if compact {
                progress::update(owner, label, percent, count, bytes, cancelling);
                let title = format!("{label} {percent}% — ZipLit");
                SetWindowTextW(owner, wide(title.as_ref()).as_ptr());
                return;
            }
        }
        let caption = if cancelling {
            crate::messages::t("취소하는 중")
        } else {
            crate::messages::t("작업 중")
        };
        text(
            owner,
            STATUS,
            &format!("{caption} · {count} · {}", size_label(bytes)),
        );
    }
    if !busy() {
        unsafe { KillTimer(owner, TIMER) };
    }
}

fn keyboard(owner: HWND, message: &MSG) -> bool {
    if message.message != WM_KEYDOWN || unsafe { GetAncestor(message.hwnd, GA_ROOT) } != owner {
        return false;
    }
    let focus = message.hwnd;
    let key = message.wParam as u16;
    if key == VK_ESCAPE && APP.with_borrow(|app| app.operation.is_some()) {
        command(owner, CANCEL);
        return true;
    }
    if busy() {
        return false;
    }
    let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
    if ctrl && key == b'O' as u16 {
        command(owner, OPEN);
        return true;
    }
    if ctrl && key == b'F' as u16 {
        unsafe {
            let search = GetDlgItem(owner, SEARCH as i32);
            SetFocus(search);
            SendMessageW(search, EM_SETSEL, 0, -1);
        }
        return true;
    }
    if ctrl && key == b'L' as u16 {
        unsafe {
            let address = GetDlgItem(owner, ADDRESS as i32);
            SetFocus(address);
            SendMessageW(address, EM_SETSEL, 0, -1);
        }
        return true;
    }
    if focus == unsafe { GetDlgItem(owner, ADDRESS as i32) } && key == VK_RETURN {
        let path = PathBuf::from(read_text(focus));
        if !path.as_os_str().is_empty() {
            navigate(owner, path);
        }
        return true;
    }
    if focus == unsafe { GetDlgItem(owner, LIST as i32) } {
        if key == VK_RETURN {
            activate(owner);
            return true;
        }
        if key == VK_BACK {
            up(owner);
            return true;
        }
    }
    false
}

fn file_dialog(owner: HWND) -> Option<PathBuf> {
    let mut path = vec![0u16; 32768];
    let patterns = ziplit::format_name::EXTENSIONS
        .iter()
        .flat_map(|(_, group)| group.iter().copied())
        .chain(ziplit::formats::ALZ_PART_FILTERS.iter().copied())
        .chain(["0??", "z??", "r??"])
        .map(|ext| format!("*.{ext}"))
        .collect::<Vec<_>>()
        .join(";");
    let filter: Vec<u16> = format!(
        "{}\0{patterns}\0{}\0*.*\0\0",
        crate::messages::t("압축 파일"),
        crate::messages::t("모든 파일")
    )
    .encode_utf16()
    .collect();
    let mut config = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut config) } == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(
        &path[..path.iter().position(|&unit| unit == 0)?],
    )))
}

fn folder_dialog(owner: HWND) -> Option<PathBuf> {
    let info = BROWSEINFOW {
        hwndOwner: owner,
        lpszTitle: tw!("압축을 풀 폴더를 고르세요."),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        ..Default::default()
    };
    let selected = unsafe { SHBrowseForFolderW(&info) };
    if selected.is_null() {
        return None;
    }
    let mut path = vec![0u16; 32768];
    let result = unsafe {
        let ok = SHGetPathFromIDListEx(
            selected,
            path.as_mut_ptr(),
            path.len() as u32,
            GPFIDL_DEFAULT,
        );
        CoTaskMemFree(selected.cast());
        ok
    };
    if result == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(
        &path[..path.iter().position(|&unit| unit == 0)?],
    )))
}

fn dropped(drop: HDROP) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    unsafe {
        for index in 0..DragQueryFileW(drop, u32::MAX, null_mut(), 0) {
            let len = DragQueryFileW(drop, index, null_mut(), 0);
            let mut path = vec![0u16; len as usize + 1];
            let copied = DragQueryFileW(drop, index, path.as_mut_ptr(), len + 1);
            if copied != 0 {
                paths.push(PathBuf::from(OsString::from_wide(&path[..copied as usize])));
            }
        }
        DragFinish(drop);
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    #[test]
    fn progress_centers_in_each_monitors_available_area() {
        for (left, top, right, bottom, dpi, expected) in [
            (0, 0, 1920, 1040, 96, (760, 442, 400, 156)),
            (-2500, -200, 0, 1240, 144, (-1550, 403, 600, 234)),
            (1920, 48, 3840, 1080, 192, (2480, 408, 800, 312)),
        ] {
            let area = RECT {
                left,
                top,
                right,
                bottom,
            };
            assert_eq!(centered_progress_bounds(area, dpi), expected);
        }
    }

    #[test]
    fn drop_keeps_unicode_and_split_paths() {
        let selected = ["C:/테스트/자료.zip", "C:/테스트/분할.7z.002"];
        let paths: Vec<u16> = selected
            .iter()
            .flat_map(|path| wide(path.as_ref()))
            .chain([0])
            .collect();
        unsafe {
            let header_size = size_of::<DROPFILES>();
            let handle = GlobalAlloc(GMEM_MOVEABLE, header_size + paths.len() * size_of::<u16>());
            assert!(!handle.is_null());
            let memory = GlobalLock(handle);
            assert!(!memory.is_null());
            memory.cast::<DROPFILES>().write(DROPFILES {
                pFiles: header_size as u32,
                fWide: 1,
                ..Default::default()
            });
            std::ptr::copy_nonoverlapping(
                paths.as_ptr(),
                memory.cast::<u8>().add(header_size).cast::<u16>(),
                paths.len(),
            );
            GlobalUnlock(handle);
            assert_eq!(dropped(handle.cast()), selected.map(PathBuf::from));
        }
    }
}

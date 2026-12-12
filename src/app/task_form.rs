use super::*;

const DIALOG_USER: i32 = (2 * size_of::<isize>()) as i32;
const NAME: usize = 201;
const PATH: usize = 202;
const CHOOSE: usize = 203;
const SOURCES: usize = 204;
const ADD_FILES: usize = 205;
const ADD_FOLDER: usize = 206;
const ERROR: usize = 207;

pub(super) enum Request {
    Create {
        paths: Vec<PathBuf>,
        folder: PathBuf,
        name: OsString,
    },
    Extract {
        archive: PathBuf,
        count: usize,
        folder: PathBuf,
    },
}

pub(super) struct Output {
    pub(super) destination: PathBuf,
    pub(super) paths: Vec<PathBuf>,
}

struct Form {
    request: Request,
    output: Option<Output>,
}

pub(super) fn ask(owner: HWND, request: Request) -> Option<Output> {
    let mut form = Form {
        request,
        output: None,
    };
    // DLGTEMPLATE와 뒤따르는 메뉴·클래스·제목은 DWORD 경계에서 시작한다.
    let mut words = [0u32; 7];
    words[0] = WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME as u32 | DS_CENTER as u32;
    unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null()),
            words.as_ptr().cast(),
            owner,
            Some(dialog_proc),
            (&mut form as *mut Form) as LPARAM,
        );
    }
    form.output
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    if msg == WM_INITDIALOG {
        unsafe { SetWindowLongPtrW(dialog, DIALOG_USER, lparam) };
        let form = unsafe { &*(lparam as *const Form) };
        if !build(dialog, &form.request) {
            unsafe { EndDialog(dialog, 0) };
        }
        return 1;
    }
    if msg != WM_COMMAND {
        return 0;
    }
    let id = wparam & 0xffff;
    let pointer = unsafe { GetWindowLongPtrW(dialog, DIALOG_USER) } as *mut Form;
    if pointer.is_null() {
        return 0;
    }
    let form = unsafe { &mut *pointer };
    match id {
        id if id == IDOK as usize => submit(dialog, form),
        id if id == IDCANCEL as usize => {
            unsafe { EndDialog(dialog, 0) };
        }
        CHOOSE => {
            if let Some(path) = folder_dialog(dialog) {
                set_value(dialog, PATH, path.as_os_str());
            }
        }
        ADD_FILES | ADD_FOLDER => {
            let chosen = if id == ADD_FILES {
                choose_files(dialog)
            } else {
                folder_dialog(dialog).into_iter().collect()
            };
            if let Request::Create { paths, .. } = &mut form.request {
                for path in chosen {
                    if !paths.contains(&path) {
                        paths.push(path);
                    }
                }
                source_status(dialog, paths);
                text(dialog, ERROR, "");
            }
        }
        _ => return 0,
    }
    1
}

fn set_value(dialog: HWND, id: usize, value: &std::ffi::OsStr) {
    let value = wide(value);
    unsafe { SetWindowTextW(GetDlgItem(dialog, id as i32), value.as_ptr()) };
}

fn source_status(dialog: HWND, paths: &[PathBuf]) {
    let label = match paths {
        [] => crate::messages::t("선택한 파일 없음").to_owned(),
        [path] => path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned(),
        paths => format!("{}{}", paths.len(), crate::messages::t("개 선택")),
    };
    text(dialog, SOURCES, &label);
}

fn submit(dialog: HWND, form: &mut Form) {
    let path = PathBuf::from(read_text(unsafe { GetDlgItem(dialog, PATH as i32) }));
    if !path.is_dir() {
        text(
            dialog,
            ERROR,
            crate::messages::t("저장할 폴더를 확인해 주세요."),
        );
        return;
    }
    let (destination, paths) = match &mut form.request {
        Request::Create { paths, .. } => {
            if paths.is_empty() {
                text(
                    dialog,
                    ERROR,
                    crate::messages::t("압축할 파일이나 폴더를 추가해 주세요."),
                );
                return;
            }
            let value = read_text(unsafe { GetDlgItem(dialog, NAME as i32) });
            let value = value.to_string_lossy();
            let value = value.trim();
            if value.is_empty()
                || value.ends_with('.')
                || value
                    .chars()
                    .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
            {
                text(
                    dialog,
                    ERROR,
                    crate::messages::t("ZIP에 사용할 파일 이름을 입력해 주세요."),
                );
                return;
            }
            let mut destination = path.join(value);
            if !archive::is_zip(&destination) {
                let mut name = destination.into_os_string();
                name.push(".zip");
                destination = PathBuf::from(name);
            }
            (destination, std::mem::take(paths))
        }
        Request::Extract { .. } => (path, Vec::new()),
    };
    form.output = Some(Output { destination, paths });
    unsafe { EndDialog(dialog, IDOK as isize) };
}

fn build(dialog: HWND, request: &Request) -> bool {
    let create = matches!(request, Request::Create { .. });
    let (title, action) = if create {
        (crate::messages::t("새 압축"), tw!("압축하기"))
    } else {
        (crate::messages::t("압축 풀기"), tw!("풀기"))
    };
    let parent = unsafe { GetWindow(dialog, GW_OWNER) };
    let font = unsafe { SendMessageW(GetDlgItem(parent, OPEN as i32), WM_GETFONT, 0, 0) };
    let child = |id, class, label, x, y, width, height, style| {
        let handle = unsafe {
            CreateWindowExW(
                0,
                class,
                label,
                WS_CHILD | WS_VISIBLE | style,
                scaled(dialog, x),
                scaled(dialog, y),
                scaled(dialog, width),
                scaled(dialog, height),
                dialog,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            )
        };
        if !handle.is_null() {
            unsafe { SendMessageW(handle, WM_SETFONT, font as usize, 0) };
        }
        !handle.is_null()
    };
    let height = if create { 267 } else { 212 };
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: scaled(dialog, 458),
        bottom: scaled(dialog, height),
    };
    unsafe {
        AdjustWindowRectEx(
            &mut frame,
            GetWindowLongW(dialog, GWL_STYLE) as u32,
            0,
            GetWindowLongW(dialog, GWL_EXSTYLE) as u32,
        );
        let mut anchor = RECT::default();
        GetWindowRect(parent, &mut anchor);
        let width = frame.right - frame.left;
        let height = frame.bottom - frame.top;
        SetWindowPos(
            dialog,
            null_mut(),
            (anchor.left + anchor.right - width) / 2,
            (anchor.top + anchor.bottom - height) / 2,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        SetWindowTextW(dialog, wide(title.as_ref()).as_ptr());
    }
    let label = w!("STATIC");
    let button = w!("BUTTON");
    let edit = w!("EDIT");
    let entry = WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32;
    let press = WS_TABSTOP | BS_PUSHBUTTON as u32;
    let headline = match request {
        Request::Create { paths, name, .. } => {
            if !child(0, label, tw!("파일 이름"), 16, 15, 420, 20, 0)
                || !child(NAME, edit, w!(""), 16, 37, 426, 28, entry)
                || !child(ADD_FILES, button, tw!("파일 추가"), 16, 135, 82, 28, press)
                || !child(
                    ADD_FOLDER,
                    button,
                    tw!("폴더 추가"),
                    106,
                    135,
                    82,
                    28,
                    press,
                )
                || !child(
                    SOURCES,
                    label,
                    w!(""),
                    198,
                    136,
                    244,
                    26,
                    SS_CENTERIMAGE | SS_ENDELLIPSIS,
                )
            {
                return false;
            }
            set_value(dialog, NAME, name);
            source_status(dialog, paths);
            (tw!("저장 위치"), 78)
        }
        Request::Extract { archive, count, .. } => {
            if !child(
                SOURCES,
                label,
                w!(""),
                16,
                15,
                426,
                27,
                SS_CENTERIMAGE | SS_ENDELLIPSIS,
            ) || !child(
                0,
                label,
                tw!("같은 이름의 폴더가 있으면 (2), (3)을 붙여요."),
                16,
                103,
                426,
                22,
                0,
            ) {
                return false;
            }
            let archive = archive
                .file_name()
                .unwrap_or(archive.as_os_str())
                .to_string_lossy();
            let selection = if *count == 0 {
                crate::messages::t("전체 항목").to_owned()
            } else {
                format!("{count}{}", crate::messages::t("개 선택"))
            };
            text(dialog, SOURCES, &format!("{archive}  ·  {selection}"));
            (tw!("풀 위치"), 47)
        }
    };
    if !child(0, label, headline.0, 16, headline.1, 426, 20, 0)
        || !child(PATH, edit, w!(""), 16, headline.1 + 21, 341, 28, entry)
        || !child(
            CHOOSE,
            button,
            tw!("찾아보기"),
            365,
            headline.1 + 21,
            77,
            28,
            press,
        )
        || !child(
            ERROR,
            label,
            w!(""),
            16,
            height - 92,
            426,
            30,
            SS_CENTERIMAGE | SS_ENDELLIPSIS,
        )
        || !child(
            IDCANCEL as usize,
            button,
            tw!("취소"),
            270,
            height - 51,
            76,
            31,
            press,
        )
        || !child(
            IDOK as usize,
            button,
            action,
            354,
            height - 51,
            88,
            31,
            WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        )
    {
        return false;
    }
    let folder = match request {
        Request::Create { folder, .. } | Request::Extract { folder, .. } => folder,
    };
    set_value(dialog, PATH, folder.as_os_str());
    true
}

fn choose_files(owner: HWND) -> Vec<PathBuf> {
    let mut data = vec![0u16; 32768];
    let mut options = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: tw!("모든 파일", "\0*.*\0"),
        lpstrFile: data.as_mut_ptr(),
        nMaxFile: data.len() as u32,
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_ALLOWMULTISELECT,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut options) } == 0 {
        return Vec::new();
    }
    let mut parts = data
        .split(|&unit| unit == 0)
        .take_while(|part| !part.is_empty());
    let Some(first) = parts.next() else {
        return Vec::new();
    };
    let first = PathBuf::from(OsString::from_wide(first));
    let rest: Vec<_> = parts
        .map(|part| first.join(OsString::from_wide(part)))
        .collect();
    if rest.is_empty() { vec![first] } else { rest }
}

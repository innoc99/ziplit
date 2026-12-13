use super::*;
use std::sync::mpsc::{RecvTimeoutError, Sender};
use std::time::Duration;

pub(super) fn extract(
    path: &Path,
    cancel: &AtomicBool,
    mut ask: impl FnMut(bool) -> Result<Option<String>>,
    mut progress: impl FnMut(usize, u64, u8),
) -> Result<archive::Summary> {
    let mut password = None;
    loop {
        anyhow::ensure!(!cancel.load(Relaxed), "작업을 취소했어요.");
        let err = match archive::extract_configured(
            path,
            &[],
            Destination::Smart,
            cancel,
            archive::Performance::default(),
            password.as_deref(),
            &mut progress,
        ) {
            Ok(result) => return Ok(result),
            Err(e) => e,
        };
        let invalid = archive::invalid_password(&err);
        if !invalid && !err.is::<archive::PasswordRequired>() {
            return Err(err);
        }
        anyhow::ensure!(!cancel.load(Relaxed), "작업을 취소했어요.");
        password = ask(invalid)?;
        if password.is_none() {
            cancel.store(true, Relaxed);
            anyhow::bail!("작업을 취소했어요.");
        }
    }
}

pub(super) struct Prompt {
    name: OsString,
    invalid: bool,
    reply: Sender<Result<Option<String>>>,
    value: Option<String>,
}

pub(super) fn request(
    counts: &Counts,
    path: &Path,
    invalid: bool,
    cancel: &AtomicBool,
) -> Result<Option<String>> {
    let (reply, rx) = channel();
    *counts.prompt.lock().unwrap() = Some(Prompt {
        name: path.file_name().unwrap_or_default().to_owned(),
        invalid,
        reply,
        value: None,
    });
    loop {
        if cancel.load(Relaxed) {
            return Ok(None);
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(_) => anyhow::bail!("ZipLit 창을 만들 수 없어요."),
        }
    }
}

const FIELD: i32 = 301;
const USER: i32 = (2 * size_of::<isize>()) as i32;
impl Prompt {
    pub(super) fn show(mut self, owner: HWND) {
        let mut template = [0u32; 7];
        template[0] = WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME as u32 | DS_CENTER as u32;
        let rc = unsafe {
            KillTimer(owner, SHOW_PROGRESS);
            ShowWindow(owner, SW_SHOWNOACTIVATE);
            DialogBoxIndirectParamW(
                GetModuleHandleW(null()),
                template.as_ptr().cast(),
                owner,
                Some(dialog),
                (&mut self as *mut Self) as LPARAM,
            )
        };
        let result = if rc == -1 {
            Err(anyhow::anyhow!("ZipLit 창을 만들 수 없어요."))
        } else {
            Ok(self.value)
        };
        let _ = self.reply.send(result);
    }
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                SetWindowLongPtrW(hwnd, USER, lp);
                let p = &*(lp as *const Prompt);
                if !build(hwnd, &p.name, p.invalid) {
                    EndDialog(hwnd, -1);
                } else {
                    shell_theme::apply(hwnd, &[FIELD, IDOK, IDCANCEL]);
                    SetFocus(GetDlgItem(hwnd, FIELD));
                }
                0
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_ACTIVATE if msg != WM_ACTIVATE || wp & 0xffff != 0 => {
                shell_theme::apply(hwnd, &[FIELD, IDOK, IDCANCEL]);
                0
            }
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT if shell_theme::dark() =>
                shell_theme::brush(wp as HDC, msg == WM_CTLCOLOREDIT) as isize,
            WM_COMMAND if wp & 0xffff == IDOK as usize => {
                let field = GetDlgItem(hwnd, FIELD);
                let value = read_text(field);
                if !value.is_empty() {
                    let ptr = GetWindowLongPtrW(hwnd, USER) as *mut Prompt;
                    if !ptr.is_null() {
                        (*ptr).value = Some(value.to_string_lossy().into_owned());
                        SetWindowTextW(field, w!(""));
                        EndDialog(hwnd, IDOK as isize);
                    }
                } else {
                    SetFocus(field);
                }
                1
            }
            WM_CLOSE | WM_COMMAND if msg == WM_CLOSE || wp & 0xffff == IDCANCEL as usize => {
                EndDialog(hwnd, 0);
                1
            }
            _ => 0,
        }
    }
}

fn build(hwnd: HWND, name: &std::ffi::OsStr, invalid: bool) -> bool {
    let dip = |v| scaled(hwnd, v);
    unsafe {
        let owner = GetWindow(hwnd, GW_OWNER);
        let font = SendMessageW(GetDlgItem(owner, STATUS as i32), WM_GETFONT, 0, 0);
        let mut anchor = RECT::default();
        GetWindowRect(owner, &mut anchor);
        let mut frame = RECT {
            left: 0,
            top: 0,
            right: dip(408),
            bottom: dip(154),
        };
        AdjustWindowRectEx(
            &mut frame,
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            0,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
        );
        let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
        SetWindowPos(
            hwnd,
            null_mut(),
            (anchor.left + anchor.right - width) / 2,
            (anchor.top + anchor.bottom - height) / 2,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        SetWindowTextW(hwnd, tw!("압축 파일 암호 입력"));
        let filename = wide(name);
        let hint = if invalid {
            tw!("암호가 맞지 않아요. 다시 입력해 주세요.")
        } else {
            tw!("압축 파일 암호 입력")
        };
        for (id, class, label, x, y, width, height, style) in [
            (
                0,
                w!("STATIC"),
                filename.as_ptr(),
                16,
                10,
                376,
                22,
                SS_ENDELLIPSIS | windows_sys::Win32::System::SystemServices::SS_NOPREFIX,
            ),
            (0, w!("STATIC"), hint, 16, 36, 376, 22, 0),
            (
                FIELD,
                w!("EDIT"),
                w!(""),
                16,
                61,
                376,
                28,
                WS_BORDER | WS_TABSTOP | (ES_PASSWORD | ES_AUTOHSCROLL) as u32,
            ),
            (
                IDOK,
                w!("BUTTON"),
                tw!("풀기"),
                188,
                108,
                98,
                30,
                WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            ),
            (
                IDCANCEL,
                w!("BUTTON"),
                tw!("취소"),
                294,
                108,
                98,
                30,
                WS_TABSTOP,
            ),
        ] {
            let child = CreateWindowExW(
                0,
                class,
                label,
                WS_CHILD | WS_VISIBLE | style,
                dip(x),
                dip(y),
                dip(width),
                dip(height),
                hwnd,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            if child.is_null() {
                return false;
            }
            SendMessageW(child, WM_SETFONT, font as usize, 0);
        }
    }
    true
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};
    #[test]
    fn smart_retry_cancel_and_collision() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let path = root.join("locked.zip");
        let cancel = AtomicBool::new(false);
        let make = |names: &[&str]| -> Result<()> {
            let mut out = zip::ZipWriter::new(fs::File::create(&path)?);
            for name in names {
                out.start_file(
                    *name,
                    zip::write::SimpleFileOptions::default()
                        .with_aes_encryption(zip::AesMode::Aes256, " pass "),
                )?;
                out.write_all(b"new")?;
            }
            out.finish()?;
            Ok(())
        };
        make(&["folder/a.txt"])?;
        assert!(extract(&path, &cancel, |_| Ok(None), |_, _, _| {}).is_err());
        assert!(cancel.swap(false, Relaxed));
        assert_eq!(fs::read_dir(root)?.count(), 1);
        let mut prompts = Vec::new();
        let done = extract(
            &path,
            &cancel,
            |invalid| {
                prompts.push(invalid);
                Ok(Some(if invalid { " pass " } else { "wrong" }.to_owned()))
            },
            |_, _, _| {},
        )?;
        assert_eq!(prompts, [false, true]);
        assert_eq!(done.count, 1);
        let run = || extract(&path, &cancel, |_| Ok(Some(" pass ".into())), |_, _, _| {});
        assert_eq!(fs::read(root.join("folder/a.txt"))?, b"new");
        fs::write(root.join("folder/a.txt"), b"old")?;
        run()?;
        assert_eq!(fs::read(root.join("folder/a.txt"))?, b"old");
        assert_eq!(fs::read(root.join("folder (2)/a.txt"))?, b"new");
        make(&["one.txt"])?;
        run()?;
        assert_eq!(fs::read(root.join("one.txt"))?, b"new");
        run()?;
        assert_eq!(fs::read(root.join("locked/one.txt"))?, b"new");
        make(&["one.txt", "two.txt"])?;
        run()?;
        assert_eq!(fs::read(root.join("locked (2)/two.txt"))?, b"new");
        Ok(())
    }
    #[test]
    fn plain_zip_skips_prompt_and_pending_request_can_cancel() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("normal.zip");
        let mut out = zip::ZipWriter::new(fs::File::create(&path)?);
        out.start_file("plain.txt", zip::write::SimpleFileOptions::default())?;
        out.write_all(b"normal")?;
        out.finish()?;
        let cancel = AtomicBool::new(false);
        extract(
            &path,
            &cancel,
            |_| panic!("일반 파일에서 암호 요청"),
            |_, _, _| {},
        )?;
        assert_eq!(fs::read(tmp.path().join("plain.txt"))?, b"normal");
        let counts = Counts::default();
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| request(&counts, &path, false, &cancel));
            for _ in 0..200 {
                if counts.prompt.lock().unwrap().is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            cancel.store(true, Relaxed);
            assert!(worker.join().unwrap().unwrap().is_none());
            assert_eq!(
                counts.prompt.lock().unwrap().take().unwrap().name,
                "normal.zip"
            );
        });
        Ok(())
    }

    #[test]
    fn masked_field_in_hidden_window() {
        unsafe {
            let owner = CreateWindowExW(
                0,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                410,
                180,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!owner.is_null());
            assert!(build(owner, "safe.zip".as_ref(), true));
            let field = GetDlgItem(owner, FIELD);
            assert_ne!(GetWindowLongW(field, GWL_STYLE) & ES_PASSWORD, 0);
            SetWindowTextW(field, w!(" pass "));
            assert_eq!(read_text(field), " pass ");
            DestroyWindow(owner);
        }
    }
}

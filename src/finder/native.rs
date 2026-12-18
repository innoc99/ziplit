use super::*;
use std::{
    ffi::{CStr, CString, c_char, c_void},
    time::{Duration, Instant},
};

static CANCEL: AtomicBool = AtomicBool::new(false);
unsafe extern "C" {
    fn zl_show(
        title: *const c_char,
        name: *const c_char,
        cancel: *const c_char,
        ok: *const c_char,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
        stop: extern "C" fn(),
    );
    fn zl_update(percent: u8, info: *const c_char);
    fn zl_password(title: *const c_char, name: *const c_char) -> *mut c_char;
    fn zl_free(value: *mut c_char);
    fn zl_alert(title: *const c_char, detail: *const c_char);
}

fn c(s: &str) -> CString {
    CString::new(s.replace('\0', "�")).unwrap()
}
extern "C" fn stop() {
    CANCEL.store(true, Relaxed)
}

fn ask(path: &std::path::Path, invalid: bool) -> Option<String> {
    let title = if invalid {
        t("암호가 맞지 않아요. 다시 입력해 주세요.")
    } else {
        t("압축 파일 암호 입력")
    };
    // AppKit에서 복사한 문자열의 소유권을 받아 사용 직후 반환해요.
    unsafe {
        let value = zl_password(c(title).as_ptr(), c(&path.to_string_lossy()).as_ptr());
        if value.is_null() {
            return None;
        }
        let password = CStr::from_ptr(value).to_string_lossy().into_owned();
        zl_free(value);
        Some(password)
    }
}

extern "C" fn work(context: *mut c_void) {
    // 한 프로세스에서 한 번만 호출하며 Rust 오류가 C 경계를 넘지 않게 해요.
    let result = std::panic::catch_unwind(|| {
        let job = unsafe { Box::from_raw(context.cast::<Job>()) };
        let mut last = None::<Instant>;
        job.execute(&CANCEL, ask, |count, bytes, percent| {
            if percent != 100 && last.is_some_and(|at| at.elapsed() < Duration::from_millis(90)) {
                return;
            }
            last = Some(Instant::now());
            let info = format!("{count} · {}", crate::messages::size_label(bytes));
            unsafe { zl_update(percent, c(&info).as_ptr()) }
        })
    });
    let (title, message) = match result {
        Ok(Ok(0)) => return,
        Ok(Ok(n)) => (t("건너뛴 항목"), n.to_string()),
        Ok(Err(_)) if CANCEL.load(Relaxed) => return,
        Ok(Err(err)) => (t("ZipLit 작업 오류"), crate::messages::error(err)),
        Err(_) => (t("ZipLit 작업 오류"), String::new()),
    };
    unsafe { zl_alert(c(title).as_ptr(), c(&message).as_ptr()) }
}

pub fn run(job: Job) {
    let (title, path) = match &job {
        Job::Create(paths) => (t("ZIP 압축"), &paths[0]),
        Job::Extract(paths) => (t("압축 풀기"), &paths[0]),
        Job::Add(path, _) => (t("파일 추가"), path),
    };
    let name = c(&path.file_name().unwrap_or_default().to_string_lossy());
    unsafe {
        zl_show(
            c(title).as_ptr(),
            name.as_ptr(),
            c(t("취소")).as_ptr(),
            c(t("확인")).as_ptr(),
            Box::into_raw(Box::new(job)).cast(),
            work,
            stop,
        )
    }
}

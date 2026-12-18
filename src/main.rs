#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(any(windows, target_os = "macos"))]
use ziplit::language;
#[cfg(any(windows, target_os = "macos"))]
mod desktop;
#[cfg(any(target_os = "macos", all(test, windows)))]
mod finder;
#[cfg(any(windows, target_os = "macos"))]
mod messages;
#[cfg(windows)]
mod theme;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::theme;

#[cfg(any(windows, target_os = "macos"))]
fn add_request(
    args: &[std::ffi::OsString],
) -> Option<(std::path::PathBuf, Vec<std::path::PathBuf>)> {
    let [flag, separator, archive, sources @ ..] = args else {
        return None;
    };
    let path = std::path::PathBuf::from(archive);
    if flag != "--add-to-zip"
        || separator != "--"
        || !path.is_absolute()
        || !ziplit::archive::is_zip(&path)
        || sources.is_empty()
        || sources
            .iter()
            .any(|p| !std::path::Path::new(p).is_absolute())
    {
        return None;
    }
    Some((path, sources.iter().map(std::path::PathBuf::from).collect()))
}

fn main() {
    #[cfg(any(windows, target_os = "macos"))]
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(target_os = "macos")]
    if let Some(job) = finder::request(&args) {
        return finder::run(job);
    }
    #[cfg(windows)]
    if let Some((path, sources)) = add_request(&args) {
        return desktop::run(Some(path), sources);
    }
    #[cfg(target_os = "macos")]
    desktop::run(
        args.into_iter()
            .map(std::path::PathBuf::from)
            .find(|path| path.exists())
            .and_then(|path| std::path::absolute(path).ok()),
        Vec::new(),
    );
    #[cfg(windows)]
    {
        if args.is_empty()
            && let Ok(exe) = std::env::current_exe()
            && ziplit::format_name::is_self_extracting(&exe)
        {
            app::run(vec!["--extract-smart".into(), exe.into_os_string()]);
        } else if app::is_shell_job(&args) {
            app::run(args);
        } else {
            let path = args
                .into_iter()
                .find(|arg| arg != "--" && arg != "--extract-smart" && arg != "--create-zip")
                .map(std::path::PathBuf::from)
                .map(|path| std::path::absolute(&path).unwrap_or(path));
            desktop::run(path, Vec::new());
        }
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
#[test]
fn shell_add_requires_explicit_target_and_sources() {
    let dir = tempfile::tempdir().unwrap();
    let zip = dir.path().join("기존 자료.ZIP");
    let file = dir.path().join("--파일.txt");
    let folder = dir.path().join("새 폴더");
    let args = [
        "--add-to-zip".into(),
        "--".into(),
        zip.clone().into_os_string(),
        file.clone().into_os_string(),
        folder.clone().into_os_string(),
    ];
    assert!(add_request(&args[..3]).is_none());
    assert!(add_request(&args[1..]).is_none());
    assert_eq!(add_request(&args), Some((zip, vec![file, folder])));
}

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
use ziplit::language;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod messages;
#[cfg(windows)]
mod theme;

fn main() {
    #[cfg(windows)]
    {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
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
            desktop::run(path);
        }
    }
}

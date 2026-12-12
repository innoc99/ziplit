#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
use ziplit::language;
#[cfg(windows)]
mod messages;
#[cfg(windows)]
mod desktop;

fn main() {
    #[cfg(windows)]
    {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        if app::is_shell_job(&args) {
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

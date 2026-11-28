#![windows_subsystem = "windows"]

mod app;
mod chrome;
mod document;
mod editor;
mod highlight;
mod settings;
mod theme;

fn main() -> std::process::ExitCode {
    let path = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    match app::run(path.as_deref()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            app::show_error(None, &format!("Umay Not Defteri başlatılamadı.\n\n{error}"));
            std::process::ExitCode::FAILURE
        }
    }
}

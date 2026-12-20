#![windows_subsystem = "windows"]
mod logging;
mod model;
mod settings;
mod win;
fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "update")
    {
        std::process::exit(win::update_cli());
    }
    if let Err(error) = win::run() {
        win::fatal(&error);
    }
}

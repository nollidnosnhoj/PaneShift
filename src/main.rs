#![windows_subsystem = "windows"]
mod model;
mod settings;
mod win;
fn main() {
    if let Err(error) = win::run() {
        win::fatal(&error);
    }
}

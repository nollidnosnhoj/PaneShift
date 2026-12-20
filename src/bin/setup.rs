#![windows_subsystem = "windows"]

#[path = "../win/setup.rs"]
mod setup;

fn main() {
    if let Err(error) = setup::run() {
        setup::report(&error);
        std::process::exit(1);
    }
}

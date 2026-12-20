// All raw Win32 calls live in this module tree. Handles are used only on the UI
// thread; callback pointers and user-data allocations outlive message dispatch.
#![allow(unsafe_op_in_unsafe_fn)]
mod app;
mod keyboard;
mod logs;
#[cfg(test)]
mod smoke;
mod ui;
mod update;
mod windows;
pub(crate) use app::run;
use std::{os::windows::ffi::OsStrExt, path::Path};
pub(crate) use update::cli as update_cli;
use windows_sys::Win32::{Foundation::*, Storage::FileSystem::*, UI::WindowsAndMessaging::*};
pub(super) fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
pub(super) fn path_wide(value: &Path) -> Vec<u16> {
    value.as_os_str().encode_wide().chain(Some(0)).collect()
}
pub(super) fn error(context: &str) -> String {
    let e = std::io::Error::last_os_error();
    if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
        format!("{context}: access denied. The target may run at a higher privilege level. ({e})")
    } else {
        format!("{context}: {e}")
    }
}
pub(crate) fn replace_file(from: &Path, to: &Path) -> Result<(), String> {
    unsafe {
        if MoveFileExW(
            path_wide(from).as_ptr(),
            path_wide(to).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        ) == 0
        {
            Err(error("Save settings"))
        } else {
            Ok(())
        }
    }
}
pub(crate) fn fatal(message: &str) {
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(message).as_ptr(),
            wide("PaneShift").as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

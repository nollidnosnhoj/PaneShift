//! Native adapters for the logger: time, notification, and opening the log directory.
use super::{path_wide, wide};
use crate::logging::Logger;
use std::{mem::zeroed, ptr::null};
use windows_sys::Win32::{
    Foundation::*,
    System::{SystemInformation::*, Time::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub(super) const UPDATE: u32 = WM_APP + 4;
pub(super) fn timestamp() -> String {
    unsafe {
        let mut utc = zeroed();
        GetSystemTime(&mut utc);
        let mut local = zeroed();
        let mut utc_ft = zeroed();
        let mut local_ft = zeroed();
        let success = SystemTimeToTzSpecificLocalTime(null(), &utc, &mut local) != 0
            && SystemTimeToFileTime(&utc, &mut utc_ft) != 0
            && SystemTimeToFileTime(&local, &mut local_ft) != 0;
        let value =
            |t: FILETIME| ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as i64;
        let offset = if success {
            (value(local_ft) - value(utc_ft)) / 600_000_000
        } else {
            local = utc;
            0
        };
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}{}{:02}:{:02}",
            local.wYear,
            local.wMonth,
            local.wDay,
            local.wHour,
            local.wMinute,
            local.wSecond,
            local.wMilliseconds,
            if offset < 0 { '-' } else { '+' },
            offset.abs() / 60,
            offset.abs() % 60
        )
    }
}

pub(super) unsafe fn open_folder(parent: HWND, logger: &Logger) -> Result<(), String> {
    let folder = logger.folder.as_ref().ok_or("Log folder is unavailable")?;
    let result = ShellExecuteW(
        parent,
        wide("open").as_ptr(),
        path_wide(folder).as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL,
    ) as isize;
    if result <= 32 {
        Err(format!("Open log folder failed (shell code {result})"))
    } else {
        Ok(())
    }
}

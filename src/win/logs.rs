//! Native adapters for the logger: time, notification, and the read-only viewer.
use super::{path_wide, wide};
use crate::logging::Logger;
use std::{
    mem::{size_of, zeroed},
    ptr::null,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{SystemInformation::*, Time::*},
    UI::{Controls::*, Input::KeyboardAndMouse::EnableWindow, Shell::*, WindowsAndMessaging::*},
};

pub(super) const UPDATE: u32 = WM_APP + 4;
pub(super) const TABS: usize = 120;
pub(super) const TEXT: usize = 121;
pub(super) const COPY: usize = 122;
pub(super) const FOLDER: usize = 123;
pub(super) const DIAGNOSTIC: usize = 124;
pub(super) const HEALTH: usize = 125;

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

#[derive(Default)]
pub(super) struct Viewer {
    shown: String,
    evicted: u64,
}
impl Viewer {
    pub unsafe fn refresh(&mut self, parent: HWND, logger: &Logger) {
        let health = format!(
            "{} | {} older entries removed from view | {} file entries lost",
            logger.failure.as_deref().unwrap_or("File logging active"),
            logger.evicted,
            logger.dropped
        );
        SetWindowTextW(GetDlgItem(parent, HEALTH as i32), wide(&health).as_ptr());
        EnableWindow(
            GetDlgItem(parent, FOLDER as i32),
            logger.folder.is_some() as i32,
        );
        let next = logger.text();
        if next == self.shown {
            return;
        }
        let edit = GetDlgItem(parent, TEXT as i32);
        let mut first = 0u32;
        let mut last = 0u32;
        SendMessageW(
            edit,
            EM_GETSEL,
            &mut first as *mut _ as usize,
            &mut last as *mut _ as isize,
        );
        let top = SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        let horizontal = GetScrollPos(edit, SB_HORZ);
        let mut scroll: SCROLLINFO = zeroed();
        scroll.cbSize = size_of::<SCROLLINFO>() as u32;
        scroll.fMask = SIF_ALL;
        GetScrollInfo(edit, SB_VERT, &mut scroll);
        let follow = self.shown.is_empty()
            || scroll.nPos >= scroll.nMax - scroll.nPage.saturating_sub(1) as i32;
        let removed_lines = (logger.evicted - self.evicted) as usize;
        let removed_chars: usize = self
            .shown
            .split_inclusive('\n')
            .take(removed_lines)
            .map(|s| s.encode_utf16().count())
            .sum();
        SendMessageW(edit, WM_SETREDRAW, 0, 0);
        SetWindowTextW(edit, wide(&next).as_ptr());
        // Restoring selection does not move the viewport unless EM_SCROLLCARET is sent.
        SendMessageW(
            edit,
            EM_SETSEL,
            first.saturating_sub(removed_chars as u32) as usize,
            last.saturating_sub(removed_chars as u32) as isize,
        );
        if follow {
            SendMessageW(edit, WM_VSCROLL, SB_BOTTOM as usize, 0);
        } else {
            let current = SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
            SendMessageW(
                edit,
                EM_LINESCROLL,
                0,
                (top - removed_lines as isize).max(0) - current,
            );
        }
        // Scrollbar positions use native units; EM_LINESCROLL uses character
        // widths and would multiply the saved horizontal offset on each refresh.
        SendMessageW(
            edit,
            WM_HSCROLL,
            SB_THUMBPOSITION as usize | ((horizontal as usize) << 16),
            0,
        );
        SendMessageW(edit, WM_SETREDRAW, 1, 0);
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(edit, null(), 1);
        self.shown = next;
        self.evicted = logger.evicted;
    }

    pub unsafe fn copy_all(parent: HWND) {
        let edit = GetDlgItem(parent, TEXT as i32);
        let mut first = 0u32;
        let mut last = 0u32;
        SendMessageW(
            edit,
            EM_GETSEL,
            &mut first as *mut _ as usize,
            &mut last as *mut _ as isize,
        );
        SendMessageW(edit, EM_SETSEL, 0, -1);
        SendMessageW(edit, WM_COPY, 0, 0);
        SendMessageW(edit, EM_SETSEL, first as usize, last as isize);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::{Category, HISTORY_LIMIT, Level};
    use std::{ptr::null_mut, sync::Arc};

    #[test]
    #[ignore = "creates native controls on the interactive desktop"]
    fn viewer_preserves_horizontal_scroll_and_selection_during_eviction() {
        unsafe {
            struct Window(HWND);
            impl Drop for Window {
                fn drop(&mut self) {
                    unsafe {
                        DestroyWindow(self.0);
                    }
                }
            }
            let parent = Window(CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                wide("PaneShift log viewer test").as_ptr(),
                WS_POPUP,
                0,
                0,
                400,
                300,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            ));
            assert!(!parent.0.is_null());
            let edit = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                wide("").as_ptr(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_HSCROLL
                    | WS_VSCROLL
                    | ES_MULTILINE as u32
                    | ES_READONLY as u32
                    | ES_AUTOHSCROLL as u32,
                0,
                0,
                390,
                250,
                parent.0,
                TEXT as HMENU,
                null_mut(),
                null(),
            );
            assert!(!edit.is_null());
            SendMessageW(edit, EM_SETLIMITTEXT, 32 * 1024 * 1024, 0);
            let mut logger = Logger::new(None, timestamp, Arc::new(|| {}));
            for n in 0..HISTORY_LIMIT {
                logger.record(
                    Level::Info,
                    Category::Command,
                    &format!("{n} {}", "long line ".repeat(60)),
                );
            }
            logger.shutdown();
            // The file-open warning, if present, is also part of bounded history.
            let removed_chars = logger.history.front().unwrap().encode_utf16().count() + 2;
            let mut viewer = Viewer::default();
            viewer.refresh(parent.0, &logger);
            SendMessageW(edit, WM_VSCROLL, SB_TOP as usize, 0);
            SendMessageW(edit, EM_LINESCROLL, 20, 5);
            let horizontal = GetScrollPos(edit, SB_HORZ);
            let top = SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
            assert!(horizontal > 0);
            SendMessageW(
                edit,
                EM_SETSEL,
                removed_chars + 10,
                (removed_chars + 20) as isize,
            );
            logger.record(Level::Info, Category::Command, "new entry");
            viewer.refresh(parent.0, &logger);
            assert_eq!(
                GetScrollPos(edit, SB_HORZ),
                horizontal,
                "Horizontal reading position changed"
            );
            assert_eq!(SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0), top - 1);
            assert_eq!(SendMessageW(edit, EM_GETSEL, 0, 0), 10 | (20 << 16));
        }
    }
}

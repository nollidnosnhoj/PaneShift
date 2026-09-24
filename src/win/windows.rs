use super::{error, wide};
use crate::logging::Level;
use crate::model::{
    Command, Monitor, Rect, UndoStore, adjacent_monitor, order_monitors, placement, transfer,
};
use std::{
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::Threading::*,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

const IDENTITY: &str = "PaneShift.WindowIdentity.1";
#[derive(Debug)]
pub(super) struct Failure {
    pub message: String,
    pub level: Level,
}
impl Failure {
    fn skipped(message: &str) -> Self {
        Self {
            message: message.into(),
            level: Level::Info,
        }
    }
    fn constrained(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            level: Level::Warn,
        }
    }
}
impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            level: Level::Error,
        }
    }
}
impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}
#[derive(Clone)]
pub(super) struct Snapshot {
    hwnd: HWND,
    pid: u32,
    tid: u32,
    token: usize,
    normal: Rect,
    maximized: bool,
    monitor: Monitor,
}
pub(super) struct Manager {
    undo: UndoStore<Snapshot>,
    serial: usize,
}
impl Default for Manager {
    fn default() -> Self {
        Self {
            undo: UndoStore::default(),
            serial: 1,
        }
    }
}
fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}
unsafe extern "system" fn enum_monitor(
    handle: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> i32 {
    let mut info: MONITORINFOEXW = unsafe { zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(handle, &mut info as *mut _ as *mut MONITORINFO) } != 0 {
        let end = info
            .szDevice
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(info.szDevice.len());
        unsafe { &mut *(data as *mut Vec<Monitor>) }.push(Monitor {
            id: String::from_utf16_lossy(&info.szDevice[..end]),
            bounds: rect(info.monitorInfo.rcMonitor),
            work: rect(info.monitorInfo.rcWork),
        });
    }
    1
}
pub(super) fn monitors() -> Result<Vec<Monitor>, String> {
    unsafe {
        let mut items = Vec::<Monitor>::new();
        if EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(enum_monitor),
            &mut items as *mut _ as isize,
        ) == 0
            || items.is_empty()
        {
            return Err(error("Enumerate monitors"));
        }
        order_monitors(&mut items);
        Ok(items)
    }
}
unsafe fn monitor_for(hwnd: HWND, items: &[Monitor]) -> Result<usize, String> {
    let handle = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut info: MONITORINFOEXW = zeroed();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(handle, &mut info as *mut _ as *mut MONITORINFO) == 0 {
        return Err(error("Read monitor"));
    }
    let end = info
        .szDevice
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(info.szDevice.len());
    let name = String::from_utf16_lossy(&info.szDevice[..end]);
    items
        .iter()
        .position(|m| m.id == name)
        .ok_or("Monitor disappeared".into())
}
unsafe fn outer(hwnd: HWND) -> Result<Rect, String> {
    let mut r = zeroed();
    if GetWindowRect(hwnd, &mut r) == 0 {
        Err(error("Read window rectangle"))
    } else {
        Ok(rect(r))
    }
}
pub(super) unsafe fn visible(hwnd: HWND) -> Result<Rect, String> {
    let mut r: RECT = zeroed();
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS as u32,
        &mut r as *mut _ as *mut _,
        size_of::<RECT>() as u32,
    ) >= 0
        && r.right > r.left
    {
        Ok(rect(r))
    } else {
        outer(hwnd)
    }
}
unsafe fn window_placement(hwnd: HWND) -> Result<WINDOWPLACEMENT, String> {
    let mut p: WINDOWPLACEMENT = zeroed();
    p.length = size_of::<WINDOWPLACEMENT>() as u32;
    if GetWindowPlacement(hwnd, &mut p) == 0 {
        Err(error("Read window placement"))
    } else {
        Ok(p)
    }
}
unsafe fn eligible(hwnd: HWND, own_pid: u32) -> Result<(), Failure> {
    if hwnd.is_null() || IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return Err(Failure::skipped("No eligible foreground window"));
    }
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    // Borderless application windows need no sizing border to accept SetWindowPos.
    let borderless = style & (WS_CAPTION | WS_THICKFRAME) == 0;
    let mut class = [0u16; 256];
    let len = GetClassNameW(hwnd, class.as_mut_ptr(), 256);
    let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
    if pid == own_pid
        || GetAncestor(hwnd, GA_ROOT) != hwnd
        || !GetWindow(hwnd, GW_OWNER).is_null()
        || (style & WS_THICKFRAME == 0 && !borderless)
        || style & WS_CHILD != 0
        || ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0
        || matches!(
            class.as_str(),
            "#32770" | "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        )
    {
        return Err(Failure::skipped(
            "Skipped: select a resizable or borderless application window",
        ));
    }
    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        &mut cloaked as *mut _ as *mut _,
        4,
    ) >= 0
        && cloaked != 0
    {
        return Err(Failure::skipped("Skipped a cloaked window"));
    }
    // Monitor-sized bounds also describe ordinary borderless game windows.
    // Let placement verification report whether the application accepts the move.
    let mut result = 0;
    if SendMessageTimeoutW(
        hwnd,
        WM_NULL,
        0,
        0,
        SMTO_ABORTIFHUNG | SMTO_BLOCK,
        200,
        &mut result,
    ) == 0
    {
        return Err(error("Window is not responding").into());
    }
    Ok(())
}
unsafe fn same(s: &Snapshot) -> bool {
    let mut pid = 0;
    let tid = GetWindowThreadProcessId(s.hwnd, &mut pid);
    IsWindow(s.hwnd) != 0
        && pid == s.pid
        && tid == s.tid
        && GetPropW(s.hwnd, wide(IDENTITY).as_ptr()) as usize == s.token
}
unsafe fn place_visible(hwnd: HWND, target: Rect) -> Result<(), Failure> {
    let raw = outer(hwnd)?;
    let frame = visible(hwnd)?;
    // Predict invisible borders at the destination DPI before the single move.
    // Non-DPI-aware windows keep their existing border measurements.
    let source_dpi = GetDpiForWindow(hwnd).max(96);
    let mut dest_dpi = source_dpi;
    let target_rect = RECT {
        left: target.x,
        top: target.y,
        right: target.x + target.w,
        bottom: target.y + target.h,
    };
    if GetAwarenessFromDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd))
        == DPI_AWARENESS_PER_MONITOR_AWARE
    {
        let mut dpi_y = source_dpi;
        let _ = GetDpiForMonitor(
            MonitorFromRect(&target_rect, MONITOR_DEFAULTTONEAREST),
            MDT_EFFECTIVE_DPI,
            &mut dest_dpi,
            &mut dpi_y,
        );
    }
    let scale = |v: i32| {
        ((i64::from(v) * i64::from(dest_dpi) + i64::from(source_dpi) / 2) / i64::from(source_dpi))
            as i32
    };
    let left = scale(frame.x - raw.x);
    let top = scale(frame.y - raw.y);
    let right = scale(raw.x + raw.w - frame.x - frame.w);
    let bottom = scale(raw.y + raw.h - frame.y - frame.h);
    let x = target.x - left;
    let y = target.y - top;
    let w = target.w + left + right;
    let h = target.h + top + bottom;
    SetLastError(0);
    if SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) == 0 {
        return Err(error("Place window").into());
    }
    let _ = DwmFlush();
    let actual = visible(hwnd)?;
    if actual != target {
        return Err(Failure::constrained(format!(
            "Application constrained placement (requested {},{} {}×{}, received {},{} {}×{}).",
            target.x, target.y, target.w, target.h, actual.x, actual.y, actual.w, actual.h
        )));
    }
    Ok(())
}
impl Manager {
    unsafe fn capture(&mut self, hwnd: HWND, m: &Monitor) -> Result<Snapshot, String> {
        let p = window_placement(hwnd)?;
        let maximized = IsZoomed(hwnd) != 0;
        let normal = if maximized {
            let r = rect(p.rcNormalPosition);
            Rect::new(
                r.x + m.work.x - m.bounds.x,
                r.y + m.work.y - m.bounds.y,
                r.w,
                r.h,
            )
        } else {
            outer(hwnd)?
        };
        let mut pid = 0;
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        let existing = GetPropW(hwnd, wide(IDENTITY).as_ptr()) as usize;
        let token = if existing != 0 {
            existing
        } else {
            self.serial += 1;
            self.serial
        };
        if SetPropW(hwnd, wide(IDENTITY).as_ptr(), token as HANDLE) == 0 {
            return Err(error("Track window identity"));
        }
        Ok(Snapshot {
            hwnd,
            pid,
            tid,
            token,
            normal,
            maximized,
            monitor: m.clone(),
        })
    }
    pub fn execute_target(&mut self, cmd: Command, hwnd: HWND) -> Result<String, Failure> {
        unsafe { self.execute_on(cmd, hwnd, GetCurrentProcessId()) }
    }
    unsafe fn execute_on(
        &mut self,
        cmd: Command,
        hwnd: HWND,
        own_pid: u32,
    ) -> Result<String, Failure> {
        self.undo.retain(|_, s| same(s));
        eligible(hwnd, own_pid)?;
        let items = monitors()?;
        let current = monitor_for(hwnd, &items)?;
        if cmd == Command::Undo {
            return self.restore(hwnd, &items);
        }
        let before = self.capture(hwnd, &items[current])?;
        if cmd == Command::Maximize {
            if before.maximized {
                return Ok("Already maximized".into());
            }
            ShowWindow(hwnd, SW_MAXIMIZE);
            if IsZoomed(hwnd) == 0 {
                return Err(Failure::constrained("Application did not maximize"));
            }
        } else {
            let moving = matches!(cmd, Command::PreviousMonitor | Command::NextMonitor);
            if moving && items.len() == 1 {
                return Ok("Only one monitor is connected".into());
            }
            if before.maximized {
                ShowWindow(hwnd, SW_RESTORE);
                let _ = DwmFlush();
                if IsZoomed(hwnd) != 0 {
                    return Err(Failure::constrained("Application did not restore"));
                }
            }
            let frame = visible(hwnd)?;
            let dest = if moving {
                adjacent_monitor(current, items.len(), cmd == Command::NextMonitor)
            } else {
                current
            };
            let target = if moving {
                transfer(frame, items[current].work, items[dest].work)
            } else {
                placement(cmd, items[current].work, frame)
            };
            if target == frame && !before.maximized {
                return Ok("Window is already in place".into());
            }
            let placed = place_visible(hwnd, target);
            if moving && before.maximized {
                ShowWindow(hwnd, SW_MAXIMIZE);
                if IsZoomed(hwnd) == 0 {
                    return Err(Failure::constrained(
                        "Application did not retain maximized state",
                    ));
                }
            }
            placed?;
            if moving && monitor_for(hwnd, &items)? != dest {
                return Err(Failure::constrained(
                    "Application did not move to the requested monitor",
                ));
            }
        }
        self.undo.remember(hwnd as usize, before, true);
        Ok(format!("{} applied", cmd.label()))
    }
    unsafe fn restore(&mut self, hwnd: HWND, items: &[Monitor]) -> Result<String, Failure> {
        let snapshot = self
            .undo
            .get(hwnd as usize)
            .cloned()
            .ok_or_else(|| Failure::skipped("No undo snapshot for this window"))?;
        if !same(&snapshot) {
            self.undo.consume(hwnd as usize);
            return Err(Failure::constrained(
                "Window identity changed; undo discarded",
            ));
        }
        let dest = items
            .iter()
            .find(|m| m.id == snapshot.monitor.id)
            .unwrap_or(&items[monitor_for(hwnd, items)?]);
        let normal = if dest.id == snapshot.monitor.id && dest.work == snapshot.monitor.work {
            snapshot.normal
        } else {
            transfer(snapshot.normal, snapshot.monitor.work, dest.work)
        };
        let mut p = window_placement(hwnd)?;
        p.flags = 0;
        p.showCmd = if snapshot.maximized {
            SW_SHOWMAXIMIZED as u32
        } else {
            SW_SHOWNORMAL as u32
        };
        let x = normal.x - (dest.work.x - dest.bounds.x);
        let y = normal.y - (dest.work.y - dest.bounds.y);
        p.rcNormalPosition = RECT {
            left: x,
            top: y,
            right: x + normal.w,
            bottom: y + normal.h,
        };
        if SetWindowPlacement(hwnd, &p) == 0 {
            return Err(error("Restore window").into());
        }
        let _ = DwmFlush();
        if (IsZoomed(hwnd) != 0) != snapshot.maximized
            || (!snapshot.maximized && outer(hwnd)? != normal)
        {
            return Err(Failure::constrained(
                "Application constrained undo; snapshot retained",
            ));
        }
        self.undo.consume(hwnd as usize);
        RemovePropW(hwnd, wide(IDENTITY).as_ptr());
        Ok("Previous placement restored".into())
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        unsafe {
            self.undo.retain(|_, s| {
                if same(s) {
                    RemovePropW(s.hwnd, wide(IDENTITY).as_ptr());
                }
                false
            });
        }
    }
}

#[cfg(test)]
pub(crate) mod native_tests {
    use super::*;
    #[test]
    #[ignore = "interactive Windows desktop required; run with --ignored --test-threads=1"]
    fn borderless_center_and_undo() {
        unsafe {
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            let name = wide("PaneShift.BorderlessTest");
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: instance,
                lpszClassName: name.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_APPWINDOW,
                name.as_ptr(),
                name.as_ptr(),
                WS_POPUP | WS_VISIBLE,
                100,
                100,
                600,
                400,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            assert!(!hwnd.is_null());
            let mut manager = Manager::default();
            let items = monitors().unwrap();
            let monitor = &items[monitor_for(hwnd, &items).unwrap()];
            for ex in [WS_EX_TOOLWINDOW, WS_EX_NOACTIVATE] {
                SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
                assert!(manager.execute_on(Command::Center, hwnd, 0).is_err());
            }
            SetWindowLongW(hwnd, GWL_EXSTYLE, WS_EX_APPWINDOW as i32);
            SetWindowLongW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CAPTION) as i32);
            assert!(manager.execute_on(Command::Center, hwnd, 0).is_err());
            SetWindowLongW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE) as i32);
            for initial in [
                Rect::new(monitor.work.x + 20, monitor.work.y + 20, 600, 400),
                monitor.bounds,
            ] {
                place_visible(hwnd, initial).unwrap();
                let result = manager.execute_on(Command::Center, hwnd, 0);
                assert!(
                    result.is_ok(),
                    "Center rejected borderless window {initial:?}: {result:?}"
                );
                assert_eq!(
                    visible(hwnd).unwrap(),
                    placement(Command::Center, monitor.work, initial)
                );
                manager.execute_on(Command::Undo, hwnd, 0).unwrap();
                assert_eq!(visible(hwnd).unwrap(), initial);
            }
            DestroyWindow(hwnd);
        }
    }
    // The probe test is opt-in because it creates and moves real desktop windows.
    #[test]
    #[ignore = "interactive Windows desktop required; run with --ignored --test-threads=1"]
    fn native_placement_constraints_maximize_and_stale_identity() {
        unsafe {
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
                if m == WM_GETMINMAXINFO {
                    let info = &mut *(l as *mut MINMAXINFO);
                    info.ptMinTrackSize = POINT {
                        x: if GetWindowLongPtrW(h, GWLP_USERDATA) == 1 {
                            20000
                        } else {
                            350
                        },
                        y: 220,
                    };
                    return 0;
                }
                DefWindowProcW(h, m, w, l)
            }
            let name = wide("PaneShift.NativeTest");
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                lpszClassName: name.as_ptr(),
                ..zeroed()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                name.as_ptr(),
                name.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                100,
                100,
                600,
                400,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            assert!(!hwnd.is_null());
            let mut manager = Manager::default();
            let initial = outer(hwnd).unwrap();
            manager.execute_on(Command::Center, hwnd, 0).unwrap();
            manager.execute_on(Command::Center, hwnd, 0).unwrap();
            manager.execute_on(Command::Undo, hwnd, 0).unwrap();
            assert_eq!(outer(hwnd).unwrap(), initial);
            assert_eq!(
                manager
                    .execute_on(Command::Undo, hwnd, 0)
                    .unwrap_err()
                    .level,
                Level::Info
            );
            manager.execute_on(Command::Center, hwnd, 0).unwrap();
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
            assert_eq!(
                manager
                    .execute_on(Command::Left, hwnd, 0)
                    .unwrap_err()
                    .level,
                Level::Warn
            );
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            manager.execute_on(Command::Undo, hwnd, 0).unwrap();
            assert_eq!(
                outer(hwnd).unwrap(),
                initial,
                "Failed placement must preserve the prior undo entry"
            );
            let initial_visible = visible(hwnd).unwrap();
            manager.execute_on(Command::Maximize, hwnd, 0).unwrap();
            manager.execute_on(Command::FillWidth, hwnd, 0).unwrap();
            let filled = visible(hwnd).unwrap();
            assert_eq!((filled.y, filled.h), (initial_visible.y, initial_visible.h));
            manager.execute_on(Command::Undo, hwnd, 0).unwrap();
            assert_ne!(IsZoomed(hwnd), 0);
            ShowWindow(hwnd, SW_RESTORE);
            manager.execute_on(Command::Maximize, hwnd, 0).unwrap();
            assert_ne!(IsZoomed(hwnd), 0);
            manager.execute_on(Command::Center, hwnd, 0).unwrap();
            assert_eq!(IsZoomed(hwnd), 0);
            manager.execute_on(Command::Undo, hwnd, 0).unwrap();
            assert_ne!(IsZoomed(hwnd), 0);
            ShowWindow(hwnd, SW_RESTORE);
            assert!(place_visible(hwnd, Rect::new(100, 100, 10, 10)).is_err());
            let items = monitors().unwrap();
            let snap = manager
                .capture(hwnd, &items[monitor_for(hwnd, &items).unwrap()])
                .unwrap();
            assert!(same(&snap));
            assert!(eligible(hwnd, GetCurrentProcessId()).is_err());
            let fullscreen = items[monitor_for(hwnd, &items).unwrap()].bounds;
            place_visible(hwnd, fullscreen).unwrap();
            assert!(eligible(hwnd, 0).is_ok());
            RemovePropW(hwnd, wide(IDENTITY).as_ptr());
            assert!(!same(&snap));
            DestroyWindow(hwnd);
            assert!(!same(&snap));
        }
    }
}

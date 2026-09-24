//! Opt-in desktop acceptance test and measurement harness. It uses an isolated
//! APPDATA/LOCALAPPDATA directories, changes no login entries, and shuts down its own processes.
use super::{logs, wide, windows};
use crate::settings::{self, Settings};
use std::{
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{LibraryLoader::*, ProcessStatus::*, Threading::*},
    UI::{Controls::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

unsafe fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        let mut msg: MSG = zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "Desktop operation timed out"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}
struct ChildGuard(std::process::Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
unsafe fn cpu_time(process: HANDLE) -> u64 {
    let (mut created, mut exit, mut kernel, mut user): (FILETIME, FILETIME, FILETIME, FILETIME) =
        (zeroed(), zeroed(), zeroed(), zeroed());
    assert_ne!(
        GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user),
        0
    );
    ((u64::from(kernel.dwHighDateTime) << 32) | u64::from(kernel.dwLowDateTime))
        + ((u64::from(user.dwHighDateTime) << 32) | u64::from(user.dwLowDateTime))
}
unsafe fn list_text(list: HWND, index: usize) -> String {
    let len = SendMessageW(list, LB_GETTEXTLEN, index, 0);
    assert!(len >= 0);
    let mut buffer = vec![0u16; len as usize + 1];
    SendMessageW(list, LB_GETTEXT, index, buffer.as_mut_ptr() as isize);
    String::from_utf16_lossy(&buffer[..len as usize])
}
unsafe fn edit_shortcut(settings: HWND, index: usize, value: &str) {
    SendMessageW(GetDlgItem(settings, 100), LB_SETCURSEL, index, 0);
    SendMessageW(
        settings,
        WM_COMMAND,
        100 | ((LBN_SELCHANGE as usize) << 16),
        0,
    );
    SendMessageW(
        GetDlgItem(settings, 101),
        WM_SETTEXT,
        0,
        wide(value).as_ptr() as isize,
    );
    SendMessageW(settings, WM_COMMAND, 102, 0);
}
unsafe fn control_text(parent: HWND, id: usize) -> String {
    let child = GetDlgItem(parent, id as i32);
    let length = SendMessageW(child, WM_GETTEXTLENGTH, 0, 0) as usize;
    let mut buffer = vec![0u16; length + 1];
    let read = SendMessageW(
        child,
        WM_GETTEXT,
        buffer.len(),
        buffer.as_mut_ptr() as isize,
    ) as usize;
    String::from_utf16_lossy(&buffer[..read])
}
unsafe fn logs_page(parent: HWND, show: bool) {
    let tab = GetDlgItem(parent, logs::TABS as i32);
    assert_eq!(SendMessageW(tab, TCM_GETITEMCOUNT, 0, 0), 2);
    if SendMessageW(tab, TCM_GETCURSEL, 0, 0) != show as isize {
        // Let the tab control generate its own in-process WM_NOTIFY pointer.
        SendMessageW(
            tab,
            WM_KEYDOWN,
            if show { VK_RIGHT } else { VK_LEFT } as usize,
            0,
        );
    }
    wait_until(|| (IsWindowVisible(GetDlgItem(parent, logs::TEXT as i32)) != 0) == show);
}
#[test]
#[ignore = "launches release application and a native desktop window; build --release first"]
fn release_smoke_and_measurements() {
    unsafe {
        let class = wide("PaneShift.Hidden.1");
        assert!(
            FindWindowW(class.as_ptr(), null()).is_null(),
            "Exit the running manager before this test"
        );
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let exe = root.join("target/x86_64-pc-windows-msvc/release/paneshift.exe");
        assert!(exe.exists(), "Build release first");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let data = root.join(format!("target/smoke-appdata-{stamp}"));
        let local_data = data.join("local");
        let log_path = local_data.join("PaneShift/logs/paneshift.log");
        let path = data.join("PaneShift/settings.json");
        let mut config = Settings::default();
        assert_ne!(
            RegisterHotKey(
                null_mut(),
                241,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT,
                VK_F24 as u32
            ),
            0
        );
        config.bindings[4].shortcut = crate::settings::Hotkey::parse("Ctrl+Alt+Shift+F24").unwrap();
        settings::save(&path, &config).unwrap();
        let before = Instant::now();
        let mut child = ChildGuard(
            std::process::Command::new(&exe)
                .env("APPDATA", &data)
                .env("LOCALAPPDATA", &local_data)
                .spawn()
                .unwrap(),
        );
        let mut hidden = null_mut();
        wait_until(|| {
            hidden = FindWindowW(class.as_ptr(), null());
            !hidden.is_null()
        });
        let mut result = 0;
        assert_ne!(
            SendMessageTimeoutW(hidden, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 5000, &mut result),
            0
        );
        let startup_ms = before.elapsed().as_secs_f64() * 1000.0;
        assert!(
            FindWindowW(wide("PaneShift.Settings.1").as_ptr(), null()).is_null(),
            "Normal start must remain quiet"
        );
        let process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, child.0.id());
        assert!(!process.is_null());
        let cpu_before = cpu_time(process);
        let idle = Instant::now();
        std::thread::sleep(Duration::from_secs(3));
        let cpu_after = cpu_time(process);
        let idle_cpu_percent =
            (cpu_after - cpu_before) as f64 / 10000000.0 / idle.elapsed().as_secs_f64() * 100.0;
        let mut memory: PROCESS_MEMORY_COUNTERS_EX = zeroed();
        memory.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        assert_ne!(
            GetProcessMemoryInfo(
                process,
                &mut memory as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                memory.cb
            ),
            0
        );
        CloseHandle(process);
        let mut second = std::process::Command::new(&exe)
            .env("APPDATA", &data)
            .env("LOCALAPPDATA", &local_data)
            .spawn()
            .unwrap();
        wait_until(|| second.try_wait().unwrap().is_some());
        assert!(second.wait().unwrap().success());
        let mut settings_hwnd = null_mut();
        wait_until(|| {
            settings_hwnd = FindWindowW(wide("PaneShift.Settings.1").as_ptr(), null());
            !settings_hwnd.is_null() && IsWindowVisible(settings_hwnd) != 0
        });
        let mut settings_pid = 0;
        GetWindowThreadProcessId(settings_hwnd, &mut settings_pid);
        assert_eq!(settings_pid, child.0.id());
        logs_page(settings_hwnd, true);
        wait_until(|| control_text(settings_hwnd, logs::TEXT).contains("[Lifecycle]"));
        let log_view = control_text(settings_hwnd, logs::TEXT);
        assert_eq!(log_view.matches(" started; pid=").count(), 1);
        assert!(log_view.contains("[Warn] [Shortcut]"));
        assert!(!log_view.contains("[Debug]"));
        wait_until(|| std::fs::read_to_string(&log_path).is_ok_and(|s| s == log_view));
        // Redisplaying an existing status must not create a second log event.
        SendMessageW(settings_hwnd, WM_CLOSE, 0, 0);
        SendMessageW(hidden, WM_APP + 2, 0, 0);
        assert_eq!(control_text(settings_hwnd, logs::TEXT), log_view);
        logs_page(settings_hwnd, false);
        let list = GetDlgItem(settings_hwnd, 100);
        assert_eq!(SendMessageW(list, LB_GETCOUNT, 0, 0), 20);
        assert!(list_text(list, 4).contains("Unavailable"));
        edit_shortcut(settings_hwnd, 0, "Ctrl+Alt+Shift+F23");
        assert!(list_text(list, 0).contains("Registered"));
        edit_shortcut(settings_hwnd, 5, "Ctrl+Alt+Shift+F23");
        assert!(
            list_text(list, 5).contains("Unassigned"),
            "Duplicate must be rejected"
        );
        UnregisterHotKey(null_mut(), 241);
        SendMessageW(settings_hwnd, WM_COMMAND, 107, 0);
        assert!(list_text(list, 4).contains("Registered"));
        SendMessageW(settings_hwnd, WM_COMMAND, 103, 0);
        assert!(
            settings::load(&path).settings.bindings[5]
                .shortcut
                .is_none()
        );
        PostMessageW(settings_hwnd, WM_CLOSE, 0, 0);
        wait_until(|| IsWindowVisible(settings_hwnd) == 0);
        let instance = GetModuleHandleW(null());
        let name = wide("PaneShift.SmokeTarget");
        let wc = WNDCLASSW {
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            lpfnWndProc: Some(DefWindowProcW),
            ..zeroed()
        };
        RegisterClassW(&wc);
        let target = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("PaneShift automated placement target").as_ptr(),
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
        assert!(!target.is_null());
        SetForegroundWindow(target);
        wait_until(|| GetForegroundWindow() == target);
        let initial = windows::visible(target).unwrap();
        let mut inputs = Vec::<INPUT>::new();
        for (key, flags) in [
            (VK_CONTROL, 0),
            (VK_MENU, 0),
            (VK_SHIFT, 0),
            (VK_F23, 0),
            (VK_F23, KEYEVENTF_KEYUP),
            (VK_SHIFT, KEYEVENTF_KEYUP),
            (VK_MENU, KEYEVENTF_KEYUP),
            (VK_CONTROL, KEYEVENTF_KEYUP),
        ] {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: key,
                        dwFlags: flags,
                        ..zeroed()
                    },
                },
            });
        }
        assert_eq!(
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32
            ),
            inputs.len() as u32
        );
        wait_until(|| windows::visible(target).is_ok_and(|r| r != initial));
        // Undo through the hook and OS registration together. Duplicate dispatch
        // would restore once, then overwrite status with "No undo snapshot".
        edit_shortcut(settings_hwnd, 19, "Ctrl+Alt+Shift+F22");
        assert!(list_text(list, 19).contains("Registered"));
        for input in &mut inputs {
            if input.Anonymous.ki.wVk == VK_F23 {
                input.Anonymous.ki.wVk = VK_F22;
            }
        }
        assert_eq!(
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32
            ),
            inputs.len() as u32
        );
        wait_until(|| windows::visible(target).is_ok_and(|r| r == initial));
        std::thread::sleep(Duration::from_millis(100));
        let mut status = [0u16; 256];
        SendMessageW(
            GetDlgItem(settings_hwnd, 106),
            WM_GETTEXT,
            status.len(),
            status.as_mut_ptr() as isize,
        );
        let end = status.iter().position(|c| *c == 0).unwrap();
        assert_eq!(
            String::from_utf16_lossy(&status[..end]),
            "Previous placement restored"
        );
        wait_until(|| {
            std::fs::read_to_string(&log_path)
                .is_ok_and(|s| s.contains("Undo: Previous placement restored"))
        });
        let records = std::fs::read_to_string(&log_path).unwrap();
        assert_eq!(records.matches("[Info] [Command] Left half:").count(), 1);
        assert_eq!(records.matches("[Info] [Command] Undo:").count(), 1);
        let mut samples = Vec::new();
        for index in 0..20 {
            let command = if index % 2 == 0 {
                crate::model::Command::Left
            } else {
                crate::model::Command::Right
            };
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(
                MonitorFromWindow(target, MONITOR_DEFAULTTONEAREST),
                &mut info,
            );
            let area = crate::model::Rect::new(
                info.rcWork.left,
                info.rcWork.top,
                info.rcWork.right - info.rcWork.left,
                info.rcWork.bottom - info.rcWork.top,
            );
            let expected = crate::model::placement(command, area, crate::model::Rect::default());
            let start = Instant::now();
            assert_ne!(
                PostMessageW(hidden, WM_HOTKEY, if index % 2 == 0 { 1 } else { 2 }, 0),
                0
            );
            wait_until(|| windows::visible(target).is_ok_and(|r| r == expected));
            assert_ne!(
                SendMessageTimeoutW(hidden, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 5000, &mut result),
                0
            );
            samples.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(f64::total_cmp);
        SendMessageW(hidden, WM_APP + 2, 0, 0);
        logs_page(settings_hwnd, true);
        let log_edit = GetDlgItem(settings_hwnd, logs::TEXT as i32);
        assert!(
            control_text(settings_hwnd, logs::TEXT).contains("Undo: Previous placement restored")
        );
        // Enable diagnostics through the real checkbox, then deliver a command
        // against the test-owned target without changing foreground focus.
        SendMessageW(
            GetDlgItem(settings_hwnd, logs::DIAGNOSTIC as i32),
            BM_CLICK,
            0,
            0,
        );
        SendMessageW(hidden, super::keyboard::COMMAND, 14, target as isize);
        wait_until(|| control_text(settings_hwnd, logs::TEXT).contains("delivery=hook"));
        let detailed = control_text(settings_hwnd, logs::TEXT);
        assert!(detailed.contains("hwnd=0x"));
        assert!(detailed.contains("before="));
        assert!(detailed.contains("after="));
        assert!(!detailed.contains("PaneShift automated placement target"));
        assert!(!detailed.contains(&root.to_string_lossy().to_string()));
        // Populate the viewer using harmless skipped commands against Settings.
        for _ in 0..70 {
            SendMessageW(hidden, super::keyboard::COMMAND, 14, settings_hwnd as isize);
        }
        SendMessageW(hidden, logs::UPDATE, 0, 0);
        SendMessageW(log_edit, WM_VSCROLL, SB_TOP as usize, 0);
        SendMessageW(log_edit, EM_SETSEL, 10, 20);
        let top = SendMessageW(log_edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        SendMessageW(hidden, super::keyboard::COMMAND, 14, settings_hwnd as isize);
        SendMessageW(hidden, logs::UPDATE, 0, 0);
        assert_eq!(SendMessageW(log_edit, EM_GETFIRSTVISIBLELINE, 0, 0), top);
        assert_eq!(SendMessageW(log_edit, EM_GETSEL, 0, 0), 10 | (20 << 16));
        SendMessageW(log_edit, WM_VSCROLL, SB_BOTTOM as usize, 0);
        let bottom = SendMessageW(log_edit, EM_GETFIRSTVISIBLELINE, 0, 0);
        SendMessageW(hidden, super::keyboard::COMMAND, 14, settings_hwnd as isize);
        SendMessageW(hidden, logs::UPDATE, 0, 0);
        assert!(SendMessageW(log_edit, EM_GETFIRSTVISIBLELINE, 0, 0) > bottom);
        let final_view = control_text(settings_hwnd, logs::TEXT);
        wait_until(|| std::fs::read_to_string(&log_path).is_ok_and(|s| s == final_view));
        DestroyWindow(target);
        PostMessageW(
            hidden,
            RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            0,
            0,
        );
        PostMessageW(hidden, WM_CLOSE, 0, 0);
        wait_until(|| child.0.try_wait().unwrap().is_some());
        assert!(child.0.wait().unwrap().success());
        assert!(
            std::fs::read_to_string(&log_path)
                .unwrap()
                .ends_with("[Info] [Lifecycle] PaneShift shutting down\r\n")
        );
        let report = format!(
            "Executable bytes: {}\nStartup to message-loop ready: {:.2} ms\nIdle working set: {} bytes\nIdle private memory: {} bytes\nIdle CPU (3 seconds, percent of one core): {:.4}%\nPosted WM_HOTKEY to verified placement, 20 samples: median {:.2} ms; p95 {:.2} ms\nMonitor count: {}\n",
            std::fs::metadata(&exe).unwrap().len(),
            startup_ms,
            memory.WorkingSetSize,
            memory.PrivateUsage,
            idle_cpu_percent,
            samples[10],
            samples[18],
            windows::monitors().unwrap().len()
        );
        println!("{report}");
        std::fs::write(root.join("target/measurements.txt"), report).unwrap();

        // First launch and malformed-file recovery use a separate fresh directory.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let recovery_data = root.join(format!("target/recovery-smoke-{stamp}"));
        let recovery_path = recovery_data.join("PaneShift/settings.json");
        for malformed in [false, true] {
            if malformed {
                std::fs::write(&recovery_path, b"{broken").unwrap();
            }
            let mut recovery_child = ChildGuard(
                std::process::Command::new(&exe)
                    .env("APPDATA", &recovery_data)
                    .env("LOCALAPPDATA", &local_data)
                    .spawn()
                    .unwrap(),
            );
            let mut recovery_window = null_mut();
            wait_until(|| {
                recovery_window = FindWindowW(wide("PaneShift.Settings.1").as_ptr(), null());
                !recovery_window.is_null() && IsWindowVisible(recovery_window) != 0
            });
            logs_page(recovery_window, true);
            assert_eq!(
                SendMessageW(
                    GetDlgItem(recovery_window, logs::DIAGNOSTIC as i32),
                    BM_GETCHECK,
                    0,
                    0
                ),
                BST_UNCHECKED as isize
            );
            assert!(!control_text(recovery_window, logs::TEXT).contains("delivery=hook"));
            if malformed {
                assert!(
                    control_text(recovery_window, logs::TEXT).contains("Settings recovery pending")
                );
            }
            logs_page(recovery_window, false);
            if malformed {
                edit_shortcut(recovery_window, 0, "Ctrl+Alt+Shift+F23");
                assert_eq!(std::fs::read(&recovery_path).unwrap(), b"{broken");
                SendMessageW(recovery_window, WM_COMMAND, 104, 0);
                assert!(settings::load(&recovery_path).recovery.is_none());
                let preserved = std::fs::read_dir(recovery_path.parent().unwrap())
                    .unwrap()
                    .filter_map(Result::ok)
                    .find(|p| p.file_name().to_string_lossy().contains("preserved-"))
                    .unwrap();
                assert_eq!(std::fs::read(preserved.path()).unwrap(), b"{broken");
            } else {
                assert!(recovery_path.exists());
            }
            let recovery_hidden = FindWindowW(class.as_ptr(), null());
            PostMessageW(recovery_hidden, WM_CLOSE, 0, 0);
            wait_until(|| recovery_child.0.try_wait().unwrap().is_some());
            assert!(recovery_child.0.wait().unwrap().success());
        }
        // A test-owned file blocks the log directory; recovery and commands must
        // still work. No real user paths or login entries are touched.
        let blocked = data.join("blocked-local");
        std::fs::write(&blocked, "not a directory").unwrap();
        let mut failed_writer = ChildGuard(
            std::process::Command::new(&exe)
                .arg("--settings")
                .env("APPDATA", &data)
                .env("LOCALAPPDATA", &blocked)
                .spawn()
                .unwrap(),
        );
        let mut failed_settings = null_mut();
        wait_until(|| {
            failed_settings = FindWindowW(wide("PaneShift.Settings.1").as_ptr(), null());
            !failed_settings.is_null() && IsWindowVisible(failed_settings) != 0
        });
        logs_page(failed_settings, true);
        wait_until(|| {
            control_text(failed_settings, logs::HEALTH).contains("File logging unavailable")
        });
        let failed_hidden = FindWindowW(class.as_ptr(), null());
        SendMessageW(
            failed_hidden,
            super::keyboard::COMMAND,
            14,
            failed_settings as isize,
        );
        SendMessageW(failed_hidden, logs::UPDATE, 0, 0);
        assert!(
            control_text(failed_settings, logs::TEXT).contains("[Info] [Command] Center: Skipped")
        );
        logs_page(failed_settings, false);
        edit_shortcut(failed_settings, 0, "Ctrl+Alt+Shift+F23");
        assert!(list_text(GetDlgItem(failed_settings, 100), 0).contains("Registered"));
        PostMessageW(failed_hidden, WM_CLOSE, 0, 0);
        wait_until(|| failed_writer.0.try_wait().unwrap().is_some());
        assert!(failed_writer.0.wait().unwrap().success());
    }
}

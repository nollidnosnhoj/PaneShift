//! Opt-in desktop acceptance test and measurement harness. It uses isolated
//! APPDATA/LOCALAPPDATA directories, changes no login entries, and shuts down its own processes.
use super::{wide, windows};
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
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[track_caller]
unsafe fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        let mut msg: MSG = zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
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
// Exercise the same accessible controls as a screen reader. GPUI has one HWND,
// so the old GetDlgItem/WM_COMMAND probes would bypass all application logic.
use ::windows::Win32::{
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::Accessibility::*,
};

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

struct Controls {
    root: IUIAutomationElement,
    all: IUIAutomationCondition,
}
impl Controls {
    unsafe fn connect(hwnd: HWND) -> Self {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        let root = automation
            .ElementFromHandle(::windows::Win32::Foundation::HWND(hwnd))
            .unwrap();
        let controls = Self {
            root,
            all: automation.CreateTrueCondition().unwrap(),
        };
        controls.find("Settings");
        controls
    }

    unsafe fn lookup(&self, prefix: &str) -> Option<IUIAutomationElement> {
        let items = self.root.FindAll(TreeScope_Descendants, &self.all).ok()?;
        for i in 0..items.Length().ok()? {
            let element = items.GetElement(i).ok()?;
            let name = element.CurrentName().ok()?.to_string();
            if name.starts_with(prefix) {
                return Some(element);
            }
        }
        None
    }

    #[track_caller]
    unsafe fn find(&self, prefix: &str) -> IUIAutomationElement {
        let mut element = None;
        wait_until(|| {
            element = self.lookup(prefix);
            element.is_some()
        });
        element.unwrap()
    }

    unsafe fn invoke(&self, name: &str) {
        self.find(name)
            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            .unwrap()
            .Invoke()
            .unwrap();
    }

    unsafe fn value(&self, name: &str) -> IUIAutomationValuePattern {
        self.find(name)
            .GetCurrentPatternAs(UIA_ValuePatternId)
            .unwrap()
    }

    unsafe fn edit(&self, command: &str, previous: &str, value: &str) {
        self.invoke(&format!("{command},"));
        wait_until(|| self.value("Shortcut").CurrentValue().unwrap() == previous);
        self.value("Shortcut").SetValue(&value.into()).unwrap();
        wait_until(|| self.value("Shortcut").CurrentValue().unwrap() == value);
        self.invoke("Set shortcut");
    }

    unsafe fn diagnostic(&self) -> IUIAutomationTogglePattern {
        self.find("Diagnostic logging")
            .GetCurrentPatternAs(UIA_TogglePatternId)
            .unwrap()
    }

    unsafe fn history(&self) -> String {
        let field = self.value("Session log");
        let text = field.CurrentValue().unwrap().to_string();
        format!("{}\r\n", text.replace("\r\n", "\n").replace('\n', "\r\n"))
    }
}

unsafe fn settings_window(pid: u32) -> HWND {
    let mut hwnd = null_mut();
    wait_until(|| {
        hwnd = FindWindowW(null(), wide(super::ui::TITLE).as_ptr());
        let mut owner = 0;
        !hwnd.is_null()
            && IsWindowVisible(hwnd) != 0
            && GetWindowThreadProcessId(hwnd, &mut owner) != 0
            && owner == pid
    });
    hwnd
}
#[test]
#[ignore = "launches release application and a native desktop window; run scripts/build.ps1 first"]
fn release_smoke_and_measurements() {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let _com = Com;
        let class = wide("PaneShift.Hidden.1");
        assert!(
            FindWindowW(class.as_ptr(), null()).is_null(),
            "Exit the running manager before this test"
        );
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let exe = root.join("dist/PaneShift.exe");
        assert!(exe.exists(), "Run scripts/build.ps1 first");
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
            FindWindowW(null(), wide(super::ui::TITLE).as_ptr()).is_null(),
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
        let settings_hwnd = settings_window(child.0.id());
        let ui = Controls::connect(settings_hwnd);
        ui.find("Check for updates");
        ui.invoke("Logs");
        let log_view = ui.history();
        // AccessKit exposes a value pattern for read-only text. Try an edit
        // and wait for a round-trip through the UI before checking the value.
        let _ = ui
            .value("Session log")
            .SetValue(&"cannot replace history".into());
        ui.invoke("Settings");
        ui.find("Left half,");
        ui.invoke("Logs");
        assert_eq!(ui.history(), log_view);
        assert_eq!(log_view.matches(" started; pid=").count(), 1);
        assert!(log_view.contains("[Warn] [Shortcut]"));
        assert!(!log_view.contains("[Debug]"));
        assert!(!log_view.contains("[Warn] [Tray]"));
        wait_until(|| std::fs::read_to_string(&log_path).is_ok_and(|s| s == log_view));
        // Reopening the window must retain history and the original process.
        PostMessageW(settings_hwnd, WM_CLOSE, 0, 0);
        wait_until(|| IsWindow(settings_hwnd) == 0);
        // Simulate Explorer's left-button notification for the tray icon.
        PostMessageW(hidden, WM_APP + 1, 1, WM_LBUTTONUP as isize);
        let settings_hwnd = settings_window(child.0.id());
        let ui = Controls::connect(settings_hwnd);
        ui.invoke("Logs");
        assert_eq!(ui.history(), log_view);
        ui.invoke("Settings");
        for command in crate::model::Command::ALL {
            ui.find(&format!("{},", command.label()));
        }
        ui.find("Top left quarter, Ctrl+Alt+Shift+F24, Unavailable");
        ui.edit("Left half", "Ctrl+Alt+Left", "Ctrl+Alt+Shift+F23");
        ui.find("Left half, Ctrl+Alt+Shift+F23, Registered");
        ui.edit("Top right quarter", "", "Ctrl+Alt+Shift+F23");
        ui.find("That shortcut is already assigned");
        ui.find("Top right quarter, Unassigned");
        UnregisterHotKey(null_mut(), 241);
        ui.invoke("Retry registration");
        ui.find("Top left quarter, Ctrl+Alt+Shift+F24, Registered");
        ui.invoke("Top left quarter,");
        wait_until(|| ui.value("Shortcut").CurrentValue().unwrap() == "Ctrl+Alt+Shift+F24");
        ui.invoke("Clear");
        ui.find("Top left quarter, Unassigned");
        assert!(
            settings::load(&path).settings.bindings[4]
                .shortcut
                .is_none()
        );
        // Navigate to the final command through the keyboard, bringing it into view.
        PostMessageW(settings_hwnd, WM_KEYDOWN, VK_END as usize, 1);
        PostMessageW(settings_hwnd, WM_KEYUP, VK_END as usize, 1);
        wait_until(|| ui.value("Shortcut").CurrentValue().unwrap() == "Ctrl+Alt+Z");
        // Enter focuses the editor, then submits the updated value.
        let enter = || {
            PostMessageW(settings_hwnd, WM_KEYDOWN, VK_RETURN as usize, 1);
            PostMessageW(settings_hwnd, WM_KEYUP, VK_RETURN as usize, 1);
        };
        enter();
        wait_until(|| {
            ui.find("Shortcut")
                .CurrentHasKeyboardFocus()
                .unwrap()
                .as_bool()
        });
        ui.value("Shortcut")
            .SetValue(&"Ctrl+Alt+Shift+F22".into())
            .unwrap();
        wait_until(|| ui.value("Shortcut").CurrentValue().unwrap() == "Ctrl+Alt+Shift+F22");
        enter();
        ui.find("Undo, Ctrl+Alt+Shift+F22, Registered");
        PostMessageW(settings_hwnd, WM_CLOSE, 0, 0);
        wait_until(|| IsWindow(settings_hwnd) == 0);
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
        PostMessageW(hidden, WM_APP + 2, 0, 0);
        let settings_hwnd = settings_window(child.0.id());
        let ui = Controls::connect(settings_hwnd);
        ui.invoke("Logs");
        assert!(ui.history().contains("Undo: Previous placement restored"));
        ui.diagnostic().Toggle().unwrap();
        wait_until(|| ui.history().contains("Diagnostic logging enabled"));
        SendMessageW(hidden, super::keyboard::COMMAND, 14, target as isize);
        wait_until(|| ui.history().contains("delivery=hook"));
        let detailed = ui.history();
        assert!(detailed.contains("hwnd=0x"));
        assert!(detailed.contains("before="));
        assert!(detailed.contains("after="));
        assert!(!detailed.contains("PaneShift automated placement target"));
        assert!(!detailed.contains(&root.to_string_lossy().to_string()));
        for _ in 0..70 {
            SendMessageW(hidden, super::keyboard::COMMAND, 14, settings_hwnd as isize);
        }
        wait_until(|| ui.history().matches("delivery=hook").count() == 71);
        wait_until(|| std::fs::read_to_string(&log_path).is_ok_and(|s| s == ui.history()));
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
            let recovery_window = settings_window(recovery_child.0.id());
            let ui = Controls::connect(recovery_window);
            ui.invoke("Logs");
            assert!(ui.diagnostic().CurrentToggleState().unwrap() == ToggleState_Off);
            assert!(!ui.history().contains("delivery=hook"));
            if malformed {
                assert!(ui.history().contains("Settings recovery pending"));
            }
            ui.invoke("Settings");
            if malformed {
                ui.find("Settings preserved");
                let _ = ui.value("Shortcut").SetValue(&"Ctrl+Alt+Shift+F23".into());
                for name in ["Set shortcut", "Clear", "Start at login"] {
                    assert!(
                        !ui.find(name).CurrentIsEnabled().unwrap().as_bool(),
                        "{name}"
                    );
                }
                assert_eq!(
                    ui.value("Shortcut").CurrentValue().unwrap().to_string(),
                    "Ctrl+Alt+Left"
                );
                assert_eq!(std::fs::read(&recovery_path).unwrap(), b"{broken");
                ui.invoke("Restore defaults");
                ui.find("Default shortcuts restored. Original file");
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
        let failed_settings = settings_window(failed_writer.0.id());
        let ui = Controls::connect(failed_settings);
        ui.invoke("Logs");
        ui.find("File logging unavailable");
        let failed_hidden = FindWindowW(class.as_ptr(), null());
        SendMessageW(
            failed_hidden,
            super::keyboard::COMMAND,
            14,
            failed_settings as isize,
        );
        wait_until(|| ui.history().contains("[Info] [Command] Center: Skipped"));
        ui.invoke("Settings");
        ui.edit("Left half", "Ctrl+Alt+Shift+F23", "Ctrl+Alt+Shift+F21");
        ui.find("Left half, Ctrl+Alt+Shift+F21, Registered");
        PostMessageW(failed_hidden, WM_CLOSE, 0, 0);
        wait_until(|| failed_writer.0.try_wait().unwrap().is_some());
        assert!(failed_writer.0.wait().unwrap().success());
    }
}

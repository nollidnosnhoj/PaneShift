use super::{
    error,
    keyboard::{self, KeyboardHook},
    logs, wide,
    windows::Manager,
};
use crate::{
    logging::{Category, Level, Logger},
    model::Command,
    settings::{self, Hotkey, Settings},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    rc::Rc,
    sync::{Arc, Mutex},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{LibraryLoader::*, Registry::*, Threading::*},
    UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const CLASS: &str = "PaneShift.Hidden.1";
const SETTINGS_CLASS: &str = "PaneShift.Settings.1";
const TRAY: u32 = WM_APP + 1;
const OPEN: u32 = WM_APP + 2;
const LIST: usize = 100;
const EDIT: usize = 101;
const APPLY: usize = 102;
const CLEAR: usize = 103;
const DEFAULTS: usize = 104;
const STARTUP: usize = 105;
const STATUS: usize = 106;
const RETRY: usize = 107;
const EXIT: usize = 108;
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "PaneShift";
thread_local! {static APP:RefCell<Option<App>>=const {RefCell::new(None)};}
struct App {
    logger: Rc<RefCell<Logger>>,
    viewer: logs::Viewer,
    logs_page: bool,
    logs_pending: bool,
    log_warning_sent: bool,
    hwnd: HWND,
    settings_hwnd: HWND,
    config: Settings,
    path: PathBuf,
    recovery: Option<String>,
    registered: HashMap<Command, Hotkey>,
    statuses: HashMap<Command, String>,
    manager: Manager,
    keyboard: Option<KeyboardHook>,
    taskbar_created: u32,
    font: HFONT,
    status: String,
    startup: bool,
}
unsafe fn set_text(hwnd: HWND, text: &str) {
    SetWindowTextW(hwnd, wide(text).as_ptr());
}
unsafe fn text(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    let mut buf = vec![0u16; len as usize + 1];
    let read = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..read.max(0) as usize])
}
unsafe fn startup_state() -> Result<bool, String> {
    let mut key = null_mut();
    let result = RegOpenKeyExW(
        HKEY_CURRENT_USER,
        wide(RUN_KEY).as_ptr(),
        0,
        KEY_QUERY_VALUE,
        &mut key,
    );
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if result != ERROR_SUCCESS {
        return Err(format!("Read login entry: Windows error {result}"));
    }
    let mut kind = 0;
    let mut size = 0;
    let result = RegQueryValueExW(
        key,
        wide(RUN_VALUE).as_ptr(),
        null(),
        &mut kind,
        null_mut(),
        &mut size,
    );
    if result == ERROR_FILE_NOT_FOUND {
        RegCloseKey(key);
        return Ok(false);
    }
    if result != ERROR_SUCCESS {
        RegCloseKey(key);
        return Err(format!("Read login entry: Windows error {result}"));
    }
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    let result = RegQueryValueExW(
        key,
        wide(RUN_VALUE).as_ptr(),
        null(),
        &mut kind,
        buffer.as_mut_ptr() as *mut u8,
        &mut size,
    );
    RegCloseKey(key);
    if result != ERROR_SUCCESS {
        return Err(format!("Read login entry: Windows error {result}"));
    }
    let expected = login_command()?;
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    if kind != REG_SZ || String::from_utf16_lossy(&buffer[..end]) != expected {
        return Err(
            "Login entry points to another path. Toggle Start at login to refresh it.".into(),
        );
    }
    Ok(true)
}
fn login_command() -> Result<String, String> {
    Ok(format!(
        "\"{}\"",
        std::env::current_exe()
            .map_err(|e| e.to_string())?
            .display()
    ))
}
unsafe fn set_startup(enabled: bool) -> Result<(), String> {
    let mut key = null_mut();
    let result = RegCreateKeyExW(
        HKEY_CURRENT_USER,
        wide(RUN_KEY).as_ptr(),
        0,
        null(),
        0,
        KEY_SET_VALUE,
        null(),
        &mut key,
        null_mut(),
    );
    if result != ERROR_SUCCESS {
        return Err(format!("Open login entry: Windows error {result}"));
    }
    let result = if enabled {
        let value = wide(&login_command()?);
        RegSetValueExW(
            key,
            wide(RUN_VALUE).as_ptr(),
            0,
            REG_SZ,
            value.as_ptr() as *const u8,
            (value.len() * 2) as u32,
        )
    } else {
        RegDeleteValueW(key, wide(RUN_VALUE).as_ptr())
    };
    RegCloseKey(key);
    if result == ERROR_SUCCESS || (!enabled && result == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(format!("Update login entry: Windows error {result}"))
    }
}
impl App {
    unsafe fn log(&mut self, level: Level, category: Category, message: &str) {
        self.logger.borrow_mut().record(level, category, message);
        if !self.logs_pending {
            self.logs_pending = PostMessageW(self.hwnd, logs::UPDATE, 0, 0) != 0;
        }
    }
    unsafe fn refresh_logs(&mut self) {
        self.logs_pending = false;
        self.logger.borrow_mut().poll();
        let failure = self.logger.borrow().failure.clone();
        if let Some(failure) = failure
            && !self.log_warning_sent
        {
            self.log_warning_sent = true;
            self.balloon(&failure);
        }
        if !self.settings_hwnd.is_null()
            && self.logs_page
            && IsWindowVisible(self.settings_hwnd) != 0
        {
            self.viewer
                .refresh(self.settings_hwnd, &self.logger.borrow());
        }
    }
    unsafe fn select_page(&mut self) {
        self.logs_page = SendMessageW(
            GetDlgItem(self.settings_hwnd, logs::TABS as i32),
            TCM_GETCURSEL,
            0,
            0,
        ) == 1;
        for id in [
            110, LIST, 111, EDIT, APPLY, CLEAR, STARTUP, DEFAULTS, RETRY, STATUS, 112,
        ] {
            ShowWindow(
                GetDlgItem(self.settings_hwnd, id as i32),
                if self.logs_page { SW_HIDE } else { SW_SHOW },
            );
        }
        for id in [
            logs::TEXT,
            logs::COPY,
            logs::FOLDER,
            logs::DIAGNOSTIC,
            logs::HEALTH,
        ] {
            ShowWindow(
                GetDlgItem(self.settings_hwnd, id as i32),
                if self.logs_page { SW_SHOW } else { SW_HIDE },
            );
        }
        self.refresh_logs();
    }
    unsafe fn icon_data(&self) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = 1;
        data
    }
    unsafe fn tray_add(&mut self) {
        let mut data = self.icon_data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = TRAY;
        data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        copy_text(&mut data.szTip, "PaneShift");
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            self.status = "Could not add tray icon; reopen the executable for settings.".into();
            self.log(Level::Warn, Category::Tray, "Could not add tray icon");
        }
    }
    unsafe fn report(&mut self, message: &str, notify: bool) {
        self.status = message.into();
        if !self.settings_hwnd.is_null() {
            set_text(GetDlgItem(self.settings_hwnd, STATUS as i32), message);
        }
        if notify {
            self.balloon(message);
        }
    }
    unsafe fn balloon(&self, message: &str) {
        let mut data = self.icon_data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        copy_text(&mut data.szInfoTitle, "PaneShift");
        copy_text(&mut data.szInfo, message);
        Shell_NotifyIconW(NIM_MODIFY, &data);
    }
    unsafe fn register(&mut self) {
        if let Some(keyboard) = &self.keyboard {
            keyboard.clear();
        }
        let duplicates = self.config.duplicates();
        for (i, cmd) in Command::ALL.iter().enumerate() {
            let desired = self
                .config
                .bindings
                .iter()
                .find(|b| b.command == *cmd)
                .and_then(|b| b.shortcut);
            if self.registered.get(cmd).copied() != desired || duplicates.contains(cmd) {
                UnregisterHotKey(self.hwnd, i as i32 + 1);
                self.registered.remove(cmd);
            }
        }
        for (i, cmd) in Command::ALL.iter().enumerate() {
            let hotkey = self
                .config
                .bindings
                .iter()
                .find(|b| b.command == *cmd)
                .and_then(|b| b.shortcut);
            let status = if duplicates.contains(cmd) {
                "Duplicate shortcut".into()
            } else if let Some(h) = hotkey {
                if self.registered.contains_key(cmd) {
                    "Registered".into()
                } else if RegisterHotKey(self.hwnd, i as i32 + 1, h.modifiers | MOD_NOREPEAT, h.key)
                    != 0
                {
                    self.registered.insert(*cmd, h);
                    "Registered".into()
                } else {
                    format!("Unavailable (Windows {})", GetLastError())
                }
            } else {
                "Unassigned".into()
            };
            if duplicates.contains(cmd) || (hotkey.is_some() && !self.registered.contains_key(cmd))
            {
                self.log(
                    Level::Warn,
                    Category::Shortcut,
                    &format!("{}: {status}", cmd.label()),
                );
            }
            self.statuses.insert(*cmd, status);
        }
        if let Some(keyboard) = &self.keyboard {
            for (i, cmd) in Command::ALL.iter().enumerate() {
                if let Some(shortcut) = self.registered.get(cmd) {
                    keyboard.bind(i as u8 + 1, *shortcut);
                }
            }
        }
        self.refresh_list();
    }
    unsafe fn selected(&self) -> Option<usize> {
        let index = SendMessageW(
            GetDlgItem(self.settings_hwnd, LIST as i32),
            LB_GETCURSEL,
            0,
            0,
        );
        if (0..20).contains(&index) {
            Some(index as usize)
        } else {
            None
        }
    }
    unsafe fn refresh_list(&self) {
        if self.settings_hwnd.is_null() {
            return;
        }
        let selected = self.selected().unwrap_or(0);
        let list = GetDlgItem(self.settings_hwnd, LIST as i32);
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        for cmd in Command::ALL {
            let binding = self
                .config
                .bindings
                .iter()
                .find(|b| b.command == cmd)
                .and_then(|b| b.shortcut)
                .map(|h| h.label())
                .unwrap_or_else(|| "—".into());
            let label = format!(
                "{}    |    {}    |    {}",
                cmd.label(),
                binding,
                self.statuses.get(&cmd).map(String::as_str).unwrap_or("")
            );
            SendMessageW(list, LB_ADDSTRING, 0, wide(&label).as_ptr() as isize);
        }
        SendMessageW(list, LB_SETCURSEL, selected, 0);
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        InvalidateRect(list, null(), 1);
        self.selection_changed();
    }
    unsafe fn selection_changed(&self) {
        if let Some(index) = self.selected() {
            let value = self
                .config
                .bindings
                .iter()
                .find(|b| b.command == Command::ALL[index])
                .and_then(|b| b.shortcut)
                .map(|h| h.label())
                .unwrap_or_default();
            set_text(GetDlgItem(self.settings_hwnd, EDIT as i32), &value);
        }
    }
    unsafe fn persist(&mut self, next: Settings) -> Result<(), String> {
        if self.recovery.is_some() {
            return Err(
                "Settings are preserved for recovery. Choose Restore defaults first.".into(),
            );
        }
        settings::save(&self.path, &next)?;
        self.config = next;
        Ok(())
    }
    unsafe fn toggle_startup(&mut self) -> Result<(), String> {
        if self.recovery.is_some() {
            return Err("Restore defaults to recover settings before changing startup.".into());
        }
        let enabled = !self.startup;
        set_startup(enabled)?;
        let mut next = self.config.clone();
        next.startup = enabled;
        if let Err(e) = self.persist(next) {
            let rollback = set_startup(self.startup);
            return Err(format!(
                "{e}{}",
                rollback
                    .err()
                    .map(|e| format!("; startup rollback failed: {e}"))
                    .unwrap_or_default()
            ));
        }
        self.startup = enabled;
        self.log(
            Level::Info,
            Category::Startup,
            if enabled {
                "Start at login enabled"
            } else {
                "Start at login disabled"
            },
        );
        self.sync_checkbox();
        self.report(
            if enabled {
                "Start at login enabled for this executable path."
            } else {
                "Start at login disabled."
            },
            false,
        );
        Ok(())
    }
    unsafe fn sync_checkbox(&self) {
        if !self.settings_hwnd.is_null() {
            SendMessageW(
                GetDlgItem(self.settings_hwnd, STARTUP as i32),
                BM_SETCHECK,
                if self.startup {
                    BST_CHECKED
                } else {
                    BST_UNCHECKED
                } as usize,
                0,
            );
        }
    }
    unsafe fn apply(&mut self, clear: bool) -> Result<(), String> {
        let index = self.selected().ok_or("Select a command")?;
        let cmd = Command::ALL[index];
        let h = if clear {
            None
        } else {
            Hotkey::parse(&text(GetDlgItem(self.settings_hwnd, EDIT as i32)))?
        };
        if h.is_some()
            && self
                .config
                .bindings
                .iter()
                .any(|b| b.command != cmd && b.shortcut == h)
        {
            return Err("That shortcut is already assigned to another command.".into());
        }
        let mut next = self.config.clone();
        next.bindings
            .iter_mut()
            .find(|b| b.command == cmd)
            .unwrap()
            .shortcut = h;
        self.persist(next)?;
        self.register();
        let status = self.statuses.get(&cmd).cloned().unwrap_or_default();
        self.log(
            Level::Info,
            Category::Settings,
            &format!(
                "{} shortcut {}",
                cmd.label(),
                if clear { "cleared" } else { "updated" }
            ),
        );
        self.report(&format!("{}: {status}", cmd.label()), false);
        Ok(())
    }
    unsafe fn defaults(&mut self) -> Result<(), String> {
        let preserved = if self.recovery.is_some() && self.path.exists() {
            Some(settings::backup(&self.path)?)
        } else {
            None
        };
        let next = Settings {
            startup: self.startup,
            ..Settings::default()
        };
        settings::save(&self.path, &next)?;
        self.config = next;
        self.recovery = None;
        self.log(
            Level::Info,
            Category::Settings,
            if preserved.is_some() {
                "Defaults restored; original settings preserved in recovery backup"
            } else {
                "Default shortcuts restored; startup preference retained"
            },
        );
        self.register();
        self.report(
            &preserved
                .map(|p| format!("Default shortcuts restored. Original file: {}", p.display()))
                .unwrap_or_else(|| {
                    "Default shortcuts restored; startup preference retained.".into()
                }),
            false,
        );
        Ok(())
    }
    unsafe fn open_settings(&mut self) {
        if self.settings_hwnd.is_null() {
            let dpi = GetDpiForWindow(self.hwnd).max(96);
            let scale = |n: i32| n * dpi as i32 / 96;
            self.settings_hwnd = CreateWindowExW(
                WS_EX_APPWINDOW,
                wide(SETTINGS_CLASS).as_ptr(),
                wide("PaneShift — Settings").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                scale(800),
                scale(710),
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if self.settings_hwnd.is_null() {
                self.log(
                    Level::Error,
                    Category::Settings,
                    &error("Create settings window"),
                );
                self.report(&error("Create settings window"), true);
                return;
            }
            for (id, class, label, style) in [
                (
                    logs::TABS,
                    "SysTabControl32",
                    "",
                    WS_TABSTOP | WS_CLIPSIBLINGS,
                ),
                (
                    logs::TEXT,
                    "EDIT",
                    "",
                    WS_TABSTOP
                        | WS_BORDER
                        | WS_VSCROLL
                        | WS_HSCROLL
                        | ES_MULTILINE as u32
                        | ES_READONLY as u32
                        | ES_AUTOVSCROLL as u32
                        | ES_AUTOHSCROLL as u32,
                ),
                (logs::COPY, "BUTTON", "Copy all", WS_TABSTOP),
                (logs::FOLDER, "BUTTON", "Open log folder", WS_TABSTOP),
                (
                    logs::DIAGNOSTIC,
                    "BUTTON",
                    "Diagnostic logging (this run)",
                    WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                ),
                (logs::HEALTH, "STATIC", "", 0),
                (110, "STATIC", "Command  |  Shortcut  |  Registration", 0),
                (
                    LIST,
                    "LISTBOX",
                    "",
                    LBS_NOTIFY as u32 | WS_VSCROLL | WS_BORDER | WS_TABSTOP,
                ),
                (
                    111,
                    "STATIC",
                    "Shortcut (for example Ctrl+Alt+Left or Win+Shift+F2)",
                    0,
                ),
                (
                    EDIT,
                    "EDIT",
                    "",
                    WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                ),
                (APPLY, "BUTTON", "Set shortcut", WS_TABSTOP),
                (CLEAR, "BUTTON", "Clear", WS_TABSTOP),
                (
                    STARTUP,
                    "BUTTON",
                    "Start at login",
                    BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
                ),
                (DEFAULTS, "BUTTON", "Restore defaults", WS_TABSTOP),
                (RETRY, "BUTTON", "Retry registration", WS_TABSTOP),
                (STATUS, "STATIC", "", 0),
                (
                    112,
                    "STATIC",
                    "Close this window to keep running in the tray. Tray menu → Exit to quit.",
                    0,
                ),
            ] {
                CreateWindowExW(
                    0,
                    wide(class).as_ptr(),
                    wide(label).as_ptr(),
                    WS_CHILD | WS_VISIBLE | style,
                    0,
                    0,
                    0,
                    0,
                    self.settings_hwnd,
                    id as HMENU,
                    GetModuleHandleW(null()),
                    null(),
                );
            }
            let tab = GetDlgItem(self.settings_hwnd, logs::TABS as i32);
            for (index, label) in ["Settings", "Logs"].iter().enumerate() {
                let mut label = wide(label);
                let item = TCITEMW {
                    mask: TCIF_TEXT,
                    pszText: label.as_mut_ptr(),
                    ..zeroed()
                };
                SendMessageW(tab, TCM_INSERTITEMW, index, &item as *const _ as isize);
            }
            SendMessageW(
                GetDlgItem(self.settings_hwnd, logs::TEXT as i32),
                EM_SETLIMITTEXT,
                32 * 1024 * 1024,
                0,
            );
            self.layout();
            self.select_page();
            self.refresh_list();
            self.sync_checkbox();
            let message = self.recovery.clone().unwrap_or_else(|| self.status.clone());
            self.report(&message, false);
        }
        ShowWindow(self.settings_hwnd, SW_RESTORE);
        self.refresh_logs();
        SetForegroundWindow(self.settings_hwnd);
    }
    unsafe fn layout(&mut self) {
        if self.settings_hwnd.is_null() {
            return;
        }
        let dpi = GetDpiForWindow(self.settings_hwnd).max(96) as i32;
        let s = |n: i32| n * dpi / 96;
        let font = CreateFontW(
            -s(14),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            wide("Segoe UI").as_ptr(),
        );
        let mut area: RECT = zeroed();
        GetClientRect(self.settings_hwnd, &mut area);
        let w = area.right;
        let h = area.bottom;
        let list_h = (h - s(310)).max(s(150));
        let y = s(82) + list_h;
        for (id, x, y, cw, ch) in [
            (logs::TABS, s(16), s(8), w - s(32), s(32)),
            (logs::TEXT, s(16), s(50), w - s(32), h - s(174)),
            (logs::COPY, s(16), h - s(112), s(96), s(30)),
            (logs::FOLDER, s(124), h - s(112), s(140), s(30)),
            (logs::DIAGNOSTIC, s(280), h - s(112), w - s(296), s(30)),
            (logs::HEALTH, s(16), h - s(72), w - s(32), s(64)),
            (110, s(16), s(52), w - s(32), s(24)),
            (LIST, s(16), s(80), w - s(32), list_h),
            (111, s(16), y + s(8), w - s(32), s(24)),
            (EDIT, s(16), y + s(36), w - s(268), s(30)),
            (APPLY, w - s(240), y + s(36), s(128), s(30)),
            (CLEAR, w - s(104), y + s(36), s(88), s(30)),
            (STARTUP, s(16), y + s(82), s(180), s(30)),
            (DEFAULTS, s(210), y + s(82), s(148), s(30)),
            (RETRY, s(370), y + s(82), s(160), s(30)),
            (STATUS, s(16), y + s(122), w - s(32), s(64)),
            (112, s(16), y + s(190), w - s(32), s(24)),
        ] {
            let child = GetDlgItem(self.settings_hwnd, id as i32);
            MoveWindow(child, x, y, cw, ch, 1);
            SendMessageW(child, WM_SETFONT, font as usize, 1);
        }
        if !self.font.is_null() {
            DeleteObject(self.font);
        }
        self.font = font;
    }
    unsafe fn menu(&mut self) {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, OPEN as usize, wide("Settings").as_ptr());
        AppendMenuW(
            menu,
            MF_STRING | if self.startup { MF_CHECKED } else { 0 },
            STARTUP,
            wide("Start at login").as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, EXIT, wide("Exit").as_ptr());
        let mut point = zeroed();
        GetCursorPos(&mut point);
        SetForegroundWindow(self.hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            self.hwnd,
            null(),
        );
        DestroyMenu(menu);
        PostMessageW(self.hwnd, WM_NULL, 0, 0);
        match cmd as usize {
            n if n == OPEN as usize => self.open_settings(),
            STARTUP => {
                if let Err(e) = self.toggle_startup() {
                    self.log(
                        Level::Error,
                        Category::Startup,
                        "Start at login update failed; see Settings status",
                    );
                    self.report(&e, true);
                }
            }
            EXIT => {
                PostQuitMessage(0);
            }
            _ => {}
        }
    }
}
fn copy_text<const N: usize>(target: &mut [u16; N], source: &str) {
    for (dst, src) in target.iter_mut().take(N - 1).zip(source.encode_utf16()) {
        *dst = src;
    }
}
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_GETMINMAXINFO && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CHILD == 0 {
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let info = &mut *(l as *mut MINMAXINFO);
        info.ptMinTrackSize = POINT {
            x: 680 * dpi / 96,
            y: 580 * dpi / 96,
        };
        return 0;
    }
    APP.with(|cell| {
        let Ok(mut state) = cell.try_borrow_mut() else {
            return DefWindowProcW(hwnd, message, w, l);
        };
        let Some(app) = state.as_mut() else {
            return DefWindowProcW(hwnd, message, w, l);
        };
        if message == app.taskbar_created {
            app.tray_add();
            return 0;
        }
        match message {
            logs::UPDATE => {
                app.refresh_logs();
                0
            }
            WM_NOTIFY if hwnd == app.settings_hwnd => {
                let notification = &*(l as *const NMHDR);
                if notification.idFrom == logs::TABS && notification.code == TCN_SELCHANGE {
                    app.select_page();
                }
                0
            }
            OPEN => {
                app.open_settings();
                0
            }
            WM_HOTKEY | keyboard::COMMAND => {
                if let Some(cmd) = w.checked_sub(1).and_then(|i| Command::ALL.get(i)) {
                    let target = if message == keyboard::COMMAND {
                        l as HWND
                    } else {
                        GetForegroundWindow()
                    };
                    let diagnostic = app.logger.borrow().diagnostic;
                    let start = Instant::now();
                    if diagnostic {
                        let mut pid = 0;
                        let tid = GetWindowThreadProcessId(target, &mut pid);
                        app.log(
                            Level::Debug,
                            Category::Command,
                            &format!(
                                "{} delivery={} hwnd={:#x} pid={pid} tid={tid} before={:?}",
                                cmd.label(),
                                if message == keyboard::COMMAND {
                                    "hook"
                                } else {
                                    "WM_HOTKEY"
                                },
                                target as usize,
                                super::windows::visible(target).ok()
                            ),
                        );
                    }
                    let result = app.manager.execute_target(*cmd, target);
                    match result {
                        Ok(s) => {
                            app.log(
                                Level::Info,
                                Category::Command,
                                &format!("{}: {s}", cmd.label()),
                            );
                            app.report(&s, false);
                        }
                        Err(e) => {
                            app.log(
                                e.level,
                                Category::Command,
                                &format!("{}: {}", cmd.label(), e.message),
                            );
                            app.report(&e.message, true);
                        }
                    }
                    if diagnostic {
                        app.log(
                            Level::Debug,
                            Category::Command,
                            &format!(
                                "{} completed in {:.3} ms; after={:?}",
                                cmd.label(),
                                start.elapsed().as_secs_f64() * 1000.0,
                                super::windows::visible(target).ok()
                            ),
                        );
                    }
                }
                0
            }
            TRAY => {
                match l as u32 {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => app.open_settings(),
                    WM_RBUTTONUP | WM_CONTEXTMENU => app.menu(),
                    _ => {}
                }
                0
            }
            WM_COMMAND => {
                let id = w & 0xffff;
                let notification = (w >> 16) & 0xffff;
                let result = match id {
                    logs::COPY => {
                        app.refresh_logs();
                        logs::Viewer::copy_all(app.settings_hwnd);
                        Ok(())
                    }
                    logs::FOLDER => logs::open_folder(app.settings_hwnd, &app.logger.borrow()),
                    logs::DIAGNOSTIC => {
                        let enabled = SendMessageW(
                            GetDlgItem(app.settings_hwnd, logs::DIAGNOSTIC as i32),
                            BM_GETCHECK,
                            0,
                            0,
                        ) == BST_CHECKED as isize;
                        app.logger.borrow_mut().diagnostic = enabled;
                        app.log(
                            Level::Info,
                            Category::Logging,
                            if enabled {
                                "Diagnostic logging enabled for this run"
                            } else {
                                "Diagnostic logging disabled"
                            },
                        );
                        Ok(())
                    }
                    LIST if notification == LBN_SELCHANGE as usize => {
                        app.selection_changed();
                        Ok(())
                    }
                    APPLY => app.apply(false),
                    CLEAR => app.apply(true),
                    DEFAULTS => app.defaults(),
                    STARTUP => app.toggle_startup(),
                    RETRY => {
                        app.register();
                        app.log(
                            Level::Info,
                            Category::Shortcut,
                            "Shortcut registration refreshed",
                        );
                        app.report("Shortcut registration refreshed.", false);
                        Ok(())
                    }
                    _ => Ok(()),
                };
                if let Err(e) = result {
                    app.sync_checkbox();
                    // Do not persist arbitrary parser input or recovery filenames.
                    app.log(
                        Level::Error,
                        Category::Settings,
                        &format!(
                            "{} failed; see Settings status",
                            match id {
                                APPLY => "Set shortcut",
                                CLEAR => "Clear shortcut",
                                DEFAULTS => "Restore defaults",
                                STARTUP => "Start at login update",
                                logs::FOLDER => "Open log folder",
                                _ => "Settings action",
                            }
                        ),
                    );
                    app.report(&e, false);
                    if id == logs::FOLDER {
                        app.balloon(&e);
                    }
                }
                0
            }
            WM_CLOSE if hwnd == app.settings_hwnd => {
                ShowWindow(hwnd, SW_HIDE);
                0
            }
            WM_CLOSE if hwnd == app.hwnd => {
                PostQuitMessage(0);
                0
            }
            WM_SIZE if hwnd == app.settings_hwnd => {
                app.layout();
                0
            }
            WM_DPICHANGED if hwnd == app.settings_hwnd => {
                let r = &*(l as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                app.layout();
                0
            }
            WM_ENDSESSION if w != 0 => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, message, w, l),
        }
    })
}
pub(crate) fn run() -> Result<(), String> {
    unsafe {
        let username = std::env::var("USERNAME").map_err(|e| e.to_string())?;
        let mutex = CreateMutexW(
            null(),
            0,
            wide(&format!("Local\\PaneShift.{username}")).as_ptr(),
        );
        if mutex.is_null() {
            return Err(error("Create single-instance mutex"));
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let mut existing = null_mut();
            for _ in 0..40 {
                existing = FindWindowW(wide(CLASS).as_ptr(), null());
                if !existing.is_null() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if existing.is_null() {
                CloseHandle(mutex);
                return Err("The existing instance is still starting. Try again shortly.".into());
            }
            let mut pid = 0;
            GetWindowThreadProcessId(existing, &mut pid);
            AllowSetForegroundWindow(pid);
            let result = PostMessageW(existing, OPEN, 0, 0);
            CloseHandle(mutex);
            return if result == 0 {
                Err(error("Activate existing settings"))
            } else {
                Ok(())
            };
        }
        // Only the singleton owner creates a writer. The callback's mutex guards
        // the native window lifetime while the worker posts a notification.
        let notify_window = Arc::new(Mutex::new(0usize));
        let worker_window = notify_window.clone();
        let logger = Rc::new(RefCell::new(Logger::new(
            std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("PaneShift/logs")),
            logs::timestamp,
            Arc::new(move || {
                let target = worker_window.lock().unwrap();
                if *target != 0 {
                    PostMessageW(*target as HWND, logs::UPDATE, 0, 0);
                }
            }),
        )));
        logger.borrow_mut().record(
            Level::Info,
            Category::Lifecycle,
            &format!(
                "PaneShift {} started; pid={}",
                env!("CARGO_PKG_VERSION"),
                std::process::id()
            ),
        );
        let result = run_instance(logger.clone(), &notify_window);
        if let Err(e) = &result {
            logger
                .borrow_mut()
                .record(Level::Error, Category::Lifecycle, e);
        }
        logger
            .borrow_mut()
            .record(Level::Info, Category::Lifecycle, "PaneShift shutting down");
        logger.borrow_mut().shutdown();
        CloseHandle(mutex);
        result
    }
}
unsafe fn run_instance(
    logger: Rc<RefCell<Logger>>,
    notify_window: &Mutex<usize>,
) -> Result<(), String> {
    let controls = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_TAB_CLASSES,
    };
    if InitCommonControlsEx(&controls) == 0 {
        return Err(error("Initialize settings tabs"));
    }
    let path = PathBuf::from(std::env::var_os("APPDATA").ok_or("APPDATA is unavailable")?)
        .join("PaneShift/settings.json");
    let instance = GetModuleHandleW(null());
    for class in [CLASS, SETTINGS_CLASS] {
        let name = wide(class);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(error("Register window class"));
        }
    }
    let hwnd = CreateWindowExW(
        0,
        wide(CLASS).as_ptr(),
        wide("PaneShift").as_ptr(),
        WS_OVERLAPPED,
        0,
        0,
        0,
        0,
        null_mut(),
        null_mut(),
        instance,
        null(),
    );
    if hwnd.is_null() {
        return Err(error("Create message window"));
    }
    *notify_window.lock().unwrap() = hwnd as usize;
    let loaded = settings::load(&path);
    let first = loaded.first;
    let recovery = loaded.recovery;
    let startup_result = startup_state();
    if let Err(e) = &startup_result {
        logger
            .borrow_mut()
            .record(Level::Warn, Category::Startup, e);
    }
    let startup = startup_result.as_ref().copied().unwrap_or(false);
    let mut status = startup_result
        .err()
        .unwrap_or_else(|| "Ready. Select a command to edit its shortcut.".into());
    let keyboard = match KeyboardHook::start(hwnd) {
        Ok(keyboard) => Some(keyboard),
        Err(e) => {
            logger.borrow_mut().record(Level::Warn, Category::Hook, &e);
            status = format!("{e}. Standard shortcuts remain active.");
            None
        }
    };
    let mut app = App {
        logger,
        viewer: logs::Viewer::default(),
        logs_page: false,
        logs_pending: false,
        log_warning_sent: false,
        hwnd,
        settings_hwnd: null_mut(),
        config: loaded.settings,
        path,
        recovery,
        registered: HashMap::new(),
        statuses: HashMap::new(),
        manager: Manager::default(),
        keyboard,
        taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        font: null_mut(),
        status,
        startup,
    };
    app.config.startup = startup;
    if first && let Err(e) = settings::save(&app.path, &app.config) {
        app.recovery = Some(e);
    }
    app.log(
        if app.recovery.is_some() {
            Level::Warn
        } else {
            Level::Info
        },
        Category::Settings,
        if app.recovery.is_some() {
            "Settings recovery pending; original file preserved and temporary defaults active"
        } else if first {
            "Initial settings saved"
        } else {
            "Settings loaded"
        },
    );
    app.tray_add();
    app.register();
    let open = first || app.recovery.is_some() || std::env::args().any(|s| s == "--settings");
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    if open {
        PostMessageW(hwnd, OPEN, 0, 0);
    }
    let mut message: MSG = zeroed();
    let result = loop {
        let code = GetMessageW(&mut message, null_mut(), 0, 0);
        if code == 0 {
            break Ok(());
        }
        if code == -1 {
            break Err(error("Message loop"));
        }
        let settings = APP.with(|cell| {
            cell.borrow()
                .as_ref()
                .map(|a| a.settings_hwnd)
                .unwrap_or(null_mut())
        });
        if settings.is_null()
            || IsWindowVisible(settings) == 0
            || IsDialogMessageW(settings, &message) == 0
        {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    };
    let mut app = APP.with(|cell| cell.borrow_mut().take()).unwrap();
    *notify_window.lock().unwrap() = 0;
    drop(app.keyboard.take());
    for i in 1..=20 {
        UnregisterHotKey(hwnd, i);
    }
    Shell_NotifyIconW(NIM_DELETE, &app.icon_data());
    if !app.settings_hwnd.is_null() {
        DestroyWindow(app.settings_hwnd);
    }
    if !app.font.is_null() {
        DeleteObject(app.font);
    }
    DestroyWindow(hwnd);
    result
}

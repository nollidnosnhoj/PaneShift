use super::{
    error,
    keyboard::{self, KeyboardHook},
    logs, update, wide,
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
    System::{LibraryLoader::*, Registry::*, Threading::*},
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const CLASS: &str = "PaneShift.Hidden.1";
const TRAY: u32 = WM_APP + 1;
const OPEN: u32 = WM_APP + 2;
const STARTUP: usize = 105;
const EXIT: usize = 108;
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "PaneShift";
thread_local! {static APP:RefCell<Option<App>>=const {RefCell::new(None)};}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Registration {
    Registered(Hotkey),
    Unassigned,
    Duplicate,
    Unavailable(u32),
}

impl std::fmt::Display for Registration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Registered(_) => f.write_str("Registered"),
            Self::Unassigned => f.write_str("Unassigned"),
            Self::Duplicate => f.write_str("Duplicate shortcut"),
            Self::Unavailable(code) => write!(f, "Unavailable (Windows {code})"),
        }
    }
}

struct App {
    update: Arc<Mutex<UpdateState>>,
    shutting_down: Arc<Mutex<bool>>,
    restart: bool,
    logger: Rc<RefCell<Logger>>,
    ui_wake: async_channel::Sender<()>,
    open_requested: bool,
    logs_pending: bool,
    log_warning_sent: bool,
    hwnd: HWND,
    config: Settings,
    path: PathBuf,
    recovery: Option<String>,
    statuses: HashMap<Command, Registration>,
    manager: Manager,
    keyboard: Option<KeyboardHook>,
    taskbar_created: u32,
    status: String,
}

#[derive(Clone)]
pub(super) enum UpdateState {
    Idle,
    Checking,
    Current,
    Available(update::Update),
    Installing,
    Installed(String),
    Failed(String),
}

impl App {
    fn start_update(&self, install: bool) {
        use UpdateState::*;
        let mut state = self.update.lock().unwrap();
        let release = match (&*state, install) {
            (Available(release), true) => Some(release.clone()),
            (Idle | Current | Failed(_), false) => None,
            _ => return,
        };
        *state = if install { Installing } else { Checking };
        let result = self.update.clone();
        let shutting_down = self.shutting_down.clone();
        let wake = self.ui_wake.clone();
        if std::thread::Builder::new()
            .spawn(move || {
                let next = match release {
                    Some(release) => release.download().and_then(|bytes| {
                        // Only the final disk operation needs to finish before exit.
                        let closing = shutting_down.lock().unwrap();
                        if *closing {
                            return Ok(Idle);
                        }
                        update::install(&bytes)?;
                        Ok(Installed(release.version.to_string()))
                    }),
                    None => update::check().map(|u| u.map_or(Current, Available)),
                };
                *result.lock().unwrap() = next.unwrap_or_else(Failed);
                let _ = wake.try_send(());
            })
            .is_err()
        {
            *state = Failed("Could not start the update worker.".into());
        }
        self.wake_ui();
    }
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
    let command = enabled.then(login_command).transpose()?;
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
    let result = if let Some(command) = command {
        let value = wide(&command);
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
        self.wake_ui();
    }
    fn wake_ui(&self) {
        // Coalesce changes. GPUI reads current state after Win32 dispatch returns.
        let _ = self.ui_wake.try_send(());
    }
    fn open_settings(&mut self) {
        self.open_requested = true;
        self.wake_ui();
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
        // LR_SHARED icons belong to the module for its lifetime, including Explorer restarts.
        data.hIcon = LoadImageW(
            GetModuleHandleW(null()),
            std::ptr::without_provenance(1),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        ) as HICON;
        if data.hIcon.is_null() {
            self.log(Level::Warn, Category::Tray, "Could not load PaneShift icon");
            data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
        copy_text(&mut data.szTip, "PaneShift");
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            self.status = "Could not add tray icon; reopen the executable for settings.".into();
            self.log(Level::Warn, Category::Tray, "Could not add tray icon");
        }
    }
    unsafe fn report(&mut self, message: &str, notify: bool) {
        self.status = message.into();
        self.wake_ui();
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
        // Release all changed chords before registering any replacements, so
        // a swap or Restore defaults cannot conflict with our own old bindings.
        for (i, cmd) in Command::ALL.iter().enumerate() {
            if let Some(Registration::Registered(key)) = self.statuses.get(cmd)
                && (self.config.shortcut(*cmd) != Some(*key) || duplicates.contains(cmd))
            {
                UnregisterHotKey(self.hwnd, i as i32 + 1);
                self.statuses.remove(cmd);
            }
        }
        for (i, cmd) in Command::ALL.iter().enumerate() {
            let id = i as i32 + 1;
            let status = match self.config.shortcut(*cmd) {
                None => Registration::Unassigned,
                Some(_) if duplicates.contains(cmd) => Registration::Duplicate,
                Some(key)
                    if self.statuses.get(cmd) == Some(&Registration::Registered(key))
                        || RegisterHotKey(self.hwnd, id, key.modifiers | MOD_NOREPEAT, key.key)
                            != 0 =>
                {
                    Registration::Registered(key)
                }
                Some(_) => Registration::Unavailable(GetLastError()),
            };
            match status {
                Registration::Registered(key) => {
                    if let Some(keyboard) = &self.keyboard {
                        keyboard.bind(id as u8, key);
                    }
                }
                Registration::Duplicate | Registration::Unavailable(_) => self.log(
                    Level::Warn,
                    Category::Shortcut,
                    &format!("{}: {status}", cmd.label()),
                ),
                Registration::Unassigned => {}
            }
            self.statuses.insert(*cmd, status);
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
        let enabled = !self.config.startup;
        set_startup(enabled)?;
        let mut next = self.config.clone();
        next.startup = enabled;
        if let Err(e) = self.persist(next) {
            let rollback = set_startup(self.config.startup);
            return Err(format!(
                "{e}{}",
                rollback
                    .err()
                    .map(|e| format!("; startup rollback failed: {e}"))
                    .unwrap_or_default()
            ));
        }
        self.log(
            Level::Info,
            Category::Startup,
            if enabled {
                "Start at login enabled"
            } else {
                "Start at login disabled"
            },
        );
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
    unsafe fn apply(&mut self, cmd: Command, text: &str) -> Result<(), String> {
        let next = self.config.with_shortcut(cmd, text)?;
        let clear = next.shortcut(cmd).is_none();
        self.persist(next)?;
        self.register();
        let status = self.statuses[&cmd];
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
        let preserved =
            if self.recovery.is_some() && self.path.try_exists().map_err(|e| e.to_string())? {
                Some(settings::backup(&self.path)?)
            } else {
                None
            };
        let next = Settings {
            startup: self.config.startup,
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
}

unsafe fn tray_menu(hwnd: HWND, startup: bool, blocked: bool) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, OPEN as usize, wide("Settings").as_ptr());
    AppendMenuW(
        menu,
        MF_STRING | if startup { MF_CHECKED } else { 0 } | if blocked { MF_GRAYED } else { 0 },
        STARTUP,
        wide("Start at login").as_ptr(),
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, EXIT, wide("Exit").as_ptr());
    let mut point = zeroed();
    GetCursorPos(&mut point);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        point.x,
        point.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);
    PostMessageW(hwnd, WM_NULL, 0, 0);
    match cmd as usize {
        n if n == OPEN as usize => {
            PostMessageW(hwnd, OPEN, 0, 0);
        }
        STARTUP => {
            perform(super::ui::Action::Startup);
        }
        EXIT => PostQuitMessage(0),
        _ => {}
    }
}

pub(super) fn take_open_request() -> bool {
    APP.with_borrow_mut(|state| std::mem::take(&mut state.as_mut().unwrap().open_requested))
}

pub(super) fn snapshot() -> super::ui::Snapshot {
    APP.with_borrow(|state| {
        let app = state.as_ref().unwrap();
        super::ui::Snapshot {
            update: app.update.lock().unwrap().clone(),
            settings: app.config.clone(),
            statuses: app.statuses.clone(),
            recovery: app.recovery.clone(),
            status: app.status.clone(),
            logger: app.logger.clone(),
        }
    })
}

pub(super) fn perform(action: super::ui::Action) -> bool {
    use super::ui::Action;
    APP.with_borrow_mut(|state| unsafe {
        let app = state.as_mut().unwrap();
        let notify = matches!(
            action,
            Action::Folder | Action::OpenFailed | Action::Startup
        );
        let (name, result) = match action {
            Action::CheckUpdate | Action::InstallUpdate => {
                app.start_update(matches!(action, Action::InstallUpdate));
                return true;
            }
            Action::Restart => {
                if matches!(*app.update.lock().unwrap(), UpdateState::Installed(_)) {
                    app.restart = true;
                    PostQuitMessage(0);
                }
                return true;
            }
            Action::Set(command, value) => ("Set shortcut", app.apply(command, &value)),
            Action::Defaults => ("Restore defaults", app.defaults()),
            Action::Startup => ("Start at login update", app.toggle_startup()),
            Action::Retry => {
                app.register();
                app.log(
                    Level::Info,
                    Category::Shortcut,
                    "Shortcut registration refreshed",
                );
                app.report("Shortcut registration refreshed.", false);
                return true;
            }
            Action::Diagnostic(enabled) => {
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
                return true;
            }
            Action::Folder => (
                "Open log folder",
                logs::open_folder(app.hwnd, &app.logger.borrow()),
            ),
            Action::OpenFailed => ("Open settings", Err("Could not open Settings.".into())),
        };
        if let Err(message) = result {
            // Keep parser input and recovery filenames out of the logs.
            app.log(
                Level::Error,
                Category::Settings,
                &format!("{name} failed; see Settings status"),
            );
            app.report(&message, notify);
            return false;
        }
        true
    })
}

fn copy_text<const N: usize>(target: &mut [u16; N], source: &str) {
    for (dst, src) in target.iter_mut().take(N - 1).zip(source.encode_utf16()) {
        *dst = src;
    }
}
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    APP.with(|cell| {
        let Ok(mut state) = cell.try_borrow_mut() else {
            return DefWindowProcW(hwnd, message, w, l);
        };
        let Some(app) = state.as_mut() else {
            return DefWindowProcW(hwnd, message, w, l);
        };
        if app.taskbar_created != 0 && message == app.taskbar_created {
            app.tray_add();
            return 0;
        }
        match message {
            logs::UPDATE => {
                app.refresh_logs();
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
                    WM_RBUTTONUP | WM_CONTEXTMENU => {
                        // TrackPopupMenu runs a nested message loop. Release the
                        // controller before it dispatches hotkeys or GPUI events.
                        let startup = app.config.startup;
                        let blocked = app.recovery.is_some();
                        drop(state);
                        tray_menu(hwnd, startup, blocked);
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE if hwnd == app.hwnd => {
                PostQuitMessage(0);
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
        if result? {
            std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
                .arg("--settings")
                .spawn()
                .map_err(|e| format!("Updated. Please reopen PaneShift manually: {e}"))?;
        }
        Ok(())
    }
}
unsafe fn run_instance(
    logger: Rc<RefCell<Logger>>,
    notify_window: &Mutex<usize>,
) -> Result<bool, String> {
    let path = PathBuf::from(std::env::var_os("APPDATA").ok_or("APPDATA is unavailable")?)
        .join("PaneShift/settings.json");
    let instance = GetModuleHandleW(null());
    {
        let name = wide(CLASS);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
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
        .unwrap_or_else(|| "Closing Settings keeps PaneShift running in the system tray.".into());
    let keyboard = match KeyboardHook::start(hwnd) {
        Ok(keyboard) => Some(keyboard),
        Err(e) => {
            logger.borrow_mut().record(Level::Warn, Category::Hook, &e);
            status = format!("{e}. Standard shortcuts remain active.");
            None
        }
    };
    let (ui_wake, events) = async_channel::bounded(1);
    let mut app = App {
        update: Arc::new(Mutex::new(UpdateState::Idle)),
        shutting_down: Arc::new(Mutex::new(false)),
        restart: false,
        logger,
        ui_wake,
        open_requested: false,
        logs_pending: false,
        log_warning_sent: false,
        hwnd,
        config: loaded.settings,
        path,
        recovery,
        statuses: HashMap::new(),
        manager: Manager::default(),
        keyboard,
        taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
        status,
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
        TranslateMessage(&message);
        DispatchMessageW(&message);
        if APP.with_borrow(|state| state.as_ref().unwrap().open_requested) {
            // GPUI's Windows backend pumps this same thread's message queue.
            // Keep quiet launches free of graphics and font initialization.
            super::ui::run(events);
            break Ok(());
        }
    };
    let mut app = APP.with(|cell| cell.borrow_mut().take()).unwrap();
    *app.shutting_down.lock().unwrap() = true;
    *notify_window.lock().unwrap() = 0;
    drop(app.keyboard.take());
    for (i, cmd) in Command::ALL.iter().enumerate() {
        if matches!(app.statuses.get(cmd), Some(Registration::Registered(_))) {
            UnregisterHotKey(hwnd, i as i32 + 1);
        }
    }
    Shell_NotifyIconW(NIM_DELETE, &app.icon_data());
    DestroyWindow(hwnd);
    result.map(|()| app.restart)
}

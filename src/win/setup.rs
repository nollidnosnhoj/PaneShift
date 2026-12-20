use std::{
    env, fs,
    io::{self, Read, Seek},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::{LibraryLoader::GetModuleHandleW, Threading::CREATE_NO_WINDOW},
    UI::{Controls::*, WindowsAndMessaging::*},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
type Install = JoinHandle<Result<PathBuf, String>>;

// package.ps1 appends the portable ZIP to the linked stub. Never use archive
// paths as destinations or extract unrelated files such as the native probe.
fn extract(reader: impl Read + Seek, directory: &Path) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(reader)?;
    for name in ["PaneShift.exe", "install.ps1", "uninstall.ps1", "README.md"] {
        let mut entry = archive.by_name(name)?;
        let size = entry.size();
        if size == 0 || size > 128 * 1024 * 1024 {
            return Err(io::Error::other("Unexpected file size"));
        }
        let mut file = fs::File::create_new(directory.join(name))?;
        if io::copy(&mut entry.by_ref().take(size + 1), &mut file)? != size {
            return Err(io::Error::other("Incomplete setup file"));
        }
    }
    Ok(())
}

fn install(desktop: bool) -> Result<PathBuf, String> {
    let stage = tempfile::tempdir().map_err(|e| e.to_string())?;
    let dir = stage.path();
    env::current_exe()
        .and_then(fs::File::open)
        .and_then(|file| extract(file, dir))
        .map_err(|e| format!("Could not unpack PaneShift. Download setup again.\n\n{e}"))?;
    let system = env::var_os("SystemRoot").ok_or("Windows directory unavailable")?;
    let mut command =
        Command::new(PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"));
    command
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(dir.join("install.ps1"))
        .arg("-FromSetup");
    if desktop {
        command.arg("-DesktopShortcut");
    }
    let output = command
        .output()
        .map_err(|e| format!("Could not start Windows PowerShell: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "Installation failed.\n\n{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let app = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    if !app.is_absolute() || !app.is_file() {
        return Err("Could not locate the installed application.".into());
    }
    Ok(app)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

const ACTION: i32 = 101;

unsafe extern "system" fn progress(hwnd: HWND, msg: u32, _: usize, _: isize, data: isize) -> i32 {
    // TaskDialogIndirect is synchronous. The caller owns the join handle until it returns.
    let worker = unsafe { &*(data as *const Install) };
    unsafe {
        match msg as i32 {
            TDN_CREATED => {
                SendMessageW(hwnd, TDM_ENABLE_BUTTON as u32, ACTION as usize, 0);
                SendMessageW(hwnd, TDM_SET_PROGRESS_BAR_MARQUEE as u32, 1, 0);
            }
            TDN_TIMER if worker.is_finished() => {
                SendMessageW(hwnd, TDM_ENABLE_BUTTON as u32, ACTION as usize, 1);
                PostMessageW(hwnd, TDM_CLICK_BUTTON as u32, ACTION as usize, 0);
            }
            _ => {}
        }
    }
    0
}

enum Page<'a> {
    Start,
    Installing(&'a Install),
    Finish,
}

fn page(page: Page<'_>) -> Result<Option<bool>, String> {
    let intro = format!(
        "Version {VERSION} · For your Windows account only\n\nSetup adds PaneShift to the Start menu. If PaneShift is running, exit it from the tray before installing."
    );
    let (heading, content, button, checkbox) = match page {
        Page::Start => (
            "Install PaneShift",
            intro.as_str(),
            "Install",
            Some("Create a desktop shortcut"),
        ),
        Page::Installing(_) => (
            "Installing PaneShift",
            "This may take a few seconds.",
            "Installing…",
            None,
        ),
        Page::Finish => (
            "PaneShift is installed",
            "Find PaneShift in the Start menu. Once launched, open Settings from its tray icon.",
            "Finish",
            Some("Launch PaneShift"),
        ),
    };
    let title = wide("PaneShift Setup");
    let heading = wide(heading);
    let content = wide(content);
    let button = wide(button);
    let checkbox = checkbox.map(wide);
    let action = TASKDIALOG_BUTTON {
        nButtonID: ACTION,
        pszButtonText: button.as_ptr(),
    };
    let mut config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: unsafe { GetModuleHandleW(null()) },
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: std::ptr::without_provenance(1),
        },
        pszWindowTitle: title.as_ptr(),
        pszMainInstruction: heading.as_ptr(),
        pszContent: content.as_ptr(),
        pszVerificationText: checkbox.as_ref().map_or(null(), |text| text.as_ptr()),
        cButtons: 1,
        pButtons: &action,
        nDefaultButton: ACTION,
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        ..Default::default()
    };
    if let Page::Installing(worker) = page {
        config.dwCommonButtons = 0;
        config.dwFlags = TDF_CALLBACK_TIMER | TDF_SHOW_MARQUEE_PROGRESS_BAR;
        config.pfCallback = Some(progress);
        config.lpCallbackData = std::ptr::from_ref(worker) as isize;
    } else if matches!(page, Page::Finish) {
        config.dwCommonButtons = 0;
        config.dwFlags = TDF_VERIFICATION_FLAG_CHECKED | TDF_ALLOW_DIALOG_CANCELLATION;
    }
    let (mut clicked, mut checked) = (0, 0);
    let result = unsafe { TaskDialogIndirect(&config, &mut clicked, null_mut(), &mut checked) };
    if result < 0 {
        return Err(format!("Could not display setup (0x{result:08X})."));
    }
    Ok((clicked == ACTION).then_some(checked != 0))
}

pub fn run() -> Result<(), String> {
    let Some(desktop) = page(Page::Start)? else {
        return Ok(());
    };
    let worker = thread::spawn(move || install(desktop));
    let progress = page(Page::Installing(&worker));
    let app = worker.join().map_err(|_| "Installation interrupted.")??;
    progress?;
    if page(Page::Finish)? == Some(true) {
        Command::new(&app)
            .current_dir(app.parent().unwrap())
            .spawn()
            .map_err(|e| format!("PaneShift was installed but could not launch: {e}"))?;
    }
    Ok(())
}

pub fn report(error: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(error).as_ptr(),
            wide("PaneShift Setup").as_ptr(),
            MB_ICONERROR,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn extracts_only_installation_files_after_an_executable_prefix() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in [
            "../unexpected",
            "PaneShift.exe",
            "install.ps1",
            "uninstall.ps1",
            "README.md",
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"MZtest").unwrap();
        }
        let mut bytes = b"MZsetup".to_vec();
        bytes.extend(zip.finish().unwrap().into_inner());
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join("stage");
        fs::create_dir(&stage).unwrap();
        extract(Cursor::new(bytes), &stage).unwrap();
        assert_eq!(fs::read(stage.join("PaneShift.exe")).unwrap(), b"MZtest");
        assert!(!dir.path().join("unexpected").exists());
        assert!(extract(Cursor::new(b"truncated"), &stage).is_err());
    }
}

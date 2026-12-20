# PaneShift

PaneShift is a portable Windows 11 x64 window manager written in Rust. Use keyboard shortcuts to resize windows, move them between monitors, and undo the last placement. Settings and Logs use GPUI and GPUI Kit. Win32 handles the tray, shortcuts and window placement.

## Quick start

**Download [PaneShift-Setup.exe from GitHub Releases](https://github.com/nollidnosnhoj/PaneShift/releases)** and open it to install for your Windows account. To verify the download, compare `(Get-FileHash .\PaneShift-Setup.exe -Algorithm SHA256).Hash` in PowerShell with its entry in the release's `SHA256SUMS-zips.txt`.

**Portable option:** Download `PaneShift-portable.zip`, extract it and double-click `PaneShift.exe`. To open Settings explicitly, run `.\PaneShift.exe --settings` from that folder in PowerShell. No installer, browser, .NET runtime, administrator rights, or Visual C++ runtime installation is required.

**Building from source?** Install the [build prerequisites](#build-and-verify), then run these commands in PowerShell from the repository root or the extracted source folder.

```powershell
.\scripts\build.ps1
.\dist\PaneShift.exe --settings
```

If you've already built PaneShift, skip the first command. The first launch opens Settings automatically. Later launches start quietly in the notification area unless you pass `--settings`. Launching again while PaneShift is running opens the existing instance's Settings.

**Try the default shortcuts.** Focus a resizable window in another app and press **Ctrl+Alt+Left** to move it to the left half of the screen. Press **Ctrl+Alt+Z** to undo.

Left-click the blue three-pane tray icon to open Settings. Right-click it for **Settings**, **Start at login**, and **Exit**. Closing the Settings window keeps shortcuts active.

## Install and uninstall

Exit PaneShift using its tray menu before installing, upgrading or uninstalling. Run **PaneShift-Setup.exe**, optionally select **Create a desktop shortcut**, then choose **Install**. Leave **Launch PaneShift** checked to start the tray app when you choose **Finish**.

Setup installs to `%LOCALAPPDATA%\Programs\PaneShift`, adds a Start menu shortcut and registers PaneShift in **Settings → Apps → Installed apps**. It uses Windows PowerShell in the background, requires no administrator rights and works offline. Running setup again updates the same installation, including earlier script installations. Existing settings and login preferences are preserved.

### Install with PowerShell

The same installation scripts also work directly in Windows PowerShell 5.1 or PowerShell 7. Add `-DesktopShortcut` for a desktop shortcut.

From the repository root, after building (or using the existing `dist\PaneShift.exe`):

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\install.ps1
```

For a downloaded portable ZIP, extract the entire archive, open PowerShell in the extracted folder, and run:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
```

The installer copies the executable, README, and uninstaller to `%LOCALAPPDATA%\Programs\PaneShift` and creates a **PaneShift** Start menu shortcut. Launch it from the Start menu. Installation does not enable startup or launch the app automatically. `-ExecutionPolicy Bypass` applies only to that PowerShell process.

### Update from GitHub

If your copy lacks **Check for updates** (including the published `v0.1.0`), use the [manual update steps](#rebuild-or-update-manually) once to get a build with the updater.

In **Settings**, choose **Check for updates**. If a newer stable release is available, choose **Install update**, then **Restart PaneShift**. You can close Settings while the download runs and reopen it from the tray.

Or run these commands from the folder containing the copy you want to update. For a Start menu installation, that folder is `$env:LOCALAPPDATA\Programs\PaneShift`.

```powershell
.\PaneShift.exe update --check | Out-Host  # Check only
.\PaneShift.exe update | Out-Host          # Install if newer
```

`PaneShift.exe update` leaves any running instance active. Exit it from the tray and relaunch to use the new version. Piping to `Out-Host` makes PowerShell wait for this GUI executable. `$LASTEXITCODE` is 0 on success (including already up to date) and 1 on failure.

Checks run only on request. PaneShift uses GitHub's latest stable release, verifies the portable ZIP against GitHub's SHA-256 asset digest, and replaces only the executable in its current folder. The folder must be writable. Settings, login registration, scripts and documentation stay in place. The updater reserves `PaneShift.exe.previous` for the last executable. To roll back, exit PaneShift and rename the backup to `PaneShift.exe` after moving the newer executable aside.

### Rebuild or update manually

1. Right-click the tray icon and choose **Exit** to release the running executable.
2. For a source build, run `.\scripts\build.ps1` again from the repository root. For a downloaded release, extract the new portable ZIP.
3. If you run the portable copy, launch the new executable using the [quick start](#quick-start) instructions. If you use the Start menu shortcut, rerun the matching installer command above, then launch **PaneShift** from the Start menu. Rebuilding alone leaves the installed copy unchanged.

Your settings and login preference are preserved. If you changed the executable's location, open Settings in the new copy and refresh **Start at login**.

### Uninstall

Exit PaneShift from the tray. In Windows **Settings → Apps → Installed apps**, find **PaneShift**, choose **Uninstall** and confirm removal. Alternatively, run this command from any PowerShell directory.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\PaneShift\uninstall.ps1"
```

You can also run `.\scripts\uninstall.ps1` from the repository or `.\uninstall.ps1` from the extracted ZIP. Uninstall removes the installed files, Installed apps registration, and Start menu shortcut, desktop shortcut and login entry pointing to the installed executable. Other files in the installation folder and portable copies are left alone. Settings remain in `%APPDATA%\PaneShift`; delete that folder manually after exiting PaneShift if you want to remove your preferences too.

Logs remain in `%LOCALAPPDATA%\PaneShift\logs` after uninstall; you can delete that folder after exiting PaneShift.

## Shortcuts

Activate a resizable or borderless application window, then press:

| Action | Default shortcut |
| --- | --- |
| Left / right / top / bottom half | Ctrl+Alt+corresponding arrow |
| Center / maximize | Ctrl+Alt+C / Ctrl+Alt+M |
| Fill width / fill height | Ctrl+Alt+H / Ctrl+Alt+V |
| Undo last successful change to this window | Ctrl+Alt+Z |
| Previous / next monitor | Ctrl+Alt+PageUp / Ctrl+Alt+PageDown |
| Four quarters, three thirds, left/right two-thirds | Unassigned |

Settings shows each command, a placement preview, its shortcut, and the registration result. Click a row and edit the shortcut below the list. With the list focused, use **Up** and **Down** or **Home** and **End** to select a command, then press **Enter** to edit. Type a shortcut such as `Ctrl+Alt+Left` or `Win+Shift+F2` and press **Enter** or choose **Set shortcut**. **Clear** removes the binding. Supported keys include letters, digits, arrows, PageUp/PageDown, Home/End, Insert/Delete, Space, and F1–F24. At least one modifier is required. Windows reserves some combinations; conflicts are reported independently and working bindings stay active. **Retry registration** retries unavailable shortcuts. **Restore defaults** resets shortcuts while retaining your startup preference.

Registered shortcuts also use a keyboard hook so they work in games that consume ordinary Windows hotkey delivery. A matching shortcut is consumed once per key press; other keys pass through. No keystrokes are recorded. If Windows cannot install the hook, Settings reports the failure and ordinary hotkeys remain available.

## Placement and undo

Halves, quarters and thirds align visible borders to the current monitor's taskbar-adjusted work area. Center keeps the restored size, shrinking only to fit. Fill width preserves height and vertical position; fill height preserves width and horizontal position, even if that axis extends off-screen. Maximized windows are restored before placement. A monitor transfer keeps proportional position/size and retains maximization; monitor order is left-to-right, then top-to-bottom, with wraparound.

Borderless application windows are supported, including ones that cover the entire monitor. Center keeps their current size, shrinking to the taskbar-adjusted work area if necessary; it does not change the game's resolution or display-mode settings. Games may enforce their own placement or intercept shortcuts, and exclusive fullscreen behavior is not guaranteed.

Dialogs, owned/tool windows, desktop/taskbars, this utility, cloaked windows, and fixed-size framed windows are excluded. Application minimum sizes, custom frames, delayed layout, and DPI behavior can prevent exact placement. The utility makes one placement attempt, verifies the resulting visible rectangle, and reports constraints through Settings and a brief tray notification. Windows can suppress notifications; the last status remains in Settings. A constrained attempt can partially move/resize a window, but preserves the prior undo entry. Access-denied errors are described as such without assuming all failures are elevation-related.

Undo is per window, lives only for this run, and is consumed after successful restoration. No-ops and failures preserve the previous entry. Window identity is checked using its handle, process/thread IDs, and a window-lifetime property. If the saved monitor disappears or its work area changes, restoration maps into an available work area. Windows that close lose their snapshot; this utility does not recreate applications.

## Settings and login

Settings are versioned JSON at `%APPDATA%\PaneShift\settings.json`, written through a flushed temporary file and an atomic replacement. Unsupported or malformed files are left untouched. Settings opens with a recovery message; **Restore defaults** preserves the original in a timestamped `settings.preserved-….json` before writing defaults. While recovery is pending, edits are blocked so the original remains recoverable. Defaults apply temporarily to hotkeys.

**Start at login** is off initially. Enabling it writes a quoted absolute executable path to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\PaneShift`. There is no scheduled task or service. If you move the executable, open it at the new location and refresh Start at login. Disable startup before deleting the executable. The registry's current entry determines the switch state; a stale path is reported in Settings. Settings files can be deleted manually after exiting if you want a fresh setup.

## Logs

Settings has **Settings** and **Logs** tabs. Logging starts automatically for the active instance and continues with Settings closed. Logs shows the latest 2,000 entries from this run, with selectable read-only text, **Copy all**, and **Open log folder**. Copy all copies the retained viewer history. New entries follow automatically when you are at the bottom; scrolling up preserves your reading position until those entries leave the history. The footer reports discarded history and file queue losses. Previous runs are available in files, not loaded into the viewer.

Readable UTF-8 files live at `%LOCALAPPDATA%\PaneShift\logs`. `paneshift.log` appends across launches and rotates at 2 MiB into `paneshift.1.log` through `paneshift.4.log` (newest to oldest), keeping about 10 MiB total. Each line includes local time with milliseconds and UTC offset, severity, category and message. Very long entries are truncated at 8 KiB; embedded line breaks are escaped.

Normal logs record startup/shutdown, delivered commands and their outcomes (including no-ops and skips), settings changes/recovery, shortcut registration problems and native integration failures. **Info** covers ordinary activity, **Warn** covers constraints or degraded functionality, and **Error** covers failed operations. Enable **Diagnostic logging (this run)** for extra **Debug** entries in both the viewer and files: command delivery source, target process/thread IDs and window handle, geometry, and elapsed command time. Diagnostic logging resets to off on each launch and works during settings recovery without changing the settings file.

Logs exclude window titles, application names and executable paths, raw keystrokes, and settings-file contents. Recovery filenames and arbitrary parser input are omitted; the existing Settings status still provides recovery details. Logs stay on this computer; there is no telemetry or upload.

A bounded background writer keeps disk waits off the command and UI thread. It flushes batches promptly and drains on clean exit, but crashes or power loss can lose recent entries. Queue overflow drops file-bound entries and reports the count in both outputs when the writer catches up; the viewer retains its own history. If the log folder cannot be opened or a write/rotation fails, hotkeys and in-memory logging continue. Logs shows a persistent warning and PaneShift requests one tray notification (Windows may suppress it). File logging retries on the next launch. Failures before singleton ownership retain the existing error dialog and are not recorded in files.

## Build and verify

Install Rust's `x86_64-pc-windows-msvc` toolchain and Visual Studio Build Tools with the C++ desktop workload and Windows SDK. The GPUI build was tested with Rust 1.100.1, MSVC 14.44, and SDK 10.0.26100.0. Dependencies are pinned by `Cargo.lock`.

The build script loads the optional project-local toolchain automatically. Run it from the repository root in PowerShell.

```powershell
.\scripts\build.ps1
```

The first build downloads and compiles the UI dependencies. The script checks formatting, runs Clippy with warnings denied, runs unit and headless GPUI tests, and builds optimized release executables. It copies the executables and documentation to `dist`.

GPUI Kit supplies GPUI, the component library and bundled Lucide icons. The executable includes their license from `src/win/LICENSE-LUCIDE`. `.cargo/config.toml` selects x64 MSVC and static CRT. `build.rs` embeds the multi-resolution PaneShift icon. Direct `cargo build --release --locked` builds use GPUI’s PerMonitorV2, asInvoker manifest. The build script uses the Windows SDK manifest tool to apply `app.manifest` to `dist\PaneShift.exe`, preserving the application identity and long-path support.

Run `.\scripts\package.ps1` in PowerShell 7 after building to create `PaneShift-Setup.exe`, `PaneShift-portable.zip`, `PaneShift-source.zip` and `SHA256SUMS-zips.txt` in `dist`. Packaging appends the portable ZIP to the Rust setup executable. Only the packaged installer contains the application. The portable archive includes `install.ps1`, `uninstall.ps1` and a separate `SHA256SUMS.txt` for the executable. The source archive includes `Cargo.lock`, build/install/uninstall scripts and tests. It excludes the project-local toolchain and build cache.

After packaging, run `powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\scripts\test-setup.ps1` on an interactive desktop to test setup using temporary folders and registry keys.

For desktop tests, exit any running PaneShift instance and run `.\scripts\build.ps1` to refresh `dist\PaneShift.exe`. Then run the desktop suite on an interactive Windows desktop.

```powershell
# Load the optional local toolchain for direct Cargo commands.
. .\scripts\dev-env.ps1
cargo test --locked --bin paneshift -- --ignored --test-threads=1 --nocapture
```

These tests briefly create and move their own windows, start release instances with isolated `APPDATA` and `LOCALAPPDATA` under timestamped `target/smoke-appdata-*` and `target/recovery-smoke-*` directories, exercise the GPUI controls via Windows UI Automation, and send test shortcuts. They leave user settings and login startup unchanged and close their processes. Measurements are written to `target/measurements.txt`. `dist\native-probe.exe` is an optional manual target enforcing a 640×400 minimum size. See [VALIDATION.md](VALIDATION.md) for measured results and the remaining hardware/manual checks.

## GitHub releases

To test packaging without publishing, select **Actions → Release → Run workflow** on GitHub. Download the `PaneShift-windows-x64` artifact from the completed run. The workflow runs the standard Windows build and packaging scripts. Interactive desktop tests remain a separate local check.

To publish a stable release, set the package version in `Cargo.toml` and the four-part assembly version in `app.manifest` (for example, `0.1.0` and `0.1.0.0`). Update the `paneshift` entry in `Cargo.lock` to match `Cargo.toml` and commit the version changes. Once the release commit is on `main`, tag that commit and push the tag. For the first release, the versions are already set.

```powershell
git fetch origin main
git tag -a v0.1.0 origin/main -m "PaneShift v0.1.0"
git push origin v0.1.0
```

Pushing a `vMAJOR.MINOR.PATCH` tag triggers publication. The workflow checks both versions, builds and tests PaneShift, verifies the checksums and publishes the installer, both ZIPs and their checksum file with generated release notes. Use a new version for each release.

## Source layout

- `src/bin/setup.rs`, `src/win/setup.rs`: standalone installer entry point, Windows dialogs and payload extraction.

- `src/model.rs`: pure geometry, commands, monitor ordering, undo storage.
- `src/settings.rs`: shortcut parsing, schema validation, persistence and recovery.
- `src/logging.rs`: bounded session history, formatting, background writer and file rotation.
- `src/win/windows.rs`: eligibility, DWM borders/DPI, placement, window identity and undo.
- `src/win/app.rs`: message loop, singleton, hotkeys, tray, settings actions, startup registry entry.
- `src/win/ui.rs`: GPUI Kit window, shortcut editor, placement previews and live log viewer.
- `src/win/update.rs`: GitHub release checks, archive verification, executable replacement and update CLI.
- `src/win/paneshift.rc` and `paneshift.ico`: shared executable, window and tray icon.
- `src/win/keyboard.rs`: dedicated keyboard-hook thread, registered-chord matching and repeat suppression.
- `src/win/logs.rs`: native timestamps, log notifications and opening the log folder.
- `src/win/smoke.rs`: opt-in desktop acceptance and measurement harness.
- `src/bin/native_probe.rs`: standalone native test window.

Quiet startup uses `GetMessageW`, `RegisterHotKey(MOD_NOREPEAT)`, and a low-level keyboard hook. The first request for Settings initializes GPUI on the same application thread. GPUI then pumps Win32 messages until Exit. Closing Settings releases the window and keeps the tray, registered shortcuts and session logs active. The hook only posts commands. Placement runs on the application thread without polling. PaneShift has no telemetry, automatic updates or automatic tiling. Network requests are limited to user-initiated updates. All raw Win32 operations are isolated under `src/win` apart from the standalone native probe.

Implementation references: Microsoft's [windows-rs bindings](https://github.com/microsoft/windows-rs), [WINDOWPLACEMENT coordinate rules](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-windowplacement), [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey), and [LowLevelKeyboardProc](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc).

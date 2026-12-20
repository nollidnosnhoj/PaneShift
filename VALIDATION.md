# Validation record

## Windows installer (2026-12-19)

- `scripts/build.ps1` passed formatting, Clippy, 22 unit/headless tests and the release build. The setup test checks extraction after an executable prefix, ignores unrelated archive paths and rejects a truncated payload.
- `scripts/package.ps1` produced the standalone setup executable and portable and source archives. `mt.exe` confirmed `asInvoker`, PerMonitorV2 and Common Controls v6 on setup.
- `scripts/test-setup.ps1` exercised cancellation, installation with a desktop shortcut, reinstallation and the registered uninstall command including confirmation. The install and removal tests use a private payload with redirected folder and registry paths. They verified the installed executable hash, both shortcut targets, backup cleanup and preservation of an unrelated file and a portable login entry.
- Pending: launching the tray app from Finish, uninstalling through the Windows Settings interface, managed PowerShell restrictions and GitHub-hosted release publication.

## On-demand updates (2026-12-19)

- `scripts/build.ps1` passed formatting, Clippy, 21 unit/headless tests and the release build. Updater tests cover stable version ordering, malformed tags, missing assets and digests, SHA-256 mismatch, ZIP entry selection, size limits, invalid executable headers, locked targets, backup replacement and staging cleanup.
- All three interactive desktop tests passed on one monitor, including discovery of **Check for updates** via Windows UI Automation. The regular test suite makes no update requests.
- Live GitHub check: the release build reported `0.1.0` as current for both `update --check` and `update`. An invalid option returned exit code 1. A separate test build versioned `0.0.1` reported `0.1.0` available and installed the published portable executable via CLI. In another isolated copy, UI Automation invoked **Check for updates**, **Install update** and **Restart PaneShift**. The installed executable matched the CLI result, and the isolated session log showed the new process starting at `0.1.0`. The installed user copy was relaunched after testing.
- Unverified: interrupted power during replacement, proxy-specific network behavior, and manual rollback. The digest comes from the same GitHub release as the archive; this verifies integrity and relies on GitHub and the publisher for authenticity.

## GPUI Settings and tray icon (2026-12-16)

Tested the x64 distribution on Windows 11 Home build 26300 with one connected monitor. The older Win32 control results below are historical.

- `scripts/build.ps1` passed formatting, Clippy with warnings denied, 18 tests and the release build. New coverage checks shortcut edits in reordered settings, duplicate rejection, and a GPUI Kit headless log viewer. The viewer test checks following new entries, UTF-8 selection and direction, and both scroll axes across eviction.
- All three opt-in desktop tests passed against `dist\PaneShift.exe` and test-owned windows. The previous fourth test of a native edit control moved to the headless GPUI suite. Windows UI Automation exercised the two tabs, all 20 command rows, conflict and retry, editing, clearing, duplicate rejection, keyboard selection and submission with End and Enter, diagnostics, read-only log content, session/file agreement, failed file logging, first launch and malformed-file recovery. The suite checked singleton activation, a synthetic left-click tray callback, closing and reopening Settings, injected shortcut delivery and Undo, clean shutdown, native placement and borderless windows.
- Inspected the dark Settings and Logs layouts at default and minimum sizes, including a long shortcut. Reviewed the recovery banner and disabled controls. The log field rejected a simulated value change even though the UI Automation value pattern reported it as writable. The accessibility label identifies it as read-only. A full screen reader review remains pending.
- Explorer returned success and a 24 × 32 notification area rectangle for the test instance via `Shell_NotifyIconGetRect`. The embedded three-pane icon was visible in the window title bar. Actual Explorer restart and different taskbar scale factors remain pending.
- `mt.exe` extracted the PaneShift identity, `PerMonitorV2`, `longPathAware` and `asInvoker` from the distribution. `dumpbin /dependents` showed Windows system DLLs only, including D3D11 and DirectWrite, with no dynamic Visual C++ CRT. SHA-256 for this build was `072BECC12FD8F1FC358ADC73F9C739B6ADBCEBCCE9C08C4DEE9E11306F29B8D4`.

The executable was 13,473,280 bytes. A single quiet launch took 199.38 ms to respond. The idle working set was 14,249,984 bytes and private memory was 2,859,008 bytes before opening Settings. Sampled CPU was 0.0000% of one core over three seconds. After opening and closing Settings, 20 posted placements measured 8.02 ms median and 9.36 ms p95. These measurements describe one run. Memory after GPUI initialization was not measured.

Tests used isolated settings and log directories and left the user's login entry unchanged. Clipboard transfer, launching Explorer from Logs, sign-in, elevation and physical mixed-DPI checks remain pending.

## Earlier Win32 results (2026-09-23)

Validated on 2026-09-23 on Windows 11 25H2, build 26200, x64 with one connected monitor. Hardware-dependent cases below remain unverified; this is not a claim of complete acceptance across all Windows applications or display setups.

## Borderless-window fix (2026-09-23)

Removed the sizing-border requirement for borderless application windows and the monitor-sized rectangle exclusion. The new native regression failed first on the missing sizing border, then on the fullscreen exclusion, and now passes Center and Undo for both smaller and monitor-sized borderless windows. Tool/no-activate windows and fixed-size framed windows remain excluded.

The initial borderless fix passed the native placement tests but did not resolve keyboard delivery in Skyrim Special Edition. A live test then reproduced the remaining failure: SendInput accepted all six Ctrl+Alt+C events, but the registered hotkey produced no command while Skyrim was focused. Posting Center directly moved Skyrim, and Undo restored it. Both processes ran at medium integrity.

Added a dedicated low-level keyboard-hook thread that matches only successfully registered shortcuts, posts commands for the window focused at keydown, and consumes matching key events to prevent duplicate WM_HOTKEY delivery. Repeats are suppressed until key release. All other keyboard events pass through; no keystrokes are persisted.

With the updated installed build, the same injected Ctrl+Alt+C chord moved the running Skyrim window from (0,0)-(2176,1224) to (1472,84)-(3648,1308), with status Center applied. Undo restored the exact original rectangle. The user also confirmed that physically pressing Ctrl+Alt+C in Skyrim now works. The three desktop tests below were rerun on the interactive input desktop.

## Earlier automated checks (2026-09-23)

- `cargo fmt --check`
- `cargo clippy --all-targets --locked -- -D warnings`
- `cargo test --locked`: 16 unit tests; desktop tests intentionally opt-in.
- `cargo build --release --locked`: portable x64 MSVC executables.
- `cargo test --locked --bin paneshift -- --ignored --test-threads=1 --nocapture`: 4 desktop tests.

Unit coverage: odd-size halves/quarters/thirds, negative coordinates, centering/shrinking, preserved axes, proportional transfer and clamping, deterministic monitor order/wrap, undo replacement/consumption, shortcut parsing/duplicates, hook repeat suppression and key release after binding changes, version checks, settings replacement, malformed-file preservation and recovery backup.

Desktop coverage: native minimum-size constraint detection, no-op and failure preservation of undo, undo consumption, maximized-state undo, restored-size fill width, stale identity/closed window rejection, utility-owned exclusion (the previous fullscreen exclusion was removed by the borderless fix), quiet launch, second-instance settings activation in the original process, 20 native settings rows, shortcut edits and duplicate rejection, OS registration conflict and retry, injected registered shortcuts with the hook active, including Undo checked for duplicate delivery, message-driven placement and undo, first-launch settings, malformed-file editing protection and recovery backup, clean exit. Explorer recovery's notification handler is exercised by a synthetic `TaskbarCreated` message; an actual Explorer restart is still pending.

Earlier PE inspection with `dumpbin /dependents` confirmed only Windows system DLL imports (no dynamic Visual C++ CRT, browser, or managed runtime). Extracting the embedded manifest with `mt.exe` confirmed `PerMonitorV2` and `asInvoker`.

Delivered executable SHA-256: `BC57A15CCB3396B961D791FE07D35D4ECFFC65F969EC057428A8C26D49476CE2`.

## Logging and Logs tab (2026-09-23)

`scripts/build.ps1` passed formatting, Clippy with warnings denied, all 16 unit tests and the release build. Six new logger unit tests cover UTF-8 truncation and escaped control characters, diagnostic filtering and bounded history, append/rotation with four backups, overflow reporting without a later event, orderly draining, and open/write/rotation failures with private error details excluded.

All four desktop tests passed on the interactive desktop after gracefully exiting the installed instance; that original installed copy was restarted afterward. The expanded smoke test isolates both APPDATA and LOCALAPPDATA and checks two native tabs and arrow-key switching, current-run GUI/file agreement, singleton ownership of the log file, hidden/reopened history without duplicate events, exactly one command outcome for injected Left and Undo, diagnostic delivery/identity/geometry entries, selection and scroll preservation, following new entries at the bottom, clean-exit flushing, diagnostic reset on restart, previous sessions excluded from the viewer, and logging during settings recovery. A test-owned file blocks LOCALAPPDATA to verify the persistent logging warning, continued command reporting and working settings edits. Target titles and repository paths are absent from the tested log output. Native placement tests also assert Info severity for missing undo and Warn for constrained placement.

The additional native viewer regression first reproduced a horizontal scroll jump (160 to 1280), then passed after restoring scroll positions in native scrollbar units. It also verifies vertical position and selection after eviction from the 2,000-entry history. An initial suite attempt stopped at the existing-instance guard; a later run timed out in the smoke test with the new viewer test using a visible parent. The fixture now uses a hidden parent to avoid foreground interference, and the final four-test suite passed. No user settings or login entry was changed. Clipboard transfer, opening Explorer from the log-folder button, visual layout/accessibility review and mixed-DPI behavior remain manual checks; the smoke test verifies native controls and text rather than claiming those manual checks passed.

## Earlier measurements (2026-09-23)

Release with settings closed, a three-second idle interval, then 20 alternating half placements against a separate native process. Startup means process launch to the hidden message loop responding. Latency means posting WM_HOTKEY to verified placement and message-handler completion; it excludes physical keyboard/input dispatch latency. The actual registered shortcut path is independently exercised through SendInput.

| Metric | Observed |
| --- | ---: |
| Executable size | 413,184 bytes (403.5 KiB) |
| Idle working set | 11,214,848 bytes (10.70 MiB) |
| Idle private memory | 2,756,608 bytes (2.63 MiB) |
| Idle CPU | 0.0000% of one core sampled over 3 seconds |
| Startup | 55.97 ms |
| Message-to-placement median | 8.85 ms |
| Message-to-placement p95 | 10.94 ms |

These are single-run observations, not performance guarantees. CPU timer resolution and the short sample limit the idle reading. No memory trimming or working-set manipulation is used. Re-running the desktop test updates `target/measurements.txt`.

## Manual acceptance checklist

Use `native-probe.exe` and ordinary applications; inspect status after every operation.

| Check | Procedure / expected behavior | Status |
| --- | --- | --- |
| Multiple monitors / mixed scaling | Use 100%, 150%, 200%; exercise halves/quarters/thirds on every display; borders align with work areas. Transfer normal and maximized windows both directions and wrap. | Pending: one monitor available |
| Negative coordinates / vertical layouts | Put a monitor left/above primary; verify placements and horizontal-then-vertical ordering. | Arithmetic tested; physical layout pending |
| Monitor disconnection | Move a window, disconnect its prior display, then undo; window lands in an available work area. | Pending |
| Alternate taskbar positions / auto-hide | Exercise placement and undo with work-area offsets, including maximized windows; no accumulated drift. | Pending |
| Real application constraints | Compare native probe and several custom-frame apps; constrained placements are reported once, without repeated forcing. | Native constraints passed; broader app coverage pending |
| Shortcut conflicts / repeat suppression | Reserve a configured chord in another app; other chords stay active. Hold an available chord; no auto-repeat placements. | Conflict/retry automated; held-key check pending |
| Elevated applications | Activate an elevated editor and invoke placement; blocked operations report the actual failure and preserve undo. | Pending |
| Borderless / exclusions | Center and undo borderless windows, including monitor-sized ones. Dialogs, desktop/taskbar, Settings, tool windows, and fixed-size framed windows remain excluded. | Native borderless/own-process/tool/no-activate/fixed-frame tests passed; Skyrim Center/Undo passed with injected shortcut; physical Ctrl+Alt+C confirmed by user; exclusive fullscreen behavior pending |
| Explorer restart | Restart Explorer from Task Manager; tray icon returns and hotkeys keep working. | Synthetic message passed; actual restart pending |
| Settings DPI and keyboard navigation | Move Settings across different DPI displays; verify sizing, Tab navigation, list selection, editing and clear. | GPUI editing and End/Enter passed, mixed-DPI and full accessibility review pending |
| Logs tab | Inspect sizing, select/copy text and Copy all, open the log folder, navigate with Tab and move across different DPI displays. | GPUI tab switching and text agreement passed, selection and scroll tested headlessly. Clipboard, Explorer, screen reader and mixed-DPI checks pending |
| Malformed settings UX / first launch | Exit, preserve a copy of settings, introduce malformed JSON; next launch opens recovery; Restore defaults creates a backup. Delete test settings and verify first launch opens Settings. | Passed in desktop smoke test |
| Login startup | Enable, sign out/in, confirm one quiet instance. Move executable and refresh entry; disable and sign in again. | Pending; startup not enabled during verification |

Manual shell restarts, sign-outs, elevation, and display reconfiguration were not performed automatically because they would disrupt the user's session.

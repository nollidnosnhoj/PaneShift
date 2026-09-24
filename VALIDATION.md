# Validation record

Validated on 2026-09-23 on Windows 11 25H2, build 26200, x64 with one connected monitor. Hardware-dependent cases below remain unverified; this is not a claim of complete acceptance across all Windows applications or display setups.

## Borderless-window fix (2026-09-23)

Removed the sizing-border requirement for borderless application windows and the monitor-sized rectangle exclusion. The new native regression failed first on the missing sizing border, then on the fullscreen exclusion, and now passes Center and Undo for both smaller and monitor-sized borderless windows. Tool/no-activate windows and fixed-size framed windows remain excluded.

The initial borderless fix passed the native placement tests but did not resolve keyboard delivery in Skyrim Special Edition. A live test then reproduced the remaining failure: SendInput accepted all six Ctrl+Alt+C events, but the registered hotkey produced no command while Skyrim was focused. Posting Center directly moved Skyrim, and Undo restored it. Both processes ran at medium integrity.

Added a dedicated low-level keyboard-hook thread that matches only successfully registered shortcuts, posts commands for the window focused at keydown, and consumes matching key events to prevent duplicate WM_HOTKEY delivery. Repeats are suppressed until key release. All other keyboard events pass through; no keystrokes are persisted.

With the updated installed build, the same injected Ctrl+Alt+C chord moved the running Skyrim window from (0,0)-(2176,1224) to (1472,84)-(3648,1308), with status Center applied. Undo restored the exact original rectangle. The user also confirmed that physically pressing Ctrl+Alt+C in Skyrim now works. The three desktop tests below were rerun on the interactive input desktop.

## Automated checks

- `cargo fmt --check`
- `cargo clippy --all-targets --locked -- -D warnings`
- `cargo test --locked`: 10 unit tests; desktop tests intentionally opt-in.
- `cargo build --release --locked`: portable x64 MSVC executables.
- `cargo test --locked --bin paneshift -- --ignored --test-threads=1 --nocapture`: 3 desktop tests.

Unit coverage: odd-size halves/quarters/thirds, negative coordinates, centering/shrinking, preserved axes, proportional transfer and clamping, deterministic monitor order/wrap, undo replacement/consumption, shortcut parsing/duplicates, hook repeat suppression and key release after binding changes, version checks, settings replacement, malformed-file preservation and recovery backup.

Desktop coverage: native minimum-size constraint detection, no-op and failure preservation of undo, undo consumption, maximized-state undo, restored-size fill width, stale identity/closed window rejection, utility-owned exclusion (the previous fullscreen exclusion was removed by the borderless fix), quiet launch, second-instance settings activation in the original process, 20 native settings rows, shortcut edits and duplicate rejection, OS registration conflict and retry, injected registered shortcuts with the hook active, including Undo checked for duplicate delivery, message-driven placement and undo, first-launch settings, malformed-file editing protection and recovery backup, clean exit. Explorer recovery's notification handler is exercised by a synthetic `TaskbarCreated` message; an actual Explorer restart is still pending.

Earlier PE inspection with `dumpbin /dependents` confirmed only Windows system DLL imports (no dynamic Visual C++ CRT, browser, or managed runtime). Extracting the embedded manifest with `mt.exe` confirmed `PerMonitorV2` and `asInvoker`.

Delivered executable SHA-256: `66428AAB5C32F0C9C2191C8BFA5405BF47CC94FF541B70A2EC3D00D9125E5B97`.

## Measurements

Release with settings closed, a three-second idle interval, then 20 alternating half placements against a separate native process. Startup means process launch to the hidden message loop responding. Latency means posting WM_HOTKEY to verified placement and message-handler completion; it excludes physical keyboard/input dispatch latency. The actual registered shortcut path is independently exercised through SendInput.

| Metric | Observed |
| --- | ---: |
| Executable size | 366,080 bytes (357.5 KiB) |
| Idle working set | 10,870,784 bytes (10.37 MiB) |
| Idle private memory | 2,572,288 bytes (2.45 MiB) |
| Idle CPU | 0.0000% of one core sampled over 3 seconds |
| Startup | 21.70 ms |
| Message-to-placement median | 8.81 ms |
| Message-to-placement p95 | 9.09 ms |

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
| Settings DPI and keyboard navigation | Move Settings across different DPI displays; verify sizing, Tab navigation, list selection, editing and clear. | Native editing passed; mixed-DPI/manual accessibility pending |
| Malformed settings UX / first launch | Exit, preserve a copy of settings, introduce malformed JSON; next launch opens recovery; Restore defaults creates a backup. Delete test settings and verify first launch opens Settings. | Passed in desktop smoke test |
| Login startup | Enable, sign out/in, confirm one quiet instance. Move executable and refresh entry; disable and sign in again. | Pending; startup not enabled during verification |

Manual shell restarts, sign-outs, elevation, and display reconfiguration were not performed automatically because they would disrupt the user's session.

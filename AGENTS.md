# Agent guidance

PaneShift is a portable Windows 11 x64 window manager written in Rust. Settings and Logs use GPUI and GPUI Kit. Win32 handles the tray, global shortcuts, startup registration, and window placement. The checkout folder may be named PlaneShift. Use PaneShift for the product name and `paneshift` for Cargo commands.

## Read before changing behavior

- Read [README.md](README.md) for placement, undo, shortcut, settings recovery, and startup behavior before changing those features. Its Source layout section maps responsibilities to modules.
- Read [VALIDATION.md](VALIDATION.md) when changing desktop integration or reporting acceptance results. Distinguish automated coverage from pending hardware and manual checks; record only checks actually performed.
- Update README.md when user-visible behavior or usage changes. Update VALIDATION.md when new verification changes the recorded evidence.

## Implementation boundaries

- Keep GPUI rendering, focus, and editing in `src/win/ui.rs`. Read controller state through `app::snapshot()` and send actions through `app::perform()`. Keep shortcut registration, tray handling, and startup changes in `src/win/app.rs`. Use the same `Registration` results for the UI and keyboard hook.
- Preserve quiet startup. Initialize GPUI on the application thread only when Settings is first requested. GPUI then pumps Win32 messages on that thread. Closing Settings releases the window and keeps the tray, shortcuts, and session logging active.
- Keep geometry and undo storage in `src/model.rs`, independent of Win32. Reuse its placement calculations for UI previews. Keep shortcut parsing, settings validation, and recovery in `src/settings.rs`. Use the existing Windows adapter for atomic file replacement.
- Keep bounded history, file rotation, and the background writer in `src/logging.rs`. Preserve log selection and scroll position across refreshes and history eviction. Keep raw keystrokes, window titles, and settings contents out of logs.
- Keep raw Win32 calls under `src/win`, except for the standalone `src/bin/native_probe.rs` test application. Review handle ownership and callback lifetimes when modifying unsafe code.
- Preserve the message-driven architecture. The keyboard hook posts commands from a dedicated thread. Window placement runs on the application thread. Keep hook callbacks short and retain repeat suppression and single delivery of each command.
- Preserve per-window identity checks and undo semantics. No-ops and failed or constrained placements retain the prior snapshot. Successful undo consumes it.
- Preserve malformed or unsupported settings until explicit recovery, including the recovery backup and atomic save path.
- Preserve portable, non-administrator deployment and the static CRT. GPUI already links a Windows manifest. Keep the post-link `mt.exe` step in `scripts/build.ps1` that applies `app.manifest` to `dist\PaneShift.exe` for PerMonitorV2, asInvoker, application identity, and long-path support. The standalone probe gets its manifest from `build.rs`.
- Keep the shared PaneShift icon at resource ID 1 in `src/win/paneshift.rc`. The executable, Settings window, and tray use that icon. When changing resources, check the icon and Lucide license inputs in `build.rs` and their inclusion in the source archive.

## Build and validation

Use PowerShell from the repository root. Windows, the x64 MSVC Rust toolchain, C++ Build Tools, and the Windows SDK are required. For individual Cargo commands, load the optional local toolchain with the following command.

```powershell
. .\scripts\dev-env.ps1
```

For Rust changes, run relevant tests during development, then run the standard verification pipeline. Exit any instance running from `dist` before replacing its executable.

```powershell
.\scripts\build.ps1
```

The script loads the development environment, checks formatting, runs Clippy with warnings denied, runs unit and headless GPUI tests, builds release executables, and refreshes `dist`. Use `--locked` for Cargo commands that resolve dependencies. For documentation-only changes, check links and content. No Rust build is needed.

For changes to placement, hotkey delivery, tray behavior, or the GPUI interface, also run the desktop tests on an interactive Windows desktop. Exit any running PaneShift instance first. The smoke test launches `dist\PaneShift.exe`, so refresh it with `.\scripts\build.ps1` before testing. A direct Cargo build leaves `dist` unchanged.

```powershell
cargo test --locked --bin paneshift -- --ignored --test-threads=1 --nocapture
```

The smoke test in `src/win/smoke.rs` uses Windows UI Automation to interact with GPUI controls. Keep accessible labels and the corresponding test selectors in sync. The tests create and move windows and send test input. Preserve their isolated `APPDATA` and `LOCALAPPDATA` directories and cleanup behavior. Use test-owned windows and processes. Leave the user's settings and login entry intact. Report unavailable display configurations or desktop checks as unverified.

For release packaging, run `.\scripts\package.ps1` after a successful build. Treat `target/`, `dist/`, and `.tools/` as generated output or local tooling. Make changes in source files and scripts.

## Agent skills

### Issue tracker

Use GitHub Issues for `nollidnosnhoj/PaneShift`. See [Issue tracker](docs/agents/issue-tracker.md).

### Triage labels

Use the five default triage labels. See [Triage labels](docs/agents/triage-labels.md).

### Domain docs

PaneShift uses a single domain context. See [Domain docs](docs/agents/domain.md).

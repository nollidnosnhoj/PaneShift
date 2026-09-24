# Agent guidance

This repository contains PaneShift, a portable Windows 11 x64 window manager written in Rust with native Win32 controls. The repository folder may be named PlaneShift; use PaneShift for the product name and `paneshift` for Cargo commands.

## Read before changing behavior

- Read [README.md](README.md) for placement, undo, shortcut, settings recovery, and startup behavior before changing those features. Its Source layout section maps responsibilities to modules.
- Read [VALIDATION.md](VALIDATION.md) when changing desktop integration or reporting acceptance results. Distinguish automated coverage from pending hardware and manual checks; record only checks actually performed.
- Update README.md when user-visible behavior or usage changes. Update VALIDATION.md when new verification changes the recorded evidence.

## Implementation boundaries

- Keep geometry and undo storage in `src/model.rs`, independent of Win32. Keep shortcut parsing, settings validation, and recovery in `src/settings.rs`; use the existing Windows adapter for atomic file replacement.
- Keep raw Win32 calls under `src/win`, except for the standalone `src/bin/native_probe.rs` test application. Review handle ownership and callback lifetimes when modifying unsafe code.
- Preserve the message-driven architecture. The keyboard hook runs on a dedicated thread and posts commands; window placement runs on the application thread. Keep hook callbacks short and retain repeat suppression and single delivery of each command.
- Preserve per-window identity checks and undo semantics: no-ops and failed or constrained placements retain the prior snapshot; successful undo consumes it.
- Preserve malformed or unsupported settings until explicit recovery, including the recovery backup and atomic save path.
- Keep the portable, non-administrator deployment model, static CRT, and PerMonitorV2 manifest intact when changing build or packaging behavior.

## Build and validation

Use PowerShell from the repository root. Windows, the x64 MSVC Rust toolchain, C++ Build Tools, and the Windows SDK are required. For individual Cargo commands, load the optional local toolchain with:

```powershell
. .\scripts\dev-env.ps1
```

For Rust changes, run the relevant tests during development and then the standard verification pipeline:

```powershell
.\scripts\build.ps1
```

The script loads the development environment, checks formatting, runs Clippy with warnings denied and unit tests, builds release executables, and refreshes `dist`. Use `--locked` for Cargo commands that resolve dependencies. Documentation-only changes need link and content checks rather than a Rust build.

For changes to window placement, hotkey delivery, or native UI behavior, also run the desktop tests on an interactive Windows desktop after building release and exiting any running PaneShift instance:

```powershell
cargo test --locked --bin paneshift -- --ignored --test-threads=1 --nocapture
```

These tests create and move windows and send test input. Preserve their isolated settings directories and cleanup behavior. Use test-owned windows and processes for automation; leave the user's settings and login entry intact. Report unavailable display configurations or desktop checks as unverified.

For release packaging, run `scripts/package.ps1` after a successful build. Treat `target/`, `dist/`, and `.tools/` as generated output or local tooling; edit source files and scripts instead.

# Changelog

All notable changes to **Cleanmgr+ Modern (Rust)** are documented in this file.

## [v2.0.0] - 2026-11-28

### Added
- **Complete Rust Rewrite** split into `cleanmgr-core` (library) and `cleanmgr-app` (GUI + CLI binary `cleanmgr-plus.exe`).
- **Native Win32 Engine (`windows-sys`)**:
  - High-speed `FindFirstFileExW` directory traversal with `\\?\` extended-length path support.
  - Protected root blocking (`C:\`, `Windows`, `System32`, `WinSxS`, `Program Files`, `UserProfile`, `AppData`, `LocalAppData`).
  - Reparse-point/junction safety and self-only junction unlink mode for `Windows.old`.
  - Accurate locked-file tracking, 15 ms sharing-violation retry, and optional `MOVEFILE_DELAY_UNTIL_REBOOT`.
  - Native Recycle Bin (`SHQueryRecycleBinW` / `SHEmptyRecycleBinW`), Clipboard, DNS resolver cache, Registry, and Service Control Manager helpers.
- **37 Built-in & Windows 11 Modern Cleaners** + **27 `.csc` Script Cleaners** with `rayon` parallel scanning and sequential execution.
- **`eframe` / `egui` Desktop GUI** with 18 themes (`ui.ini`), item descriptions (`windata.ini`), exclusions dialog, dry-run simulation toggle, profile import/export, and live logs.
- **Headless CLI** supporting `/preview`, `/autoclean`, `/dryrun`, `/silent`, `/profile:<path>`, and `/version`.
- **12 Integration Tests** in `crates/cleanmgr-core/tests/core_tests.rs`.
- **GitHub Actions** CI (`ci.yml`) and tag-based Release packaging (`release.yml`).

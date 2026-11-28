# Cleanmgr+ Modern (Rust Rewrite)

A clean-room Rust rewrite of `CleanmgrPlusModern`, built as a standalone Cargo workspace using native Win32 APIs (`windows-sys`), `rayon` parallel directory scanning, and an `eframe`/`egui` desktop UI.

## Workspace Layout

- `crates/cleanmgr-core` — Core cleanup engine, Win32 `FindFirstFileExW` traversal (junction/reparse-safe, long-path `\\?\` aware, minimum-age filtering, locked-file accounting), `.ini` parser/writer, `.csc` script engine, Windows Service Control Manager integration, and all 37 built-in + Windows 11 modern cleanup modules.
- `crates/cleanmgr-app` — Native Windows GUI (`cleanmgr-plus.exe`) and headless CLI (`/preview`, `/autoclean`, `/dryrun`, `/silent`, `/profile:<path>`), supporting all themes in `data/bin/packages/ui.ini`, descriptions in `data/bin/windata.ini`, and `.csc` scripts in `data/scripts/`.
- `data/` — Copied runtime data assets (themes, localization, and `.csc` cleanup scripts).

## Building & Testing

```powershell
cargo test --workspace
cargo build --workspace --release
```

## CLI Usage

```powershell
cleanmgr-plus.exe /preview
cleanmgr-plus.exe /autoclean /dryrun
cleanmgr-plus.exe /autoclean /silent /profile:"C:\path\to\custom.ini"
```

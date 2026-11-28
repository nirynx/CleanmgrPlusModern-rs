<div align="center">

# Cleanmgr+ Modern (Rust)

**A fast, safety-first Windows 10 & Windows 11 disk cleanup utility rewritten in Rust.**

[![Version](https://img.shields.io/badge/version-v2.0.0-0078D4?style=for-the-badge)](https://github.com/nirynx/CleanmgrPlusModern-rs/releases)
[![Rust](https://img.shields.io/badge/Rust-2021%20%7C%201.94%2B-orange?style=for-the-badge&logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64)-0078D6?style=for-the-badge&logo=windows)](https://github.com/nirynx/CleanmgrPlusModern-rs)
[![Tests](https://img.shields.io/badge/tests-12%20passed-2EA44F?style=for-the-badge)](crates/cleanmgr-core/tests/core_tests.rs)

[Features](#-features) • [Versions](#-versions) • [Cleanup Modules](#-cleanup-modules) • [Safety Architecture](#-safety-architecture) • [CLI Usage](#-cli-usage) • [Build from Source](#-build-from-source)

</div>

---

## ✨ Overview

**Cleanmgr+ Modern (Rust)** is a clean-room native Rust rewrite of `CleanmgrPlusModern`. It pairs direct Win32 API filesystem traversal (`windows-sys`) and `rayon` parallel scanning with an `eframe`/`egui` desktop UI and a headless CLI runner—eliminating the .NET Framework runtime dependency while preserving full compatibility with `.ini` profiles, `ui.ini` themes, `windata.ini` descriptions, and `.csc` cleanup scripts.

---

## 🚀 Features

- **64 Cleanup Modules Out of the Box** — 27 classic Windows Built-in cleaners, 10 Windows 11 Modern high-recovery cleaners, and 27 community/app `.csc` scripts.
- **High-Speed Parallel Scanning** — Uses Win32 `FindFirstFileExW` (`FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`) across a `rayon` thread pool (2–8 threads) for fast previews, then executes cleanups sequentially to prevent service/DISM contention.
- **Dry-Run Simulation Mode** — Toggle `DRY-RUN` in the header or pass `/dryrun` on the CLI to inspect exact byte counts, file counts, and commands with zero filesystem or registry mutations.
- **Full `.csc` Script Engine** — Supports `[Info]`, `[Variables]`, `[Files]` (`DeleteFile`, `DeleteDir`, `DeleteRegKey`, `Start`, `Exec`, `TaskKill`, `Detect`, `Calc`, `Echo`), wildcard profile matching, and `$MozillaProfileCache$` / `$MozillaProfileRoot$` expansion.
- **18 Built-in UI Themes** — Loads `Light (default)` plus all 17 themes from `data/bin/packages/ui.ini` (including Dark, Terminal, Electron, Vue, Azure, Monokai Dark, Solarized Dark, and more).
- **Reversible System Actions** — Supports Undo/Revert for `CompactOS` compression and Windows Hibernation (`powercfg /hibernate on`).
- **Windows Service Awareness** — Safely pauses and restores `wuauserv`, `bits`, `dosvc`, `Spooler`, and `msiserver` around cache cleanup, and skips `SoftwareDistribution` cleanup when a Windows Update reboot is pending.

---

## 📦 Versions

| Version | Date | Stack | Highlights |
| :--- | :--- | :--- | :--- |
| **v2.0.0** | 2026-11-28 | Rust 2021 (`windows-sys`, `rayon`, `eframe`/`egui`) | Clean-room Rust rewrite of `CleanmgrPlusModern`; native x64 binary (`cleanmgr-plus.exe`), zero .NET runtime requirement, `/version` CLI support, GitHub Actions CI & Release packaging, and all 12 core safety/integration tests passing. |
| **v1.x (Legacy)** | — | C# / .NET Framework 4.8 (WinForms) | Original `CleanmgrPlusModern` implementation (kept separately). |

See [CHANGELOG.md](CHANGELOG.md) for detailed release notes.

---

## 🧹 Cleanup Modules

<details>
<summary><strong>Windows Built-in Cleaners (27 modules)</strong></summary>

- Windows Update Cleanup (`wuauserv`/`bits`/`dosvc`-aware, reboot-pending safe)
- Windows Component Store (`DISM /AnalyzeComponentStore` & `/StartComponentCleanup` + optional `/ResetBase`)
- Downloaded Program Files
- Temporary Internet Files & `WebCache` logs
- DirectX Shader Cache (Windows `D3DSCache`, NVIDIA, AMD, Intel)
- Delivery Optimization Files (`dosvc`-aware)
- Recycle Bin (`SHQueryRecycleBinW` / `SHEmptyRecycleBinW`)
- Temporary Files (`%TEMP%`, `Windows\Temp`, Windows 11 `Windows\SystemTemp` with minimum-age protection)
- Thumbnails (`thumbcache_*.db`)
- Internet History (with optional In-Depth WinINet cleanup)
- Offline Web Pages
- Game Statistic Files
- Clipboard
- Prefetch Data (`*.pf`)
- Recent Documents & Jump Lists
- Run (in Start Menu `RunMRU`)
- User File History (`fhmanagew.exe` age-filtered cleanup)
- DNS Cache (`DnsFlushResolverCache`)
- BranchCache (`netsh branchcache flush`)
- Print Queue (`Spooler`-aware)
- Active Setup Temp Folders
- Windows Upgrade Log Files (`Panther`, `MoSetup`, `$Windows.~BT`, `setupapi*.log`)
- System Error Memory Dump Files (`MEMORY.DMP`, `Minidump`, `LiveKernelReports`, `CrashDumps`)
- System Archived & Queued Windows Error Reports (WER)
- System Hibernation File (`powercfg /hibernate off` + Revert)
- Compress System Installation (`compact.exe /CompactOS:always` + Revert)

</details>

<details>
<summary><strong>Windows 11 Modern High-Recovery Cleaners (10 modules)</strong></summary>

- `[Win11+] Winget Installer Cache`
- `[Win11+] Microsoft Store & UWP Temp Caches` (preserves `LocalState`, `RoamingState`, and settings)
- `[Win11+] Diagnostic ETL & Rotated CBS Archives` (keeps active `CBS.log` intact)
- `[Win11+] Developer Caches (NuGet/pip/uv/npm/VS)` (NuGet, pip, uv, npm `_cacache`, Yarn, Scoop, Chocolatey/JetBrains/Docker logs, MSBuild/VS caches)
- `[Win11+] Previous Windows Installation (Windows.old)` (reparse-safe self-unlink + `takeown`/`icacls` fallback)
- `[Win11+] Edge WebView2 & Widgets Caches`
- `[Win11+] Extracted Driver Installers (NVIDIA/AMD/Intel)`
- `[Win11+] Search GatherLogs & Catroot2 Logs`
- `[Win11+] Orphaned MSI Temp & Config.Msi Leftovers` (`msiserver` + `msiexec` idle check)
- `[Win11+] App Crash & .NET/VS Diagnostic Temp`

</details>

<details>
<summary><strong>+ more (.csc Script Modules — 27 included)</strong></summary>

Includes ready-to-use scripts in `data/scripts/` for Adobe Media Cache, Brave, Chrome (Cache & History), Discord, Edge, Epic/Battle.net/EA/Ubisoft, Firefox, Opera, Spotify & Steam, Teams & Slack, Telegram/WhatsApp/Zoom, VS Code, Vivaldi, Waterfox, Windows Defender, Downloads, Error Reporting, Event Viewer Logs, Font Cache, Icon Cache, Installer PatchCache, Windows Logs, MUICache, Remote Desktop Cache, Shadow Copies, and Update Logs.

</details>

---

## 🛡️ Safety Architecture

| Protection | How It Works |
| :--- | :--- |
| **Protected Root Blocking** | Blocks direct deletion of drive roots (`C:\`), `Windows`, `System32`, `WinSxS` (and all subpaths), `Program Files`, `UserProfile`, `AppData`, and `LocalAppData`. |
| **Reparse & Junction Guard** | Never traverses NTFS junctions, symlinks, or OneDrive cloud placeholders (`FILE_ATTRIBUTE_REPARSE_POINT`). `Windows.old` cleanup unlinks junction entries self-only without touching target folders. |
| **Long-Path Support (`>260` chars)** | All filesystem operations convert paths to extended `\\?\` / `\\?\UNC\` syntax and embed a `longPathAware` Windows manifest. |
| **Age & Exclusion Filters** | Respects configurable minimum file age (default `24h` for temp files) and wildcard/prefix rules in `ExclusionList` (`*\Windows\WinSxS\*`, `*\desktop.ini`, `*\pagefile.sys`, `*\swapfile.sys`). |
| **Locked File Accounting** | Retries sharing/lock violations once after 15 ms, accurately tracks skipped bytes/files, and optionally schedules locked temp files for deletion on reboot (`MoveFileExW`). |

---

## ⌨️ CLI Usage

`cleanmgr-plus.exe` supports both interactive GUI launch (no flags) and headless automation:

| Flag | Alias | Description |
| :--- | :--- | :--- |
| `/preview` | `--preview` | Scan selected modules without deleting and write `data/cleanmgrplus-cli.log`. |
| `/autoclean` | `--clean` | Clean selected safe modules (skips modules requiring confirmation). |
| `/dryrun` | `--dry-run` | Simulate cleanup without mutating files or registry keys. |
| `/silent` | `--silent` | Suppress console output when running headless. |
| `/profile:<path>` | — | Load settings and item selections from a custom `.ini` profile. |
| `/version` | `--version`, `-V` | Print the binary version and exit. |

```powershell
# Preview reclaimable space without deleting anything
.\cleanmgr-plus.exe /preview

# Simulate an automated cleanup pass
.\cleanmgr-plus.exe /autoclean /dryrun

# Run silent cleanup using a custom INI profile
.\cleanmgr-plus.exe /autoclean /silent /profile:"C:\path\to\custom.ini"
```

---

## 🛠️ Build from Source

**Requirements:** Windows 10/11 (x64) and Rust 1.94+ (`x86_64-pc-windows-msvc` or `x86_64-pc-windows-gnu`).

```powershell
# Run all 12 unit & integration tests
cargo test --workspace

# Build optimized release binary (target\release\cleanmgr-plus.exe)
cargo build --workspace --release
```

---

## 🗂️ Workspace Layout

```text
CleanmgrPlusModern-rs/
├── .github/workflows/       # CI tests & automated tagged GitHub Releases
├── crates/
│   ├── cleanmgr-core/       # Core engine, Win32 interop, .csc script engine, built-in cleaners & tests
│   └── cleanmgr-app/        # egui/eframe desktop GUI, theme/locale loaders, CLI & Win32 manifest
├── data/
│   ├── bin/                 # windata.ini descriptions & packages/ (ui.ini themes, locale.ini)
│   └── scripts/             # 27 .csc cleanup scripts + #Rules.txt syntax reference
├── CHANGELOG.md
└── Cargo.toml
```

---

## 🏷️ Creating a GitHub Release (Version Tag)

Tagging a commit with `v*` triggers `.github/workflows/release.yml`, which builds `cleanmgr-plus.exe`, runs the test suite, and publishes a downloadable `.zip` release on GitHub:

```powershell
git tag v2.0.0
git push origin v2.0.0
```

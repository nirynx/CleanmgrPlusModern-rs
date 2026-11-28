#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod embedded_data;
mod gui;
mod locale;
mod theme;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cleanmgr_core::coordinator::CleanupCoordinator;
use cleanmgr_core::fast_fs::format_bytes;
use cleanmgr_core::interop::{is_process_elevated, to_wide_null};
use cleanmgr_core::local_datetime_string;
use cleanmgr_core::models::{AppSettings, CleanupContext, CleanupModule};
use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let data_dir = resolve_data_directory(&exe_dir);
    let mut ini_path = data_dir.join("bin").join("cleanmgr+.ini");
    let scripts_dir = data_dir.join("scripts");

    let mut cli_preview = false;
    let mut cli_clean = false;
    let mut cli_dry_run = false;
    let mut cli_silent = false;
    let mut cli_version = false;
    let mut profile_override: Option<String> = None;

    for raw in &args {
        let a = raw.trim();
        if a.eq_ignore_ascii_case("/preview") || a.eq_ignore_ascii_case("--preview") {
            cli_preview = true;
        } else if a.eq_ignore_ascii_case("/autoclean") || a.eq_ignore_ascii_case("--clean") {
            cli_clean = true;
        } else if a.eq_ignore_ascii_case("/dryrun") || a.eq_ignore_ascii_case("--dry-run") {
            cli_dry_run = true;
        } else if a.eq_ignore_ascii_case("/silent") || a.eq_ignore_ascii_case("--silent") {
            cli_silent = true;
        } else if a.eq_ignore_ascii_case("/version")
            || a.eq_ignore_ascii_case("--version")
            || a == "-V"
        {
            cli_version = true;
        } else if a.len() > 9 && a[..9].eq_ignore_ascii_case("/profile:") {
            let p = a[9..].trim().trim_matches('"').to_string();
            if !p.is_empty() {
                profile_override = Some(p);
            }
        }
    }

    if cli_version {
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
        println!("cleanmgr-plus v{}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if let Some(ref prof) = profile_override {
        let prof_path = PathBuf::from(prof);
        if prof_path.exists() {
            ini_path = prof_path;
        }
    }

    let mut coordinator = CleanupCoordinator::new();
    coordinator.initialize(&scripts_dir);
    let settings = CleanupCoordinator::load_settings(
        &ini_path,
        coordinator.built_in_modules(),
        coordinator.script_modules(),
    );

    if cli_preview || cli_clean {
        if !cli_silent {
            unsafe {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
        let code = run_headless(
            &coordinator,
            &settings,
            &data_dir,
            cli_preview,
            cli_clean,
            cli_dry_run,
            cli_silent,
        );
        std::process::exit(code);
    }

    if settings.run_always_in_elevated_mode && !is_process_elevated() {
        if try_restart_elevated(&args) {
            return;
        }
    }

    let is_admin = is_process_elevated();
    let title = if is_admin {
        "Administrator: Cleanmgr+ (Modern Windows 11 Edition - Rust)"
    } else {
        "Cleanmgr+ (Modern Windows 11 Edition - Rust)"
    };

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([
            settings.window_width.max(880) as f32,
            settings.window_height.max(560) as f32,
        ])
        .with_min_inner_size([880.0, 560.0])
        .with_title(title);

    if settings.window_left >= 0 && settings.window_top >= 0 {
        viewport = viewport.with_position([settings.window_left as f32, settings.window_top as f32]);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let app_data_dir = data_dir.clone();
    let app_ini_path = ini_path.clone();

    if let Err(e) = eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            Ok(Box::new(gui::CleanmgrApp::new(
                cc,
                coordinator,
                settings,
                app_data_dir,
                app_ini_path,
            )))
        }),
    ) {
        eprintln!("Failed to start Cleanmgr+ GUI: {}", e);
    }
}

fn run_headless(
    coordinator: &CleanupCoordinator,
    settings: &AppSettings,
    data_dir: &Path,
    preview: bool,
    clean: bool,
    dry_run: bool,
    silent: bool,
) -> i32 {
    let mut ctx = CleanupContext::default();
    ctx.target_drive = settings.target_drive.clone();
    ctx.dry_run = dry_run || settings.dry_run_mode || !clean;
    ctx.is_elevated = is_process_elevated();
    ctx.reset_base_component_store = false;
    ctx.in_depth_browser_clean = settings.enable_ie_in_depth_cleanup;
    ctx.user_file_history_min_age_days = settings.user_file_history_age;
    ctx.temp_file_min_age_hours = settings.temp_file_min_age_hours;
    ctx.exclusions.set_rules(&settings.exclusions);

    let mut selected: Vec<Arc<dyn CleanupModule>> = Vec::new();
    for m in coordinator.all_modules() {
        let id = m.id();
        let is_sel = settings.selected_built_in_ids.iter().any(|s| s == id)
            || settings.selected_script_ids.iter().any(|s| s == id)
            || (settings.selected_built_in_ids.is_empty() && m.selected_by_default());
        if is_sel && !m.requires_confirmation() {
            selected.push(m);
        }
    }

    let mut report_lines = Vec::new();
    report_lines.push(format!("Cleanmgr+ CLI Report - {}", local_datetime_string()));
    report_lines.push(format!(
        "Elevated: {} | DryRun: {}",
        ctx.is_elevated, ctx.dry_run
    ));

    if preview && !clean {
        let scans = coordinator.scan_parallel::<fn(_)>(&selected, &ctx, None);
        let mut total = 0u64;
        for s in &scans {
            total += s.estimated_bytes;
            report_lines.push(format!(
                "{:<42} {:>12} ({} files)",
                s.display_name,
                format_bytes(s.estimated_bytes),
                s.file_count
            ));
        }
        report_lines.push(format!("Total Reclaimable: {}", format_bytes(total)));
    } else {
        let execs = coordinator.clean_sequential::<fn(_)>(&selected, &ctx, None);
        let mut freed = 0u64;
        for e in &execs {
            freed += e.freed_bytes;
            report_lines.push(format!(
                "{:<42} {:>12} ({} files, {} errors)",
                e.display_name,
                format_bytes(e.freed_bytes),
                e.deleted_files,
                e.errors.len()
            ));
        }
        report_lines.push(format!("Total Freed: {}", format_bytes(freed)));
    }

    let log_path = data_dir.join("cleanmgrplus-cli.log");
    let joined = report_lines.join("\r\n");
    let _ = fs::write(&log_path, joined.as_bytes());

    if !silent {
        println!("{}", joined);
    }
    0
}

pub fn try_restart_elevated(args: &[String]) -> bool {
    let exe = match env::current_exe() {
        Ok(p) => p,
        Err(_) => return false,
    };
    let verb = to_wide_null("runas");
    let file = to_wide_null(&exe.to_string_lossy());
    let params = to_wide_null(&args.join(" "));
    let h = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            if args.is_empty() {
                std::ptr::null()
            } else {
                params.as_ptr()
            },
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    (h as isize) > 32
}

pub fn resolve_data_directory(base_dir: &Path) -> PathBuf {
    if base_dir.join("bin").is_dir() {
        return base_dir.to_path_buf();
    }

    let mut cur = Some(base_dir);
    while let Some(dir) = cur {
        let candidate = dir.join("data");
        if candidate.join("bin").is_dir() {
            return candidate;
        }
        cur = dir.parent();
    }

    if let Ok(cwd) = env::current_dir() {
        let mut cur_cwd = Some(cwd.as_path());
        while let Some(dir) = cur_cwd {
            let candidate = dir.join("data");
            if candidate.join("bin").is_dir() {
                return candidate;
            }
            cur_cwd = dir.parent();
        }
    }

    embedded_data::ensure_standalone_data_dir(base_dir)
}

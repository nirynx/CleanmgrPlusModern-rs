use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;

use crate::built_in::create_all_built_in_modules;
use crate::ini::IniFile;
use crate::models::{
    AppSettings, CleanupContext, CleanupExecutionResult, CleanupModule, CleanupScanResult,
    ExclusionList,
};
use crate::script_engine::ScriptCleanupModule;

#[derive(Debug, Clone)]
pub struct ScanProgressInfo {
    pub completed_count: usize,
    pub total_count: usize,
    pub latest_result: CleanupScanResult,
}

#[derive(Debug, Clone)]
pub struct CleanProgressInfo {
    pub completed_count: usize,
    pub total_count: usize,
    pub latest_result: CleanupExecutionResult,
}

#[derive(Default)]
pub struct CleanupCoordinator {
    built_in_modules: Vec<Arc<dyn CleanupModule>>,
    script_modules: Vec<Arc<dyn CleanupModule>>,
}

impl CleanupCoordinator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn built_in_modules(&self) -> &[Arc<dyn CleanupModule>] {
        &self.built_in_modules
    }

    pub fn script_modules(&self) -> &[Arc<dyn CleanupModule>] {
        &self.script_modules
    }

    pub fn all_modules(&self) -> Vec<Arc<dyn CleanupModule>> {
        let mut all =
            Vec::with_capacity(self.built_in_modules.len() + self.script_modules.len());
        all.extend(self.built_in_modules.iter().cloned());
        all.extend(self.script_modules.iter().cloned());
        all
    }

    pub fn initialize(&mut self, scripts_dir: &Path) {
        self.built_in_modules = create_all_built_in_modules();
        self.reload_scripts(scripts_dir);
    }

    pub fn reload_scripts(&mut self, scripts_dir: &Path) {
        self.script_modules.clear();
        if !scripts_dir.exists() || !scripts_dir.is_dir() {
            return;
        }
        let mut files = Vec::new();
        if let Ok(entries) = fs::read_dir(scripts_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                        if ext.eq_ignore_ascii_case("csc") {
                            files.push(path);
                        }
                    }
                }
            }
        }
        files.sort_by(|a, b| {
            a.to_string_lossy()
                .to_ascii_lowercase()
                .cmp(&b.to_string_lossy().to_ascii_lowercase())
        });

        for file in files {
            if let Ok(mod_) = ScriptCleanupModule::load_from_file(&file) {
                self.script_modules.push(Arc::new(mod_));
            }
        }
    }

    pub fn scan_parallel<F>(
        &self,
        modules: &[Arc<dyn CleanupModule>],
        ctx: &CleanupContext,
        progress: Option<F>,
    ) -> Vec<CleanupScanResult>
    where
        F: Fn(ScanProgressInfo) + Send + Sync,
    {
        let total = modules.len();
        if total == 0 {
            return Vec::new();
        }
        let completed = AtomicUsize::new(0);
        let results_map: Mutex<HashMap<String, CleanupScanResult>> =
            Mutex::new(HashMap::with_capacity(total));

        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 8);

        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build();

        let run_scan = || {
            modules.par_iter().for_each(|mod_| {
                if ctx.is_cancelled() {
                    return;
                }
                let res = mod_.scan(ctx);
                let id = mod_.id().to_string();
                {
                    let mut map = results_map.lock().unwrap();
                    map.insert(id, res.clone());
                }
                let done = completed.fetch_add(1, Ordering::SeqCst) + 1;
                if let Some(ref cb) = progress {
                    cb(ScanProgressInfo {
                        completed_count: done,
                        total_count: total,
                        latest_result: res,
                    });
                }
            });
        };

        match pool {
            Ok(p) => p.install(run_scan),
            Err(_) => run_scan(),
        }

        let mut map = results_map.into_inner().unwrap();
        let mut ordered = Vec::with_capacity(total);
        for m in modules {
            if let Some(res) = map.remove(m.id()) {
                ordered.push(res);
            }
        }
        ordered
    }

    pub fn clean_sequential<F>(
        &self,
        modules: &[Arc<dyn CleanupModule>],
        ctx: &CleanupContext,
        progress: Option<F>,
    ) -> Vec<CleanupExecutionResult>
    where
        F: Fn(CleanProgressInfo) + Send + Sync,
    {
        let total = modules.len();
        let mut results = Vec::with_capacity(total);
        for (idx, mod_) in modules.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            ctx.log(&format!(
                "[{}/{}] {}: {}",
                idx + 1,
                total,
                if ctx.dry_run { "Simulating" } else { "Cleaning" },
                mod_.title()
            ));
            let res = mod_.clean(ctx);
            results.push(res.clone());
            if let Some(ref cb) = progress {
                cb(CleanProgressInfo {
                    completed_count: idx + 1,
                    total_count: total,
                    latest_result: res,
                });
            }
        }
        results
    }

    pub fn load_settings(
        ini_path: &Path,
        built_in: &[Arc<dyn CleanupModule>],
        scripts: &[Arc<dyn CleanupModule>],
    ) -> AppSettings {
        let mut settings = AppSettings::default();
        if !ini_path.exists() {
            let def = ExclusionList::new();
            def.load_defaults();
            settings.exclusions = def.rules();
            return settings;
        }

        let ini = IniFile::load(ini_path);
        settings.command_line_param_cleanmgr =
            ini.get("Settings", "CommandLineParamCleanmgr", "Cleanmgr /sageset:1");
        settings.custom_cleaner = ini.get("Settings", "CustomCleaner", "");
        settings.final_task_arguments = ini.get("Settings", "FinalTaskArguments", "");
        settings.run_cleanmgr = ini.get_bool("Settings", "RunCleanmgr", false);
        settings.automate_cleanmgr = ini.get_bool("Settings", "AutomateCleanmgr", false);
        settings.run_custom_cleaner = ini.get_bool("Settings", "RunCustomCleaner", false);
        settings.final_task = ini.get_bool("Settings", "FinalTask", false);
        settings.run_always_in_elevated_mode =
            ini.get_bool("Settings", "RunAlwaysInElevatedMode", false);
        settings.enable_ie_in_depth_cleanup =
            ini.get_bool("Settings", "EnableIEInDepthCleanup", false);
        settings.user_file_history_age =
            ini.get_int("Settings", "UserFileHistoryAge", 360).max(0) as u32;
        settings.temp_file_min_age_hours =
            ini.get_int("Settings", "TempFileMinAgeHours", 24).max(0) as u32;
        settings.show_detailed_preview = ini.get_bool("Settings", "ShowDetailedPreview", true);
        settings.auto_preview_cleaner = ini.get_bool("Settings", "AutoPreviewCleaner", true);
        settings.show_description = ini.get_bool("Settings", "ShowDescription", true);
        settings.dry_run_mode = ini.get_bool("Settings", "DryRunMode", false);
        settings.schedule_locked_temp_on_reboot =
            ini.get_bool("Settings", "ScheduleLockedTempOnReboot", false);
        settings.ui_color_default =
            ini.get("Settings", "UIColorDefault", "Light (default)");
        settings.target_drive = ini.get("Settings", "TargetDrive", "C:\\");

        let win_sel = ini.get("Items", "Windows", "");
        parse_legacy_selection_bits(&win_sel, built_in, &mut settings.selected_built_in_ids);

        let script_sel = ini.get("Items", "Scripts", "");
        parse_legacy_selection_bits(&script_sel, scripts, &mut settings.selected_script_ids);

        if ini.has_section("Exclusions") {
            for entry in ini.get_entries("Exclusions") {
                if !entry.value.trim().is_empty() {
                    settings.exclusions.push(entry.value);
                }
            }
        } else {
            let def = ExclusionList::new();
            def.load_defaults();
            settings.exclusions = def.rules();
        }

        settings.window_left = ini.get_int("WindowState", "Left", -1);
        settings.window_top = ini.get_int("WindowState", "Top", -1);
        settings.window_width = ini.get_int("WindowState", "Width", 1120).max(820);
        settings.window_height = ini.get_int("WindowState", "Height", 620).max(520);

        settings
    }

    pub fn save_settings(
        ini_path: &Path,
        settings: &AppSettings,
        built_in: &[Arc<dyn CleanupModule>],
        scripts: &[Arc<dyn CleanupModule>],
    ) -> std::io::Result<()> {
        let mut ini = IniFile::new();
        ini.set("RunOnce", "RunOnce", "1");
        ini.set("RunOnce", "DateRun", &crate::local_date_string());

        ini.set(
            "Settings",
            "CommandLineParamCleanmgr",
            &settings.command_line_param_cleanmgr,
        );
        ini.set("Settings", "CustomCleaner", &settings.custom_cleaner);
        ini.set(
            "Settings",
            "FinalTaskArguments",
            &settings.final_task_arguments,
        );
        ini.set(
            "Settings",
            "RunCleanmgr",
            if settings.run_cleanmgr { "1" } else { "0" },
        );
        ini.set(
            "Settings",
            "AutomateCleanmgr",
            if settings.automate_cleanmgr { "1" } else { "0" },
        );
        ini.set(
            "Settings",
            "RunCustomCleaner",
            if settings.run_custom_cleaner { "1" } else { "0" },
        );
        ini.set(
            "Settings",
            "FinalTask",
            if settings.final_task { "1" } else { "0" },
        );
        ini.set(
            "Settings",
            "RunAlwaysInElevatedMode",
            if settings.run_always_in_elevated_mode {
                "1"
            } else {
                "0"
            },
        );
        ini.set(
            "Settings",
            "EnableIEInDepthCleanup",
            if settings.enable_ie_in_depth_cleanup {
                "1"
            } else {
                "0"
            },
        );
        ini.set(
            "Settings",
            "UserFileHistoryAge",
            &settings.user_file_history_age.to_string(),
        );
        ini.set(
            "Settings",
            "TempFileMinAgeHours",
            &settings.temp_file_min_age_hours.to_string(),
        );
        ini.set(
            "Settings",
            "ShowDetailedPreview",
            if settings.show_detailed_preview {
                "1"
            } else {
                "0"
            },
        );
        ini.set(
            "Settings",
            "AutoPreviewCleaner",
            if settings.auto_preview_cleaner {
                "1"
            } else {
                "0"
            },
        );
        ini.set(
            "Settings",
            "ShowDescription",
            if settings.show_description { "1" } else { "0" },
        );
        ini.set(
            "Settings",
            "DryRunMode",
            if settings.dry_run_mode { "1" } else { "0" },
        );
        ini.set(
            "Settings",
            "ScheduleLockedTempOnReboot",
            if settings.schedule_locked_temp_on_reboot {
                "1"
            } else {
                "0"
            },
        );
        ini.set("Settings", "UIColorDefault", &settings.ui_color_default);
        ini.set("Settings", "TargetDrive", &settings.target_drive);

        ini.set(
            "Items",
            "Windows",
            &build_selection_bits(built_in, &settings.selected_built_in_ids),
        );
        ini.set(
            "Items",
            "Scripts",
            &build_selection_bits(scripts, &settings.selected_script_ids),
        );

        if settings.exclusions.is_empty() {
            ini.set("Exclusions", "Empty", "");
        } else {
            for (idx, rule) in settings.exclusions.iter().enumerate() {
                ini.set("Exclusions", &format!("Rule{}", idx + 1), rule);
            }
        }

        if settings.window_left >= 0 {
            ini.set("WindowState", "Left", &settings.window_left.to_string());
        }
        if settings.window_top >= 0 {
            ini.set("WindowState", "Top", &settings.window_top.to_string());
        }
        ini.set("WindowState", "Width", &settings.window_width.to_string());
        ini.set("WindowState", "Height", &settings.window_height.to_string());

        ini.save(ini_path)
    }
}

fn parse_legacy_selection_bits(
    bits: &str,
    modules: &[Arc<dyn CleanupModule>],
    target_ids: &mut Vec<String>,
) {
    if bits.trim().is_empty() || modules.is_empty() {
        return;
    }
    for (idx, part) in bits.split(';').enumerate() {
        if idx >= modules.len() {
            break;
        }
        if part.trim() == "1" {
            let id = modules[idx].id().to_string();
            if !target_ids.contains(&id) {
                target_ids.push(id);
            }
        }
    }
}

fn build_selection_bits(modules: &[Arc<dyn CleanupModule>], selected_ids: &[String]) -> String {
    if modules.is_empty() {
        return String::new();
    }
    let bits: Vec<&str> = modules
        .iter()
        .map(|m| {
            if selected_ids.iter().any(|s| s == m.id()) {
                "1"
            } else {
                "0"
            }
        })
        .collect();
    bits.join(";")
}

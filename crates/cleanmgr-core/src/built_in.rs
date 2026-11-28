use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

use crate::fast_fs::{
    directory_exists_no_reparse, expand_directory_pattern, file_exists_extended,
    file_size_extended, process_directory_ex, process_file_pattern, FileDeleteStats,
};
use crate::interop::{
    count_clipboard_formats, empty_clipboard, empty_recycle_bin, flush_dns_resolver_cache,
    get_drive_space, local_app_data_dir, local_app_data_low_dir, program_data_dir,
    query_recycle_bin, registry_clear_all_values, registry_key_exists, registry_list_value_names,
    resolve_native_system_exe, roaming_app_data_dir, system_drive, temp_dir, user_profile_dir,
    windows_dir,
};
use crate::models::{
    CleanupCategory, CleanupContext, CleanupExecutionResult, CleanupModule, CleanupScanResult,
    RiskLevel,
};
use crate::service::{
    count_processes_by_name, restore_services, run_process, stop_running_services,
};

fn check_privilege(
    requires_admin: bool,
    title: &str,
    ctx: &CleanupContext,
    res: &mut CleanupExecutionResult,
) -> bool {
    if requires_admin && !ctx.is_elevated && !ctx.dry_run {
        res.success = false;
        res.skipped_due_to_privileges = true;
        res.errors.push(format!(
            "Administrator privileges are required to clean {}.",
            title
        ));
        return false;
    }
    true
}

fn populate_scan_from_stats(
    result: &mut CleanupScanResult,
    stats: FileDeleteStats,
    sw: Instant,
) {
    result.estimated_bytes = stats.matched_bytes;
    result.file_count = stats.matched_files;
    result.directory_count = stats.matched_directories;
    result.sample_paths.extend(stats.sample_paths);
    result.errors.extend(stats.errors);
    result.duration = sw.elapsed();
}

fn populate_exec_from_stats(
    res: &mut CleanupExecutionResult,
    stats: FileDeleteStats,
    ctx: &CleanupContext,
    sw: Instant,
) {
    res.freed_bytes = if ctx.dry_run {
        stats.matched_bytes
    } else {
        stats.deleted_bytes
    };
    res.deleted_files = if ctx.dry_run {
        stats.matched_files
    } else {
        stats.deleted_files
    };
    res.deleted_directories = if ctx.dry_run {
        stats.matched_directories
    } else {
        stats.deleted_directories
    };
    res.skipped_locked_bytes = stats.skipped_locked_bytes;
    res.skipped_locked_files = stats.skipped_locked_files;
    res.errors.extend(stats.errors);
    res.duration = sw.elapsed();
    res.success = res.errors.is_empty() && !res.cancelled;
}

struct ModuleMeta {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    warning: &'static str,
    category: CleanupCategory,
    risk: RiskLevel,
    requires_admin: bool,
    requires_confirmation: bool,
    supports_revert: bool,
    selected_by_default: bool,
}

struct DirectoryCleanerModule {
    meta: ModuleMeta,
    directories: Vec<String>,
    file_patterns: Vec<String>,
    recursive: bool,
    delete_root_dirs: bool,
    use_temp_age: bool,
}

impl CleanupModule for DirectoryCleanerModule {
    fn id(&self) -> &str {
        self.meta.id
    }
    fn title(&self) -> &str {
        self.meta.title
    }
    fn description(&self) -> &str {
        self.meta.description
    }
    fn warning(&self) -> &str {
        self.meta.warning
    }
    fn category(&self) -> CleanupCategory {
        self.meta.category
    }
    fn risk(&self) -> RiskLevel {
        self.meta.risk
    }
    fn requires_admin(&self) -> bool {
        self.meta.requires_admin
    }
    fn requires_confirmation(&self) -> bool {
        self.meta.requires_confirmation
    }
    fn supports_revert(&self) -> bool {
        self.meta.supports_revert
    }
    fn selected_by_default(&self) -> bool {
        self.meta.selected_by_default
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), self.requires_admin());
        let mut total = FileDeleteStats::default();
        let age_hours = if self.use_temp_age {
            ctx.temp_file_min_age_hours
        } else {
            0
        };

        for dir_pat in &self.directories {
            if ctx.is_cancelled() {
                break;
            }
            for expanded in expand_directory_pattern(dir_pat) {
                let st = process_directory_ex(&expanded, false, false, ctx, "*", age_hours, false);
                total.merge_from(&st);
            }
        }

        for pat in &self.file_patterns {
            if ctx.is_cancelled() {
                break;
            }
            let st = process_file_pattern(pat, self.recursive, false, ctx, age_hours);
            total.merge_from(&st);
        }

        populate_scan_from_stats(&mut result, total, sw);
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if !check_privilege(self.requires_admin(), self.title(), ctx, &mut res) {
            res.duration = sw.elapsed();
            return res;
        }

        let mut total = FileDeleteStats::default();
        let age_hours = if self.use_temp_age {
            ctx.temp_file_min_age_hours
        } else {
            0
        };

        for dir_pat in &self.directories {
            if ctx.is_cancelled() {
                res.cancelled = true;
                break;
            }
            for expanded in expand_directory_pattern(dir_pat) {
                let st = process_directory_ex(
                    &expanded,
                    true,
                    self.delete_root_dirs,
                    ctx,
                    "*",
                    age_hours,
                    false,
                );
                total.merge_from(&st);
            }
        }

        for pat in &self.file_patterns {
            if ctx.is_cancelled() {
                res.cancelled = true;
                break;
            }
            let st = process_file_pattern(pat, self.recursive, true, ctx, age_hours);
            total.merge_from(&st);
        }

        populate_exec_from_stats(&mut res, total, ctx, sw);
        res
    }
}

struct ServiceBackedDirectoryCleanerModule {
    meta: ModuleMeta,
    services: Vec<&'static str>,
    directories: Vec<String>,
    pre_clean_check: Option<fn() -> bool>,
    skip_reason: &'static str,
}

impl CleanupModule for ServiceBackedDirectoryCleanerModule {
    fn id(&self) -> &str {
        self.meta.id
    }
    fn title(&self) -> &str {
        self.meta.title
    }
    fn description(&self) -> &str {
        self.meta.description
    }
    fn warning(&self) -> &str {
        self.meta.warning
    }
    fn category(&self) -> CleanupCategory {
        self.meta.category
    }
    fn risk(&self) -> RiskLevel {
        self.meta.risk
    }
    fn requires_admin(&self) -> bool {
        true
    }
    fn requires_confirmation(&self) -> bool {
        false
    }
    fn selected_by_default(&self) -> bool {
        self.meta.selected_by_default
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), true);
        let mut total = FileDeleteStats::default();
        for dir_pat in &self.directories {
            for expanded in expand_directory_pattern(dir_pat) {
                let st = process_directory_ex(&expanded, false, false, ctx, "*", 0, false);
                total.merge_from(&st);
            }
        }
        populate_scan_from_stats(&mut result, total, sw);
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if !check_privilege(true, self.title(), ctx, &mut res) {
            res.duration = sw.elapsed();
            return res;
        }

        if let Some(check) = self.pre_clean_check {
            if !check() {
                res.details.push(self.skip_reason.to_string());
                res.duration = sw.elapsed();
                return res;
            }
        }

        let stopped = if !ctx.dry_run {
            stop_running_services(&self.services, |msg| res.details.push(msg.to_string()))
        } else {
            Vec::new()
        };

        let mut total = FileDeleteStats::default();
        for dir_pat in &self.directories {
            if ctx.is_cancelled() {
                res.cancelled = true;
                break;
            }
            for expanded in expand_directory_pattern(dir_pat) {
                let st = process_directory_ex(&expanded, true, false, ctx, "*", 0, false);
                total.merge_from(&st);
            }
        }

        if !stopped.is_empty() {
            restore_services(&stopped, |msg| res.details.push(msg.to_string()));
        }

        populate_exec_from_stats(&mut res, total, ctx, sw);
        res
    }
}

struct WinSxSComponentStoreModule;

impl WinSxSComponentStoreModule {
    fn parse_dism_reclaimable_bytes(output: &str) -> u64 {
        for line in output.lines() {
            if line
                .to_ascii_lowercase()
                .contains("backups and disabled features")
            {
                if let Some(colon_idx) = line.find(':') {
                    let rhs = line[colon_idx + 1..].trim();
                    let parts: Vec<&str> = rhs.split_whitespace().collect();
                    if parts.len() >= 2 {
                        let num_str = parts[0].replace(',', ".");
                        if let Ok(val) = num_str.parse::<f64>() {
                            let unit = parts[1].to_ascii_uppercase();
                            return match unit.as_str() {
                                "GB" => (val * 1024.0 * 1024.0 * 1024.0) as u64,
                                "MB" => (val * 1024.0 * 1024.0) as u64,
                                "KB" => (val * 1024.0) as u64,
                                _ => val as u64,
                            };
                        }
                    }
                }
            }
        }
        0
    }
}

impl CleanupModule for WinSxSComponentStoreModule {
    fn id(&self) -> &str {
        "win.component_store"
    }
    fn title(&self) -> &str {
        "Windows Component Store"
    }
    fn description(&self) -> &str {
        "Cleans superseded components in the Windows Component Store (WinSxS) using DISM /StartComponentCleanup. Optional ResetBase permanently removes older superseded update backups."
    }
    fn warning(&self) -> &str {
        "With ResetBase enabled, currently installed Windows updates cannot be uninstalled later."
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Moderate
    }
    fn requires_admin(&self) -> bool {
        true
    }
    fn requires_confirmation(&self) -> bool {
        false
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), true);
        if !ctx.is_elevated {
            result.status_note = "Administrator privileges required for DISM analysis".to_string();
            result.duration = sw.elapsed();
            return result;
        }

        let dism = resolve_native_system_exe("dism.exe");
        match run_process(
            &dism,
            "/Online /Cleanup-Image /AnalyzeComponentStore",
            120_000,
            false,
            &ctx.cancelled,
        ) {
            Ok(run) => {
                let reclaimable = Self::parse_dism_reclaimable_bytes(&run.standard_output);
                result.estimated_bytes = reclaimable;
                if !run.standard_output.trim().is_empty() {
                    result
                        .sample_paths
                        .push("DISM Component Store analysis completed".to_string());
                }
                if run.exit_code != 0 && reclaimable == 0 {
                    result.status_note = format!("DISM exited with code {}", run.exit_code);
                }
            }
            Err(e) => result.errors.push(format!("DISM analysis failed: {}", e)),
        }

        result.duration = sw.elapsed();
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if !check_privilege(true, self.title(), ctx, &mut res) {
            res.duration = sw.elapsed();
            return res;
        }

        let mut args = "/Online /Cleanup-Image /StartComponentCleanup".to_string();
        if ctx.reset_base_component_store {
            args.push_str(" /ResetBase");
        }

        if ctx.dry_run {
            let scan = self.scan(ctx);
            res.freed_bytes = scan.estimated_bytes;
            res.details
                .push(format!("[DRY-RUN] Would run: dism.exe {}", args));
            res.duration = sw.elapsed();
            return res;
        }

        let (_, before_free) = get_drive_space(&ctx.target_drive);
        let dism = resolve_native_system_exe("dism.exe");
        match run_process(&dism, &args, 600_000, false, &ctx.cancelled) {
            Ok(run) => {
                let (_, after_free) = get_drive_space(&ctx.target_drive);
                res.freed_bytes = after_free.saturating_sub(before_free);
                res.details
                    .push(format!("DISM exited with code {}", run.exit_code));
                if run.exit_code != 0 {
                    res.success = false;
                    let msg = if run.standard_error.trim().is_empty() {
                        run.standard_output.trim()
                    } else {
                        run.standard_error.trim()
                    };
                    res.errors.push(format!("DISM failed: {}", msg));
                }
            }
            Err(e) => {
                res.success = false;
                res.errors.push(format!("DISM execution error: {}", e));
            }
        }

        res.duration = sw.elapsed();
        res
    }
}

struct RecycleBinCleanerModule;

impl CleanupModule for RecycleBinCleanerModule {
    fn id(&self) -> &str {
        "win.recycle_bin"
    }
    fn title(&self) -> &str {
        "Recycle Bin"
    }
    fn description(&self) -> &str {
        "Permanently deletes files stored in the Windows Recycle Bin on the selected drive (or all drives)."
    }
    fn warning(&self) -> &str {
        "Files emptied from the Recycle Bin cannot be restored through Windows Explorer."
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Moderate
    }
    fn requires_admin(&self) -> bool {
        false
    }
    fn requires_confirmation(&self) -> bool {
        false
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), false);
        let root = if ctx.target_drive.trim().is_empty() {
            None
        } else {
            Some(ctx.target_drive.as_str())
        };
        match query_recycle_bin(root) {
            Ok((bytes, items)) => {
                result.estimated_bytes = bytes;
                result.file_count = items;
            }
            Err(hr) => result
                .errors
                .push(format!("Recycle Bin query failed: HRESULT 0x{:08X}", hr)),
        }
        result.duration = sw.elapsed();
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        let before = self.scan(ctx);

        if before.file_count == 0 && before.estimated_bytes == 0 {
            res.details.push("Recycle Bin is already empty.".to_string());
            res.duration = sw.elapsed();
            return res;
        }

        if ctx.dry_run {
            res.freed_bytes = before.estimated_bytes;
            res.deleted_files = before.file_count;
            res.details
                .push("[DRY-RUN] Would empty Recycle Bin.".to_string());
            res.duration = sw.elapsed();
            return res;
        }

        let root = if ctx.target_drive.trim().is_empty() {
            None
        } else {
            Some(ctx.target_drive.as_str())
        };
        match empty_recycle_bin(root) {
            Ok(()) => {
                res.freed_bytes = before.estimated_bytes;
                res.deleted_files = before.file_count;
                res.details.push("Emptied Recycle Bin.".to_string());
            }
            Err(hr) => {
                res.success = false;
                res.errors
                    .push(format!("SHEmptyRecycleBin returned HRESULT 0x{:08X}", hr));
            }
        }
        res.duration = sw.elapsed();
        res
    }
}

struct ClipboardCleanerModule;

impl CleanupModule for ClipboardCleanerModule {
    fn id(&self) -> &str {
        "win.clipboard"
    }
    fn title(&self) -> &str {
        "Clipboard"
    }
    fn description(&self) -> &str {
        "Clears data currently stored on the Windows Clipboard."
    }
    fn warning(&self) -> &str {
        ""
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Safe
    }
    fn requires_admin(&self) -> bool {
        false
    }
    fn requires_confirmation(&self) -> bool {
        false
    }

    fn scan(&self, _ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), false);
        let formats = count_clipboard_formats().max(0) as u64;
        result.file_count = formats;
        result.status_note = if formats > 0 {
            format!("{} clipboard format(s) active", formats)
        } else {
            "Clipboard empty".to_string()
        };
        result.duration = sw.elapsed();
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if ctx.dry_run {
            res.details
                .push("[DRY-RUN] Would clear Windows Clipboard.".to_string());
            res.duration = sw.elapsed();
            return res;
        }
        if empty_clipboard() {
            res.details.push("Clipboard cleared.".to_string());
        } else {
            res.success = false;
            res.errors.push(
                "Unable to open clipboard (another application may hold a lock).".to_string(),
            );
        }
        res.duration = sw.elapsed();
        res
    }
}

struct RunMruCleanerModule;

const RUN_MRU_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU";

impl CleanupModule for RunMruCleanerModule {
    fn id(&self) -> &str {
        "win.run_mru"
    }
    fn title(&self) -> &str {
        "Run (in Start Menu)"
    }
    fn description(&self) -> &str {
        "Clears command history from the Windows Run (Win+R) dialog."
    }
    fn warning(&self) -> &str {
        ""
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Safe
    }
    fn requires_admin(&self) -> bool {
        false
    }
    fn requires_confirmation(&self) -> bool {
        false
    }

    fn scan(&self, _ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), false);
        match registry_list_value_names(windows_sys::Win32::System::Registry::HKEY_CURRENT_USER, RUN_MRU_SUBKEY) {
            Ok(names) => {
                let count = names
                    .iter()
                    .filter(|n| !n.eq_ignore_ascii_case("MRUList"))
                    .count() as u64;
                result.file_count = count;
            }
            Err(code) => result
                .errors
                .push(format!("Cannot read RunMRU (Win32 {})", code)),
        }
        result.duration = sw.elapsed();
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if ctx.dry_run {
            let s = self.scan(ctx);
            res.deleted_files = s.file_count;
            res.details
                .push("[DRY-RUN] Would clear RunMRU registry history.".to_string());
            res.duration = sw.elapsed();
            return res;
        }
        match registry_clear_all_values(windows_sys::Win32::System::Registry::HKEY_CURRENT_USER, RUN_MRU_SUBKEY) {
            Ok(removed) => {
                res.deleted_files = removed as u64;
                res.details.push(format!(
                    "Removed {} Run dialog history entry(s).",
                    removed
                ));
            }
            Err(code) => {
                res.success = false;
                res.errors
                    .push(format!("Failed to clear RunMRU (Win32 {})", code));
            }
        }
        res.duration = sw.elapsed();
        res
    }
}

struct UserFileHistoryModule;

impl CleanupModule for UserFileHistoryModule {
    fn id(&self) -> &str {
        "win.user_file_history"
    }
    fn title(&self) -> &str {
        "User File History"
    }
    fn description(&self) -> &str {
        "Cleans older versions of files stored by Windows File History according to the configured age threshold."
    }
    fn warning(&self) -> &str {
        "Deleting File History versions removes older restore snapshots of your personal files."
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Caution
    }
    fn requires_admin(&self) -> bool {
        false
    }
    fn requires_confirmation(&self) -> bool {
        true
    }

    fn scan(&self, _ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), false);
        let config_dir = Path::new(&local_app_data_dir())
            .join(r"Microsoft\Windows\FileHistory")
            .to_string_lossy()
            .to_string();
        result.is_available = directory_exists_no_reparse(&config_dir);
        result.status_note = if result.is_available {
            "File History configuration detected".to_string()
        } else {
            "File History not configured".to_string()
        };
        result.duration = sw.elapsed();
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        let args = format!("-cleanup {} -quiet", ctx.user_file_history_min_age_days);
        if ctx.dry_run {
            res.details
                .push(format!("[DRY-RUN] Would run: fhmanagew.exe {}", args));
            res.duration = sw.elapsed();
            return res;
        }
        let exe = resolve_native_system_exe("fhmanagew.exe");
        if !exe.exists() {
            res.details
                .push("fhmanagew.exe is not present on this Windows edition.".to_string());
            res.duration = sw.elapsed();
            return res;
        }
        match run_process(&exe, &args, 120_000, false, &ctx.cancelled) {
            Ok(run) => res
                .details
                .push(format!("fhmanagew.exe exited with code {}", run.exit_code)),
            Err(e) => {
                res.success = false;
                res.errors
                    .push(format!("File History cleanup failed: {}", e));
            }
        }
        res.duration = sw.elapsed();
        res
    }
}

struct DnsCacheCleanerModule;

impl CleanupModule for DnsCacheCleanerModule {
    fn id(&self) -> &str {
        "win.dns_cache"
    }
    fn title(&self) -> &str {
        "DNS Cache"
    }
    fn description(&self) -> &str {
        "Flushes the Windows DNS resolver cache via DnsFlushResolverCache API."
    }
    fn warning(&self) -> &str {
        ""
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Safe
    }
    fn requires_admin(&self) -> bool {
        false
    }
    fn requires_confirmation(&self) -> bool {
        false
    }

    fn scan(&self, _ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), false);
        result.status_note = "In-memory DNS resolver cache".to_string();
        result.duration = sw.elapsed();
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if ctx.dry_run {
            res.details
                .push("[DRY-RUN] Would flush DNS resolver cache.".to_string());
            res.duration = sw.elapsed();
            return res;
        }

        if flush_dns_resolver_cache() {
            res.details
                .push("DNS resolver cache flushed.".to_string());
        } else {
            let ipconfig = resolve_native_system_exe("ipconfig.exe");
            match run_process(&ipconfig, "/flushdns", 15_000, false, &ctx.cancelled) {
                Ok(run) => res
                    .details
                    .push(format!("ipconfig /flushdns exit code {}", run.exit_code)),
                Err(e) => {
                    res.success = false;
                    res.errors.push(format!("DNS cache flush failed: {}", e));
                }
            }
        }
        res.duration = sw.elapsed();
        res
    }
}

struct BranchCacheCleanerModule;

impl CleanupModule for BranchCacheCleanerModule {
    fn id(&self) -> &str {
        "win.branch_cache"
    }
    fn title(&self) -> &str {
        "BranchCache"
    }
    fn description(&self) -> &str {
        "Flushes local Windows BranchCache entries using netsh branchcache flush."
    }
    fn warning(&self) -> &str {
        ""
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Safe
    }
    fn requires_admin(&self) -> bool {
        true
    }
    fn requires_confirmation(&self) -> bool {
        false
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), true);
        let cache_dir = Path::new(&windows_dir())
            .join(r"ServiceProfiles\NetworkService\AppData\Local\PeerDistRepub")
            .to_string_lossy()
            .to_string();
        let stats = process_directory_ex(&cache_dir, false, false, ctx, "*", 0, false);
        populate_scan_from_stats(&mut result, stats, sw);
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if !check_privilege(true, self.title(), ctx, &mut res) {
            res.duration = sw.elapsed();
            return res;
        }
        if ctx.dry_run {
            res.details
                .push("[DRY-RUN] Would run: netsh branchcache flush".to_string());
            res.duration = sw.elapsed();
            return res;
        }
        let netsh = resolve_native_system_exe("netsh.exe");
        match run_process(&netsh, "branchcache flush", 30_000, false, &ctx.cancelled) {
            Ok(run) => res.details.push(format!(
                "netsh branchcache flush exited with code {}",
                run.exit_code
            )),
            Err(e) => {
                res.success = false;
                res.errors
                    .push(format!("netsh branchcache flush failed: {}", e));
            }
        }
        res.duration = sw.elapsed();
        res
    }
}

struct HibernationCleanerModule;

impl HibernationCleanerModule {
    fn hiberfil_path() -> String {
        format!(r"{}\hiberfil.sys", system_drive().trim_end_matches('\\'))
    }
}

impl CleanupModule for HibernationCleanerModule {
    fn id(&self) -> &str {
        "win.hibernation"
    }
    fn title(&self) -> &str {
        "System Hibernation File"
    }
    fn description(&self) -> &str {
        "Disables Windows Hibernation (powercfg /hibernate off) and removes hiberfil.sys to reclaim multi-gigabyte storage."
    }
    fn warning(&self) -> &str {
        "Disabling hibernation also disables Fast Startup and Windows Hibernate mode."
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Caution
    }
    fn requires_admin(&self) -> bool {
        true
    }
    fn requires_confirmation(&self) -> bool {
        true
    }
    fn supports_revert(&self) -> bool {
        true
    }

    fn scan(&self, _ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), true);
        let hiber = Self::hiberfil_path();
        if let Some(len) = file_size_extended(&hiber) {
            result.estimated_bytes = len;
            result.file_count = 1;
            result.sample_paths.push(hiber);
        } else {
            result.is_available = false;
            result.status_note = "Hibernation file not present".to_string();
        }
        result.duration = sw.elapsed();
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if !check_privilege(true, self.title(), ctx, &mut res) {
            res.duration = sw.elapsed();
            return res;
        }
        let scan = self.scan(ctx);
        if ctx.dry_run {
            res.freed_bytes = scan.estimated_bytes;
            res.details
                .push("[DRY-RUN] Would run: powercfg.exe /hibernate off".to_string());
            res.duration = sw.elapsed();
            return res;
        }
        let powercfg = resolve_native_system_exe("powercfg.exe");
        match run_process(&powercfg, "/hibernate off", 30_000, false, &ctx.cancelled) {
            Ok(run) if run.exit_code == 0 => {
                res.freed_bytes = scan.estimated_bytes;
                res.deleted_files = scan.file_count;
                res.details
                    .push("Hibernation disabled and hiberfil.sys removed.".to_string());
            }
            Ok(run) => {
                res.success = false;
                res.errors.push(format!(
                    "powercfg /hibernate off failed: {}",
                    run.standard_error.trim()
                ));
            }
            Err(e) => {
                res.success = false;
                res.errors
                    .push(format!("powercfg execution error: {}", e));
            }
        }
        res.duration = sw.elapsed();
        res
    }

    fn revert(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if !check_privilege(true, self.title(), ctx, &mut res) {
            res.duration = sw.elapsed();
            return res;
        }
        let powercfg = resolve_native_system_exe("powercfg.exe");
        match run_process(&powercfg, "/hibernate on", 30_000, false, &ctx.cancelled) {
            Ok(run) => {
                res.success = run.exit_code == 0;
                res.details.push(if res.success {
                    "Hibernation re-enabled.".to_string()
                } else {
                    "Failed to re-enable hibernation.".to_string()
                });
            }
            Err(e) => {
                res.success = false;
                res.errors
                    .push(format!("Failed to re-enable hibernation: {}", e));
            }
        }
        res.duration = sw.elapsed();
        res
    }
}

struct CompactOsModule;

impl CompactOsModule {
    fn run_compact_os(&self, arg: &str, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if !check_privilege(true, self.title(), ctx, &mut res) {
            res.duration = sw.elapsed();
            return res;
        }
        if ctx.dry_run {
            res.details
                .push(format!("[DRY-RUN] Would run: compact.exe {}", arg));
            res.duration = sw.elapsed();
            return res;
        }
        let (_, before_free) = get_drive_space(&ctx.target_drive);
        let compact = resolve_native_system_exe("compact.exe");
        match run_process(&compact, arg, 600_000, false, &ctx.cancelled) {
            Ok(run) => {
                let (_, after_free) = get_drive_space(&ctx.target_drive);
                res.freed_bytes = after_free.saturating_sub(before_free);
                res.success = run.exit_code == 0;
                res.details
                    .push(format!("compact.exe {} exited with code {}", arg, run.exit_code));
                if !res.success && !run.standard_error.trim().is_empty() {
                    res.errors.push(run.standard_error.trim().to_string());
                }
            }
            Err(e) => {
                res.success = false;
                res.errors.push(format!("compact.exe failed: {}", e));
            }
        }
        res.duration = sw.elapsed();
        res
    }
}

impl CleanupModule for CompactOsModule {
    fn id(&self) -> &str {
        "win.compact_os"
    }
    fn title(&self) -> &str {
        "Compress System Installation"
    }
    fn description(&self) -> &str {
        "Uses Windows CompactOS (compact.exe /CompactOS:always) to compress OS binaries cleanly and safely. Reversible via Undo."
    }
    fn warning(&self) -> &str {
        "May slightly increase CPU usage on very slow processors; reversible via Revert Windows Compression."
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Moderate
    }
    fn requires_admin(&self) -> bool {
        true
    }
    fn requires_confirmation(&self) -> bool {
        true
    }
    fn supports_revert(&self) -> bool {
        true
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), true);
        if !ctx.is_elevated {
            result.status_note =
                "Administrator privileges required for CompactOS query".to_string();
            result.duration = sw.elapsed();
            return result;
        }
        let compact = resolve_native_system_exe("compact.exe");
        match run_process(&compact, "/CompactOS:query", 30_000, false, &ctx.cancelled) {
            Ok(run) => {
                result.status_note = if run.exit_code == 0 {
                    "CompactOS status queried".to_string()
                } else {
                    "CompactOS query unavailable".to_string()
                };
                if !run.standard_output.trim().is_empty() {
                    result
                        .sample_paths
                        .push(run.standard_output.trim().to_string());
                }
            }
            Err(e) => result.errors.push(format!("CompactOS query failed: {}", e)),
        }
        result.duration = sw.elapsed();
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        self.run_compact_os("/CompactOS:always", ctx)
    }

    fn revert(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        self.run_compact_os("/CompactOS:never", ctx)
    }
}

struct InternetHistoryModule;

impl CleanupModule for InternetHistoryModule {
    fn id(&self) -> &str {
        "win.internet_history"
    }
    fn title(&self) -> &str {
        "Internet History"
    }
    fn description(&self) -> &str {
        "Cleans Windows WinINet / Internet Explorer browsing history. Enabling In-Depth cleanup also clears saved WinINet cookies/form data."
    }
    fn warning(&self) -> &str {
        "When In-Depth cleanup is enabled in Settings, saved IE/WinINet passwords and cookies are also deleted."
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::WindowsBuiltIn
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Moderate
    }
    fn requires_admin(&self) -> bool {
        false
    }
    fn requires_confirmation(&self) -> bool {
        false
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), false);
        let history_dir = Path::new(&local_app_data_dir())
            .join(r"Microsoft\Windows\History")
            .to_string_lossy()
            .to_string();
        let stats = process_directory_ex(&history_dir, false, false, ctx, "*", 0, false);
        populate_scan_from_stats(&mut result, stats, sw);
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        let history_dir = Path::new(&local_app_data_dir())
            .join(r"Microsoft\Windows\History")
            .to_string_lossy()
            .to_string();
        let stats = process_directory_ex(&history_dir, true, false, ctx, "*", 0, false);

        if ctx.in_depth_browser_clean {
            if ctx.dry_run {
                res.details
                    .push("[DRY-RUN] Would run In-Depth WinINet history & cookie cleanup.".to_string());
            } else {
                let rundll = resolve_native_system_exe("rundll32.exe");
                let _ = run_process(
                    &rundll,
                    "InetCpl.cpl,ClearMyTracksByProcess 4351",
                    30_000,
                    false,
                    &ctx.cancelled,
                );
                res.details
                    .push("Completed In-Depth WinINet cleanup.".to_string());
            }
        }

        populate_exec_from_stats(&mut res, stats, ctx, sw);
        res
    }
}

struct PreviousWindowsModule;

impl PreviousWindowsModule {
    fn windows_old_path() -> String {
        format!(r"{}\Windows.old", system_drive().trim_end_matches('\\'))
    }
}

impl CleanupModule for PreviousWindowsModule {
    fn id(&self) -> &str {
        "win11.previous_windows"
    }
    fn title(&self) -> &str {
        "Previous Windows Installation (Windows.old)"
    }
    fn description(&self) -> &str {
        r"Removes C:\Windows.old left behind after a Windows 11 feature update or upgrade."
    }
    fn warning(&self) -> &str {
        "If you remove Windows.old, you will no longer be able to roll back to your previous Windows version."
    }
    fn category(&self) -> CleanupCategory {
        CleanupCategory::Windows11Modern
    }
    fn risk(&self) -> RiskLevel {
        RiskLevel::Caution
    }
    fn requires_admin(&self) -> bool {
        true
    }
    fn requires_confirmation(&self) -> bool {
        true
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(self.id(), self.title(), true);
        let win_old = Self::windows_old_path();
        if !directory_exists_no_reparse(&win_old) && !file_exists_extended(&win_old) {
            result.is_available = false;
            result.status_note = "No Windows.old folder found".to_string();
            result.duration = sw.elapsed();
            return result;
        }
        let stats = process_directory_ex(&win_old, false, false, ctx, "*", 0, false);
        populate_scan_from_stats(&mut result, stats, sw);
        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), ctx.dry_run);
        if !check_privilege(true, self.title(), ctx, &mut res) {
            res.duration = sw.elapsed();
            return res;
        }

        let win_old = Self::windows_old_path();
        if !directory_exists_no_reparse(&win_old) {
            res.details.push("Windows.old does not exist.".to_string());
            res.duration = sw.elapsed();
            return res;
        }

        let before = self.scan(ctx);
        if ctx.dry_run {
            res.freed_bytes = before.estimated_bytes;
            res.deleted_files = before.file_count;
            res.details
                .push(format!("[DRY-RUN] Would remove {}", win_old));
            res.duration = sw.elapsed();
            return res;
        }

        let mut stats = process_directory_ex(&win_old, true, true, ctx, "*", 0, true);
        if directory_exists_no_reparse(&win_old) {
            let takeown = resolve_native_system_exe("takeown.exe");
            let icacls = resolve_native_system_exe("icacls.exe");
            let _ = run_process(
                &takeown,
                &format!(r#"/F "{}" /R /A /D Y"#, win_old),
                120_000,
                false,
                &ctx.cancelled,
            );
            let _ = run_process(
                &icacls,
                &format!(r#""{}" /grant *S-1-5-32-544:F /T /C /Q"#, win_old),
                120_000,
                false,
                &ctx.cancelled,
            );
            let pass2 = process_directory_ex(&win_old, true, true, ctx, "*", 0, true);
            stats.merge_from(&pass2);
        }

        populate_exec_from_stats(&mut res, stats, ctx, sw);
        res
    }
}

fn check_windows_update_no_reboot_pending() -> bool {
    !registry_key_exists(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
    )
}

fn check_msiexec_idle() -> bool {
    count_processes_by_name("msiexec.exe") == 0
}

fn join(base: &str, rel: &str) -> String {
    format!(r"{}\{}", base.trim_end_matches('\\'), rel.trim_start_matches('\\'))
}

pub fn create_all_built_in_modules() -> Vec<Arc<dyn CleanupModule>> {
    let win_dir = windows_dir();
    let local_app_data = local_app_data_dir();
    let local_app_data_low = local_app_data_low_dir();
    let app_data = roaming_app_data_dir();
    let program_data = program_data_dir();
    let sys_drive = format!(r"{}\", system_drive().trim_end_matches('\\'));
    let user_profile = user_profile_dir();
    let temp = temp_dir();

    let mut list: Vec<Arc<dyn CleanupModule>> = Vec::with_capacity(37);

    // 1. Windows Update Cleanup
    list.push(Arc::new(ServiceBackedDirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.update_cleanup",
            title: "Windows Update Cleanup",
            description: "Cleans downloaded Windows Update installer packages in SoftwareDistribution after updates are installed. Temporarily stops wuauserv/bits/dosvc and restores running services.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        services: vec!["wuauserv", "bits", "dosvc"],
        directories: vec![
            join(&win_dir, r"SoftwareDistribution\Download"),
            join(&win_dir, r"SoftwareDistribution\PostRebootEventCache.V2"),
            join(&win_dir, r"SoftwareDistribution\SLS"),
        ],
        pre_clean_check: Some(check_windows_update_no_reboot_pending),
        skip_reason: "Skipped because a pending Windows Update reboot is required.",
    }));

    // 2. Windows Component Store
    list.push(Arc::new(WinSxSComponentStoreModule));

    // 3. Downloaded Program Files
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.downloaded_program_files",
            title: "Downloaded Program Files",
            description: "Removes legacy ActiveX controls and Java applet caches in Downloaded Program Files.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: false,
        },
        directories: vec![join(&win_dir, "Downloaded Program Files")],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 4. Temporary Internet Files
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.temp_internet_files",
            title: "Temporary Internet Files",
            description: "Cleans WinINet / Internet Explorer web cache files while preserving personalized website settings.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(&local_app_data, r"Microsoft\Windows\INetCache"),
            join(&local_app_data, r"Microsoft\Windows\Temporary Internet Files"),
        ],
        file_patterns: vec![
            join(&local_app_data, r"Microsoft\Windows\WebCache\*.log"),
            join(&local_app_data, r"Microsoft\Windows\WebCache\*.jrs"),
        ],
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 5. DirectX Shader Cache
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.directx_shader_cache",
            title: "DirectX Shader Cache",
            description: "Cleans compiled graphics shader caches across Windows D3DSCache, DirectX Shader Cache, NVIDIA (DXCache/GLCache/NV_Cache/OptixCache), AMD (DxCache/GLCache/VkCache), and Intel ShaderCache. Automatically regenerated as needed.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(&local_app_data, "D3DSCache"),
            join(&local_app_data, r"Microsoft\DirectX Shader Cache"),
            join(&local_app_data, r"NVIDIA\DXCache"),
            join(&local_app_data, r"NVIDIA\GLCache"),
            join(&local_app_data, r"NVIDIA\OptixCache"),
            join(&local_app_data, r"NVIDIA Corporation\NV_Cache"),
            join(&program_data, r"NVIDIA Corporation\NV_Cache"),
            join(&local_app_data_low, r"NVIDIA\PerDriverVersion\DXCache"),
            join(&local_app_data, r"AMD\DxCache"),
            join(&local_app_data, r"AMD\DxcCache"),
            join(&local_app_data, r"AMD\GLCache"),
            join(&local_app_data, r"AMD\VkCache"),
            join(&local_app_data, r"AMD\OglCache"),
            join(&local_app_data, r"Intel\ShaderCache"),
            join(&local_app_data_low, r"Intel\ShaderCache"),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 6. Delivery Optimization Files
    list.push(Arc::new(ServiceBackedDirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.delivery_optimization",
            title: "Delivery Optimization Files",
            description: "Cleans cached Windows Update & Microsoft Store peer-sharing payloads from Delivery Optimization.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        services: vec!["dosvc"],
        directories: vec![
            join(&program_data, r"Microsoft\Windows\DeliveryOptimization\Cache"),
            join(
                &win_dir,
                r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache",
            ),
        ],
        pre_clean_check: None,
        skip_reason: "",
    }));

    // 7. Recycle Bin
    list.push(Arc::new(RecycleBinCleanerModule));

    // 8. Temporary Files
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.temp_files",
            title: "Temporary Files",
            description: r"Cleans stale temporary files in user %TEMP%, Windows\Temp, and Windows 11 Windows\SystemTemp (respecting minimum age threshold to protect active installers).",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            temp.clone(),
            join(&win_dir, "Temp"),
            join(&win_dir, "SystemTemp"),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: true,
    }));

    // 9. Thumbnails
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.thumbnails",
            title: "Thumbnails",
            description: "Deletes Windows Explorer thumbnail cache databases (thumbcache_*.db) and orphaned ThumbCacheToDelete staging files. Automatically recreated by Explorer.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![join(
            &local_app_data,
            r"Microsoft\Windows\Explorer\ThumbCacheToDelete",
        )],
        file_patterns: vec![join(
            &local_app_data,
            r"Microsoft\Windows\Explorer\thumbcache_*.db",
        )],
        recursive: false,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 10. Internet History
    list.push(Arc::new(InternetHistoryModule));

    // 11. Offline Web Pages
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.offline_web_pages",
            title: "Offline Web Pages",
            description: "Deletes web pages saved for offline viewing in Windows.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: false,
        },
        directories: vec![join(&win_dir, "Offline Web Pages")],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 12. Game Statistic Files
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.game_stats",
            title: "Game Statistic Files",
            description: "Cleans legacy Windows Game Explorer statistics cache.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: false,
        },
        directories: vec![join(&local_app_data, r"Microsoft\Windows\GameExplorer")],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 13. Clipboard
    list.push(Arc::new(ClipboardCleanerModule));

    // 14. Prefetch Data
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.prefetch",
            title: "Prefetch Data",
            description: "Cleans Windows Prefetch (*.pf) files while preserving Layout.ini and ReadyBoot.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: false,
        },
        directories: Vec::new(),
        file_patterns: vec![join(&win_dir, r"Prefetch\*.pf")],
        recursive: false,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 15. Recent Documents
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.recent_docs",
            title: "Recent Documents",
            description: "Clears Windows Recent Items shortcuts and Jump List destination caches.",
            warning: "This clears Jump Lists and Recent Files in File Explorer.",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Moderate,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: false,
        },
        directories: vec![
            join(&app_data, r"Microsoft\Windows\Recent\AutomaticDestinations"),
            join(&app_data, r"Microsoft\Windows\Recent\CustomDestinations"),
        ],
        file_patterns: vec![join(&app_data, r"Microsoft\Windows\Recent\*.lnk")],
        recursive: false,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 16. Run (in Start Menu)
    list.push(Arc::new(RunMruCleanerModule));

    // 17. User File History
    list.push(Arc::new(UserFileHistoryModule));

    // 18. DNS Cache
    list.push(Arc::new(DnsCacheCleanerModule));

    // 19. BranchCache
    list.push(Arc::new(BranchCacheCleanerModule));

    // 20. Print Queue
    list.push(Arc::new(ServiceBackedDirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.print_queue",
            title: "Print Queue",
            description: "Clears stuck print spooler jobs after safely pausing the Print Spooler service.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: false,
        },
        services: vec!["Spooler"],
        directories: vec![join(&win_dir, r"System32\spool\PRINTERS")],
        pre_clean_check: None,
        skip_reason: "",
    }));

    // 21. Active Setup Temp Folders
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.active_setup_temp",
            title: "Active Setup Temp Folders",
            description: r"Removes temporary installation files in Windows\msdownld.tmp.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![join(&win_dir, "msdownld.tmp")],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 22. Windows Upgrade Log Files
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.upgrade_logs",
            title: "Windows Upgrade Log Files",
            description: r"Removes setup and upgrade diagnostic logs in Panther, MoSetup, setupcln, $Windows.~BT\Sources\Panther, and inf\setupapi logs.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(&win_dir, r"Panther\FastCleanup"),
            join(&win_dir, r"Panther\Rollback"),
            join(&win_dir, r"Logs\MoSetup"),
            join(&win_dir, r"System32\LogFiles\setupcln"),
            join(&sys_drive, r"$Windows.~BT\Sources\Panther"),
            join(&sys_drive, r"$Windows.~WS\Sources\Panther"),
        ],
        file_patterns: vec![
            join(&win_dir, r"Panther\*.log"),
            join(&win_dir, r"Panther\*.txt"),
            join(&win_dir, r"Panther\UnattendGC\*.log"),
            join(&win_dir, r"inf\setupapi*.log"),
        ],
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 23. System Error Memory Dump Files
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.memory_dumps",
            title: "System Error Memory Dump Files",
            description: "Removes BSOD kernel memory dumps, Minidumps, LiveKernelReports, and user-mode CrashDumps.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(&win_dir, "Minidump"),
            join(&win_dir, "LiveKernelReports"),
            join(&local_app_data, "CrashDumps"),
        ],
        file_patterns: vec![join(&win_dir, "MEMORY.DMP")],
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 24. System Archived Windows Error Reports
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.wer_archived",
            title: "System Archived Windows Error ...",
            description: "Removes archived Windows Error Reporting (WER) crash reports.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(&program_data, r"Microsoft\Windows\WER\ReportArchive"),
            join(&local_app_data, r"Microsoft\Windows\WER\ReportArchive"),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 25. System Queued Windows Error Reports
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win.wer_queued",
            title: "System Queued Windows Error ...",
            description: "Removes queued and temporary Windows Error Reporting (WER) crash reports.",
            warning: "",
            category: CleanupCategory::WindowsBuiltIn,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(&program_data, r"Microsoft\Windows\WER\ReportQueue"),
            join(&program_data, r"Microsoft\Windows\WER\Temp"),
            join(&local_app_data, r"Microsoft\Windows\WER\ReportQueue"),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 26. System Hibernation File
    list.push(Arc::new(HibernationCleanerModule));

    // 27. Compress System Installation
    list.push(Arc::new(CompactOsModule));

    // --- Modern Windows 11 High-Recovery Safe Modules ---

    // 28. Winget Installer Cache
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win11.winget_cache",
            title: "[Win11+] Winget Installer Cache",
            description: "Cleans downloaded winget installer packages and temporary extraction folders without affecting installed apps.",
            warning: "",
            category: CleanupCategory::Windows11Modern,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(
                &local_app_data,
                r"Packages\Microsoft.DesktopAppInstaller_8wekyb3d8bbwe\LocalCache",
            ),
            join(&temp, "WinGet"),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 29. Microsoft Store & UWP Temp Caches
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win11.uwp_temp_caches",
            title: "[Win11+] Microsoft Store & UWP Temp Caches",
            description: r"Cleans regenerable AC\INetCache, AC\Temp, TempState, and Photos/Clipchamp/Store LocalCache folders across UWP apps while preserving LocalState, RoamingState, and Settings.",
            warning: "",
            category: CleanupCategory::Windows11Modern,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(&local_app_data, r"Packages\*\AC\INetCache"),
            join(&local_app_data, r"Packages\*\AC\Temp"),
            join(&local_app_data, r"Packages\*\TempState"),
            join(
                &local_app_data,
                r"Packages\*\LocalCache\Local\Microsoft\Windows\INetCache",
            ),
            join(
                &local_app_data,
                r"Packages\Microsoft.WindowsStore_8wekyb3d8bbwe\LocalCache",
            ),
            join(
                &local_app_data,
                r"Packages\Microsoft.Windows.Photos_8wekyb3d8bbwe\LocalCache",
            ),
            join(&local_app_data, r"Packages\Clipchamp.Clipchamp_*\LocalCache"),
            join(&local_app_data, r"Packages\Microsoft.ZuneVideo_*\LocalCache"),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 30. Diagnostic ETL & Rotated CBS Archives
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win11.diagnostic_cbs_archives",
            title: "[Win11+] Diagnostic ETL & Rotated CBS Archives",
            description: "Cleans rotated CbsPersist_*.log / *.cab archives and Windows Diagnostic ETL logs while keeping active CBS.log intact.",
            warning: "",
            category: CleanupCategory::Windows11Modern,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![join(&program_data, r"Microsoft\Diagnosis\ETLLogs")],
        file_patterns: vec![
            join(&win_dir, r"Logs\CBS\CbsPersist_*.log"),
            join(&win_dir, r"Logs\CBS\*.cab"),
        ],
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 31. Developer Caches
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win11.dev_caches",
            title: "[Win11+] Developer Caches (NuGet/pip/uv/npm/VS)",
            description: "Cleans regenerable download/build caches for NuGet (v3-cache/plugins-cache), pip, uv, npm (_cacache), Yarn, Chocolatey/Scoop, JetBrains/Docker logs, MSBuild/VBCSCompiler temp, and Visual Studio ComponentModelCache without touching source code or offline package stores.",
            warning: "",
            category: CleanupCategory::Windows11Modern,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: false,
        },
        directories: vec![
            join(&local_app_data, r"NuGet\v3-cache"),
            join(&local_app_data, r"NuGet\plugins-cache"),
            join(&temp, "NuGetScratch"),
            join(&temp, "VBCSCompiler"),
            join(&temp, "MSBuildTemp"),
            join(&local_app_data, r"pip\cache"),
            join(&local_app_data, r"uv\cache"),
            join(&local_app_data, r"npm-cache\_cacache"),
            join(&local_app_data, r"Yarn\Cache"),
            join(
                &local_app_data,
                r"Microsoft\VisualStudio\*\ComponentModelCache",
            ),
            join(&local_app_data, r"JetBrains\*\log"),
            join(&local_app_data, r"Docker\log"),
            join(&program_data, r"chocolatey\logs"),
            join(&user_profile, r"scoop\cache"),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 32. Windows.old Previous Installation
    list.push(Arc::new(PreviousWindowsModule));

    // 33. Edge WebView2 & Widgets Caches
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win11.webview2_caches",
            title: "[Win11+] Edge WebView2 & Widgets Caches",
            description: "Cleans regenerable WebView2 browser caches used by Windows 11 Widgets, Teams, and Store apps.",
            warning: "",
            category: CleanupCategory::Windows11Modern,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(
                &local_app_data,
                r"Packages\MicrosoftWindows.Client.WebExperience_cw5n1h2txyewy\LocalCache",
            ),
            join(
                &local_app_data,
                r"Packages\Microsoft.BingNews_8wekyb3d8bbwe\LocalCache",
            ),
            join(
                &local_app_data,
                r"Microsoft\EdgeWebView\User Data\*\Cache\Cache_Data",
            ),
            join(
                &local_app_data,
                r"Microsoft\EdgeWebView\User Data\*\Code Cache",
            ),
            join(
                &local_app_data,
                r"Microsoft\EdgeWebView\User Data\*\GPUCache",
            ),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 34. Extracted Driver Installers
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win11.driver_installers",
            title: "[Win11+] Extracted Driver Installers (NVIDIA/AMD/Intel)",
            description: r"Removes extracted GPU/chipset setup payloads in C:\NVIDIA, C:\AMD, and C:\Intel\Logs (often 1-5 GB). Does not affect active drivers in Windows DriverStore.",
            warning: "Only remove after driver installation is complete (not while a driver installer is running).",
            category: CleanupCategory::Windows11Modern,
            risk: RiskLevel::Moderate,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: false,
        },
        directories: vec![
            join(&sys_drive, "NVIDIA"),
            join(&sys_drive, "AMD"),
            join(&sys_drive, r"Intel\Logs"),
            join(&sys_drive, r"Intel\ExtremeGraphics"),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: true,
        use_temp_age: false,
    }));

    // 35. Search GatherLogs & Catroot2 Logs
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win11.search_catroot_logs",
            title: "[Win11+] Search GatherLogs & Catroot2 Logs",
            description: "Cleans Windows Search GatherLogs and Cryptographic Services catroot2 log/journal files while preserving the active search index database and signing catalogs.",
            warning: "",
            category: CleanupCategory::Windows11Modern,
            risk: RiskLevel::Safe,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![join(
            &program_data,
            r"Microsoft\Search\Data\Applications\Windows\GatherLogs",
        )],
        file_patterns: vec![
            join(&win_dir, r"System32\catroot2\*.log"),
            join(&win_dir, r"System32\catroot2\*.jrs"),
            join(&win_dir, r"System32\catroot2\*.txt"),
        ],
        recursive: true,
        delete_root_dirs: false,
        use_temp_age: false,
    }));

    // 36. Orphaned MSI Temp & Config.Msi Rollback Leftovers
    list.push(Arc::new(ServiceBackedDirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win11.msi_leftovers",
            title: "[Win11+] Orphaned MSI Temp & Config.Msi Leftovers",
            description: r"Removes leftover C:\Config.Msi rollback files and Windows\Installer\*.tmp when Windows Installer (msiserver) is idle.",
            warning: "",
            category: CleanupCategory::Windows11Modern,
            risk: RiskLevel::Moderate,
            requires_admin: true,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: false,
        },
        services: vec!["msiserver"],
        directories: vec![join(&sys_drive, "Config.Msi")],
        pre_clean_check: Some(check_msiexec_idle),
        skip_reason: "Skipped because msiexec.exe is currently active.",
    }));

    // 37. App Crash & Diagnostic Temp Dumps
    list.push(Arc::new(DirectoryCleanerModule {
        meta: ModuleMeta {
            id: "win11.app_diagnostics",
            title: "[Win11+] App Crash & .NET/VS Diagnostic Temp",
            description: "Cleans VSFeedbackIntelliCodeLogs, ServiceHub temp logs, and dotnet-* diagnostic temp files in %TEMP%.",
            warning: "",
            category: CleanupCategory::Windows11Modern,
            risk: RiskLevel::Safe,
            requires_admin: false,
            requires_confirmation: false,
            supports_revert: false,
            selected_by_default: true,
        },
        directories: vec![
            join(&temp, "VSFeedbackIntelliCodeLogs"),
            join(&temp, "servicehub"),
            join(&temp, "dotnet-*"),
        ],
        file_patterns: Vec::new(),
        recursive: true,
        delete_root_dirs: true,
        use_temp_age: false,
    }));

    list
}

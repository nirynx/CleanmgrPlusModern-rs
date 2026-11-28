use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::fast_fs::{
    directory_exists_no_reparse, expand_directory_pattern, expand_env_vars, file_exists_extended,
    process_directory_ex, process_file_pattern, FileDeleteStats,
};
use crate::ini::IniFile;
use crate::interop::{
    is_registry_path, local_app_data_dir, parse_registry_hive, registry_delete_tree,
    registry_key_exists, resolve_native_system_exe, roaming_app_data_dir,
};
use crate::models::{
    CleanupCategory, CleanupContext, CleanupExecutionResult, CleanupModule, CleanupScanResult,
    RiskLevel,
};
use crate::service::{
    count_processes_by_name, kill_processes_by_name, normalize_sysnative_path,
    replace_case_insensitive, run_process,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptActionType {
    DeleteFile,
    DeleteDir,
    DeleteRegKey,
    Start,
    Exec,
    TaskKill,
    Detect,
    Calc,
    Echo,
}

#[derive(Debug, Clone)]
pub struct ScriptAction {
    pub raw_key: String,
    pub action_type: ScriptActionType,
    pub target: String,
    pub parameter: String,
}

#[derive(Debug, Clone)]
pub struct ScriptCleanupModule {
    pub file_path: PathBuf,
    file_path_str: String,
    pub browser_id: String,
    pub author: String,
    pub author_url: String,
    pub force_recursive_calc: bool,
    id: String,
    title: String,
    description: String,
    warning: String,
    risk: RiskLevel,
    requires_admin: bool,
    requires_confirmation: bool,
    variables: HashMap<String, String>,
    actions: Vec<ScriptAction>,
}

impl ScriptCleanupModule {
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, String> {
        let p = path.as_ref();
        if !p.exists() {
            return Err(format!("Script file does not exist: {}", p.display()));
        }
        let ini = IniFile::load(p);

        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("script");

        let mut raw_title = ini.get("Info", "Title", stem);
        let mut force_recursive_calc = false;
        if raw_title.ends_with('*') {
            force_recursive_calc = true;
            raw_title = raw_title.trim_end_matches('*').trim().to_string();
        }

        let id = format!("script:{}", stem.to_ascii_lowercase().replace(' ', "_"));
        let description = ini.get("Info", "Description", "");
        let author = ini.get("Info", "Author", "");
        let author_url = ini.get("Info", "AuthorURL", "");
        let warning = ini.get("Info", "Warning", "");
        let browser_id = ini.get("Info", "BrowserID", "");

        let confirm = ini.get_bool("Info", "Confirm", false);
        let requires_confirmation = confirm || !warning.trim().is_empty();

        let risk_str = ini.get("Info", "Risk", "");
        let risk = if risk_str.eq_ignore_ascii_case("Caution") || requires_confirmation {
            RiskLevel::Caution
        } else if risk_str.eq_ignore_ascii_case("Moderate") {
            RiskLevel::Moderate
        } else {
            RiskLevel::Safe
        };

        let mut requires_admin = ini.get_bool("Info", "RequiresAdmin", false);

        let mut variables = HashMap::new();
        for entry in ini.get_entries("Variables") {
            if !entry.key.trim().is_empty() {
                variables.insert(entry.key.to_ascii_lowercase(), expand_env_vars(&entry.value));
            }
        }

        let mut actions = Vec::new();
        for entry in ini.get_entries("Files") {
            if let Some(parsed) = parse_action(&entry.key, &entry.value) {
                if !requires_admin && requires_admin_for_target(&parsed) {
                    requires_admin = true;
                }
                actions.push(parsed);
            }
        }

        Ok(Self {
            file_path: p.to_path_buf(),
            file_path_str: p.to_string_lossy().to_string(),
            browser_id,
            author,
            author_url,
            force_recursive_calc,
            id,
            title: raw_title,
            description,
            warning,
            risk,
            requires_admin,
            requires_confirmation,
            variables,
            actions,
        })
    }

    pub fn actions(&self) -> &[ScriptAction] {
        &self.actions
    }

    fn expand_target(&self, raw_target: &str) -> Vec<String> {
        let mut expanded = Vec::new();
        if raw_target.trim().is_empty() {
            return expanded;
        }

        let mut value = raw_target.trim().to_string();
        for (k, v) in &self.variables {
            value = replace_case_insensitive(&value, &format!("${}$", k), v);
            value = replace_case_insensitive(&value, &format!("%{}%", k), v);
        }

        value = normalize_sysnative_path(&value);

        if value
            .to_ascii_lowercase()
            .contains("$mozillaprofilecache$")
        {
            for dir in self.get_mozilla_profile_dirs(true) {
                let sub = replace_case_insensitive(&value, "$MozillaProfileCache$", &dir);
                expanded.push(expand_env_vars(&sub));
            }
            return expanded;
        }

        if value
            .to_ascii_lowercase()
            .contains("$mozillaprofileroot$")
        {
            for dir in self.get_mozilla_profile_dirs(false) {
                let sub = replace_case_insensitive(&value, "$MozillaProfileRoot$", &dir);
                expanded.push(expand_env_vars(&sub));
            }
            return expanded;
        }

        expanded.push(expand_env_vars(&value));
        expanded
    }

    fn get_mozilla_profile_dirs(&self, local_cache: bool) -> Vec<String> {
        let mut dirs = Vec::new();
        let browser_rel = if self.browser_id.trim().is_empty() {
            r"Mozilla\Firefox"
        } else {
            self.browser_id.trim()
        };
        let base_root = if local_cache {
            local_app_data_dir()
        } else {
            roaming_app_data_dir()
        };
        if base_root.is_empty() {
            return dirs;
        }
        let profiles_path = Path::new(&base_root).join(browser_rel).join("Profiles");
        let profiles_str = profiles_path.to_string_lossy().to_string();
        if directory_exists_no_reparse(&profiles_str) {
            if let Ok(read_dir) = fs::read_dir(&profiles_path) {
                for entry in read_dir.flatten() {
                    let path_str = entry.path().to_string_lossy().to_string();
                    if directory_exists_no_reparse(&path_str) {
                        dirs.push(path_str);
                    }
                }
            }
        }
        dirs
    }

    fn check_detect_actions(&self, ctx: &CleanupContext) -> bool {
        let mut has_detect = false;
        for act in &self.actions {
            if act.action_type != ScriptActionType::Detect {
                continue;
            }
            has_detect = true;
            for target in self.expand_target(&act.target) {
                if target_exists(&target, ctx) {
                    return true;
                }
            }
        }
        !has_detect
    }
}

impl CleanupModule for ScriptCleanupModule {
    fn id(&self) -> &str {
        &self.id
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn warning(&self) -> &str {
        &self.warning
    }

    fn category(&self) -> CleanupCategory {
        CleanupCategory::ScriptMore
    }

    fn risk(&self) -> RiskLevel {
        self.risk
    }

    fn requires_admin(&self) -> bool {
        self.requires_admin
    }

    fn requires_confirmation(&self) -> bool {
        self.requires_confirmation
    }

    fn script_path(&self) -> Option<&str> {
        Some(&self.file_path_str)
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult {
        let sw = Instant::now();
        let mut result = CleanupScanResult::new(&self.id, &self.title, self.requires_admin);

        if !self.check_detect_actions(ctx) {
            result.is_available = false;
            result.status_note = "Not detected on system".to_string();
            result.duration = sw.elapsed();
            return result;
        }

        let mut total_stats = FileDeleteStats::default();
        let has_calc = self
            .actions
            .iter()
            .any(|a| a.action_type == ScriptActionType::Calc);

        for act in &self.actions {
            if ctx.is_cancelled() {
                break;
            }

            if act.action_type == ScriptActionType::Calc {
                for target in self.expand_target(&act.target) {
                    for dir in expand_directory_pattern(&target) {
                        let st = process_directory_ex(&dir, false, false, ctx, "*", 0, false);
                        total_stats.merge_from(&st);
                    }
                }
            } else if !has_calc && act.action_type == ScriptActionType::DeleteDir {
                for target in self.expand_target(&act.target) {
                    let trimmed = target.trim_end_matches('\\');
                    let tgt = if trimmed.ends_with(r"\*.*") || trimmed.ends_with(r"\*") {
                        Path::new(trimmed)
                            .parent()
                            .map(|p| p.to_string_lossy().to_string())
                            .unwrap_or_else(|| trimmed.to_string())
                    } else {
                        trimmed.to_string()
                    };
                    for dir in expand_directory_pattern(&tgt) {
                        let st = process_directory_ex(&dir, false, false, ctx, "*", 0, false);
                        total_stats.merge_from(&st);
                    }
                }
            } else if !has_calc && act.action_type == ScriptActionType::DeleteFile {
                let recursive = act.parameter.eq_ignore_ascii_case("RECURSE");
                for target in self.expand_target(&act.target) {
                    let st = process_file_pattern(&target, recursive, false, ctx, 0);
                    total_stats.merge_from(&st);
                }
            } else if act.action_type == ScriptActionType::Echo && ctx.detailed_logging {
                for target in self.expand_target(&act.target) {
                    result
                        .sample_paths
                        .push(format!("[Echo preview] {}", target));
                }
            }
        }

        result.estimated_bytes = total_stats.matched_bytes;
        result.file_count = total_stats.matched_files;
        result.directory_count = total_stats.matched_directories;
        result.sample_paths.extend(total_stats.sample_paths);
        result.errors.extend(total_stats.errors);
        result.duration = sw.elapsed();

        if total_stats.matched_files == 0 && !result.errors.is_empty() {
            result.status_note = "Access limited or elevation required".to_string();
        }

        result
    }

    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult {
        let sw = Instant::now();
        let mut res = CleanupExecutionResult::new(&self.id, &self.title, ctx.dry_run);

        if self.requires_admin && !ctx.is_elevated && !ctx.dry_run {
            res.success = false;
            res.skipped_due_to_privileges = true;
            res.errors
                .push(format!("Administrator privileges required for {}", self.title));
            res.duration = sw.elapsed();
            return res;
        }

        if !self.check_detect_actions(ctx) {
            res.details
                .push("Not detected on system; skipped.".to_string());
            res.duration = sw.elapsed();
            return res;
        }

        let mut stats = FileDeleteStats::default();
        for act in &self.actions {
            if ctx.is_cancelled() {
                res.cancelled = true;
                break;
            }

            match act.action_type {
                ScriptActionType::TaskKill => {
                    execute_task_kill(&act.target, ctx, &mut res);
                }
                ScriptActionType::DeleteFile => {
                    let recursive = act.parameter.eq_ignore_ascii_case("RECURSE");
                    for target in self.expand_target(&act.target) {
                        let st = process_file_pattern(&target, recursive, true, ctx, 0);
                        stats.merge_from(&st);
                    }
                }
                ScriptActionType::DeleteDir => {
                    for target in self.expand_target(&act.target) {
                        let trimmed = target.trim_end_matches('\\');
                        let (tgt, keep_root) =
                            if trimmed.ends_with(r"\*.*") || trimmed.ends_with(r"\*") {
                                (
                                    Path::new(trimmed)
                                        .parent()
                                        .map(|p| p.to_string_lossy().to_string())
                                        .unwrap_or_else(|| trimmed.to_string()),
                                    true,
                                )
                            } else {
                                (trimmed.to_string(), false)
                            };
                        for dir in expand_directory_pattern(&tgt) {
                            let st =
                                process_directory_ex(&dir, true, !keep_root, ctx, "*", 0, false);
                            stats.merge_from(&st);
                        }
                    }
                }
                ScriptActionType::DeleteRegKey => {
                    for target in self.expand_target(&act.target) {
                        delete_registry_key(&target, ctx, &mut res);
                    }
                }
                ScriptActionType::Exec => {
                    let show_cli = act.parameter.eq_ignore_ascii_case("SHOWCLI");
                    for target in self.expand_target(&act.target) {
                        execute_shell_command(&target, show_cli, ctx, &mut res);
                    }
                }
                ScriptActionType::Start => {
                    for target in self.expand_target(&act.target) {
                        if ctx.dry_run {
                            res.details
                                .push(format!("[DRY-RUN] Would start: {}", target));
                        } else if file_exists_extended(&target) {
                            match Command::new(&target).spawn() {
                                Ok(_) => res.details.push(format!("Started: {}", target)),
                                Err(e) => res
                                    .errors
                                    .push(format!("Failed to start {}: {}", target, e)),
                            }
                        }
                    }
                }
                ScriptActionType::Detect | ScriptActionType::Calc | ScriptActionType::Echo => {}
            }
        }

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
        res
    }
}

fn requires_admin_for_target(action: &ScriptAction) -> bool {
    let t = action.target.to_ascii_uppercase();
    t.contains("%WINDIR%")
        || t.contains("%SYSTEMROOT%")
        || t.contains("%PROGRAMDATA%")
        || t.contains("%ALLUSERSPROFILE%")
        || t.contains("%PROGRAMFILES%")
        || t.contains(r"%SYSTEMDRIVE%\")
        || t.starts_with(r"HKLM\")
        || t.starts_with(r"HKEY_LOCAL_MACHINE\")
        || t.contains("VSSADMIN")
        || t.contains("WEVTUTIL")
        || t.contains("NET STOP")
}

fn parse_action(key: &str, raw_value: &str) -> Option<ScriptAction> {
    if raw_value.trim().is_empty() {
        return None;
    }
    let parts: Vec<&str> = raw_value.split('|').collect();
    if parts.len() < 2 {
        return None;
    }

    let verb = parts[0].trim();
    let target = parts[1].trim().to_string();
    let parameter = if parts.len() >= 3 {
        parts[2].trim().to_string()
    } else {
        String::new()
    };

    let action_type = if verb.eq_ignore_ascii_case("DeleteFile") {
        ScriptActionType::DeleteFile
    } else if verb.eq_ignore_ascii_case("DeleteDir") {
        ScriptActionType::DeleteDir
    } else if verb.eq_ignore_ascii_case("DeleteRegKey") {
        ScriptActionType::DeleteRegKey
    } else if verb.eq_ignore_ascii_case("Start") {
        ScriptActionType::Start
    } else if verb.eq_ignore_ascii_case("Exec") {
        ScriptActionType::Exec
    } else if verb.eq_ignore_ascii_case("TaskKill") {
        ScriptActionType::TaskKill
    } else if verb.eq_ignore_ascii_case("Detect") {
        ScriptActionType::Detect
    } else if verb.eq_ignore_ascii_case("Calc") {
        ScriptActionType::Calc
    } else if verb.eq_ignore_ascii_case("Echo") {
        ScriptActionType::Echo
    } else {
        return None;
    };

    Some(ScriptAction {
        raw_key: key.to_string(),
        action_type,
        target,
        parameter,
    })
}

fn target_exists(target: &str, ctx: &CleanupContext) -> bool {
    if target.trim().is_empty() {
        return false;
    }

    if is_registry_path(target) {
        if let Some((hive, subkey)) = parse_registry_hive(target) {
            return registry_key_exists(hive, subkey);
        }
        return false;
    }

    if target.contains('*') || target.contains('?') {
        let p = Path::new(target);
        let dir = p
            .parent()
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or_default();
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if !dir.is_empty() {
            let dirs = expand_directory_pattern(&dir);
            if !dirs.is_empty() {
                if name.is_empty() || name == "*" || name == "*.*" {
                    return true;
                }
                let probe = process_file_pattern(target, false, false, ctx, 0);
                return probe.matched_files > 0;
            }
        }
        return false;
    }

    file_exists_extended(target) || directory_exists_no_reparse(target)
}

fn execute_task_kill(process_image: &str, ctx: &CleanupContext, res: &mut CleanupExecutionResult) {
    if process_image.trim().is_empty() {
        return;
    }
    if ctx.dry_run {
        let count = count_processes_by_name(process_image);
        if count > 0 {
            res.details.push(format!(
                "[DRY-RUN] Would close {} running instance(s) of {}",
                count,
                process_image.trim()
            ));
        }
        return;
    }

    let killed = kill_processes_by_name(process_image);
    if killed > 0 {
        res.details.push(format!(
            "Closed {} instance(s) of {}",
            killed,
            process_image.trim()
        ));
    }
}

fn delete_registry_key(reg_path: &str, ctx: &CleanupContext, res: &mut CleanupExecutionResult) {
    let (hive, subkey) = match parse_registry_hive(reg_path) {
        Some((h, s)) if !s.trim().is_empty() => (h, s),
        _ => {
            res.errors.push(format!("Invalid registry path: {}", reg_path));
            return;
        }
    };

    if !registry_key_exists(hive, subkey) {
        return;
    }

    if ctx.dry_run {
        res.details
            .push(format!("[DRY-RUN] Would delete registry key: {}", reg_path));
        return;
    }

    match registry_delete_tree(hive, subkey) {
        Ok(()) => res
            .details
            .push(format!("Deleted registry key: {}", reg_path)),
        Err(code) => res.errors.push(format!(
            "Registry delete failed ({}): Win32 error {}",
            reg_path, code
        )),
    }
}

fn execute_shell_command(
    command_line: &str,
    show_cli: bool,
    ctx: &CleanupContext,
    res: &mut CleanupExecutionResult,
) {
    if command_line.trim().is_empty() {
        return;
    }
    let mut cmd = command_line.trim().to_string();
    let lower = cmd.to_ascii_lowercase();
    if lower.contains("vssadmin")
        && lower.contains("delete shadows")
        && !lower.contains("/quiet")
    {
        cmd.push_str(" /quiet");
    }

    if ctx.dry_run {
        res.details
            .push(format!("[DRY-RUN] Would run: {}", cmd));
        return;
    }

    let cmd_exe = resolve_native_system_exe("cmd.exe");
    match run_process(
        &cmd_exe,
        &format!("/c {}", cmd),
        120_000,
        show_cli,
        &ctx.cancelled,
    ) {
        Ok(run) => {
            res.details
                .push(format!("Executed '{}' (exit code {})", cmd, run.exit_code));
            if !run.standard_error.trim().is_empty() && run.exit_code != 0 {
                res.errors.push(run.standard_error.trim().to_string());
            }
        }
        Err(e) => res
            .errors
            .push(format!("Command failed ({}): {}", cmd, e)),
    }
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupCategory {
    WindowsBuiltIn,
    Windows11Modern,
    ScriptMore,
}

impl CleanupCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            CleanupCategory::WindowsBuiltIn => "WindowsBuiltIn",
            CleanupCategory::Windows11Modern => "Windows11Modern",
            CleanupCategory::ScriptMore => "ScriptMore",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskLevel {
    Safe,
    Moderate,
    Caution,
}

impl RiskLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            RiskLevel::Safe => "Safe",
            RiskLevel::Moderate => "Moderate",
            RiskLevel::Caution => "Caution",
        }
    }
}

#[derive(Clone)]
pub struct CleanupContext {
    pub target_drive: String,
    pub dry_run: bool,
    pub is_elevated: bool,
    pub reset_base_component_store: bool,
    pub in_depth_browser_clean: bool,
    pub user_file_history_min_age_days: u32,
    pub temp_file_min_age_hours: u32,
    pub schedule_locked_temp_on_reboot: bool,
    pub detailed_logging: bool,
    pub exclusions: ExclusionList,
    pub cancelled: Arc<AtomicBool>,
    pub log_callback: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

impl Default for CleanupContext {
    fn default() -> Self {
        Self {
            target_drive: "C:\\".to_string(),
            dry_run: false,
            is_elevated: false,
            reset_base_component_store: false,
            in_depth_browser_clean: false,
            user_file_history_min_age_days: 360,
            temp_file_min_age_hours: 24,
            schedule_locked_temp_on_reboot: false,
            detailed_logging: false,
            exclusions: ExclusionList::new(),
            cancelled: Arc::new(AtomicBool::new(false)),
            log_callback: None,
        }
    }
}

impl CleanupContext {
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn log(&self, message: &str) {
        if let Some(ref cb) = self.log_callback {
            cb(message);
        }
    }
}

#[derive(Debug, Clone)]
pub struct CleanupScanResult {
    pub item_id: String,
    pub display_name: String,
    pub estimated_bytes: u64,
    pub file_count: u64,
    pub directory_count: u64,
    pub skipped_locked_bytes: u64,
    pub skipped_locked_files: u64,
    pub requires_admin: bool,
    pub is_available: bool,
    pub status_note: String,
    pub sample_paths: Vec<String>,
    pub errors: Vec<String>,
    pub duration: Duration,
}

impl CleanupScanResult {
    pub fn new(item_id: impl Into<String>, display_name: impl Into<String>, requires_admin: bool) -> Self {
        Self {
            item_id: item_id.into(),
            display_name: display_name.into(),
            estimated_bytes: 0,
            file_count: 0,
            directory_count: 0,
            skipped_locked_bytes: 0,
            skipped_locked_files: 0,
            requires_admin,
            is_available: true,
            status_note: String::new(),
            sample_paths: Vec::new(),
            errors: Vec::new(),
            duration: Duration::ZERO,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CleanupExecutionResult {
    pub item_id: String,
    pub display_name: String,
    pub was_dry_run: bool,
    pub success: bool,
    pub skipped_due_to_privileges: bool,
    pub cancelled: bool,
    pub freed_bytes: u64,
    pub deleted_files: u64,
    pub deleted_directories: u64,
    pub skipped_locked_bytes: u64,
    pub skipped_locked_files: u64,
    pub details: Vec<String>,
    pub errors: Vec<String>,
    pub duration: Duration,
}

impl CleanupExecutionResult {
    pub fn new(item_id: impl Into<String>, display_name: impl Into<String>, was_dry_run: bool) -> Self {
        Self {
            item_id: item_id.into(),
            display_name: display_name.into(),
            was_dry_run,
            success: true,
            skipped_due_to_privileges: false,
            cancelled: false,
            freed_bytes: 0,
            deleted_files: 0,
            deleted_directories: 0,
            skipped_locked_bytes: 0,
            skipped_locked_files: 0,
            details: Vec::new(),
            errors: Vec::new(),
            duration: Duration::ZERO,
        }
    }
}

pub trait CleanupModule: Send + Sync {
    fn id(&self) -> &str;
    fn title(&self) -> &str;
    fn description(&self) -> &str;
    fn warning(&self) -> &str;
    fn category(&self) -> CleanupCategory;
    fn risk(&self) -> RiskLevel;
    fn requires_admin(&self) -> bool;
    fn requires_confirmation(&self) -> bool;
    fn supports_revert(&self) -> bool {
        false
    }
    fn selected_by_default(&self) -> bool {
        false
    }
    fn script_path(&self) -> Option<&str> {
        None
    }

    fn scan(&self, ctx: &CleanupContext) -> CleanupScanResult;
    fn clean(&self, ctx: &CleanupContext) -> CleanupExecutionResult;
    fn revert(&self, _ctx: &CleanupContext) -> CleanupExecutionResult {
        let mut res = CleanupExecutionResult::new(self.id(), self.title(), false);
        res.success = false;
        res.errors
            .push(format!("Revert is not supported by {}", self.title()));
        res
    }
}

#[derive(Clone, Debug)]
pub struct ExclusionList {
    rules: Arc<RwLock<Vec<String>>>,
}

impl Default for ExclusionList {
    fn default() -> Self {
        Self::new()
    }
}

impl ExclusionList {
    pub fn new() -> Self {
        Self {
            rules: Arc::new(RwLock::new(Vec::new())),
        }
    }

    pub fn rules(&self) -> Vec<String> {
        self.rules.read().unwrap().clone()
    }

    pub fn load_defaults(&self) {
        let mut guard = self.rules.write().unwrap();
        guard.clear();
        guard.push(r"*\Windows\WinSxS\*".to_string());
        guard.push(r"*\desktop.ini".to_string());
        guard.push(r"*\pagefile.sys".to_string());
        guard.push(r"*\swapfile.sys".to_string());
    }

    pub fn set_rules<I, S>(&self, rules: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut guard = self.rules.write().unwrap();
        guard.clear();
        for r in rules {
            let trimmed = r.as_ref().trim();
            if !trimmed.is_empty() && !guard.iter().any(|existing| existing == trimmed) {
                guard.push(trimmed.to_string());
            }
        }
    }

    pub fn add_rule(&self, rule: &str) {
        let trimmed = rule.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut guard = self.rules.write().unwrap();
        if !guard.iter().any(|existing| existing == trimmed) {
            guard.push(trimmed.to_string());
        }
    }

    pub fn remove_rule(&self, rule: &str) -> bool {
        let mut guard = self.rules.write().unwrap();
        if let Some(pos) = guard.iter().position(|r| r == rule) {
            guard.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn is_excluded(&self, full_path: &str) -> bool {
        if full_path.trim().is_empty() {
            return false;
        }

        let mut normalized = full_path.replace('/', "\\");
        let lower_prefix = normalized.to_ascii_lowercase();
        if lower_prefix.starts_with(r"\\?\unc\") {
            normalized = format!(r"\\{}", &normalized[8..]);
        } else if lower_prefix.starts_with(r"\\?\") {
            normalized = normalized[4..].to_string();
        }

        let snapshot = self.rules.read().unwrap().clone();
        if snapshot.is_empty() {
            return false;
        }

        let norm_trimmed = normalized.trim_end_matches('\\');
        for raw_rule in snapshot {
            let expanded = crate::fast_fs::expand_env_vars(&raw_rule)
                .replace('/', "\\");
            let rule = expanded.trim_end_matches('\\');
            if rule.is_empty() {
                continue;
            }

            if rule.contains('*') || rule.contains('?') {
                if Self::wildcard_match(&normalized, rule) {
                    return true;
                }
            } else {
                let norm_lower = norm_trimmed.to_ascii_lowercase();
                let rule_lower = rule.to_ascii_lowercase();
                if norm_lower == rule_lower
                    || norm_lower.starts_with(&format!("{}\\", rule_lower))
                {
                    return true;
                }
            }
        }

        false
    }

    pub fn wildcard_match(input: &str, pattern: &str) -> bool {
        let inp: Vec<char> = input.chars().collect();
        let pat: Vec<char> = pattern.chars().collect();
        let mut i = 0usize;
        let mut p = 0usize;
        let mut star_idx: Option<usize> = None;
        let mut match_idx = 0usize;

        while i < inp.len() {
            if p < pat.len()
                && (pat[p] == '?' || pat[p].to_lowercase().eq(inp[i].to_lowercase()))
            {
                i += 1;
                p += 1;
            } else if p < pat.len() && pat[p] == '*' {
                star_idx = Some(p);
                match_idx = i;
                p += 1;
            } else if let Some(s) = star_idx {
                p = s + 1;
                match_idx += 1;
                i = match_idx;
            } else {
                return false;
            }
        }

        while p < pat.len() && pat[p] == '*' {
            p += 1;
        }

        p == pat.len()
    }
}

#[derive(Debug, Clone)]
pub struct AppSettings {
    pub command_line_param_cleanmgr: String,
    pub custom_cleaner: String,
    pub final_task_arguments: String,
    pub run_cleanmgr: bool,
    pub automate_cleanmgr: bool,
    pub run_custom_cleaner: bool,
    pub final_task: bool,
    pub run_always_in_elevated_mode: bool,
    pub enable_ie_in_depth_cleanup: bool,
    pub user_file_history_age: u32,
    pub temp_file_min_age_hours: u32,
    pub show_detailed_preview: bool,
    pub auto_preview_cleaner: bool,
    pub show_description: bool,
    pub dry_run_mode: bool,
    pub schedule_locked_temp_on_reboot: bool,
    pub ui_color_default: String,
    pub target_drive: String,
    pub selected_built_in_ids: Vec<String>,
    pub selected_script_ids: Vec<String>,
    pub exclusions: Vec<String>,
    pub window_left: i32,
    pub window_top: i32,
    pub window_width: i32,
    pub window_height: i32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            command_line_param_cleanmgr: "Cleanmgr /sageset:1".to_string(),
            custom_cleaner: String::new(),
            final_task_arguments: String::new(),
            run_cleanmgr: false,
            automate_cleanmgr: false,
            run_custom_cleaner: false,
            final_task: false,
            run_always_in_elevated_mode: false,
            enable_ie_in_depth_cleanup: false,
            user_file_history_age: 360,
            temp_file_min_age_hours: 24,
            show_detailed_preview: true,
            auto_preview_cleaner: true,
            show_description: true,
            dry_run_mode: false,
            schedule_locked_temp_on_reboot: false,
            ui_color_default: "Light (default)".to_string(),
            target_drive: "C:\\".to_string(),
            selected_built_in_ids: Vec::new(),
            selected_script_ids: Vec::new(),
            exclusions: Vec::new(),
            window_left: -1,
            window_top: -1,
            window_width: 1120,
            window_height: 620,
        }
    }
}

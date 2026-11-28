use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{mpsc, Arc};
use std::time::Instant;

use cleanmgr_core::coordinator::{CleanProgressInfo, CleanupCoordinator, ScanProgressInfo};
use cleanmgr_core::fast_fs::format_bytes;
use cleanmgr_core::interop::{get_drive_space, is_process_elevated, list_fixed_drives, resolve_native_system_exe};
use cleanmgr_core::models::{
    AppSettings, CleanupContext, CleanupExecutionResult, CleanupModule, CleanupScanResult,
    ExclusionList, RiskLevel,
};
use cleanmgr_core::{local_datetime_string, local_timestamp_compact};
use eframe::egui::{
    self, Align, Color32, Context, FontId, Layout, RichText, ScrollArea, Stroke, TextEdit, Vec2,
};

use crate::locale::LocalizationManager;
use crate::theme::{load_themes, UiTheme};
use crate::try_restart_elevated;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortColumn {
    None,
    Name,
    Size,
}

enum WorkerEvent {
    ScanProgress(ScanProgressInfo),
    ScanDone {
        results: Vec<CleanupScanResult>,
        elapsed_secs: f64,
    },
    CleanProgress(CleanProgressInfo),
    CleanDone {
        results: Vec<CleanupExecutionResult>,
        elapsed_secs: f64,
        was_dry_run: bool,
    },
}

enum ConfirmAction {
    CleanSelected(Vec<Arc<dyn CleanupModule>>),
    ElevationPrompt(Vec<Arc<dyn CleanupModule>>),
    CliHelp,
    About,
}

pub struct CleanmgrApp {
    coordinator: CleanupCoordinator,
    settings: AppSettings,
    data_dir: PathBuf,
    ini_path: PathBuf,
    theme_order: Vec<String>,
    themes: HashMap<String, UiTheme>,
    active_theme: UiTheme,
    locale: LocalizationManager,

    scan_cache: HashMap<String, CleanupScanResult>,
    checked_built_in: HashSet<String>,
    checked_scripts: HashSet<String>,

    drives: Vec<String>,
    drive_total_bytes: u64,
    drive_free_bytes: u64,

    showing_more_tab: bool,
    showing_settings: bool,
    is_busy: bool,
    busy_progress: f32,
    status_text: String,
    log_text: String,
    filter_text: String,
    selected_module_id: Option<String>,
    sort_col: SortColumn,
    sort_desc: bool,

    cancel_flag: Arc<AtomicBool>,
    worker_rx: Option<mpsc::Receiver<WorkerEvent>>,

    // Exclusions dialog state
    show_exclusions_modal: bool,
    excl_working_copy: ExclusionList,
    excl_input: String,
    excl_selected: Option<String>,

    // Modal confirmation / help dialog
    active_modal: Option<ConfirmAction>,
    modal_message: String,
    reset_base_component_store: bool,

    is_admin: bool,
}

impl CleanmgrApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        coordinator: CleanupCoordinator,
        settings: AppSettings,
        data_dir: PathBuf,
        ini_path: PathBuf,
    ) -> Self {
        let ui_ini = data_dir.join("bin").join("packages").join("ui.ini");
        let (theme_order, themes) = load_themes(&ui_ini);

        let mut locale = LocalizationManager::default();
        locale.load(
            &data_dir.join("bin").join("packages").join("locale.ini"),
            &data_dir.join("bin").join("windata.ini"),
        );

        let mut checked_built_in = HashSet::new();
        for id in &settings.selected_built_in_ids {
            checked_built_in.insert(id.clone());
        }
        let mut checked_scripts = HashSet::new();
        for id in &settings.selected_script_ids {
            checked_scripts.insert(id.clone());
        }
        if checked_built_in.is_empty() {
            for m in coordinator.built_in_modules() {
                if m.selected_by_default() {
                    checked_built_in.insert(m.id().to_string());
                }
            }
        }

        let active_theme = themes
            .get(&settings.ui_color_default)
            .cloned()
            .unwrap_or_default();

        let drives = list_fixed_drives();
        let mut selected_drive = settings.target_drive.clone();
        if !drives.iter().any(|d| d.eq_ignore_ascii_case(&selected_drive)) {
            if let Some(first) = drives.first() {
                selected_drive = first.clone();
            }
        }
        let (drive_total_bytes, drive_free_bytes) = get_drive_space(&selected_drive);

        let is_admin = is_process_elevated();
        let status_text = if is_admin {
            "Ready (Elevated Administrator session)".to_string()
        } else {
            "Ready (Standard user - [Admin] items require elevation)".to_string()
        };

        let first_id = coordinator
            .built_in_modules()
            .first()
            .map(|m| m.id().to_string());

        let mut app = Self {
            coordinator,
            settings,
            data_dir,
            ini_path,
            theme_order,
            themes,
            active_theme: active_theme.clone(),
            locale,
            scan_cache: HashMap::new(),
            checked_built_in,
            checked_scripts,
            drives,
            drive_total_bytes,
            drive_free_bytes,
            showing_more_tab: false,
            showing_settings: false,
            is_busy: false,
            busy_progress: 0.0,
            status_text,
            log_text: "Click Preview (or click 'gain >') to safely calculate reclaimable space without deleting any files.".to_string(),
            filter_text: String::new(),
            selected_module_id: first_id,
            sort_col: SortColumn::None,
            sort_desc: true,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            worker_rx: None,
            show_exclusions_modal: false,
            excl_working_copy: ExclusionList::new(),
            excl_input: String::new(),
            excl_selected: None,
            active_modal: None,
            modal_message: String::new(),
            reset_base_component_store: false,
            is_admin,
        };
        app.settings.target_drive = selected_drive;
        app.apply_egui_theme(&cc.egui_ctx);
        app
    }

    fn apply_egui_theme(&self, ctx: &Context) {
        let t = &self.active_theme;
        let mut visuals = if t.is_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = t.back_color;
        visuals.window_fill = t.back_color;
        visuals.extreme_bg_color = t.back_color;
        visuals.faint_bg_color = t.sidebar_color;
        visuals.widgets.noninteractive.bg_fill = t.sidebar_color;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.fore_color);
        visuals.widgets.inactive.bg_fill = t.header_color;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, t.fore_color);
        visuals.selection.bg_fill = t.accent_color;
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        ctx.set_visuals(visuals);
    }

    fn current_modules(&self) -> &[Arc<dyn CleanupModule>] {
        if self.showing_more_tab {
            self.coordinator.script_modules()
        } else {
            self.coordinator.built_in_modules()
        }
    }

    fn refresh_drive_stats(&mut self) {
        let (tot, free) = get_drive_space(&self.settings.target_drive);
        self.drive_total_bytes = tot;
        self.drive_free_bytes = free;
    }

    fn total_gain_bytes(&self) -> u64 {
        let checks = if self.showing_more_tab {
            &self.checked_scripts
        } else {
            &self.checked_built_in
        };
        let mut gain: u64 = self
            .current_modules()
            .iter()
            .filter(|m| checks.contains(m.id()))
            .filter_map(|m| self.scan_cache.get(m.id()))
            .map(|r| r.estimated_bytes)
            .sum();

        if gain == 0 {
            gain = self
                .scan_cache
                .iter()
                .filter(|(k, _)| {
                    self.checked_built_in.contains(*k) || self.checked_scripts.contains(*k)
                })
                .map(|(_, v)| v.estimated_bytes)
                .sum();
        }
        gain
    }

    fn build_context(&self, force_dry_run: bool) -> CleanupContext {
        let mut ctx = CleanupContext::default();
        ctx.target_drive = self.settings.target_drive.clone();
        ctx.dry_run = force_dry_run || self.settings.dry_run_mode;
        ctx.is_elevated = self.is_admin;
        ctx.reset_base_component_store = self.reset_base_component_store;
        ctx.in_depth_browser_clean = self.settings.enable_ie_in_depth_cleanup;
        ctx.user_file_history_min_age_days = self.settings.user_file_history_age;
        ctx.temp_file_min_age_hours = self.settings.temp_file_min_age_hours;
        ctx.schedule_locked_temp_on_reboot = self.settings.schedule_locked_temp_on_reboot;
        ctx.detailed_logging = self.settings.show_detailed_preview;
        ctx.exclusions.set_rules(&self.settings.exclusions);
        ctx.cancelled = Arc::clone(&self.cancel_flag);
        ctx
    }

    fn start_preview_scan(&mut self, egui_ctx: &Context, modules_override: Option<Vec<Arc<dyn CleanupModule>>>) {
        if self.is_busy {
            return;
        }
        let to_scan = match modules_override {
            Some(v) => v,
            None => {
                let checks = if self.showing_more_tab {
                    &self.checked_scripts
                } else {
                    &self.checked_built_in
                };
                let selected: Vec<Arc<dyn CleanupModule>> = self
                    .current_modules()
                    .iter()
                    .filter(|m| checks.contains(m.id()))
                    .cloned()
                    .collect();
                if selected.is_empty() {
                    self.current_modules().to_vec()
                } else {
                    selected
                }
            }
        };
        if to_scan.is_empty() {
            return;
        }

        self.cancel_flag = Arc::new(AtomicBool::new(false));
        let clean_ctx = self.build_context(true);
        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.is_busy = true;
        self.busy_progress = 0.0;
        self.status_text = format!("Scanning {} item(s)...", to_scan.len());

        let repainter = egui_ctx.clone();
        std::thread::spawn(move || {
            let sw = Instant::now();
            let coord = CleanupCoordinator::new();
            let results = coord.scan_parallel(&to_scan, &clean_ctx, Some(|info: ScanProgressInfo| {
                let _ = tx.send(WorkerEvent::ScanProgress(info));
                repainter.request_repaint();
            }));
            let _ = tx.send(WorkerEvent::ScanDone {
                results,
                elapsed_secs: sw.elapsed().as_secs_f64(),
            });
            repainter.request_repaint();
        });
    }

    fn initiate_cleanup(&mut self, egui_ctx: &Context, selected: Vec<Arc<dyn CleanupModule>>) {
        if self.is_busy {
            return;
        }
        if selected.is_empty() {
            self.status_text = "Please select at least one cleanup item first.".to_string();
            return;
        }

        let confirm_items: Vec<String> = selected
            .iter()
            .filter(|m| m.requires_confirmation())
            .map(|m| format!("• {}: {}", m.title(), m.warning()))
            .collect();

        if !confirm_items.is_empty() && !self.settings.dry_run_mode {
            self.modal_message = format!(
                "The following selected items require explicit confirmation:\n\n{}\n\nProceed with cleanup?",
                confirm_items.join("\n")
            );
            self.active_modal = Some(ConfirmAction::CleanSelected(selected));
            return;
        }

        self.check_elevation_and_run_clean(egui_ctx, selected);
    }

    fn check_elevation_and_run_clean(
        &mut self,
        egui_ctx: &Context,
        selected: Vec<Arc<dyn CleanupModule>>,
    ) {
        let needs_admin = selected.iter().any(|m| m.requires_admin());
        if needs_admin && !self.is_admin && !self.settings.dry_run_mode {
            self.modal_message = "One or more selected items require Administrator privileges.\n\nRestart Cleanmgr+ as Administrator now? (Choose 'Continue Without Admin' to skip elevated items.)".to_string();
            self.active_modal = Some(ConfirmAction::ElevationPrompt(selected));
            return;
        }

        self.start_clean_worker(egui_ctx, selected);
    }

    fn start_clean_worker(&mut self, egui_ctx: &Context, selected: Vec<Arc<dyn CleanupModule>>) {
        self.cancel_flag = Arc::new(AtomicBool::new(false));
        let clean_ctx = self.build_context(false);
        let was_dry = clean_ctx.dry_run;

        let mut header = format!(
            "Cleanmgr+ {} ({})\r\n{}\r\n",
            if was_dry {
                "DRY-RUN SIMULATION"
            } else {
                "CLEANUP EXECUTION"
            },
            local_datetime_string(),
            "-".repeat(72)
        );
        self.log_text = header.clone();

        let (tx, rx) = mpsc::channel();
        self.worker_rx = Some(rx);
        self.is_busy = true;
        self.busy_progress = 0.0;
        self.status_text = if was_dry {
            "Simulating...".to_string()
        } else {
            "Cleaning...".to_string()
        };

        let repainter = egui_ctx.clone();
        std::thread::spawn(move || {
            let sw = Instant::now();
            let coord = CleanupCoordinator::new();
            let results = coord.clean_sequential(
                &selected,
                &clean_ctx,
                Some(|info: CleanProgressInfo| {
                    let _ = tx.send(WorkerEvent::CleanProgress(info));
                    repainter.request_repaint();
                }),
            );
            let _ = tx.send(WorkerEvent::CleanDone {
                results,
                elapsed_secs: sw.elapsed().as_secs_f64(),
                was_dry_run: was_dry,
            });
            repainter.request_repaint();
        });
        let _ = &mut header;
    }

    fn poll_worker(&mut self) {
        let mut finished = false;
        let mut events = Vec::new();
        if let Some(ref rx) = self.worker_rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }

        for ev in events {
            match ev {
                WorkerEvent::ScanProgress(info) => {
                    self.busy_progress = info.completed_count as f32 / info.total_count.max(1) as f32;
                    self.status_text = format!(
                        "Scanning {}/{}: {}",
                        info.completed_count, info.total_count, info.latest_result.display_name
                    );
                    self.scan_cache
                        .insert(info.latest_result.item_id.clone(), info.latest_result);
                }
                WorkerEvent::ScanDone {
                    results,
                    elapsed_secs,
                } => {
                    let mut report = format!(
                        "Cleanmgr+ Preview Report ({}) - No files deleted\r\n{}\r\n",
                        local_datetime_string(),
                        "-".repeat(72)
                    );
                    let mut total_bytes = 0u64;
                    let mut total_files = 0u64;
                    for r in &results {
                        self.scan_cache.insert(r.item_id.clone(), r.clone());
                        total_bytes += r.estimated_bytes;
                        total_files += r.file_count;
                        let size_str = if r.is_available {
                            format_bytes(r.estimated_bytes)
                        } else {
                            "N/A".to_string()
                        };
                        report.push_str(&format!(
                            "{:<40} {:>12}  ({} files, {} ms)\r\n",
                            r.display_name,
                            size_str,
                            r.file_count,
                            r.duration.as_millis()
                        ));
                        if !r.status_note.is_empty() {
                            report.push_str(&format!("    Note: {}\r\n", r.status_note));
                        }
                        if self.settings.show_detailed_preview && !r.sample_paths.is_empty() {
                            for s in r.sample_paths.iter().take(3) {
                                report.push_str(&format!("    -> {}\r\n", s));
                            }
                        }
                    }
                    report.push_str(&format!(
                        "{}\r\nTotal Scanned Reclaimable: {} across {} items ({} files) in {:.2}s",
                        "-".repeat(72),
                        format_bytes(total_bytes),
                        results.len(),
                        total_files,
                        elapsed_secs
                    ));
                    self.log_text = report;
                    self.is_busy = false;
                    self.busy_progress = 0.0;
                    self.status_text = format!(
                        "Preview complete in {:.2}s: {} reclaimable.",
                        elapsed_secs,
                        format_bytes(total_bytes)
                    );
                    finished = true;
                }
                WorkerEvent::CleanProgress(info) => {
                    self.busy_progress = info.completed_count as f32 / info.total_count.max(1) as f32;
                    let r = &info.latest_result;
                    self.status_text = format!(
                        "{} {}/{}: {}",
                        if r.was_dry_run {
                            "Simulating"
                        } else {
                            "Cleaning"
                        },
                        info.completed_count,
                        info.total_count,
                        r.display_name
                    );
                    self.log_text.push_str(&format!(
                        "{:<38} {:>12} ({} files, locked: {}, err: {})\r\n",
                        r.display_name,
                        format_bytes(r.freed_bytes),
                        r.deleted_files,
                        r.skipped_locked_files,
                        r.errors.len()
                    ));
                    for d in &r.details {
                        self.log_text.push_str(&format!("    {}\r\n", d));
                    }
                    for e in &r.errors {
                        self.log_text.push_str(&format!("    [ERR] {}\r\n", e));
                    }
                }
                WorkerEvent::CleanDone {
                    results,
                    elapsed_secs,
                    was_dry_run,
                } => {
                    let total_freed: u64 = results.iter().map(|r| r.freed_bytes).sum();
                    let total_files: u64 = results.iter().map(|r| r.deleted_files).sum();
                    let total_locked: u64 = results.iter().map(|r| r.skipped_locked_files).sum();
                    self.log_text.push_str(&format!(
                        "{}\r\n{}: {} across {} deleted files ({} in-use files skipped) in {:.2}s.",
                        "-".repeat(72),
                        if was_dry_run {
                            "Simulated Reclaimable"
                        } else {
                            "Total Space Recovered"
                        },
                        format_bytes(total_freed),
                        total_files,
                        total_locked,
                        elapsed_secs
                    ));
                    self.is_busy = false;
                    self.busy_progress = 0.0;
                    self.status_text = format!(
                        "{} in {:.2}s: {}",
                        if was_dry_run {
                            "Dry-run complete"
                        } else {
                            "Cleanup complete"
                        },
                        elapsed_secs,
                        format_bytes(total_freed)
                    );
                    self.refresh_drive_stats();
                    if !was_dry_run {
                        self.run_optional_post_tasks();
                    }
                    finished = true;
                }
            }
        }
        if finished {
            self.worker_rx = None;
        }
    }

    fn run_optional_post_tasks(&self) {
        if self.settings.run_cleanmgr {
            let cleanmgr = resolve_native_system_exe("cleanmgr.exe");
            let mut cmd = Command::new(cleanmgr);
            if self.settings.automate_cleanmgr
                && !self.settings.command_line_param_cleanmgr.trim().is_empty()
            {
                cmd.raw_arg(&self.settings.command_line_param_cleanmgr);
            }
            let _ = cmd.spawn();
        }
        if self.settings.run_custom_cleaner && !self.settings.custom_cleaner.trim().is_empty() {
            let cmd_exe = resolve_native_system_exe("cmd.exe");
            let _ = Command::new(cmd_exe)
                .raw_arg(format!("/c {}", self.settings.custom_cleaner))
                .spawn();
        }
        if self.settings.final_task && !self.settings.final_task_arguments.trim().is_empty() {
            let cmd_exe = resolve_native_system_exe("cmd.exe");
            let _ = Command::new(cmd_exe)
                .raw_arg(format!("/c {}", self.settings.final_task_arguments))
                .spawn();
        }
    }

    fn save_current_settings(&mut self) {
        self.settings.selected_built_in_ids = self.checked_built_in.iter().cloned().collect();
        self.settings.selected_script_ids = self.checked_scripts.iter().cloned().collect();
        let _ = CleanupCoordinator::save_settings(
            &self.ini_path,
            &self.settings,
            self.coordinator.built_in_modules(),
            self.coordinator.script_modules(),
        );
    }

    fn apply_selection_preset(&mut self, aggressive: bool, clear_only: bool) {
        let ids_to_add: Vec<String> = if clear_only {
            Vec::new()
        } else {
            self.current_modules()
                .iter()
                .filter(|m| !m.requires_confirmation())
                .filter(|m| {
                    if aggressive {
                        matches!(m.risk(), RiskLevel::Safe | RiskLevel::Moderate)
                    } else {
                        m.selected_by_default() || m.risk() == RiskLevel::Safe
                    }
                })
                .map(|m| m.id().to_string())
                .collect()
        };

        let checks = if self.showing_more_tab {
            &mut self.checked_scripts
        } else {
            &mut self.checked_built_in
        };
        checks.clear();
        for id in ids_to_add {
            checks.insert(id);
        }
    }
}

impl eframe::App for CleanmgrApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll_worker();

        if ctx.input(|i| i.viewport().close_requested()) {
            if let Some(outer) = ctx.input(|i| i.viewport().outer_rect) {
                self.settings.window_left = outer.min.x as i32;
                self.settings.window_top = outer.min.y as i32;
                self.settings.window_width = outer.width() as i32;
                self.settings.window_height = outer.height() as i32;
            }
            self.cancel_flag
                .store(true, std::sync::atomic::Ordering::Relaxed);
            self.save_current_settings();
        }

        let t = self.active_theme.clone();

        // Top Header Bar
        egui::TopBottomPanel::top("header_bar")
            .exact_height(76.0)
            .frame(
                egui::Frame::new()
                    .fill(t.header_color)
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let cleanmgr_color = if !self.showing_more_tab {
                        t.header_fore_color
                    } else {
                        t.muted_fore_color
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Cleanmgr")
                                    .size(22.0)
                                    .strong()
                                    .color(cleanmgr_color),
                            )
                            .frame(false),
                        )
                        .clicked()
                        && !self.is_busy
                    {
                        self.showing_settings = false;
                        self.showing_more_tab = false;
                    }

                    let plus_color = if self.showing_more_tab {
                        t.accent_color
                    } else {
                        t.muted_fore_color
                    };
                    let more_color = if self.showing_more_tab {
                        t.header_fore_color
                    } else {
                        t.muted_fore_color
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("+ more")
                                    .size(16.0)
                                    .strong()
                                    .color(if self.showing_more_tab {
                                        plus_color
                                    } else {
                                        more_color
                                    }),
                            )
                            .frame(false),
                        )
                        .clicked()
                        && !self.is_busy
                    {
                        self.showing_settings = false;
                        self.showing_more_tab = true;
                        if self.settings.auto_preview_cleaner {
                            self.start_preview_scan(ctx, None);
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button(
                            RichText::new("≡").size(18.0).color(t.header_fore_color),
                            |ui| {
                                if ui
                                    .add_enabled(
                                        !self.is_admin,
                                        egui::Button::new("Run as Administrator"),
                                    )
                                    .clicked()
                                {
                                    ui.close_menu();
                                    self.save_current_settings();
                                    if try_restart_elevated(&[]) {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                    }
                                }
                                if ui.button("Open Windows Storage Sense").clicked() {
                                    ui.close_menu();
                                    let _ = Command::new("cmd.exe")
                                        .raw_arg("/c start ms-settings:storagesense")
                                        .spawn();
                                }
                                ui.separator();
                                if ui.button("Import Profile (.ini)...").clicked() {
                                    ui.close_menu();
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("INI Profile", &["ini"])
                                        .pick_file()
                                    {
                                        let loaded = CleanupCoordinator::load_settings(
                                            &path,
                                            self.coordinator.built_in_modules(),
                                            self.coordinator.script_modules(),
                                        );
                                        self.checked_built_in =
                                            loaded.selected_built_in_ids.into_iter().collect();
                                        self.checked_scripts =
                                            loaded.selected_script_ids.into_iter().collect();
                                        self.settings.exclusions = loaded.exclusions;
                                    }
                                }
                                if ui.button("Export Profile (.ini)...").clicked() {
                                    ui.close_menu();
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("INI Profile", &["ini"])
                                        .set_file_name("cleanmgrplus-profile.ini")
                                        .save_file()
                                    {
                                        self.settings.selected_built_in_ids =
                                            self.checked_built_in.iter().cloned().collect();
                                        self.settings.selected_script_ids =
                                            self.checked_scripts.iter().cloned().collect();
                                        let _ = CleanupCoordinator::save_settings(
                                            &path,
                                            &self.settings,
                                            self.coordinator.built_in_modules(),
                                            self.coordinator.script_modules(),
                                        );
                                    }
                                }
                                if ui.button("Import Script (.csc)...").clicked() {
                                    ui.close_menu();
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("Cleanmgr+ Script", &["csc"])
                                        .pick_file()
                                    {
                                        let scripts_dir = self.data_dir.join("scripts");
                                        let _ = fs::create_dir_all(&scripts_dir);
                                        if let Some(name) = path.file_name() {
                                            let dest = scripts_dir.join(name);
                                            let _ = fs::copy(&path, &dest);
                                            self.coordinator.reload_scripts(&scripts_dir);
                                            self.showing_settings = false;
                                            self.showing_more_tab = true;
                                        }
                                    }
                                }
                                ui.separator();
                                if ui.button("CLI Parameters Help").clicked() {
                                    ui.close_menu();
                                    self.active_modal = Some(ConfirmAction::CliHelp);
                                }
                                if ui.button("About Cleanmgr+ Modern (Rust)").clicked() {
                                    ui.close_menu();
                                    self.active_modal = Some(ConfirmAction::About);
                                }
                            },
                        );

                        if ui
                            .add_enabled(
                                !self.is_busy,
                                egui::Button::new(
                                    RichText::new("↻").size(16.0).color(t.header_fore_color),
                                ),
                            )
                            .clicked()
                        {
                            self.start_preview_scan(ctx, None);
                        }

                        let dry_btn = if self.settings.dry_run_mode {
                            egui::Button::new(
                                RichText::new("DRY-RUN: ON")
                                    .size(11.0)
                                    .strong()
                                    .color(Color32::BLACK),
                            )
                            .fill(Color32::from_rgb(255, 193, 7))
                        } else {
                            egui::Button::new(
                                RichText::new("DRY-RUN: OFF")
                                    .size(11.0)
                                    .strong()
                                    .color(t.muted_fore_color),
                            )
                            .fill(t.header_color)
                        };
                        if ui.add(dry_btn).clicked() {
                            self.settings.dry_run_mode = !self.settings.dry_run_mode;
                        }
                    });
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("v2.0 Win11 (Rust)")
                            .size(11.0)
                            .color(t.muted_fore_color),
                    );
                    ui.add_space(28.0);

                    let current_drive = self.settings.target_drive.clone();
                    egui::ComboBox::from_id_salt("drive_combo")
                        .width(68.0)
                        .selected_text(current_drive.trim_end_matches('\\'))
                        .show_ui(ui, |ui| {
                            for d in self.drives.clone() {
                                let label = d.trim_end_matches('\\').to_string();
                                if ui
                                    .selectable_value(&mut self.settings.target_drive, d.clone(), label)
                                    .changed()
                                {
                                    self.scan_cache.remove("win.recycle_bin");
                                    self.refresh_drive_stats();
                                }
                            }
                        });

                    ui.label(
                        RichText::new(format!(
                            "{} > {}     free > {}",
                            self.settings.target_drive.trim_end_matches('\\'),
                            format_bytes(self.drive_total_bytes),
                            format_bytes(self.drive_free_bytes)
                        ))
                        .color(t.header_fore_color),
                    );
                    ui.add_space(16.0);
                    let gain = self.total_gain_bytes();
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("gain > {}", format_bytes(gain)))
                                    .strong()
                                    .underline()
                                    .color(t.gain_color),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        self.start_preview_scan(ctx, None);
                    }
                });
            });

        // Bottom Footer Bar
        egui::TopBottomPanel::bottom("footer_bar")
            .exact_height(36.0)
            .frame(
                egui::Frame::new()
                    .fill(t.header_color)
                    .inner_margin(egui::Margin::symmetric(14, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.is_busy {
                        ui.add(
                            egui::ProgressBar::new(self.busy_progress)
                                .desired_width(180.0)
                                .animate(true),
                        );
                    }
                    ui.label(RichText::new(&self.status_text).color(t.header_fore_color));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button(
                            RichText::new("...").strong().color(t.header_fore_color),
                            |ui| {
                                if ui.button("Save Log / Report...").clicked() {
                                    ui.close_menu();
                                    let default_name = format!(
                                        "CleanmgrPlus-Report-{}.txt",
                                        local_timestamp_compact()
                                    );
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("Text Log", &["txt"])
                                        .set_file_name(&default_name)
                                        .save_file()
                                    {
                                        let _ = fs::write(&path, self.log_text.as_bytes());
                                    }
                                }
                                if ui.button("Clear Log").clicked() {
                                    ui.close_menu();
                                    self.log_text.clear();
                                }
                            },
                        );
                    });
                });
            });

        // Left Sidebar
        egui::SidePanel::left("sidebar")
            .exact_width(200.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(t.sidebar_color)
                    .inner_margin(egui::Margin::symmetric(10, 14)),
            )
            .show(ctx, |ui| {
                let total_selected = self.checked_built_in.len() + self.checked_scripts.len();
                let tab_selected = if self.showing_more_tab {
                    self.checked_scripts.len()
                } else {
                    self.checked_built_in.len()
                };

                if ui
                    .add_enabled(
                        !self.is_busy,
                        egui::Button::new(
                            RichText::new(format!("Cleanup ({})", total_selected))
                                .color(t.sidebar_fore_color),
                        )
                        .min_size(Vec2::new(180.0, 36.0)),
                    )
                    .clicked()
                {
                    let selected: Vec<Arc<dyn CleanupModule>> = self
                        .coordinator
                        .all_modules()
                        .into_iter()
                        .filter(|m| {
                            self.checked_built_in.contains(m.id())
                                || self.checked_scripts.contains(m.id())
                        })
                        .collect();
                    self.initiate_cleanup(ctx, selected);
                }

                ui.add_space(6.0);
                let preview_label = if self.is_busy { "Cancel" } else { "Preview" };
                if ui
                    .add(egui::Button::new(preview_label).min_size(Vec2::new(180.0, 36.0)))
                    .clicked()
                {
                    if self.is_busy {
                        self.cancel_flag
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                    } else {
                        self.start_preview_scan(ctx, None);
                    }
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.is_busy,
                            egui::Button::new(format!("Select ({})", tab_selected))
                                .min_size(Vec2::new(142.0, 36.0)),
                        )
                        .clicked()
                    {
                        let current_ids: Vec<String> = self
                            .current_modules()
                            .iter()
                            .filter(|m| !m.requires_confirmation())
                            .map(|m| m.id().to_string())
                            .collect();
                        let checks = if self.showing_more_tab {
                            &mut self.checked_scripts
                        } else {
                            &mut self.checked_built_in
                        };
                        if !checks.is_empty() {
                            checks.clear();
                        } else {
                            for id in current_ids {
                                checks.insert(id);
                            }
                        }
                    }

                    ui.add_enabled_ui(!self.is_busy, |ui| {
                        ui.menu_button("▾", |ui| {
                            if ui.button("Select Recommended (Default Safe)").clicked() {
                                ui.close_menu();
                                self.apply_selection_preset(false, false);
                            }
                            if ui
                                .button("Select Aggressive (All Non-Destructive Caches)")
                                .clicked()
                            {
                                ui.close_menu();
                                self.apply_selection_preset(true, false);
                            }
                            if ui.button("Deselect All").clicked() {
                                ui.close_menu();
                                self.apply_selection_preset(false, true);
                            }
                        });
                    });
                });

                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    let settings_label = if self.showing_settings {
                        "← Back to Cleaners"
                    } else {
                        "Settings"
                    };
                    if ui
                        .add_enabled(
                            !self.is_busy,
                            egui::Button::new(settings_label).min_size(Vec2::new(180.0, 36.0)),
                        )
                        .clicked()
                    {
                        self.showing_settings = !self.showing_settings;
                    }
                });
            });

        // Main Central Panel
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(t.back_color)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                if self.showing_settings {
                    self.render_settings_view(ctx, ui, &t);
                } else {
                    self.render_main_split_view(ctx, ui, &t);
                }
            });

        // Exclusions Modal
        if self.show_exclusions_modal {
            self.render_exclusions_modal(ctx);
        }

        // Confirmation / Elevation / Info Modals
        self.render_active_modal(ctx);
    }
}

impl CleanmgrApp {
    fn render_main_split_view(&mut self, ctx: &Context, ui: &mut egui::Ui, t: &UiTheme) {
        let avail = ui.available_size();
        let left_width = (avail.x * 0.43).clamp(320.0, 480.0);

        ui.horizontal_top(|ui| {
            // Left column: Filter + Item List
            ui.allocate_ui_with_layout(
                Vec2::new(left_width, avail.y),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Filter:");
                        ui.add(
                            TextEdit::singleline(&mut self.filter_text)
                                .desired_width(left_width - 90.0),
                        );
                        if ui.button("×").clicked() {
                            self.filter_text.clear();
                        }
                    });
                    ui.separator();

                    // Column headers
                    ui.horizontal(|ui| {
                        let name_hdr = match self.sort_col {
                            SortColumn::Name => {
                                if self.sort_desc {
                                    "Cleanup Target ▼"
                                } else {
                                    "Cleanup Target ▲"
                                }
                            }
                            _ => "Cleanup Target",
                        };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(name_hdr).strong())
                                    .min_size(Vec2::new(left_width - 105.0, 22.0))
                                    .frame(false),
                            )
                            .clicked()
                        {
                            if self.sort_col == SortColumn::Name {
                                self.sort_desc = !self.sort_desc;
                            } else {
                                self.sort_col = SortColumn::Name;
                                self.sort_desc = false;
                            }
                        }

                        let size_hdr = match self.sort_col {
                            SortColumn::Size => {
                                if self.sort_desc {
                                    "Size ▼"
                                } else {
                                    "Size ▲"
                                }
                            }
                            _ => "Size",
                        };
                        if ui
                            .add(egui::Button::new(RichText::new(size_hdr).strong()).frame(false))
                            .clicked()
                        {
                            if self.sort_col == SortColumn::Size {
                                self.sort_desc = !self.sort_desc;
                            } else {
                                self.sort_col = SortColumn::Size;
                                self.sort_desc = true;
                            }
                        }
                    });
                    ui.separator();

                    let filter_lower = self.filter_text.trim().to_ascii_lowercase();
                    let mut mods: Vec<Arc<dyn CleanupModule>> = self
                        .current_modules()
                        .iter()
                        .filter(|m| {
                            filter_lower.is_empty()
                                || m.title().to_ascii_lowercase().contains(&filter_lower)
                                || m.description()
                                    .to_ascii_lowercase()
                                    .contains(&filter_lower)
                        })
                        .cloned()
                        .collect();

                    match self.sort_col {
                        SortColumn::Name => mods.sort_by(|a, b| {
                            let cmp = a
                                .title()
                                .to_ascii_lowercase()
                                .cmp(&b.title().to_ascii_lowercase());
                            if self.sort_desc {
                                cmp.reverse()
                            } else {
                                cmp
                            }
                        }),
                        SortColumn::Size => mods.sort_by(|a, b| {
                            let ba = self
                                .scan_cache
                                .get(a.id())
                                .map(|s| s.estimated_bytes as i128)
                                .unwrap_or(-1);
                            let bb = self
                                .scan_cache
                                .get(b.id())
                                .map(|s| s.estimated_bytes as i128)
                                .unwrap_or(-1);
                            let cmp = ba.cmp(&bb);
                            if self.sort_desc {
                                cmp.reverse()
                            } else {
                                cmp
                            }
                        }),
                        SortColumn::None => {}
                    }

                    let mut single_preview: Option<Arc<dyn CleanupModule>> = None;
                    let mut single_clean: Option<Arc<dyn CleanupModule>> = None;
                    let mut reload_scripts = false;

                    ScrollArea::vertical()
                        .id_salt("items_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for m in &mods {
                                let id = m.id().to_string();
                                let mut checked = if self.showing_more_tab {
                                    self.checked_scripts.contains(&id)
                                } else {
                                    self.checked_built_in.contains(&id)
                                };
                                let is_selected = self.selected_module_id.as_deref() == Some(&id);

                                let mut label = m.title().to_string();
                                if m.requires_admin() && !self.is_admin {
                                    label.push_str(" [Admin]");
                                }
                                if m.requires_confirmation() {
                                    label.push_str(" [!]");
                                }

                                let size_text = if let Some(cached) = self.scan_cache.get(&id) {
                                    if cached.is_available {
                                        format_bytes(cached.estimated_bytes)
                                    } else {
                                        "N/A".to_string()
                                    }
                                } else {
                                    String::new()
                                };

                                let row = ui.horizontal(|ui| {
                                    if ui.checkbox(&mut checked, "").changed() {
                                        let set = if self.showing_more_tab {
                                            &mut self.checked_scripts
                                        } else {
                                            &mut self.checked_built_in
                                        };
                                        if checked {
                                            set.insert(id.clone());
                                        } else {
                                            set.remove(&id);
                                        }
                                    }
                                    let resp = ui.selectable_label(is_selected, &label);
                                    if resp.clicked() {
                                        self.selected_module_id = Some(id.clone());
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(size_text).color(t.muted_fore_color),
                                        );
                                    });
                                    resp
                                });

                                row.inner.context_menu(|ui| {
                                    if ui.button(format!("Preview '{}'", m.title())).clicked() {
                                        ui.close_menu();
                                        single_preview = Some(Arc::clone(m));
                                    }
                                    if ui.button(format!("Clean '{}'", m.title())).clicked() {
                                        ui.close_menu();
                                        single_clean = Some(Arc::clone(m));
                                    }
                                    if let Some(script_path) = m.script_path() {
                                        ui.separator();
                                        if ui.button("Edit Script (.csc) in Notepad").clicked() {
                                            ui.close_menu();
                                            let _ = Command::new("notepad.exe")
                                                .arg(script_path)
                                                .spawn();
                                        }
                                        if ui.button("Reload Scripts").clicked() {
                                            ui.close_menu();
                                            reload_scripts = true;
                                        }
                                    }
                                });
                            }
                        });

                    if reload_scripts {
                        let scripts_dir = self.data_dir.join("scripts");
                        self.coordinator.reload_scripts(&scripts_dir);
                    }
                    if let Some(m) = single_preview {
                        self.start_preview_scan(ctx, Some(vec![m]));
                    }
                    if let Some(m) = single_clean {
                        self.initiate_cleanup(ctx, vec![m]);
                    }
                },
            );

            ui.separator();

            // Right column: Description card + Log
            let right_width = ui.available_width();
            ui.allocate_ui_with_layout(
                Vec2::new(right_width, avail.y),
                Layout::top_down(Align::Min),
                |ui| {
                    if self.settings.show_description {
                        let selected_mod = self.selected_module_id.as_ref().and_then(|id| {
                            self.current_modules()
                                .iter()
                                .find(|m| m.id() == id)
                                .cloned()
                        });

                        egui::Frame::new()
                            .fill(t.card_back_color)
                            .inner_margin(egui::Margin::same(10))
                            .corner_radius(4.0)
                            .show(ui, |ui| {
                                ui.set_min_width(right_width - 20.0);
                                if let Some(ref m) = selected_mod {
                                    ui.label(
                                        RichText::new(m.title())
                                            .size(14.0)
                                            .strong()
                                            .color(t.card_fore_color),
                                    );
                                    let mut badges = vec![
                                        m.category().as_str().to_string(),
                                        format!("Risk: {}", m.risk().as_str()),
                                    ];
                                    if m.requires_admin() {
                                        badges.push("Requires Administrator".to_string());
                                    }
                                    if m.requires_confirmation() {
                                        badges.push("Confirmation Required".to_string());
                                    }
                                    ui.label(
                                        RichText::new(badges.join("  |  "))
                                            .size(11.0)
                                            .strong()
                                            .color(t.card_fore_color),
                                    );
                                    if !m.warning().trim().is_empty() {
                                        ui.label(
                                            RichText::new(format!("Warning: {}", m.warning()))
                                                .strong()
                                                .color(Color32::from_rgb(190, 65, 20)),
                                        );
                                    }
                                    let desc =
                                        self.locale.get_description(m.title(), m.description());
                                    ui.label(RichText::new(desc).color(t.card_fore_color));

                                    if m.id() == "win.component_store" {
                                        ui.checkbox(
                                            &mut self.reset_base_component_store,
                                            "Also run /ResetBase (makes installed updates permanent)",
                                        );
                                    } else if m.id() == "win.internet_history" {
                                        ui.checkbox(
                                            &mut self.settings.enable_ie_in_depth_cleanup,
                                            "Enable In-Depth cleanup (includes saved IE/WinINet passwords & cookies)",
                                        );
                                    } else if m.id() == "win.user_file_history" {
                                        ui.horizontal(|ui| {
                                            ui.label("Delete File History versions older than (days):");
                                            ui.add(
                                                egui::DragValue::new(
                                                    &mut self.settings.user_file_history_age,
                                                )
                                                .range(0..=3650),
                                            );
                                        });
                                    }
                                    if m.supports_revert() {
                                        if ui
                                            .link(
                                                RichText::new("Revert / Undo this system change")
                                                    .color(t.link_color),
                                            )
                                            .clicked()
                                        {
                                            if !self.is_admin {
                                                self.status_text = "Administrator privileges are required to revert this setting.".to_string();
                                            } else {
                                                let clean_ctx = self.build_context(false);
                                                let res = m.revert(&clean_ctx);
                                                let mut msg = res.details.join("\r\n");
                                                if !res.errors.is_empty() {
                                                    msg.push_str("\r\n");
                                                    msg.push_str(&res.errors.join("\r\n"));
                                                }
                                                self.log_text = msg;
                                            }
                                        }
                                    }
                                } else {
                                    ui.label(
                                        RichText::new("Select an item to inspect or clean.")
                                            .strong()
                                            .color(t.card_fore_color),
                                    );
                                }
                            });
                        ui.add_space(8.0);
                    }

                    ScrollArea::vertical()
                        .id_salt("log_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mut log_buf = self.log_text.as_str();
                            ui.add_sized(
                                ui.available_size(),
                                TextEdit::multiline(&mut log_buf)
                                    .font(FontId::monospace(12.0))
                                    .frame(false),
                            );
                        });
                },
            );
        });
    }

    fn render_settings_view(&mut self, ctx: &Context, ui: &mut egui::Ui, t: &UiTheme) {
        ScrollArea::vertical()
            .id_salt("settings_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.heading(RichText::new("Settings & Safety Controls").color(t.fore_color));
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    ui.label("Theme:");
                    let mut chosen = self.settings.ui_color_default.clone();
                    egui::ComboBox::from_id_salt("theme_combo")
                        .width(220.0)
                        .selected_text(&chosen)
                        .show_ui(ui, |ui| {
                            for name in &self.theme_order {
                                ui.selectable_value(&mut chosen, name.clone(), name);
                            }
                        });
                    if chosen != self.settings.ui_color_default {
                        if let Some(new_theme) = self.themes.get(&chosen).cloned() {
                            self.settings.ui_color_default = chosen;
                            self.active_theme = new_theme;
                            self.apply_egui_theme(ctx);
                        }
                    }
                });

                ui.add_space(8.0);
                ui.checkbox(
                    &mut self.settings.dry_run_mode,
                    "Dry-Run Simulation Mode (Cleanup logs actions without deleting anything)",
                );
                ui.checkbox(
                    &mut self.settings.run_always_in_elevated_mode,
                    "Always run Cleanmgr+ in Administrator mode (elevated UAC)",
                );
                ui.checkbox(
                    &mut self.settings.show_detailed_preview,
                    "Detailed preview logging (show sample file paths & commands)",
                );
                ui.checkbox(
                    &mut self.settings.show_description,
                    "Show item description panel",
                );
                ui.checkbox(
                    &mut self.settings.auto_preview_cleaner,
                    "Auto-preview when switching to '+ more' scripts tab",
                );
                ui.checkbox(
                    &mut self.settings.schedule_locked_temp_on_reboot,
                    "Schedule locked temporary files for deletion on next reboot (requires Admin)",
                );

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("Minimum age for Temporary Files before deletion (hours, 0 = all):");
                    ui.add(
                        egui::DragValue::new(&mut self.settings.temp_file_min_age_hours)
                            .range(0..=720),
                    );
                });

                ui.add_space(10.0);
                if ui.button("Manage Path & Pattern Exclusions...").clicked() {
                    self.excl_working_copy.set_rules(&self.settings.exclusions);
                    self.excl_input.clear();
                    self.excl_selected = None;
                    self.show_exclusions_modal = true;
                }

                ui.add_space(14.0);
                ui.separator();
                ui.add_space(8.0);

                ui.checkbox(
                    &mut self.settings.run_cleanmgr,
                    "Also launch classic Windows cleanmgr.exe after cleanup",
                );
                ui.indent("cleanmgr_indent", |ui| {
                    ui.checkbox(
                        &mut self.settings.automate_cleanmgr,
                        "Automate classic cleanmgr.exe with command-line args:",
                    );
                    ui.add(
                        TextEdit::singleline(&mut self.settings.command_line_param_cleanmgr)
                            .desired_width(360.0),
                    );
                });

                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.settings.run_custom_cleaner,
                    "Run custom external cleaner after cleanup:",
                );
                ui.indent("custom_indent", |ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.settings.custom_cleaner)
                            .desired_width(360.0),
                    );
                });

                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.settings.final_task,
                    "Run final task command after cleanup (e.g. shutdown /s):",
                );
                ui.indent("final_indent", |ui| {
                    ui.add(
                        TextEdit::singleline(&mut self.settings.final_task_arguments)
                            .desired_width(360.0),
                    );
                });
            });
    }

    fn render_exclusions_modal(&mut self, ctx: &Context) {
        let mut open = self.show_exclusions_modal;
        egui::Window::new("Cleanup Exclusions")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            .show(ctx, |ui| {
                ui.label("Files or folders matching these paths or wildcard patterns (*, ?) will never be scanned or deleted:");
                ui.add_space(6.0);

                let rules = self.excl_working_copy.rules();
                egui::Frame::new()
                    .stroke(Stroke::new(1.0, self.active_theme.border_color))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .max_height(190.0)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for r in &rules {
                                    let sel = self.excl_selected.as_deref() == Some(r.as_str());
                                    if ui.selectable_label(sel, r).clicked() {
                                        self.excl_selected = Some(r.clone());
                                    }
                                }
                            });
                    });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut self.excl_input).desired_width(320.0));
                    if ui.button("Folder...").clicked() {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            self.excl_input = folder.to_string_lossy().to_string();
                        }
                    }
                    if ui.button("Add").clicked() && !self.excl_input.trim().is_empty() {
                        self.excl_working_copy.add_rule(self.excl_input.trim());
                        self.excl_input.clear();
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Remove Selected").clicked() {
                        if let Some(ref sel) = self.excl_selected {
                            self.excl_working_copy.remove_rule(sel);
                            self.excl_selected = None;
                        }
                    }
                    if ui.button("Reset Defaults").clicked() {
                        self.excl_working_copy.load_defaults();
                        self.excl_selected = None;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            self.show_exclusions_modal = false;
                        }
                        if ui.button("OK").clicked() {
                            self.settings.exclusions = self.excl_working_copy.rules();
                            self.show_exclusions_modal = false;
                        }
                    });
                });
            });
        if !open {
            self.show_exclusions_modal = false;
        }
    }

    fn render_active_modal(&mut self, ctx: &Context) {
        let Some(action) = self.active_modal.take() else {
            return;
        };

        match action {
            ConfirmAction::CleanSelected(selected) => {
                let mut keep = true;
                egui::Window::new("Confirm Sensitive Cleanup")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(&self.modal_message);
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui.button("Yes, Proceed").clicked() {
                                keep = false;
                                self.check_elevation_and_run_clean(ctx, selected.clone());
                            }
                            if ui.button("Cancel").clicked() {
                                keep = false;
                            }
                        });
                    });
                if keep && self.active_modal.is_none() {
                    self.active_modal = Some(ConfirmAction::CleanSelected(selected));
                }
            }
            ConfirmAction::ElevationPrompt(selected) => {
                let mut keep = true;
                egui::Window::new("Administrator Privileges Recommended")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label(&self.modal_message);
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui.button("Restart as Admin").clicked() {
                                keep = false;
                                self.save_current_settings();
                                if try_restart_elevated(&[]) {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                            if ui.button("Continue Without Admin").clicked() {
                                keep = false;
                                self.start_clean_worker(ctx, selected.clone());
                            }
                            if ui.button("Cancel").clicked() {
                                keep = false;
                            }
                        });
                    });
                if keep {
                    self.active_modal = Some(ConfirmAction::ElevationPrompt(selected));
                }
            }
            ConfirmAction::CliHelp => {
                let mut keep = true;
                egui::Window::new("Command-Line Interface")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label("Supported Command-Line Parameters:\n\n/preview         Scan and write cleanmgrplus-cli.log without deleting\n/autoclean       Clean selected safe items automatically\n/dryrun          Simulate cleanup without deleting files\n/silent          Suppress console output\n/profile:<path>  Use a custom .ini profile\n/version         Print binary version and exit");
                        ui.add_space(10.0);
                        if ui.button("OK").clicked() {
                            keep = false;
                        }
                    });
                if keep {
                    self.active_modal = Some(ConfirmAction::CliHelp);
                }
            }
            ConfirmAction::About => {
                let mut keep = true;
                egui::Window::new("About Cleanmgr+ Modern (Rust)")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        ui.label("Cleanmgr+ (Clean-Room Modern Windows 11 Edition)\nRust Native 64-bit Rewrite (egui/eframe + Win32 API)\n\nFeatures parallel Win32 FindFirstFileEx scanning, junction-safe traversal, Windows 11 SystemTemp/Shader/winget/UWP/Driver Installer caches, full .csc scripting engine, and Dry-Run simulation.");
                        ui.add_space(10.0);
                        if ui.button("OK").clicked() {
                            keep = false;
                        }
                    });
                if keep {
                    self.active_modal = Some(ConfirmAction::About);
                }
            }
        }
    }
}

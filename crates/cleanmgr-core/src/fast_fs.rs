use std::path::Path;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_FILE_NOT_FOUND, ERROR_LOCK_VIOLATION, ERROR_PATH_NOT_FOUND,
    ERROR_SHARING_VIOLATION, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    DeleteFileW, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, GetFileAttributesW, MoveFileExW, RemoveDirectoryW, SetFileAttributesW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    FIND_FIRST_EX_LARGE_FETCH, INVALID_FILE_ATTRIBUTES, MOVEFILE_DELAY_UNTIL_REBOOT,
    WIN32_FIND_DATAW,
};

use crate::interop::{
    combine_file_size, expand_environment_strings, filetime_to_u64, from_wide_slice,
    local_app_data_dir, program_files_dir, program_files_x86_dir, roaming_app_data_dir,
    system_dir, to_wide_null, user_profile_dir, windows_dir,
};
use crate::models::{CleanupContext, ExclusionList};

const FILETIME_UNIX_DIFF: u64 = 116_444_736_000_000_000;

#[derive(Debug, Clone, Default)]
pub struct FileDeleteStats {
    pub matched_bytes: u64,
    pub matched_files: u64,
    pub matched_directories: u64,
    pub deleted_bytes: u64,
    pub deleted_files: u64,
    pub deleted_directories: u64,
    pub skipped_locked_bytes: u64,
    pub skipped_locked_files: u64,
    pub sample_paths: Vec<String>,
    pub errors: Vec<String>,
}

impl FileDeleteStats {
    pub fn merge_from(&mut self, other: &FileDeleteStats) {
        self.matched_bytes += other.matched_bytes;
        self.matched_files += other.matched_files;
        self.matched_directories += other.matched_directories;
        self.deleted_bytes += other.deleted_bytes;
        self.deleted_files += other.deleted_files;
        self.deleted_directories += other.deleted_directories;
        self.skipped_locked_bytes += other.skipped_locked_bytes;
        self.skipped_locked_files += other.skipped_locked_files;

        for p in &other.sample_paths {
            if self.sample_paths.len() >= 25 {
                break;
            }
            self.sample_paths.push(p.clone());
        }
        for e in &other.errors {
            if self.errors.len() >= 50 {
                break;
            }
            self.errors.push(e.clone());
        }
    }
}

pub fn expand_env_vars(input: &str) -> String {
    expand_environment_strings(input)
}

pub fn to_extended_path(path: &str) -> String {
    if path.trim().is_empty() {
        return path.to_string();
    }
    if path.starts_with(r"\\?\") {
        return path.to_string();
    }
    if let Some(rest) = path.strip_prefix(r"\\") {
        return format!(r"\\?\UNC\{}", rest);
    }
    format!(r"\\?\{}", path)
}

pub fn from_extended_path(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let lower = path.to_ascii_lowercase();
    if lower.starts_with(r"\\?\unc\") {
        return format!(r"\\{}", &path[8..]);
    }
    if lower.starts_with(r"\\?\") {
        return path[4..].to_string();
    }
    path.to_string()
}

pub fn is_protected_system_root(path: &str) -> bool {
    if path.trim().is_empty() {
        return true;
    }
    let clean_owned = from_extended_path(path).replace('/', "\\");
    let clean = clean_owned.trim_end_matches('\\');
    let bytes = clean.as_bytes();
    if bytes.len() <= 3 && bytes.len() >= 2 && bytes[1] == b':' {
        return true;
    }

    let win_dir = windows_dir().trim_end_matches('\\').to_string();
    let sys_dir = system_dir().trim_end_matches('\\').to_string();
    let prog_files = program_files_dir().trim_end_matches('\\').to_string();
    let prog_files_x86 = program_files_x86_dir().trim_end_matches('\\').to_string();
    let user_profile = user_profile_dir().trim_end_matches('\\').to_string();
    let app_data = roaming_app_data_dir().trim_end_matches('\\').to_string();
    let local_app_data = local_app_data_dir().trim_end_matches('\\').to_string();
    let win_sxs = format!(r"{}\WinSxS", win_dir);
    let system32 = format!(r"{}\System32", win_dir);

    let protected = [
        &win_dir,
        &sys_dir,
        &prog_files,
        &prog_files_x86,
        &user_profile,
        &app_data,
        &local_app_data,
        &win_sxs,
        &system32,
    ];

    for p in protected {
        if !p.is_empty() && clean.eq_ignore_ascii_case(p) {
            return true;
        }
    }

    let clean_lower = clean.to_ascii_lowercase();
    let winsxs_prefix = format!(r"{}\", win_sxs.to_ascii_lowercase());
    if clean_lower.starts_with(&winsxs_prefix) {
        return true;
    }

    false
}

pub fn directory_exists_no_reparse(path: &str) -> bool {
    if path.trim().is_empty() {
        return false;
    }
    let clean_owned = from_extended_path(path);
    let clean = clean_owned.trim_end_matches('\\');
    let ext = to_extended_path(clean);
    let wide = to_wide_null(&ext);
    let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return false;
    }
    (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 && (attrs & FILE_ATTRIBUTE_REPARSE_POINT) == 0
}

pub fn file_exists_extended(path: &str) -> bool {
    if path.trim().is_empty() {
        return false;
    }
    let ext = to_extended_path(path);
    let wide = to_wide_null(&ext);
    let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
    attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_DIRECTORY) == 0
}

pub fn file_size_extended(path: &str) -> Option<u64> {
    let ext = to_extended_path(path);
    let wide = to_wide_null(&ext);
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let h = unsafe {
        FindFirstFileExW(
            wide.as_ptr(),
            FindExInfoBasic,
            &mut data as *mut _ as *mut core::ffi::c_void,
            FindExSearchNameMatch,
            std::ptr::null(),
            0,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return None;
    }
    unsafe {
        FindClose(h);
    }
    if (data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0 {
        return None;
    }
    Some(combine_file_size(data.nFileSizeHigh, data.nFileSizeLow))
}

pub fn expand_directory_pattern(pattern_path: &str) -> Vec<String> {
    let mut results = Vec::new();
    if pattern_path.trim().is_empty() {
        return results;
    }

    let expanded_owned = expand_env_vars(pattern_path).replace('/', "\\");
    let expanded = expanded_owned.trim_end_matches('\\');
    if !expanded.contains('*') && !expanded.contains('?') {
        if directory_exists_no_reparse(expanded) {
            results.push(expanded.to_string());
        }
        return results;
    }

    let root = match split_windows_root(expanded) {
        Some(r) => r,
        None => return results,
    };
    let remainder = &expanded[root.len()..];
    let segments: Vec<&str> = remainder
        .split('\\')
        .filter(|s| !s.is_empty())
        .collect();

    let mut current_dirs = vec![root.trim_end_matches('\\').to_string()];
    for seg in segments {
        let mut next_dirs = Vec::new();
        let has_wildcard = seg.contains('*') || seg.contains('?');
        for parent in &current_dirs {
            if !has_wildcard {
                let candidate = format!(r"{}\{}", parent, seg);
                if directory_exists_no_reparse(&candidate) {
                    next_dirs.push(candidate);
                }
            } else {
                let mut subs = enumerate_immediate_subdirectories(parent, seg);
                next_dirs.append(&mut subs);
            }
        }
        current_dirs = next_dirs;
        if current_dirs.is_empty() {
            break;
        }
    }

    results.extend(current_dirs);
    results
}

fn split_windows_root(path: &str) -> Option<&str> {
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[1] == b':' && bytes[2] == b'\\' {
        return Some(&path[..3]);
    }
    if bytes.len() >= 2 && bytes[1] == b':' {
        return Some(&path[..2]);
    }
    if path.starts_with(r"\\") {
        // UNC \\server\share\
        let rest = &path[2..];
        let mut slash_count = 0;
        for (idx, ch) in rest.char_indices() {
            if ch == '\\' {
                slash_count += 1;
                if slash_count == 2 {
                    return Some(&path[..2 + idx + 1]);
                }
            }
        }
        return Some(path);
    }
    None
}

fn enumerate_immediate_subdirectories(parent_dir: &str, wildcard: &str) -> Vec<String> {
    let mut matches = Vec::new();
    let search = to_extended_path(&format!(r"{}\{}", parent_dir.trim_end_matches('\\'), wildcard));
    let wide = to_wide_null(&search);
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let h_find = unsafe {
        FindFirstFileExW(
            wide.as_ptr(),
            FindExInfoBasic,
            &mut data as *mut _ as *mut core::ffi::c_void,
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if h_find == INVALID_HANDLE_VALUE {
        return matches;
    }

    loop {
        let name = from_wide_slice(&data.cFileName);
        if name != "." && name != ".." {
            let is_dir = (data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
            let is_reparse = (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
            if is_dir && !is_reparse {
                matches.push(format!(r"{}\{}", parent_dir.trim_end_matches('\\'), name));
            }
        }
        let next = unsafe { FindNextFileW(h_find, &mut data) };
        if next == 0 {
            break;
        }
    }

    unsafe {
        FindClose(h_find);
    }
    matches
}

pub fn process_directory(
    directory_path: &str,
    delete_files_and_dirs: bool,
    delete_root_directory_itself: bool,
    ctx: &CleanupContext,
    file_pattern: &str,
    min_age_hours: u32,
) -> FileDeleteStats {
    process_directory_ex(
        directory_path,
        delete_files_and_dirs,
        delete_root_directory_itself,
        ctx,
        file_pattern,
        min_age_hours,
        false,
    )
}

pub fn process_directory_ex(
    directory_path: &str,
    delete_files_and_dirs: bool,
    delete_root_directory_itself: bool,
    ctx: &CleanupContext,
    file_pattern: &str,
    min_age_hours: u32,
    remove_reparse_links_self_only: bool,
) -> FileDeleteStats {
    let mut stats = FileDeleteStats::default();
    if directory_path.trim().is_empty() {
        return stats;
    }

    let expanded = expand_env_vars(directory_path);
    let clean_owned = from_extended_path(&expanded).replace('/', "\\");
    let clean_root = clean_owned.trim_end_matches('\\');

    if is_protected_system_root(clean_root) {
        stats
            .errors
            .push(format!("Blocked protected system directory: {}", clean_root));
        return stats;
    }

    if !directory_exists_no_reparse(clean_root) {
        return stats;
    }

    if ctx.exclusions.is_excluded(clean_root) {
        return stats;
    }

    let cutoff_ft = compute_cutoff_filetime(min_age_hours);
    let pat = if file_pattern.trim().is_empty() {
        "*"
    } else {
        file_pattern
    };

    walk_directory_internal(
        clean_root,
        delete_files_and_dirs,
        delete_root_directory_itself,
        true,
        ctx,
        pat,
        cutoff_ft,
        remove_reparse_links_self_only,
        &mut stats,
    );

    stats
}

pub fn process_file_pattern(
    path_with_pattern: &str,
    recursive: bool,
    delete_files: bool,
    ctx: &CleanupContext,
    min_age_hours: u32,
) -> FileDeleteStats {
    let mut stats = FileDeleteStats::default();
    if path_with_pattern.trim().is_empty() {
        return stats;
    }

    let expanded = expand_env_vars(path_with_pattern).replace('/', "\\");
    let p = Path::new(&expanded);
    let dir_part = p
        .parent()
        .map(|d| d.to_string_lossy().to_string())
        .unwrap_or_default();
    let file_pattern = p
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| "*".to_string());

    if dir_part.trim().is_empty() {
        return stats;
    }
    let pat = if file_pattern.trim().is_empty() {
        "*"
    } else {
        &file_pattern
    };

    let dirs = expand_directory_pattern(&dir_part);
    let cutoff_ft = compute_cutoff_filetime(min_age_hours);

    for d in dirs {
        if ctx.is_cancelled() {
            break;
        }
        if is_protected_system_root(&d) || ctx.exclusions.is_excluded(&d) {
            continue;
        }
        walk_directory_internal(
            &d,
            delete_files,
            false,
            recursive,
            ctx,
            pat,
            cutoff_ft,
            false,
            &mut stats,
        );
    }

    stats
}

fn compute_cutoff_filetime(min_age_hours: u32) -> u64 {
    if min_age_hours == 0 {
        return u64::MAX;
    }
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let cutoff_secs = now_secs.saturating_sub(min_age_hours as u64 * 3600);
    cutoff_secs * 10_000_000 + FILETIME_UNIX_DIFF
}

#[allow(clippy::too_many_arguments)]
fn walk_directory_internal(
    dir: &str,
    delete_mode: bool,
    delete_self_when_empty: bool,
    recursive: bool,
    ctx: &CleanupContext,
    file_pattern: &str,
    min_write_cutoff_ft: u64,
    remove_reparse_links_self_only: bool,
    stats: &mut FileDeleteStats,
) -> bool {
    if ctx.is_cancelled() || ctx.exclusions.is_excluded(dir) {
        return false;
    }

    let mut all_children_removed_or_empty = true;
    let search = to_extended_path(&format!(r"{}\*", dir.trim_end_matches('\\')));
    let wide_search = to_wide_null(&search);
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };

    let h_find = unsafe {
        FindFirstFileExW(
            wide_search.as_ptr(),
            FindExInfoBasic,
            &mut data as *mut _ as *mut core::ffi::c_void,
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    if h_find == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        if err != ERROR_FILE_NOT_FOUND && err != ERROR_PATH_NOT_FOUND && stats.errors.len() < 50 {
            stats
                .errors
                .push(format!("Cannot access {} (Win32 {})", dir, err));
        }
        return false;
    }

    let mut sub_dirs = Vec::new();
    let is_wildcard_all = file_pattern == "*" || file_pattern == "*.*";

    loop {
        if ctx.is_cancelled() {
            all_children_removed_or_empty = false;
            break;
        }

        let name = from_wide_slice(&data.cFileName);
        if name != "." && name != ".." {
            let child_path = format!(r"{}\{}", dir.trim_end_matches('\\'), name);
            let is_dir = (data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
            let is_reparse = (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0;

            if is_reparse {
                if is_dir && remove_reparse_links_self_only && delete_mode && !ctx.dry_run {
                    let ext_child = to_extended_path(&child_path);
                    let wide_child = to_wide_null(&ext_child);
                    if unsafe { RemoveDirectoryW(wide_child.as_ptr()) } == 0 {
                        all_children_removed_or_empty = false;
                    }
                } else {
                    all_children_removed_or_empty = false;
                }
            } else if is_dir {
                if recursive {
                    sub_dirs.push(child_path);
                } else {
                    all_children_removed_or_empty = false;
                }
            } else if !is_wildcard_all && !ExclusionList::wildcard_match(&name, file_pattern) {
                all_children_removed_or_empty = false;
            } else if ctx.exclusions.is_excluded(&child_path) {
                all_children_removed_or_empty = false;
            } else if min_write_cutoff_ft < u64::MAX
                && filetime_to_u64(&data.ftLastWriteTime) > min_write_cutoff_ft
            {
                all_children_removed_or_empty = false;
            } else {
                let size = combine_file_size(data.nFileSizeHigh, data.nFileSizeLow);
                stats.matched_files += 1;
                stats.matched_bytes += size;
                if stats.sample_paths.len() < 25 {
                    stats.sample_paths.push(child_path.clone());
                }

                if delete_mode && !ctx.dry_run {
                    match try_delete_file_with_retry(&child_path, data.dwFileAttributes) {
                        Ok(()) => {
                            stats.deleted_files += 1;
                            stats.deleted_bytes += size;
                        }
                        Err(del_err) => {
                            all_children_removed_or_empty = false;
                            stats.skipped_locked_files += 1;
                            stats.skipped_locked_bytes += size;

                            if ctx.schedule_locked_temp_on_reboot && ctx.is_elevated {
                                let ext = to_extended_path(&child_path);
                                let wide_ext = to_wide_null(&ext);
                                unsafe {
                                    MoveFileExW(
                                        wide_ext.as_ptr(),
                                        std::ptr::null(),
                                        MOVEFILE_DELAY_UNTIL_REBOOT,
                                    );
                                }
                            }

                            if stats.errors.len() < 50
                                && del_err != ERROR_SHARING_VIOLATION
                                && del_err != ERROR_LOCK_VIOLATION
                            {
                                stats
                                    .errors
                                    .push(format!("Skipped {} (Win32 {})", child_path, del_err));
                            }
                        }
                    }
                }
            }
        }

        if unsafe { FindNextFileW(h_find, &mut data) } == 0 {
            break;
        }
    }

    unsafe {
        FindClose(h_find);
    }

    for sub in sub_dirs {
        let sub_removed = walk_directory_internal(
            &sub,
            delete_mode,
            true,
            true,
            ctx,
            file_pattern,
            min_write_cutoff_ft,
            remove_reparse_links_self_only,
            stats,
        );
        if !sub_removed {
            all_children_removed_or_empty = false;
        }
    }

    if delete_self_when_empty {
        stats.matched_directories += 1;
        if delete_mode && !ctx.dry_run && all_children_removed_or_empty {
            let ext_dir = to_extended_path(dir);
            let wide_dir = to_wide_null(&ext_dir);
            if unsafe { RemoveDirectoryW(wide_dir.as_ptr()) } != 0 {
                stats.deleted_directories += 1;
                return true;
            }
            unsafe {
                SetFileAttributesW(wide_dir.as_ptr(), FILE_ATTRIBUTE_DIRECTORY);
            }
            if unsafe { RemoveDirectoryW(wide_dir.as_ptr()) } != 0 {
                stats.deleted_directories += 1;
                return true;
            }
            return false;
        }
    }

    all_children_removed_or_empty
}

fn try_delete_file_with_retry(path: &str, attributes: u32) -> Result<(), u32> {
    let ext = to_extended_path(path);
    let wide = to_wide_null(&ext);
    if (attributes & FILE_ATTRIBUTE_READONLY) != 0 {
        unsafe {
            SetFileAttributesW(wide.as_ptr(), attributes & !FILE_ATTRIBUTE_READONLY);
        }
    }

    if unsafe { DeleteFileW(wide.as_ptr()) } != 0 {
        return Ok(());
    }

    let mut last_err = unsafe { GetLastError() };
    if last_err == ERROR_FILE_NOT_FOUND || last_err == ERROR_PATH_NOT_FOUND {
        return Ok(());
    }

    if last_err == ERROR_SHARING_VIOLATION || last_err == ERROR_LOCK_VIOLATION {
        thread::sleep(Duration::from_millis(15));
        if unsafe { DeleteFileW(wide.as_ptr()) } != 0 {
            return Ok(());
        }
        last_err = unsafe { GetLastError() };
    }

    Err(last_err)
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut idx = 0usize;
    while value >= 1024.0 && idx < UNITS.len() - 1 {
        value /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} B", bytes)
    } else {
        format!("{:.2} {}", value, UNITS[idx])
    }
}

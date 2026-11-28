use std::fs::{self, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use cleanmgr_core::built_in::create_all_built_in_modules;
use cleanmgr_core::coordinator::CleanupCoordinator;
use cleanmgr_core::fast_fs::{
    format_bytes, is_protected_system_root, process_directory_ex, to_extended_path,
};
use cleanmgr_core::ini::IniFile;
use cleanmgr_core::interop::{
    is_process_elevated, local_app_data_dir, parse_registry_hive, registry_delete_tree,
    registry_key_exists, system_dir, windows_dir,
};
use cleanmgr_core::models::{AppSettings, CleanupContext, CleanupModule, ExclusionList};
use cleanmgr_core::script_engine::ScriptCleanupModule;
use cleanmgr_core::service::normalize_sysnative_path;

use windows_sys::Win32::Storage::FileSystem::{
    GetFileAttributesW, FILE_ATTRIBUTE_REPARSE_POINT, INVALID_FILE_ATTRIBUTES,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE,
};

struct Sandbox {
    path: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("CmpRsTest_{}_{}", name, nanos));
        fs::create_dir_all(&dir).unwrap();
        Self { path: dir }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if self.path.exists() {
            if let Ok(entries) = fs::read_dir(&self.path) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    let wide: Vec<u16> = p
                        .as_os_str()
                        .encode_wide()
                        .chain(Some(0))
                        .collect();
                    let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
                    if attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                        let _ = fs::remove_dir(&p);
                    }
                }
            }
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[test]
fn test_ini_file_unicode_round_trip() {
    let sb = Sandbox::new("Ini");
    let path = sb.path().join("test.ini");

    let mut ini = IniFile::new();
    ini.set("frmMain", "lblClean", "Bereinigen üöäÜÖÄß");
    ini.set("Settings", "DryRunMode", "1");
    ini.save(&path).unwrap();

    let loaded = IniFile::load(&path);
    assert_eq!(
        loaded.get("frmMain", "lblClean", ""),
        "Bereinigen üöäÜÖÄß"
    );
    assert!(loaded.get_bool("Settings", "DryRunMode", false));
}

#[test]
fn test_exclusions_wildcards_and_prefix() {
    let list = ExclusionList::new();
    list.set_rules([
        r"C:\Users\Test\KeepFolder",
        r"*\*.keep",
        r"*\node_modules\*",
    ]);

    assert!(list.is_excluded(r"C:\Users\Test\KeepFolder\file.txt"));
    assert!(list.is_excluded(r"\\?\C:\Temp\foo.keep"));
    assert!(list.is_excluded(r"C:\Work\proj\node_modules\pkg.json"));
    assert!(!list.is_excluded(r"C:\Temp\delete_me.tmp"));
}

#[test]
fn test_protected_roots_blocked() {
    assert!(is_protected_system_root(r"C:\"));
    assert!(is_protected_system_root(&windows_dir()));
    assert!(is_protected_system_root(&system_dir()));
    assert!(is_protected_system_root(&format!(
        r"{}\WinSxS\Backup",
        windows_dir()
    )));
    assert!(!is_protected_system_root(
        &std::env::temp_dir()
            .join("SafeSubfolder")
            .to_string_lossy()
    ));
}

#[test]
fn test_junction_reparse_not_traversed() {
    let sandbox = Sandbox::new("Junction");
    let protected_target = Sandbox::new("JunctionTarget");

    let secret_file = protected_target.path().join("keep_me.txt");
    fs::write(&secret_file, "important").unwrap();

    let junction_path = sandbox.path().join("linked_dir");
    let normal_file = sandbox.path().join("junk.tmp");
    fs::write(&normal_file, "trash").unwrap();

    let status = Command::new("cmd.exe")
        .raw_arg(format!(
            r#"/c mklink /J "{}" "{}""#,
            junction_path.display(),
            protected_target.path().display()
        ))
        .status()
        .unwrap();
    assert!(status.success() && junction_path.exists());

    let ctx = CleanupContext::default();
    let st = process_directory_ex(
        &sandbox.path().to_string_lossy(),
        true,
        false,
        &ctx,
        "*",
        0,
        false,
    );

    assert!(!normal_file.exists(), "Normal junk file should be deleted");
    assert!(
        secret_file.exists(),
        "File inside junction target MUST NOT be deleted!"
    );
    assert_eq!(st.deleted_files, 1);
}

#[test]
fn test_locked_file_accurate_accounting() {
    let sandbox = Sandbox::new("Locked");
    let unlocked = sandbox.path().join("unlocked.tmp");
    let locked = sandbox.path().join("locked.tmp");
    fs::write(&unlocked, vec![0u8; 1234]).unwrap();
    fs::write(&locked, vec![0u8; 5678]).unwrap();

    let ctx = CleanupContext::default();
    let st = {
        let _lock = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();
        process_directory_ex(
            &sandbox.path().to_string_lossy(),
            true,
            false,
            &ctx,
            "*",
            0,
            false,
        )
    };

    assert!(!unlocked.exists());
    assert!(locked.exists());
    assert_eq!(st.deleted_files, 1);
    assert_eq!(st.deleted_bytes, 1234);
    assert_eq!(st.skipped_locked_files, 1);
    assert_eq!(st.skipped_locked_bytes, 5678);
}

#[test]
fn test_minimum_age_filter() {
    let sandbox = Sandbox::new("Age");
    let old_file = sandbox.path().join("old.tmp");
    let new_file = sandbox.path().join("new.tmp");
    fs::write(&old_file, "old").unwrap();
    fs::write(&new_file, "new").unwrap();

    // Backdate old_file by 48 hours via PowerShell or Win32 SetFileTime
    let f = OpenOptions::new().write(true).open(&old_file).unwrap();
    let old_time = std::time::SystemTime::now() - std::time::Duration::from_secs(48 * 3600);
    f.set_modified(old_time).unwrap();
    drop(f);

    let ctx = CleanupContext::default();
    let st = process_directory_ex(
        &sandbox.path().to_string_lossy(),
        true,
        false,
        &ctx,
        "*",
        24,
        false,
    );

    assert!(!old_file.exists(), "Old file (>24h) should be deleted");
    assert!(new_file.exists(), "Recent file (<24h) should be preserved");
    assert_eq!(st.deleted_files, 1);
}

#[test]
fn test_long_path_over_260_chars() {
    let sandbox = Sandbox::new("LongPath");
    let mut deep = sandbox.path().to_path_buf();
    for i in 0..12 {
        deep = deep.join(format!("SubDirectorySegment_{:02}_PaddingName", i));
    }
    let ext_deep = to_extended_path(&deep.to_string_lossy());
    fs::create_dir_all(&ext_deep).unwrap();
    let long_file = format!(r"{}\longfile.tmp", ext_deep);
    assert!(long_file.len() > 265);
    fs::write(&long_file, "longpathdata").unwrap();

    let ctx = CleanupContext::default();
    let st = process_directory_ex(
        &sandbox.path().to_string_lossy(),
        true,
        false,
        &ctx,
        "*",
        0,
        false,
    );
    assert_eq!(st.deleted_files, 1);
    assert!(!Path::new(&long_file).exists());
}

#[test]
fn test_reparse_self_unlink_preserves_target() {
    let sandbox = Sandbox::new("WinOldSim");
    let protected_target = Sandbox::new("WinOldTarget");

    let target_file = protected_target.path().join("real_user_data.txt");
    fs::write(&target_file, "do not touch").unwrap();

    let nested_root = sandbox.path().join("Windows.old");
    fs::create_dir_all(&nested_root).unwrap();
    fs::write(nested_root.join("old.sys"), "old").unwrap();
    let junction_path = nested_root.join("AppDataLink");

    let status = Command::new("cmd.exe")
        .raw_arg(format!(
            r#"/c mklink /J "{}" "{}""#,
            junction_path.display(),
            protected_target.path().display()
        ))
        .status()
        .unwrap();
    assert!(status.success() && junction_path.exists());

    let ctx = CleanupContext::default();
    let _st = process_directory_ex(
        &nested_root.to_string_lossy(),
        true,
        true,
        &ctx,
        "*",
        0,
        true,
    );

    assert!(
        !nested_root.exists(),
        "Windows.old simulation root should be removed when unlinking junction self-only"
    );
    assert!(
        target_file.exists(),
        "Target file behind junction MUST remain untouched!"
    );
}

#[test]
fn test_empty_exclusions_persist() {
    let sandbox = Sandbox::new("EmptyExcl");
    let ini_path = sandbox.path().join("cleanmgr+.ini");
    let mut s = AppSettings::default();
    s.exclusions = Vec::new();
    let built_in = create_all_built_in_modules();

    CleanupCoordinator::save_settings(&ini_path, &s, &built_in, &[]).unwrap();
    let loaded = CleanupCoordinator::load_settings(&ini_path, &built_in, &[]);
    assert_eq!(loaded.exclusions.len(), 0);
}

#[test]
fn test_script_dry_run_zero_mutation_and_exec() {
    let sandbox = Sandbox::new("Script");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let reg_sub_key = format!(r"Software\CleanmgrPlusRsTest_{}", nanos);

    struct RegCleanup(String);
    impl Drop for RegCleanup {
        fn drop(&mut self) {
            let _ = registry_delete_tree(HKEY_CURRENT_USER, &self.0);
        }
    }
    let _guard = RegCleanup(reg_sub_key.clone());

    let cache_dir = sandbox.path().join("Cache");
    fs::create_dir_all(&cache_dir).unwrap();
    let f1 = cache_dir.join("a.tmp");
    fs::write(&f1, vec![0u8; 512]).unwrap();

    // Create HKCU test key
    let wide: Vec<u16> = reg_sub_key.encode_utf16().chain(Some(0)).collect();
    let mut hkey = std::ptr::null_mut();
    let st = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wide.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(st, 0);
    unsafe {
        RegCloseKey(hkey);
    }
    assert!(registry_key_exists(HKEY_CURRENT_USER, &reg_sub_key));

    let csc_path = sandbox.path().join("TestScript.csc");
    let csc = format!(
        "[Info]\r\nTitle=Test Script\r\nDescription=Unit test script\r\n[Variables]\r\nTargetDir={}\r\n[Files]\r\nFile1=Detect|$TargetDir$\r\nFile2=DeleteFile|$TargetDir$\\*.tmp|RECURSE\r\nFile3=DeleteRegKey|HKCU\\{}\r\n",
        cache_dir.display(),
        reg_sub_key
    );
    fs::write(&csc_path, csc).unwrap();

    let mod_ = ScriptCleanupModule::load_from_file(&csc_path).unwrap();

    // 1. Dry-run must not delete anything
    let mut dry_ctx = CleanupContext::default();
    dry_ctx.dry_run = true;
    let dry_res = mod_.clean(&dry_ctx);
    assert!(dry_res.was_dry_run);
    assert_eq!(dry_res.freed_bytes, 512);
    assert_eq!(dry_res.deleted_files, 1);
    assert!(f1.exists());
    assert!(registry_key_exists(HKEY_CURRENT_USER, &reg_sub_key));

    // 2. Live clean removes both file and registry key
    let live_ctx = CleanupContext::default();
    let live_res = mod_.clean(&live_ctx);
    assert!(live_res.success);
    assert_eq!(live_res.freed_bytes, 512);
    assert!(!f1.exists());
    assert!(!registry_key_exists(HKEY_CURRENT_USER, &reg_sub_key));
}

#[test]
fn test_wildcard_profiles_and_sysnative() {
    let norm = normalize_sysnative_path(r"%WinDir%\SysNative\vssadmin.exe");
    if cfg!(target_pointer_width = "64") {
        assert!(norm.to_ascii_lowercase().contains(r"\system32\"));
    }

    let sandbox = Sandbox::new("Profiles");
    let p1 = sandbox
        .path()
        .join(r"User Data\Profile 1\Cache\Cache_Data");
    let p2 = sandbox
        .path()
        .join(r"User Data\Profile 2\Cache\Cache_Data");
    fs::create_dir_all(&p1).unwrap();
    fs::create_dir_all(&p2).unwrap();
    fs::write(p1.join("data_0"), vec![0u8; 100]).unwrap();
    fs::write(p2.join("data_1"), vec![0u8; 250]).unwrap();

    let csc_path = sandbox.path().join("MultiProfile.csc");
    fs::write(
        &csc_path,
        format!(
            "[Info]\r\nTitle=MultiProfile\r\n[Files]\r\nFile1=DeleteDir|{}\\User Data\\Profile *\\Cache\\Cache_Data\r\n",
            sandbox.path().display()
        ),
    )
    .unwrap();

    let mod_ = ScriptCleanupModule::load_from_file(&csc_path).unwrap();
    let scan = mod_.scan(&CleanupContext::default());
    assert_eq!(scan.file_count, 2);
    assert_eq!(scan.estimated_bytes, 350);
}

#[test]
fn test_live_read_only_scan_all_modules_and_scripts() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let scripts_dir = manifest_dir
        .join("..")
        .join("..")
        .join("data")
        .join("scripts");
    assert!(
        scripts_dir.exists(),
        "Scripts dir not found at {}",
        scripts_dir.display()
    );

    let mut coord = CleanupCoordinator::new();
    coord.initialize(&scripts_dir);

    assert!(coord.built_in_modules().len() >= 37);
    assert!(coord.script_modules().len() >= 22);

    let mut ctx = CleanupContext::default();
    ctx.dry_run = true;
    ctx.is_elevated = is_process_elevated();
    ctx.exclusions.load_defaults();

    let all = coord.all_modules();
    let results = coord.scan_parallel::<fn(_)>(
        &all,
        &ctx,
        None,
    );
    assert_eq!(results.len(), all.len());

    let total_found: u64 = results.iter().map(|r| r.estimated_bytes).sum();
    println!(
        "Live read-only scan across {} modules completed: {} reclaimable detected.",
        results.len(),
        format_bytes(total_found)
    );
    assert!(!local_app_data_dir().is_empty());
    assert!(parse_registry_hive(r"HKCU\Software").is_some());
    assert!(!AtomicBool::new(false).load(std::sync::atomic::Ordering::Relaxed));
}

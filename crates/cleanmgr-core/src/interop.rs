use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;

use windows_sys::Win32::Foundation::{
    CloseHandle, FreeLibrary, FILETIME, HANDLE, HMODULE, MAX_PATH, S_OK,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, CountClipboardFormats, EmptyClipboard, OpenClipboard,
};
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteTreeW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW,
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_CONFIG, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    HKEY_USERS, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY, KEY_WRITE,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_LocalAppDataLow, FOLDERID_ProgramData, FOLDERID_ProgramFiles,
    FOLDERID_ProgramFilesX86, FOLDERID_Profile, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT,
    SHEmptyRecycleBinW, SHGetKnownFolderPath, SHQueryRecycleBinW, SHERB_NOCONFIRMATION,
    SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHQUERYRBINFO,
};

pub fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn from_wide_slice(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

pub fn filetime_to_u64(ft: &FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub fn combine_file_size(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | (low as u64)
}

pub fn expand_environment_strings(input: &str) -> String {
    if !input.contains('%') {
        return input.to_string();
    }
    let wide = to_wide_null(input);
    unsafe {
        let needed = ExpandEnvironmentStringsW(wide.as_ptr(), ptr::null_mut(), 0);
        if needed == 0 {
            return input.to_string();
        }
        let mut buf = vec![0u16; needed as usize];
        let written = ExpandEnvironmentStringsW(wide.as_ptr(), buf.as_mut_ptr(), needed);
        if written == 0 {
            return input.to_string();
        }
        from_wide_slice(&buf)
    }
}

pub fn windows_dir() -> String {
    let mut buf = vec![0u16; MAX_PATH as usize + 1];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len > 0 {
        from_wide_slice(&buf[..len as usize])
    } else {
        std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string())
    }
}

pub fn system_dir() -> String {
    let mut buf = vec![0u16; MAX_PATH as usize + 1];
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len > 0 {
        from_wide_slice(&buf[..len as usize])
    } else {
        format!(r"{}\System32", windows_dir().trim_end_matches('\\'))
    }
}

fn known_folder(id: &windows_sys::core::GUID) -> Option<String> {
    unsafe {
        let mut raw_ptr: *mut u16 = ptr::null_mut();
        let hr = SHGetKnownFolderPath(id as *const _, KF_FLAG_DEFAULT as u32, 0 as HANDLE, &mut raw_ptr);
        if hr == S_OK && !raw_ptr.is_null() {
            let mut len = 0usize;
            while *raw_ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(raw_ptr, len);
            let s = String::from_utf16_lossy(slice);
            CoTaskMemFree(raw_ptr as *const _);
            Some(s)
        } else {
            if !raw_ptr.is_null() {
                CoTaskMemFree(raw_ptr as *const _);
            }
            None
        }
    }
}

pub fn local_app_data_dir() -> String {
    known_folder(&FOLDERID_LocalAppData)
        .or_else(|| std::env::var("LOCALAPPDATA").ok())
        .unwrap_or_default()
}

pub fn local_app_data_low_dir() -> String {
    known_folder(&FOLDERID_LocalAppDataLow).unwrap_or_else(|| {
        let profile = user_profile_dir();
        if profile.is_empty() {
            String::new()
        } else {
            format!(r"{}\AppData\LocalLow", profile.trim_end_matches('\\'))
        }
    })
}

pub fn roaming_app_data_dir() -> String {
    known_folder(&FOLDERID_RoamingAppData)
        .or_else(|| std::env::var("APPDATA").ok())
        .unwrap_or_default()
}

pub fn program_data_dir() -> String {
    known_folder(&FOLDERID_ProgramData)
        .or_else(|| std::env::var("ProgramData").ok())
        .unwrap_or_default()
}

pub fn program_files_dir() -> String {
    known_folder(&FOLDERID_ProgramFiles)
        .or_else(|| std::env::var("ProgramFiles").ok())
        .unwrap_or_default()
}

pub fn program_files_x86_dir() -> String {
    known_folder(&FOLDERID_ProgramFilesX86)
        .or_else(|| std::env::var("ProgramFiles(x86)").ok())
        .unwrap_or_default()
}

pub fn user_profile_dir() -> String {
    known_folder(&FOLDERID_Profile)
        .or_else(|| std::env::var("USERPROFILE").ok())
        .unwrap_or_default()
}

pub fn temp_dir() -> String {
    std::env::temp_dir()
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_string()
}

pub fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string())
}

pub fn is_process_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

pub fn get_drive_space(drive_path: &str) -> (u64, u64) {
    let root = if drive_path.trim().is_empty() {
        "C:\\"
    } else {
        drive_path
    };
    let wide = to_wide_null(root);
    let mut free_avail = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_avail,
            &mut total,
            &mut total_free,
        )
    };
    if ok != 0 {
        (total, total_free)
    } else {
        (0, 0)
    }
}

pub fn list_fixed_drives() -> Vec<String> {
    let mut result = Vec::new();
    let mut buf = vec![0u16; 512];
    let len = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) };
    if len == 0 {
        return vec!["C:\\".to_string()];
    }
    let slice = &buf[..(len as usize).min(buf.len())];
    for part in slice.split(|&c| c == 0) {
        if part.is_empty() {
            continue;
        }
        let drive = String::from_utf16_lossy(part);
        let wide = to_wide_null(&drive);
        const DRIVE_FIXED: u32 = 3;
        let dtype = unsafe { GetDriveTypeW(wide.as_ptr()) };
        if dtype == DRIVE_FIXED {
            let (total, _) = get_drive_space(&drive);
            if total > 0 {
                result.push(drive);
            }
        }
    }
    if result.is_empty() {
        result.push("C:\\".to_string());
    }
    result
}

pub fn query_recycle_bin(root_path: Option<&str>) -> Result<(u64, u64), i32> {
    let wide = root_path.map(to_wide_null);
    let ptr = wide.as_ref().map_or(ptr::null(), |w| w.as_ptr());
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    let hr = unsafe { SHQueryRecycleBinW(ptr, &mut info) };
    if hr == 0 {
        Ok((
            info.i64Size.max(0) as u64,
            info.i64NumItems.max(0) as u64,
        ))
    } else {
        Err(hr)
    }
}

pub fn empty_recycle_bin(root_path: Option<&str>) -> Result<(), i32> {
    let wide = root_path.map(to_wide_null);
    let ptr = wide.as_ref().map_or(ptr::null(), |w| w.as_ptr());
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    let hr = unsafe { SHEmptyRecycleBinW(ptr::null_mut(), ptr, flags) };
    if hr == 0 {
        Ok(())
    } else {
        Err(hr)
    }
}

pub fn count_clipboard_formats() -> i32 {
    unsafe { CountClipboardFormats() }
}

pub fn empty_clipboard() -> bool {
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return false;
        }
        let ok = EmptyClipboard() != 0;
        CloseClipboard();
        ok
    }
}

pub fn flush_dns_resolver_cache() -> bool {
    unsafe {
        let dll_name = to_wide_null("dnsapi.dll");
        let hmod: HMODULE = LoadLibraryW(dll_name.as_ptr());
        if hmod.is_null() {
            return false;
        }
        let proc = GetProcAddress(hmod, b"DnsFlushResolverCache\0".as_ptr());
        let ok = if let Some(func_ptr) = proc {
            let func: extern "system" fn() -> i32 = std::mem::transmute(func_ptr);
            func() != 0
        } else {
            false
        };
        FreeLibrary(hmod);
        ok
    }
}

pub fn parse_registry_hive(path: &str) -> Option<(HKEY, &str)> {
    let idx = path.find('\\')?;
    if idx == 0 {
        return None;
    }
    let hive_str = &path[..idx];
    let subkey = path[idx + 1..].trim_start_matches('\\');
    let hive = if hive_str.eq_ignore_ascii_case("HKCU")
        || hive_str.eq_ignore_ascii_case("HKEY_CURRENT_USER")
    {
        HKEY_CURRENT_USER
    } else if hive_str.eq_ignore_ascii_case("HKLM")
        || hive_str.eq_ignore_ascii_case("HKEY_LOCAL_MACHINE")
    {
        HKEY_LOCAL_MACHINE
    } else if hive_str.eq_ignore_ascii_case("HKCR")
        || hive_str.eq_ignore_ascii_case("HKEY_CLASSES_ROOT")
    {
        HKEY_CLASSES_ROOT
    } else if hive_str.eq_ignore_ascii_case("HKU")
        || hive_str.eq_ignore_ascii_case("HKEY_USERS")
    {
        HKEY_USERS
    } else if hive_str.eq_ignore_ascii_case("HKCC")
        || hive_str.eq_ignore_ascii_case("HKEY_CURRENT_CONFIG")
    {
        HKEY_CURRENT_CONFIG
    } else {
        return None;
    };
    Some((hive, subkey))
}

pub fn is_registry_path(path: &str) -> bool {
    parse_registry_hive(path).is_some()
}

pub fn registry_key_exists(hive: HKEY, subkey: &str) -> bool {
    let wide = to_wide_null(subkey);
    let mut hkey: HKEY = ptr::null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            hive,
            wide.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if status == 0 {
        unsafe {
            RegCloseKey(hkey);
        }
        true
    } else {
        false
    }
}

pub fn registry_delete_tree(hive: HKEY, subkey: &str) -> Result<(), u32> {
    let wide = to_wide_null(subkey);
    let mut hkey: HKEY = ptr::null_mut();
    let open_status = unsafe {
        RegOpenKeyExW(
            hive,
            wide.as_ptr(),
            0,
            KEY_READ | KEY_WRITE | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if open_status != 0 {
        if open_status == 2 {
            return Ok(());
        }
        return Err(open_status);
    }
    unsafe {
        RegCloseKey(hkey);
    }
    let del_status = unsafe { RegDeleteTreeW(hive, wide.as_ptr()) };
    if del_status == 0 || del_status == 2 {
        Ok(())
    } else {
        Err(del_status)
    }
}

pub fn registry_list_value_names(hive: HKEY, subkey: &str) -> Result<Vec<String>, u32> {
    let wide = to_wide_null(subkey);
    let mut hkey: HKEY = ptr::null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            hive,
            wide.as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if status != 0 {
        if status == 2 {
            return Ok(Vec::new());
        }
        return Err(status);
    }

    let mut num_values = 0u32;
    let mut max_name_len = 0u32;
    let q_status = unsafe {
        RegQueryInfoKeyW(
            hkey,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut num_values,
            &mut max_name_len,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    if q_status != 0 {
        unsafe {
            RegCloseKey(hkey);
        }
        return Err(q_status);
    }

    let mut names = Vec::with_capacity(num_values as usize);
    let buf_len = (max_name_len as usize).max(256) + 2;
    for idx in 0..num_values {
        let mut buf = vec![0u16; buf_len];
        let mut cch = buf_len as u32;
        let e_status = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                buf.as_mut_ptr(),
                &mut cch,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if e_status == 0 {
            names.push(String::from_utf16_lossy(&buf[..cch as usize]));
        }
    }
    unsafe {
        RegCloseKey(hkey);
    }
    Ok(names)
}

pub fn registry_clear_all_values(hive: HKEY, subkey: &str) -> Result<usize, u32> {
    let names = registry_list_value_names(hive, subkey)?;
    if names.is_empty() {
        return Ok(0);
    }
    let wide_sub = to_wide_null(subkey);
    let mut hkey: HKEY = ptr::null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            hive,
            wide_sub.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if status != 0 {
        return Err(status);
    }
    let mut removed = 0usize;
    for name in &names {
        let wide_val = to_wide_null(name);
        let del = unsafe { RegDeleteValueW(hkey, wide_val.as_ptr()) };
        if del == 0 && !name.eq_ignore_ascii_case("MRUList") {
            removed += 1;
        }
    }
    unsafe {
        RegCloseKey(hkey);
    }
    Ok(removed)
}

pub fn resolve_native_system_exe(file_name: &str) -> PathBuf {
    PathBuf::from(system_dir()).join(file_name)
}

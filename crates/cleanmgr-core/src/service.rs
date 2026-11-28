use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx,
    StartServiceW, SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_CONTROL_STOP,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_START_PENDING, SERVICE_STATUS,
    SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOPPED, SERVICE_STOP_PENDING,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

use crate::interop::{from_wide_slice, to_wide_null};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default)]
pub struct ProcessRunResult {
    pub exit_code: i32,
    pub standard_output: String,
    pub standard_error: String,
    pub timed_out: bool,
}

pub fn normalize_sysnative_path(raw_path: &str) -> String {
    if raw_path.is_empty() {
        return String::new();
    }
    if cfg!(target_pointer_width = "64") {
        replace_case_insensitive(raw_path, r"\SysNative\", r"\System32\")
    } else {
        raw_path.to_string()
    }
}

pub fn replace_case_insensitive(input: &str, old_val: &str, new_val: &str) -> String {
    if old_val.is_empty() {
        return input.to_string();
    }
    let lower_in = input.to_ascii_lowercase();
    let lower_old = old_val.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut prev = 0usize;
    while let Some(rel_idx) = lower_in[prev..].find(&lower_old) {
        let idx = prev + rel_idx;
        out.push_str(&input[prev..idx]);
        out.push_str(new_val);
        prev = idx + old_val.len();
    }
    out.push_str(&input[prev..]);
    out
}

pub fn count_processes_by_name(image_or_stem: &str) -> usize {
    let target = normalize_proc_name(image_or_stem);
    if target.is_empty() {
        return 0;
    }
    list_pids_by_name(&target).len()
}

pub fn kill_processes_by_name(image_or_stem: &str) -> usize {
    let target = normalize_proc_name(image_or_stem);
    if target.is_empty() {
        return 0;
    }
    let pids = list_pids_by_name(&target);
    let mut killed = 0usize;
    for pid in pids {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                if TerminateProcess(h, 1) != 0 {
                    WaitForSingleObject(h, 3000);
                    killed += 1;
                }
                CloseHandle(h);
            }
        }
    }
    killed
}

fn normalize_proc_name(raw: &str) -> String {
    let trimmed = raw.trim();
    let file_name = Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(trimmed);
    let stem = file_name
        .strip_suffix(".exe")
        .or_else(|| file_name.strip_suffix(".EXE"))
        .unwrap_or(file_name);
    format!("{}.exe", stem).to_ascii_lowercase()
}

fn list_pids_by_name(target_exe_lower: &str) -> Vec<u32> {
    let mut pids = Vec::new();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return pids;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

    if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
        loop {
            let exe = from_wide_slice(&entry.szExeFile).to_ascii_lowercase();
            if exe == target_exe_lower {
                pids.push(entry.th32ProcessID);
            }
            if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                break;
            }
        }
    }
    unsafe {
        CloseHandle(snap);
    }
    pids
}

pub fn stop_running_services<F>(service_names: &[&str], mut log: F) -> Vec<String>
where
    F: FnMut(&str),
{
    let mut stopped = Vec::new();
    if service_names.is_empty() {
        return stopped;
    }

    let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        log("Could not open Service Control Manager.");
        return stopped;
    }

    for &svc_name in service_names {
        let wide = to_wide_null(svc_name);
        let svc = unsafe {
            OpenServiceW(
                scm,
                wide.as_ptr(),
                SERVICE_QUERY_STATUS | SERVICE_STOP | SERVICE_START,
            )
        };
        if svc.is_null() {
            continue;
        }

        if let Some(state) = query_service_state(svc) {
            if state == SERVICE_RUNNING || state == SERVICE_START_PENDING {
                log(&format!("Stopping service: {}", svc_name));
                let mut svc_status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
                if unsafe { ControlService(svc, SERVICE_CONTROL_STOP, &mut svc_status) } != 0 {
                    if wait_for_service_state(svc, SERVICE_STOPPED, Duration::from_secs(20)) {
                        stopped.push(svc_name.to_string());
                    } else {
                        log(&format!("Timed out stopping service: {}", svc_name));
                    }
                } else {
                    log(&format!("Could not stop service {}", svc_name));
                }
            }
        }

        unsafe {
            CloseServiceHandle(svc);
        }
    }

    unsafe {
        CloseServiceHandle(scm);
    }
    stopped
}

pub fn restore_services<F>(service_names: &[String], mut log: F)
where
    F: FnMut(&str),
{
    if service_names.is_empty() {
        return;
    }

    let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return;
    }

    for svc_name in service_names {
        let wide = to_wide_null(svc_name);
        let svc = unsafe { OpenServiceW(scm, wide.as_ptr(), SERVICE_QUERY_STATUS | SERVICE_START) };
        if svc.is_null() {
            continue;
        }

        if let Some(state) = query_service_state(svc) {
            if state == SERVICE_STOPPED || state == SERVICE_STOP_PENDING {
                log(&format!("Restarting service: {}", svc_name));
                if unsafe { StartServiceW(svc, 0, std::ptr::null()) } != 0 {
                    let _ = wait_for_service_state(svc, SERVICE_RUNNING, Duration::from_secs(20));
                } else {
                    log(&format!("Could not restart service {}", svc_name));
                }
            }
        }

        unsafe {
            CloseServiceHandle(svc);
        }
    }

    unsafe {
        CloseServiceHandle(scm);
    }
}

fn query_service_state(svc: windows_sys::Win32::System::Services::SC_HANDLE) -> Option<u32> {
    let mut ssp: SERVICE_STATUS_PROCESS = unsafe { std::mem::zeroed() };
    let mut needed = 0u32;
    let ok = unsafe {
        QueryServiceStatusEx(
            svc,
            SC_STATUS_PROCESS_INFO,
            &mut ssp as *mut _ as *mut u8,
            std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut needed,
        )
    };
    if ok != 0 {
        Some(ssp.dwCurrentState)
    } else {
        None
    }
}

fn wait_for_service_state(
    svc: windows_sys::Win32::System::Services::SC_HANDLE,
    desired: u32,
    timeout: Duration,
) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if let Some(state) = query_service_state(svc) {
            if state == desired {
                return true;
            }
        }
        thread::sleep(Duration::from_millis(200));
    }
    false
}

pub fn run_process(
    exe_path: &Path,
    raw_args: &str,
    timeout_ms: u64,
    show_window: bool,
    cancel_flag: &AtomicBool,
) -> Result<ProcessRunResult, String> {
    let mut cmd = Command::new(exe_path);
    if !raw_args.trim().is_empty() {
        // Use raw_arg on Windows so quoted arguments & cmd.exe /c work identically to Win32 CreateProcess
        cmd.raw_arg(raw_args);
    }

    if !show_window {
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
    } else {
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::null());
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn {}: {}", exe_path.display(), e))?;

    let stdout_handle = child.stdout.take().map(|mut s| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).to_string()
        })
    });
    let stderr_handle = child.stderr.take().map(|mut s| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = s.read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).to_string()
        })
    });

    let start = Instant::now();
    let timeout = if timeout_ms > 0 {
        Some(Duration::from_millis(timeout_ms))
    } else {
        None
    };

    let mut timed_out = false;
    let exit_code = loop {
        if cancel_flag.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            break -1;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) => {
                if let Some(limit) = timeout {
                    if start.elapsed() >= limit {
                        let _ = child.kill();
                        let _ = child.wait();
                        timed_out = true;
                        break -1;
                    }
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err(_) => break -1,
        }
    };

    let stdout_str = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stderr_str = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    Ok(ProcessRunResult {
        exit_code,
        standard_output: stdout_str,
        standard_error: stderr_str,
        timed_out,
    })
}

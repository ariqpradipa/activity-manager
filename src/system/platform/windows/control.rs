//! Safe Windows process management (graceful `WM_CLOSE`, `TerminateProcess`,
//! `NtSuspendProcess`/`NtResumeProcess`, and Show in Explorer) with explicit protection
//! for core Windows kernel & session processes.

use std::process::Command;

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE, HWND, LPARAM, NTSTATUS};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SUSPEND_RESUME, PROCESS_TERMINATE, TerminateProcess,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};
use windows_sys::core::BOOL;

use super::ffi::{OwnedHandle, to_wide_null};
use crate::system::control::{ProcessSignal, SafetyTier};

const CRITICAL_WINDOWS_PROCESSES: &[&str] = &[
    "system idle process",
    "system",
    "registry",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "dwm.exe",
    "explorer.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "audiodg.exe",
    "msmpeng.exe",
];

pub fn classify_safety(pid: u32, name: &str, uid: u32) -> SafetyTier {
    if pid == 0 || pid == 4 {
        return SafetyTier::Blocked;
    }
    if pid == std::process::id() {
        return SafetyTier::SelfProcess;
    }
    let lower = name.to_ascii_lowercase();
    if CRITICAL_WINDOWS_PROCESSES.contains(&lower.as_str()) || uid == 0 {
        return SafetyTier::CriticalSystem;
    }
    SafetyTier::Normal
}

pub fn send_signal(pid: u32, name: &str, signal: ProcessSignal) -> Result<String, String> {
    if pid == 0 || pid == 4 {
        return Err(format!(
            "Blocked: PID {pid} ({name}) is essential to Windows and cannot be terminated."
        ));
    }

    match signal {
        ProcessSignal::Terminate => {
            if post_wm_close_to_pid(pid) > 0 {
                return Ok(format!(
                    "Sent graceful close (WM_CLOSE) to {name} (PID {pid})"
                ));
            }
            terminate_process(pid, name, signal)
        }
        ProcessSignal::ForceQuit => terminate_process(pid, name, signal),
        ProcessSignal::Suspend => nt_suspend_or_resume(pid, name, true),
        ProcessSignal::Resume => nt_suspend_or_resume(pid, name, false),
    }
}

fn terminate_process(pid: u32, name: &str, signal: ProcessSignal) -> Result<String, String> {
    let Some(handle) = OwnedHandle::new(unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) }) else {
        return Err(format_open_error(pid, name));
    };
    if unsafe { TerminateProcess(handle.raw(), 1) } != 0 {
        Ok(format!("Sent {} to {name} (PID {pid})", signal.label()))
    } else {
        let err = std::io::Error::last_os_error();
        Err(format!("Failed to terminate {name} (PID {pid}): {err}"))
    }
}

fn nt_suspend_or_resume(pid: u32, name: &str, suspend: bool) -> Result<String, String> {
    let Some(handle) = OwnedHandle::new(unsafe { OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid) })
    else {
        return Err(format_open_error(pid, name));
    };

    let ntdll = to_wide_null("ntdll.dll");
    let module = unsafe { GetModuleHandleW(ntdll.as_ptr()) };
    if module.is_null() {
        return Err("Could not locate ntdll.dll".into());
    }
    let sym = if suspend {
        c"NtSuspendProcess"
    } else {
        c"NtResumeProcess"
    };
    let Some(proc_fn) = (unsafe { GetProcAddress(module, sym.as_ptr().cast()) }) else {
        return Err("Suspend/Resume API unavailable on this Windows build.".into());
    };
    let func = unsafe {
        std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            unsafe extern "system" fn(HANDLE) -> NTSTATUS,
        >(proc_fn)
    };
    let status = unsafe { func(handle.raw()) };
    if status == 0 {
        let verb = if suspend { "Suspended" } else { "Resumed" };
        Ok(format!("{verb} {name} (PID {pid})"))
    } else {
        Err(format!(
            "Windows refused suspend/resume for {name} (PID {pid}) (NTSTATUS 0x{status:08X})."
        ))
    }
}

fn post_wm_close_to_pid(target_pid: u32) -> usize {
    struct Ctx {
        target_pid: u32,
        sent: usize,
    }
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam as *mut Ctx) };
        if unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut pid: u32 = 0;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid == ctx.target_pid {
                unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
                ctx.sent += 1;
            }
        }
        1
    }

    let mut ctx = Ctx {
        target_pid,
        sent: 0,
    };
    unsafe {
        EnumWindows(Some(enum_cb), (&mut ctx as *mut Ctx) as LPARAM);
    }
    ctx.sent
}

fn format_open_error(pid: u32, name: &str) -> String {
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
        format!(
            "Permission denied by Windows: {name} (PID {pid}) is elevated or Protected Process Light (PPL). Run Activity Manager as Administrator to manage it."
        )
    } else {
        format!("Could not open {name} (PID {pid}): {err}")
    }
}

/// Reveals the executable in Windows File Explorer (`explorer.exe /select,<path>`).
pub fn reveal_in_file_manager(path: &str) -> Result<(), String> {
    Command::new("explorer.exe")
        .arg(format!("/select,{path}"))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not launch File Explorer: {e}"))
}

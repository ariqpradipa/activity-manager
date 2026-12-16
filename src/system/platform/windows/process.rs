//! Native Windows process collector powered by `NtQuerySystemInformation(SystemProcessInformation)`,
//! `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`, `QueryFullProcessImageNameW`,
//! `IsWow64Process2`, `LookupAccountSidW`, and `EnumWindows`.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::sync::Arc;
use std::time::Instant;

use windows_sys::Wdk::System::SystemInformation::SystemProcessInformation;
use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, UNICODE_STRING};
use windows_sys::Win32::Security::{
    GetTokenInformation, LookupAccountSidW, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64,
    IMAGE_FILE_MACHINE_I386, IMAGE_FILE_MACHINE_UNKNOWN,
};
use windows_sys::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetPriorityClass,
    HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, IsWow64Process2, OpenProcess, OpenProcessToken,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    REALTIME_PRIORITY_CLASS,
};
use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESS_INFORMATION;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
};
use windows_sys::core::BOOL;

use super::ffi::{OwnedHandle, nt_query_system_info};
use crate::system::glossary;
use crate::system::process::{
    ProcessArch, ProcessInfo, ProcessKind, ProcessStatus, normalize_self_display_name,
};

/// Binary-identical layout to Windows `SYSTEM_PROCESS_INFORMATION` with the documented
/// NT kernel fields unpacked from `winternl.h`'s `Reserved1..Reserved7` slots.
#[repr(C)]
#[derive(Clone, Copy)]
struct NtSystemProcessInfo {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UNICODE_STRING,
    base_priority: i32,
    unique_process_id: HANDLE,
    inherited_from_unique_process_id: HANDLE,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

const _: () = {
    assert!(size_of::<NtSystemProcessInfo>() == size_of::<SYSTEM_PROCESS_INFORMATION>());
};

#[derive(Clone, Copy)]
struct PrevCounters {
    start_time_us: u64,
    cpu_time_ns: u64,
    disk_read: u64,
    disk_write: u64,
}

#[derive(Clone)]
struct CachedIdentity {
    exe_path: Option<Arc<str>>,
    bundle_name: Option<Arc<str>>,
    user: Arc<str>,
    uid: u32,
    arch: ProcessArch,
    is_restricted: bool,
    nice: i32,
}

pub struct ProcessBackend {
    prev: HashMap<u32, PrevCounters>,
    last_tick: Option<Instant>,
    identities: HashMap<(u32, u64), CachedIdentity>,
    scratch: Vec<u8>,
    self_uid: u32,
}

impl Default for ProcessBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessBackend {
    pub fn new() -> Self {
        let self_user = query_token_user(unsafe { GetCurrentProcess() })
            .unwrap_or_else(|| std::env::var("USERNAME").unwrap_or_else(|_| "user".into()));
        let self_uid = user_name_to_uid(&self_user);

        Self {
            prev: HashMap::with_capacity(512),
            last_tick: None,
            identities: HashMap::with_capacity(512),
            scratch: Vec::with_capacity(512 * 1024),
            self_uid,
        }
    }

    pub fn self_uid(&self) -> u32 {
        self.self_uid
    }

    pub fn collect(&mut self, logical_cpus: usize) -> Vec<ProcessInfo> {
        let Ok(len) = nt_query_system_info(SystemProcessInformation, &mut self.scratch) else {
            return Vec::new();
        };

        let now = Instant::now();
        let elapsed_s = self
            .last_tick
            .map(|t| now.duration_since(t).as_secs_f64())
            .filter(|&dt| (0.05..=30.0).contains(&dt));
        let max_cpu_pct = (logical_cpus.max(1) as f32) * 100.0;
        let windowed = enumerate_visible_window_pids();

        let mut rows = Vec::with_capacity(self.prev.len().max(256));
        let mut next_prev = HashMap::with_capacity(self.prev.len().max(256));
        let mut off = 0usize;

        while off + size_of::<NtSystemProcessInfo>() <= len {
            let info = unsafe {
                ptr::read_unaligned(self.scratch.as_ptr().add(off).cast::<NtSystemProcessInfo>())
            };
            let pid = info.unique_process_id as usize as u32;
            let ppid = info.inherited_from_unique_process_id as usize as u32;

            // FILETIME (100ns ticks) -> microseconds for PID-reuse key.
            let start_time_us = (info.create_time.max(0) as u64) / 10;
            // 100ns ticks -> nanoseconds for CPU usage delta.
            let cpu_time_ns = (info.user_time.max(0) as u64)
                .saturating_add(info.kernel_time.max(0) as u64)
                .saturating_mul(100);
            let disk_read_total = info.read_transfer_count.max(0) as u64;
            let disk_write_total = info.write_transfer_count.max(0) as u64;

            let raw_name = if pid == 0 {
                "System Idle Process".to_string()
            } else if pid == 4 {
                "System".to_string()
            } else {
                unicode_string_to_string(&info.image_name).unwrap_or_else(|| format!("pid:{pid}"))
            };

            let prev_entry = self
                .prev
                .get(&pid)
                .filter(|p| p.start_time_us == start_time_us);

            let cpu_pct = if pid == 0 {
                // System Idle Process time represents idle cores, not real workload CPU%.
                Some(0.0)
            } else {
                match (prev_entry, elapsed_s) {
                    (Some(prev), Some(dt)) => {
                        let delta_s = cpu_time_ns.saturating_sub(prev.cpu_time_ns) as f64 / 1e9;
                        Some(((delta_s / dt) * 100.0).clamp(0.0, max_cpu_pct as f64) as f32)
                    }
                    _ => Some(0.0),
                }
            };

            let disk_read_bps = match (prev_entry, elapsed_s) {
                (Some(prev), Some(dt)) => {
                    Some(disk_read_total.saturating_sub(prev.disk_read) as f64 / dt)
                }
                _ => Some(0.0),
            };
            let disk_write_bps = match (prev_entry, elapsed_s) {
                (Some(prev), Some(dt)) => {
                    Some(disk_write_total.saturating_sub(prev.disk_write) as f64 / dt)
                }
                _ => Some(0.0),
            };

            next_prev.insert(
                pid,
                PrevCounters {
                    start_time_us,
                    cpu_time_ns,
                    disk_read: disk_read_total,
                    disk_write: disk_write_total,
                },
            );

            let key = (pid, start_time_us);
            let identity = self
                .identities
                .entry(key)
                .or_insert_with(|| build_identity(pid, &raw_name))
                .clone();

            let (name, bundle_name) = normalize_self_display_name(raw_name, identity.bundle_name);
            let has_window = windowed.contains(&pid);
            let kind = classify_kind(pid, identity.uid, has_window, identity.exe_path.as_deref());

            let status = if pid == 0 {
                ProcessStatus::Idle
            } else if cpu_pct.is_some_and(|c| c > 0.5) {
                ProcessStatus::Running
            } else {
                ProcessStatus::Sleeping
            };

            // Windows Task Manager "Memory" matches Active Private Working Set (`working_set_private_size`),
            // falling back to `working_set_size` if zero.
            let private_ws = info.working_set_private_size.max(0) as u64;
            let ws = info.working_set_size as u64;
            let mem_footprint = if private_ws > 0 { private_ws } else { ws };
            let mem_peak = (info.peak_working_set_size as u64).max(mem_footprint);
            let glossary_entry = glossary::lookup(&name);

            rows.push(ProcessInfo {
                pid,
                ppid,
                uid: identity.uid,
                user: identity.user,
                name,
                bundle_name,
                exe_path: identity.exe_path,
                command_line: None,
                status,
                kind,
                arch: identity.arch,
                has_window,
                is_restricted: identity.is_restricted,
                nice: identity.nice,
                start_time_us,
                cpu_pct,
                cpu_time_ns: Some(cpu_time_ns),
                memory_footprint: Some(mem_footprint),
                memory_peak: Some(mem_peak),
                memory_rss: Some(ws),
                memory_virtual: Some(info.virtual_size as u64),
                disk_read_bps,
                disk_write_bps,
                disk_read_total: Some(disk_read_total),
                disk_write_total: Some(disk_write_total),
                net_rx_bps: None,
                net_tx_bps: None,
                net_rx_total: None,
                net_tx_total: None,
                idle_wakeups_ps: None,
                threads: Some(info.number_of_threads),
                open_fds: Some(info.handle_count),
                page_faults: Some(info.page_fault_count),
                context_switches: None,
                glossary: glossary_entry,
            });

            if info.next_entry_offset == 0 {
                break;
            }
            let next_off = off.saturating_add(info.next_entry_offset as usize);
            if next_off <= off {
                break;
            }
            off = next_off;
        }

        self.identities
            .retain(|k, _| next_prev.get(&k.0).is_some_and(|p| p.start_time_us == k.1));
        self.prev = next_prev;
        self.last_tick = Some(now);
        rows
    }
}

fn build_identity(pid: u32, raw_name: &str) -> CachedIdentity {
    if pid <= 4 {
        return CachedIdentity {
            exe_path: None,
            bundle_name: None,
            user: Arc::from("SYSTEM"),
            uid: 0,
            arch: host_native_arch(),
            is_restricted: true,
            nice: 0,
        };
    }

    let handle =
        OwnedHandle::new(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });

    let Some(h) = handle else {
        return CachedIdentity {
            exe_path: None,
            bundle_name: extract_windows_group(None, raw_name).map(Arc::<str>::from),
            user: Arc::from("SYSTEM"),
            uid: 0,
            arch: host_native_arch(),
            is_restricted: true,
            nice: 0,
        };
    };

    let exe_path = query_exe_path(h.raw());
    let arch = query_process_arch(h.raw());
    let nice = priority_class_to_nice(unsafe { GetPriorityClass(h.raw()) });
    let user = query_token_user(h.raw()).unwrap_or_else(|| "SYSTEM".into());
    let uid = user_name_to_uid(&user);
    let bundle_name = extract_windows_group(exe_path.as_deref(), raw_name);

    CachedIdentity {
        exe_path: exe_path.map(Arc::<str>::from),
        bundle_name: bundle_name.map(Arc::<str>::from),
        user: Arc::from(user),
        uid,
        arch,
        is_restricted: false,
        nice,
    }
}

fn query_exe_path(handle: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut size = buf.len() as u32;
    if unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut size)
    } != 0
        && size > 0
    {
        let len = (size as usize).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    } else {
        None
    }
}

fn query_process_arch(handle: HANDLE) -> ProcessArch {
    let mut proc_machine: IMAGE_FILE_MACHINE = IMAGE_FILE_MACHINE_UNKNOWN;
    let mut native_machine: IMAGE_FILE_MACHINE = IMAGE_FILE_MACHINE_UNKNOWN;
    if unsafe { IsWow64Process2(handle, &mut proc_machine, &mut native_machine) } != 0 {
        if proc_machine == IMAGE_FILE_MACHINE_UNKNOWN {
            return match native_machine {
                IMAGE_FILE_MACHINE_ARM64 => ProcessArch::AppleSilicon,
                IMAGE_FILE_MACHINE_AMD64 => ProcessArch::Intel,
                IMAGE_FILE_MACHINE_I386 => ProcessArch::X86,
                _ => host_native_arch(),
            };
        }
        return match proc_machine {
            IMAGE_FILE_MACHINE_I386 => ProcessArch::X86,
            IMAGE_FILE_MACHINE_AMD64 => ProcessArch::Intel,
            IMAGE_FILE_MACHINE_ARM64 => ProcessArch::AppleSilicon,
            _ => ProcessArch::Unknown,
        };
    }
    host_native_arch()
}

fn host_native_arch() -> ProcessArch {
    match std::env::consts::ARCH {
        "aarch64" => ProcessArch::AppleSilicon,
        "x86_64" => ProcessArch::Intel,
        "x86" => ProcessArch::X86,
        _ => ProcessArch::Unknown,
    }
}

fn priority_class_to_nice(cls: u32) -> i32 {
    match cls {
        REALTIME_PRIORITY_CLASS => -20,
        HIGH_PRIORITY_CLASS => -10,
        ABOVE_NORMAL_PRIORITY_CLASS => -5,
        BELOW_NORMAL_PRIORITY_CLASS => 5,
        IDLE_PRIORITY_CLASS => 15,
        _ => 0,
    }
}

fn query_token_user(process_handle: HANDLE) -> Option<String> {
    let mut raw_tok: HANDLE = ptr::null_mut();
    if unsafe { OpenProcessToken(process_handle, TOKEN_QUERY, &mut raw_tok) } == 0 {
        return None;
    }
    let tok = OwnedHandle::new(raw_tok)?;

    let mut needed: u32 = 0;
    unsafe {
        GetTokenInformation(tok.raw(), TokenUser, ptr::null_mut(), 0, &mut needed);
    }
    if needed == 0 || needed > 4096 {
        return None;
    }
    let mut buf = vec![0u8; needed as usize];
    if unsafe {
        GetTokenInformation(
            tok.raw(),
            TokenUser,
            buf.as_mut_ptr().cast::<c_void>(),
            needed,
            &mut needed,
        )
    } == 0
    {
        return None;
    }

    if buf.len() < size_of::<TOKEN_USER>() {
        return None;
    }
    let token_user = unsafe { ptr::read_unaligned(buf.as_ptr().cast::<TOKEN_USER>()) };
    let sid = token_user.User.Sid;
    if sid.is_null() {
        return None;
    }

    let mut name_buf = [0u16; 256];
    let mut name_len = name_buf.len() as u32;
    let mut domain_buf = [0u16; 256];
    let mut domain_len = domain_buf.len() as u32;
    let mut sid_use: SID_NAME_USE = 0;
    if unsafe {
        LookupAccountSidW(
            ptr::null(),
            sid,
            name_buf.as_mut_ptr(),
            &mut name_len,
            domain_buf.as_mut_ptr(),
            &mut domain_len,
            &mut sid_use,
        )
    } != 0
    {
        let name = String::from_utf16_lossy(&name_buf[..(name_len as usize).min(name_buf.len())]);
        if !name.is_empty() {
            return Some(name);
        }
    }
    None
}

fn user_name_to_uid(user: &str) -> u32 {
    if user.eq_ignore_ascii_case("SYSTEM")
        || user.eq_ignore_ascii_case("LOCAL SERVICE")
        || user.eq_ignore_ascii_case("NETWORK SERVICE")
        || user.eq_ignore_ascii_case("DWM-1")
        || user.eq_ignore_ascii_case("UMFD-0")
        || user.eq_ignore_ascii_case("UMFD-1")
    {
        return 0;
    }
    // Stable FNV-1a non-zero hash (> 1000) so `p.uid == self_uid` works cleanly on Windows.
    let mut h: u32 = 2166136261;
    for b in user.to_ascii_lowercase().bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    1000 + (h % 60_000)
}

fn unicode_string_to_string(us: &UNICODE_STRING) -> Option<String> {
    if us.Buffer.is_null() || us.Length == 0 {
        return None;
    }
    let words = (us.Length as usize) / 2;
    if words == 0 || words > 4096 {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(us.Buffer, words) };
    let s = String::from_utf16_lossy(slice);
    (!s.is_empty()).then_some(s)
}

fn enumerate_visible_window_pids() -> HashSet<u32> {
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut pid: u32 = 0;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid > 0 {
                let set = unsafe { &mut *(lparam as *mut HashSet<u32>) };
                set.insert(pid);
            }
        }
        1
    }

    let mut pids = HashSet::with_capacity(64);
    unsafe {
        EnumWindows(Some(enum_proc), (&mut pids as *mut HashSet<u32>) as LPARAM);
    }
    pids
}

fn extract_windows_group(exe_path: Option<&str>, raw_name: &str) -> Option<String> {
    let lower = raw_name.to_ascii_lowercase();
    match lower.as_str() {
        "chrome.exe" => return Some("Google Chrome".into()),
        "msedge.exe" | "msedgewebview2.exe" => return Some("Microsoft Edge".into()),
        "firefox.exe" => return Some("Firefox".into()),
        "code.exe" => return Some("VS Code".into()),
        "discord.exe" => return Some("Discord".into()),
        "slack.exe" => return Some("Slack".into()),
        "spotify.exe" => return Some("Spotify".into()),
        "steam.exe" | "steamwebhelper.exe" => return Some("Steam".into()),
        "windowsterminal.exe" => return Some("Windows Terminal".into()),
        _ => {}
    }

    // Group apps installed under `Program Files\<App>\...` or `WindowsApps\<Pkg>\...`.
    if let Some(path) = exe_path {
        for marker in ["\\Program Files\\", "\\Program Files (x86)\\"] {
            if let Some(idx) = path.find(marker) {
                let rest = &path[idx + marker.len()..];
                if let Some(folder) = rest.split('\\').next()
                    && !folder.is_empty()
                    && !folder.eq_ignore_ascii_case("Common Files")
                    && !folder.eq_ignore_ascii_case("WindowsApps")
                {
                    return Some(folder.to_string());
                }
            }
        }
    }
    None
}

fn classify_kind(pid: u32, uid: u32, has_window: bool, exe_path: Option<&str>) -> ProcessKind {
    if pid <= 4 || uid == 0 {
        return ProcessKind::System;
    }
    if has_window {
        return ProcessKind::App;
    }
    if let Some(p) = exe_path {
        let lower = p.to_ascii_lowercase();
        if lower.contains("\\windows\\system32\\") || lower.contains("\\windows\\syswow64\\") {
            return ProcessKind::System;
        }
    }
    ProcessKind::Background
}

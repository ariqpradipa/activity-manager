//! Native macOS process collector using `libproc`, `proc_pid_rusage(RUSAGE_INFO_V4)`,
//! `sysctl(KERN_PROC_PID / KERN_PROCARGS2)`, and `CGWindowListCopyWindowInfo`.
//!
//! Design highlights:
//! - Discovers EVERY live process (apps, background agents, XPC services, CLI tools, system daemons).
//! - Applies `mach_timebase_info` so Apple Silicon 24 MHz Mach ticks convert to exact nanoseconds.
//! - Uses `ri_phys_footprint` (matching Apple Activity Monitor's "Memory" column) instead of inflated RSS.
//! - Tracks PID reuse safely via `(pid, start_time_us)`.
//! - Caches immutable process identities (executable path, bundle name, command line, architecture)
//!   and reuses scratch buffers across sweeps to minimize per-tick syscalls and allocations.
//! - Respects macOS security boundaries honestly: inaccessible fields for root/other-user processes
//!   remain `None` (`is_restricted = true`) rather than displaying misleading zeros.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int};
use std::mem::size_of;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use super::ffi::{P_TRANSLATED, cg_window_owners, mach_ticks_to_ns, mach_timebase, sysctl_int};
use crate::system::glossary;
use crate::system::process::{
    ProcessArch, ProcessInfo, ProcessKind, ProcessStatus, normalize_self_display_name,
};

/// `sizeof(struct kinfo_proc)` on 64-bit macOS (verified against SDK `<sys/sysctl.h>`).
const KINFO_PROC_SIZE: usize = 648;

/// Plain-old-data C structs returned by kernel `proc_pidinfo`.
///
/// # Safety
/// Every implementing type must be valid when initialized to all zero bytes.
unsafe trait PlainData: Sized {}
unsafe impl PlainData for libc::proc_bsdshortinfo {}
unsafe impl PlainData for libc::proc_taskallinfo {}
unsafe impl PlainData for libc::rusage_info_v4 {}

#[derive(Clone, Copy)]
struct PrevCounters {
    start_time_us: u64,
    cpu_time_ns: Option<u64>,
    disk_read: Option<u64>,
    disk_write: Option<u64>,
    idle_wakeups: Option<u64>,
}

#[derive(Clone)]
struct CachedIdentity {
    exe_path: Option<Arc<str>>,
    bundle_name: Option<Arc<str>>,
    command_line: Option<Arc<str>>,
    arch: ProcessArch,
}

pub struct ProcessBackend {
    prev: HashMap<u32, PrevCounters>,
    last_tick: Option<Instant>,
    identities: HashMap<(u32, u64), CachedIdentity>,
    users: HashMap<u32, Arc<str>>,
    args_buf: Vec<u8>,
    fd_buf: Vec<u64>,
    self_uid: u32,
}

impl ProcessBackend {
    pub fn new() -> Self {
        Self {
            prev: HashMap::with_capacity(512),
            last_tick: None,
            identities: HashMap::with_capacity(512),
            users: HashMap::with_capacity(32),
            args_buf: Vec::new(),
            fd_buf: Vec::new(),
            self_uid: unsafe { libc::geteuid() },
        }
    }

    pub fn self_uid(&self) -> u32 {
        self.self_uid
    }

    pub fn collect(&mut self, logical_cpus: usize) -> Vec<ProcessInfo> {
        let Ok(pids) = list_all_pids() else {
            return Vec::new();
        };
        let now = Instant::now();
        let elapsed_s = self
            .last_tick
            .map(|t| now.duration_since(t).as_secs_f64())
            .filter(|&dt| (0.05..=30.0).contains(&dt));
        let (numer, denom) = mach_timebase();
        let windowed = cg_window_owners();
        let max_cpu_pct = (logical_cpus.max(1) as f32) * 100.0;

        let mut rows = Vec::with_capacity(pids.len());
        let mut next_prev = HashMap::with_capacity(pids.len());

        for pid in pids {
            let Some(short) = pidinfo::<libc::proc_bsdshortinfo>(pid, libc::PROC_PIDT_SHORTBSDINFO)
            else {
                continue;
            };
            if short.pbsi_status == libc::SZOMB {
                continue;
            }

            let upid = pid as u32;
            let all = pidinfo::<libc::proc_taskallinfo>(pid, libc::PROC_PIDTASKALLINFO);
            let kp = if all.is_none() { kinfo(pid) } else { None };

            let (start_time_us, nice, is_restricted) = match (&all, &kp) {
                (Some(a), _) => (
                    a.pbsd
                        .pbi_start_tvsec
                        .saturating_mul(1_000_000)
                        .saturating_add(a.pbsd.pbi_start_tvusec.min(999_999)),
                    a.pbsd.pbi_nice,
                    false,
                ),
                (None, Some(k)) => (
                    k.start_sec
                        .saturating_mul(1_000_000)
                        .saturating_add(k.start_usec.min(999_999)),
                    k.nice,
                    true,
                ),
                (None, None) => {
                    // PID 0 (kernel_task) can still be present even without kinfo/all
                    if pid == 0 {
                        (0, 0, true)
                    } else {
                        continue;
                    }
                }
            };

            let ri = if !is_restricted { rusage_v4(pid) } else { None };

            let cpu_time_ns = all.as_ref().map(|a| {
                let raw_ticks = a
                    .ptinfo
                    .pti_total_user
                    .saturating_add(a.ptinfo.pti_total_system);
                mach_ticks_to_ns(raw_ticks, numer, denom)
            });

            let disk_read_total = ri.as_ref().map(|r| r.ri_diskio_bytesread);
            let disk_write_total = ri.as_ref().map(|r| r.ri_diskio_byteswritten);
            let idle_wkups = ri.as_ref().map(|r| r.ri_pkg_idle_wkups);

            // Match previous counters ONLY if start_time_us matches (PID reuse protection).
            let prev_entry = self
                .prev
                .get(&upid)
                .filter(|p| p.start_time_us == start_time_us);

            let cpu_pct = match (
                cpu_time_ns,
                prev_entry.and_then(|p| p.cpu_time_ns),
                elapsed_s,
            ) {
                (Some(cur), Some(prev), Some(dt)) => {
                    let delta_s = cur.saturating_sub(prev) as f64 / 1e9;
                    Some(((delta_s / dt) * 100.0).clamp(0.0, max_cpu_pct as f64) as f32)
                }
                (Some(_), None, _) => Some(0.0),
                _ => None,
            };

            let disk_read_bps = match (
                disk_read_total,
                prev_entry.and_then(|p| p.disk_read),
                elapsed_s,
            ) {
                (Some(cur), Some(prev), Some(dt)) => Some(cur.saturating_sub(prev) as f64 / dt),
                (Some(_), None, _) => Some(0.0),
                _ => None,
            };

            let disk_write_bps = match (
                disk_write_total,
                prev_entry.and_then(|p| p.disk_write),
                elapsed_s,
            ) {
                (Some(cur), Some(prev), Some(dt)) => Some(cur.saturating_sub(prev) as f64 / dt),
                (Some(_), None, _) => Some(0.0),
                _ => None,
            };

            let idle_wakeups_ps = match (
                idle_wkups,
                prev_entry.and_then(|p| p.idle_wakeups),
                elapsed_s,
            ) {
                (Some(cur), Some(prev), Some(dt)) => {
                    Some((cur.saturating_sub(prev) as f64 / dt) as f32)
                }
                (Some(_), None, _) => Some(0.0),
                _ => None,
            };

            next_prev.insert(
                upid,
                PrevCounters {
                    start_time_us,
                    cpu_time_ns,
                    disk_read: disk_read_total,
                    disk_write: disk_write_total,
                    idle_wakeups: idle_wkups,
                },
            );

            let open_fds = all
                .as_ref()
                .and_then(|a| count_open_fds(pid, a.pbsd.pbi_nfiles, &mut self.fd_buf));

            let key = (upid, start_time_us);
            let args_buf = &mut self.args_buf;
            let identity = self
                .identities
                .entry(key)
                .or_insert_with(|| {
                    let exe_path = proc_exe_path(pid).map(Arc::<str>::from);
                    let bundle_name = exe_path
                        .as_deref()
                        .and_then(extract_bundle_name)
                        .map(Arc::<str>::from);
                    let command_line = if !is_restricted {
                        read_command_line(pid, args_buf).map(Arc::<str>::from)
                    } else {
                        None
                    };
                    let flags = kp.or_else(|| kinfo(pid)).map(|k| k.flags);
                    let arch = detect_arch(flags);
                    CachedIdentity {
                        exe_path,
                        bundle_name,
                        command_line,
                        arch,
                    }
                })
                .clone();

            let user = self
                .users
                .entry(short.pbsi_uid)
                .or_insert_with(|| Arc::<str>::from(resolve_user_name(short.pbsi_uid)))
                .clone();

            let raw_name = identity
                .exe_path
                .as_deref()
                .and_then(|p| p.rsplit('/').next())
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    all.as_ref()
                        .map(|a| c_chars_to_string(&a.pbsd.pbi_name))
                        .filter(|n| !n.is_empty())
                })
                .unwrap_or_else(|| {
                    let c = c_chars_to_string(&short.pbsi_comm);
                    if c.is_empty() && pid == 0 {
                        "kernel_task".into()
                    } else {
                        c
                    }
                });

            let (name, bundle_name) = normalize_self_display_name(raw_name, identity.bundle_name);

            let has_window = windowed.contains(&upid);
            let kind = classify_kind(
                upid,
                short.pbsi_uid,
                has_window,
                identity.exe_path.as_deref(),
                bundle_name.as_deref(),
            );

            let status = match short.pbsi_status {
                libc::SSTOP => ProcessStatus::Stopped,
                libc::SIDL => ProcessStatus::Idle,
                libc::SSLEEP => ProcessStatus::Sleeping,
                libc::SRUN => ProcessStatus::Running,
                _ => {
                    if cpu_pct.is_some_and(|c| c > 0.5) {
                        ProcessStatus::Running
                    } else {
                        ProcessStatus::Sleeping
                    }
                }
            };

            let memory_rss = all.as_ref().map(|a| a.ptinfo.pti_resident_size);
            let memory_virtual = all.as_ref().map(|a| a.ptinfo.pti_virtual_size);
            let memory_footprint = ri
                .as_ref()
                .map(|r| r.ri_phys_footprint)
                .filter(|&v| v > 0)
                .or(memory_rss);
            let memory_peak = match (
                ri.as_ref().map(|r| r.ri_lifetime_max_phys_footprint),
                memory_footprint,
            ) {
                (Some(peak), Some(cur)) => Some(peak.max(cur)),
                (Some(peak), None) => Some(peak),
                (None, cur) => cur,
            };

            let glossary_entry = glossary::lookup(&name);

            rows.push(ProcessInfo {
                pid: upid,
                ppid: short.pbsi_ppid,
                uid: short.pbsi_uid,
                user,
                name,
                bundle_name,
                exe_path: identity.exe_path,
                command_line: identity.command_line,
                status,
                kind,
                arch: identity.arch,
                has_window,
                is_restricted,
                nice,
                start_time_us,
                cpu_pct,
                cpu_time_ns,
                memory_footprint,
                memory_peak,
                memory_rss,
                memory_virtual,
                disk_read_bps,
                disk_write_bps,
                disk_read_total,
                disk_write_total,
                net_rx_bps: None,
                net_tx_bps: None,
                net_rx_total: None,
                net_tx_total: None,
                idle_wakeups_ps,
                threads: all.as_ref().map(|a| a.ptinfo.pti_threadnum.max(0) as u32),
                open_fds,
                page_faults: all.as_ref().map(|a| a.ptinfo.pti_faults.max(0) as u32),
                context_switches: all.as_ref().map(|a| a.ptinfo.pti_csw.max(0) as u32),
                glossary: glossary_entry,
            });
        }

        // Prune exited processes from identity cache.
        self.identities
            .retain(|k, _| next_prev.get(&k.0).is_some_and(|p| p.start_time_us == k.1));
        self.prev = next_prev;
        self.last_tick = Some(now);

        rows
    }
}

impl Default for ProcessBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn classify_kind(
    pid: u32,
    uid: u32,
    has_window: bool,
    exe_path: Option<&str>,
    bundle_name: Option<&str>,
) -> ProcessKind {
    if pid <= 1 || uid < 500 {
        return ProcessKind::System;
    }
    if has_window {
        return ProcessKind::App;
    }
    if let Some(path) = exe_path {
        if (path.starts_with("/System/Library/CoreServices/")
            || path.starts_with("/Applications/")
            || path.starts_with("/System/Applications/"))
            && bundle_name.is_some()
            && !path.contains("/XPCServices/")
            && !path.contains(".framework/")
            && !path.contains("/Helpers/")
        {
            return ProcessKind::App;
        }
        if path.starts_with("/usr/libexec/")
            || path.starts_with("/System/Library/PrivateFrameworks/")
            || path.starts_with("/sbin/")
            || path.starts_with("/usr/sbin/")
        {
            return ProcessKind::System;
        }
    }
    ProcessKind::Background
}

fn pidinfo<T: PlainData>(pid: i32, flavor: c_int) -> Option<T> {
    let mut v: T = unsafe { std::mem::zeroed() };
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            flavor,
            0,
            (&mut v as *mut T).cast(),
            size_of::<T>() as c_int,
        )
    };
    (n > 0 && n as usize == size_of::<T>()).then_some(v)
}

fn rusage_v4(pid: i32) -> Option<libc::rusage_info_v4> {
    let mut ri: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            (&mut ri as *mut libc::rusage_info_v4).cast(),
        )
    };
    (rc == 0).then_some(ri)
}

#[derive(Clone, Copy)]
struct KInfoHead {
    start_sec: u64,
    start_usec: u64,
    flags: i32,
    nice: i32,
}

fn kinfo(pid: i32) -> Option<KInfoHead> {
    let mut buf = [0u64; KINFO_PROC_SIZE / 8];
    let mut len = KINFO_PROC_SIZE;
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len != KINFO_PROC_SIZE {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), KINFO_PROC_SIZE) };
    let got_pid = i32::from_ne_bytes(bytes[40..44].try_into().ok()?);
    if got_pid != pid {
        return None;
    }
    let start_sec = i64::from_ne_bytes(bytes[0..8].try_into().ok()?).max(0) as u64;
    let start_usec = i32::from_ne_bytes(bytes[8..12].try_into().ok()?).max(0) as u64;
    let flags = i32::from_ne_bytes(bytes[32..36].try_into().ok()?);
    let nice = bytes[242] as i8 as i32;
    Some(KInfoHead {
        start_sec,
        start_usec,
        flags,
        nice,
    })
}

fn is_arm64_host() -> bool {
    static ARM64: OnceLock<bool> = OnceLock::new();
    *ARM64.get_or_init(|| sysctl_int(c"hw.optional.arm64") == Some(1))
}

fn detect_arch(flags: Option<i32>) -> ProcessArch {
    match (is_arm64_host(), flags) {
        (false, _) => ProcessArch::Intel,
        (true, Some(f)) if f & P_TRANSLATED != 0 => ProcessArch::Rosetta,
        (true, Some(_)) => ProcessArch::AppleSilicon,
        (true, None) => ProcessArch::Unknown,
    }
}

pub fn list_all_pids() -> Result<Vec<i32>, String> {
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if n <= 0 {
        return Err(format!(
            "proc_listallpids failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut pids = vec![0i32; n as usize + 64];
    let got = unsafe {
        libc::proc_listallpids(
            pids.as_mut_ptr().cast(),
            (pids.len() * size_of::<i32>()) as c_int,
        )
    };
    if got < 0 {
        return Err(format!(
            "proc_listallpids failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    pids.truncate(got as usize);
    pids.retain(|&p| p >= 0);
    Ok(pids)
}

pub fn proc_exe_path(pid: i32) -> Option<String> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (n > 0).then(|| String::from_utf8_lossy(&buf[..(n as usize).min(buf.len())]).into_owned())
}

pub type ParsedProcArgs = (Vec<String>, Vec<(String, String)>);

pub fn parse_procargs2_args_and_env(buf: &[u8]) -> Option<ParsedProcArgs> {
    let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?);
    if !(0..=65_536).contains(&argc) {
        return None;
    }
    let rest = &buf[4..];
    let exec_end = rest.iter().position(|&b| b == 0)?;
    let mut at = exec_end + rest[exec_end..].iter().position(|&b| b != 0)?;

    let mut args = Vec::with_capacity(argc as usize);
    for _ in 0..argc {
        let len = rest.get(at..)?.iter().position(|&b| b == 0)?;
        args.push(String::from_utf8_lossy(&rest[at..at + len]).into_owned());
        at += len + 1;
    }

    // Environment variables immediately follow argv as NUL-terminated `KEY=VALUE` strings.
    let mut env = Vec::new();
    while at < rest.len() {
        while at < rest.len() && rest[at] == 0 {
            at += 1;
        }
        if at >= rest.len() {
            break;
        }
        let Some(len) = rest[at..].iter().position(|&b| b == 0) else {
            break;
        };
        if len == 0 {
            break;
        }
        let s = String::from_utf8_lossy(&rest[at..at + len]);
        if let Some((k, v)) = s.split_once('=')
            && !k.is_empty()
            && env.len() < 256
        {
            env.push((k.to_string(), v.to_string()));
        }
        at += len + 1;
    }

    Some((args, env))
}

pub fn read_procargs2_raw(pid: i32, buf: &mut Vec<u8>) -> Option<usize> {
    static ARGMAX: OnceLock<usize> = OnceLock::new();
    let max = *ARGMAX.get_or_init(|| {
        sysctl_int(c"kern.argmax")
            .map(|v| v.clamp(4096, 4 << 20) as usize)
            .unwrap_or(1 << 20)
    });
    if buf.len() < max {
        buf.resize(max, 0);
    }
    let mut len = buf.len();
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0 && len > 4).then_some(len.min(buf.len()))
}

fn read_command_line(pid: i32, buf: &mut Vec<u8>) -> Option<String> {
    let len = read_procargs2_raw(pid, buf)?;
    let (args, _) = parse_procargs2_args_and_env(&buf[..len])?;
    if args.is_empty() {
        return None;
    }
    let joined = args
        .iter()
        .map(|a| {
            if !a.is_empty() && !a.chars().any(|c| c.is_whitespace() || c == '"') {
                a.clone()
            } else {
                format!("\"{}\"", a.replace('"', "\\\""))
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    Some(joined)
}

fn count_open_fds(pid: i32, nfiles: u32, buf: &mut Vec<u64>) -> Option<u32> {
    let want = (nfiles as usize).clamp(16, 1 << 18) + 16;
    if buf.len() < want {
        buf.resize(want, 0);
    }
    let bytes = want * size_of::<libc::proc_fdinfo>();
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDLISTFDS,
            0,
            buf.as_mut_ptr().cast(),
            bytes as c_int,
        )
    };
    (n >= 0).then(|| (n as usize / size_of::<libc::proc_fdinfo>()) as u32)
}

fn resolve_user_name(uid: u32) -> String {
    let mut buf = vec![0u8; 8192];
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut res: *mut libc::passwd = std::ptr::null_mut();
    let rc =
        unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr().cast(), buf.len(), &mut res) };
    if rc != 0 || res.is_null() || pw.pw_name.is_null() {
        return uid.to_string();
    }
    unsafe { CStr::from_ptr(pw.pw_name) }
        .to_string_lossy()
        .into_owned()
}

fn c_chars_to_string(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Extracts the outermost `.app` bundle name from an executable path
/// (e.g., `Google Chrome` for Chrome and all its Helper processes).
pub fn extract_bundle_name(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').collect();
    parts
        .windows(2)
        .find_map(|w| {
            w[0].strip_suffix(".app")
                .filter(|n| !n.is_empty() && w[1] == "Contents")
        })
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_name_extraction() {
        assert_eq!(
            extract_bundle_name("/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)").as_deref(),
            Some("Google Chrome")
        );
        assert_eq!(
            extract_bundle_name("/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder")
                .as_deref(),
            Some("Finder")
        );
        assert_eq!(extract_bundle_name("/usr/bin/top"), None);
    }

    #[test]
    fn procargs2_parsing() {
        let mut buf = 2i32.to_ne_bytes().to_vec();
        buf.extend_from_slice(b"/usr/bin/env\0\0\0env\0--flag\0HOME=/Users/test\0SHELL=/bin/zsh\0");
        let (args, env) = parse_procargs2_args_and_env(&buf).unwrap();
        assert_eq!(args, vec!["env", "--flag"]);
        assert_eq!(
            env,
            vec![
                ("HOME".into(), "/Users/test".into()),
                ("SHELL".into(), "/bin/zsh".into())
            ]
        );
    }
}

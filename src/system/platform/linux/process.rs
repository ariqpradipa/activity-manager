//! Native Linux process collector using `/proc/[pid]/{stat,status,io,cmdline,exe,fd,cgroup}`.
//!
//! Works uniformly across every Linux distribution (Debian, Ubuntu, RHEL, Fedora, Arch,
//! Alpine, Gentoo, NixOS, openSUSE) on glibc or musl, Wayland or X11, x86_64 or ARM64.

use std::collections::HashMap;
use std::ffi::CStr;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use crate::system::glossary;
use crate::system::process::{
    ProcessArch, ProcessInfo, ProcessKind, ProcessStatus, normalize_self_display_name,
};

#[derive(Clone, Copy)]
struct PrevCounters {
    start_time_us: u64,
    cpu_time_ns: u64,
    disk_read: Option<u64>,
    disk_write: Option<u64>,
}

#[derive(Clone)]
struct CachedIdentity {
    exe_path: Option<Arc<str>>,
    bundle_name: Option<Arc<str>>,
    command_line: Option<Arc<str>>,
    arch: ProcessArch,
    has_window: bool,
}

pub struct ProcessBackend {
    prev: HashMap<u32, PrevCounters>,
    last_tick: Option<Instant>,
    identities: HashMap<(u32, u64), CachedIdentity>,
    users: HashMap<u32, Arc<str>>,
    clk_tck: u64,
    page_size: u64,
    self_uid: u32,
}

impl Default for ProcessBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessBackend {
    pub fn new() -> Self {
        let clk_tck = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
        let self_uid = unsafe { libc::geteuid() };
        let users = load_passwd_users();

        Self {
            prev: HashMap::with_capacity(512),
            last_tick: None,
            identities: HashMap::with_capacity(512),
            users,
            clk_tck,
            page_size,
            self_uid,
        }
    }

    pub fn self_uid(&self) -> u32 {
        self.self_uid
    }

    pub fn collect(&mut self, logical_cpus: usize) -> Vec<ProcessInfo> {
        let now = Instant::now();
        let elapsed_s = self
            .last_tick
            .map(|t| now.duration_since(t).as_secs_f64())
            .filter(|&dt| (0.05..=30.0).contains(&dt));
        let max_cpu_pct = (logical_cpus.max(1) as f32) * 100.0;

        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };

        let mut rows = Vec::with_capacity(self.prev.len().max(256));
        let mut next_prev = HashMap::with_capacity(self.prev.len().max(256));

        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid_str) = fname.to_str() else {
                continue;
            };
            if pid_str.is_empty() || !pid_str.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };

            let proc_dir = entry.path();
            let Ok(stat_str) = fs::read_to_string(proc_dir.join("stat")) else {
                continue;
            };
            let Some(stat) = parse_proc_stat(&stat_str) else {
                continue;
            };
            if stat.state == 'Z' {
                continue;
            }

            let status_info = fs::read_to_string(proc_dir.join("status"))
                .ok()
                .map(|s| parse_proc_status(&s))
                .unwrap_or_default();

            let uid = status_info.uid;
            let start_time_us = stat
                .starttime_ticks
                .saturating_mul(1_000_000)
                .checked_div(self.clk_tck)
                .unwrap_or(0);

            let cpu_ticks = stat.utime.saturating_add(stat.stime);
            let cpu_time_ns = cpu_ticks
                .saturating_mul(1_000_000_000)
                .checked_div(self.clk_tck)
                .unwrap_or(0);

            let io_stats = fs::read_to_string(proc_dir.join("io"))
                .ok()
                .and_then(|s| parse_proc_io(&s));
            let disk_read_total = io_stats.map(|(r, _)| r);
            let disk_write_total = io_stats.map(|(_, w)| w);

            // Accessible check: `/proc/<pid>/fd` or `/proc/<pid>/io` is readable for own processes.
            let open_fds = fs::read_dir(proc_dir.join("fd"))
                .ok()
                .map(|it| it.count() as u32);
            let is_restricted = uid != self.self_uid && io_stats.is_none() && open_fds.is_none();

            let prev_entry = self
                .prev
                .get(&pid)
                .filter(|p| p.start_time_us == start_time_us);

            let cpu_pct = match (prev_entry, elapsed_s) {
                (Some(prev), Some(dt)) => {
                    let delta_s = cpu_time_ns.saturating_sub(prev.cpu_time_ns) as f64 / 1e9;
                    Some(((delta_s / dt) * 100.0).clamp(0.0, max_cpu_pct as f64) as f32)
                }
                (None, _) => Some(0.0),
                _ => Some(0.0),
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
                .or_insert_with(|| build_identity(&proc_dir, &stat.comm))
                .clone();

            let user = self
                .users
                .entry(uid)
                .or_insert_with(|| Arc::<str>::from(resolve_user_name(uid)))
                .clone();

            let raw_name = if !stat.comm.is_empty() {
                // Prefer full executable basename when `/proc/<pid>/stat` comm is truncated at 15 chars.
                if stat.comm.len() >= 15 {
                    identity
                        .exe_path
                        .as_deref()
                        .and_then(|p| p.rsplit('/').next())
                        .filter(|n| !n.is_empty() && n.starts_with(&stat.comm[..8]))
                        .map(str::to_string)
                        .unwrap_or_else(|| stat.comm.clone())
                } else {
                    stat.comm.clone()
                }
            } else {
                identity
                    .exe_path
                    .as_deref()
                    .and_then(|p| p.rsplit('/').next())
                    .unwrap_or("unknown")
                    .to_string()
            };

            let (name, bundle_name) = normalize_self_display_name(raw_name, identity.bundle_name);

            let is_kernel_thread = stat.ppid == 2 || pid == 2;
            let kind = classify_kind(
                pid,
                uid,
                is_kernel_thread,
                identity.has_window,
                bundle_name.as_deref(),
            );

            let status = match stat.state {
                'R' => ProcessStatus::Running,
                'T' | 't' => ProcessStatus::Stopped,
                'I' => ProcessStatus::Idle,
                'S' | 'D' => {
                    if cpu_pct.is_some_and(|c| c > 0.5) {
                        ProcessStatus::Running
                    } else {
                        ProcessStatus::Sleeping
                    }
                }
                _ => ProcessStatus::Unknown,
            };

            let rss_bytes = status_info
                .vm_rss_bytes
                .unwrap_or_else(|| stat.rss_pages.saturating_mul(self.page_size));
            let mem_footprint = if is_kernel_thread {
                Some(0)
            } else {
                Some(rss_bytes)
            };
            let mem_peak = status_info.vm_hwm_bytes.or(mem_footprint);
            let glossary_entry = glossary::lookup(&name);

            rows.push(ProcessInfo {
                pid,
                ppid: stat.ppid,
                uid,
                user,
                name,
                bundle_name,
                exe_path: identity.exe_path,
                command_line: identity.command_line,
                status,
                kind,
                arch: identity.arch,
                has_window: identity.has_window,
                is_restricted,
                nice: stat.nice,
                start_time_us,
                cpu_pct,
                cpu_time_ns: Some(cpu_time_ns),
                memory_footprint: mem_footprint,
                memory_peak: mem_peak,
                memory_rss: Some(rss_bytes),
                memory_virtual: Some(stat.vsize),
                disk_read_bps,
                disk_write_bps,
                disk_read_total,
                disk_write_total,
                net_rx_bps: None,
                net_tx_bps: None,
                net_rx_total: None,
                net_tx_total: None,
                idle_wakeups_ps: None,
                threads: Some(stat.num_threads),
                open_fds,
                page_faults: Some(stat.faults),
                context_switches: status_info.context_switches,
                glossary: glossary_entry,
            });
        }

        self.identities
            .retain(|k, _| next_prev.get(&k.0).is_some_and(|p| p.start_time_us == k.1));
        self.prev = next_prev;
        self.last_tick = Some(now);
        rows
    }
}

struct StatParsed {
    comm: String,
    state: char,
    ppid: u32,
    faults: u32,
    utime: u64,
    stime: u64,
    nice: i32,
    num_threads: u32,
    starttime_ticks: u64,
    vsize: u64,
    rss_pages: u64,
}

/// Parses `/proc/<pid>/stat` safely even when `comm` contains spaces or nested parentheses.
fn parse_proc_stat(line: &str) -> Option<StatParsed> {
    let open = line.find('(')?;
    let close = line.rfind(')')?;
    if close <= open {
        return None;
    }
    let comm = line[open + 1..close].to_string();
    let rest = line.get(close + 2..)?;
    let f: Vec<&str> = rest.split_whitespace().collect();
    if f.len() < 22 {
        return None;
    }

    // Indices relative to field 3 (`state` = f[0]):
    let state = f[0].chars().next().unwrap_or('?');
    let ppid = f[1].parse::<u32>().unwrap_or(0);
    let minflt = f[7].parse::<u64>().unwrap_or(0);
    let majflt = f[9].parse::<u64>().unwrap_or(0);
    let utime = f[11].parse::<u64>().unwrap_or(0);
    let stime = f[12].parse::<u64>().unwrap_or(0);
    let nice = f[16].parse::<i32>().unwrap_or(0);
    let num_threads = f[17].parse::<u32>().unwrap_or(1);
    let starttime_ticks = f[19].parse::<u64>().unwrap_or(0);
    let vsize = f[20].parse::<u64>().unwrap_or(0);
    let rss_pages = f[21].parse::<i64>().unwrap_or(0).max(0) as u64;

    Some(StatParsed {
        comm,
        state,
        ppid,
        faults: minflt.saturating_add(majflt).min(u32::MAX as u64) as u32,
        utime,
        stime,
        nice,
        num_threads,
        starttime_ticks,
        vsize,
        rss_pages,
    })
}

#[derive(Default)]
struct StatusParsed {
    uid: u32,
    vm_rss_bytes: Option<u64>,
    vm_hwm_bytes: Option<u64>,
    context_switches: Option<u32>,
}

fn parse_proc_status(content: &str) -> StatusParsed {
    let mut out = StatusParsed::default();
    let mut vol = 0u64;
    let mut nonvol = 0u64;
    let mut saw_csw = false;

    for line in content.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match key {
            "Uid" => {
                // Real UID, Effective UID, Saved set UID, FS UID — prefer Effective UID (2nd).
                let mut it = val.split_whitespace();
                let ruid = it.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
                let euid = it
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(ruid);
                out.uid = euid;
            }
            "VmRSS" => {
                if let Some(kb) = val
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    out.vm_rss_bytes = Some(kb.saturating_mul(1024));
                }
            }
            "VmHWM" => {
                if let Some(kb) = val
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    out.vm_hwm_bytes = Some(kb.saturating_mul(1024));
                }
            }
            "voluntary_ctxt_switches" => {
                if let Ok(n) = val.parse::<u64>() {
                    vol = n;
                    saw_csw = true;
                }
            }
            "nonvoluntary_ctxt_switches" => {
                if let Ok(n) = val.parse::<u64>() {
                    nonvol = n;
                    saw_csw = true;
                }
            }
            _ => {}
        }
    }
    if saw_csw {
        out.context_switches = Some(vol.saturating_add(nonvol).min(u32::MAX as u64) as u32);
    }
    out
}

fn parse_proc_io(content: &str) -> Option<(u64, u64)> {
    let mut read_bytes = None;
    let mut write_bytes = None;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("read_bytes:") {
            read_bytes = rest.trim().parse::<u64>().ok();
        } else if let Some(rest) = line.strip_prefix("write_bytes:") {
            write_bytes = rest.trim().parse::<u64>().ok();
        }
    }
    Some((read_bytes?, write_bytes?))
}

fn build_identity(proc_dir: &Path, comm: &str) -> CachedIdentity {
    let exe_path = fs::read_link(proc_dir.join("exe")).ok().map(|p| {
        let s = p.to_string_lossy().into_owned();
        s.strip_suffix(" (deleted)").unwrap_or(&s).to_string()
    });

    let command_line = read_cmdline_joined(&proc_dir.join("cmdline"));
    let arch = exe_path
        .as_deref()
        .and_then(detect_elf_arch)
        .unwrap_or_else(host_default_arch);

    let cgroup = fs::read_to_string(proc_dir.join("cgroup")).ok();
    let (bundle_name, is_desktop_scope) =
        extract_linux_app_group(exe_path.as_deref(), cgroup.as_deref(), comm);

    let has_gui_env = fs::read(proc_dir.join("environ"))
        .ok()
        .is_some_and(|raw| has_display_env(&raw));

    let has_window = is_desktop_scope
        || (has_gui_env
            && bundle_name.is_some()
            && !comm.contains("helper")
            && !comm.contains("worker"));

    CachedIdentity {
        exe_path: exe_path.map(Arc::<str>::from),
        bundle_name: bundle_name.map(Arc::<str>::from),
        command_line: command_line.map(Arc::<str>::from),
        arch,
        has_window,
    }
}

pub(crate) fn read_cmdline_args(path: &Path) -> Vec<String> {
    let Ok(raw) = fs::read(path) else {
        return Vec::new();
    };
    raw.split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

fn read_cmdline_joined(path: &Path) -> Option<String> {
    let args = read_cmdline_args(path);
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

fn detect_elf_arch(path: &str) -> Option<ProcessArch> {
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 20];
    f.read_exact(&mut hdr).ok()?;
    if &hdr[0..4] != b"\x7fELF" {
        return None;
    }
    let little = hdr[5] == 1;
    let e_machine = if little {
        u16::from_le_bytes([hdr[18], hdr[19]])
    } else {
        u16::from_be_bytes([hdr[18], hdr[19]])
    };
    match e_machine {
        183 => Some(ProcessArch::AppleSilicon), // EM_AARCH64
        62 => Some(ProcessArch::Intel),         // EM_X86_64
        3 | 40 => Some(ProcessArch::X86),       // EM_386 / EM_ARM (32-bit)
        _ => Some(ProcessArch::Unknown),
    }
}

fn host_default_arch() -> ProcessArch {
    match std::env::consts::ARCH {
        "aarch64" => ProcessArch::AppleSilicon,
        "x86_64" => ProcessArch::Intel,
        "x86" | "arm" => ProcessArch::X86,
        _ => ProcessArch::Unknown,
    }
}

fn has_display_env(raw: &[u8]) -> bool {
    raw.split(|&b| b == 0)
        .any(|entry| entry.starts_with(b"WAYLAND_DISPLAY=") || entry.starts_with(b"DISPLAY="))
}

/// Extracts a clean application group name on Linux from systemd desktop scopes,
/// Flatpak/Snap paths, or well-known multi-process browser/IDE helpers.
fn extract_linux_app_group(
    exe_path: Option<&str>,
    cgroup: Option<&str>,
    comm: &str,
) -> (Option<String>, bool) {
    // 1. systemd user desktop scope (GNOME / KDE / COSMIC / Hyprland):
    //    e.g. `.../app-gnome-firefox-1234.scope` or `.../app-flatpak-org.mozilla.firefox-123.scope`
    if let Some(cg) = cgroup {
        for line in cg.lines() {
            if let Some(scope) = line
                .split('/')
                .find(|seg| seg.starts_with("app-") && seg.ends_with(".scope"))
                && let Some(clean) = parse_systemd_app_scope(scope)
            {
                return (Some(clean), true);
            }
        }
    }

    // 2. Snap package (`/snap/<name>/...`)
    if let Some(exe) = exe_path
        && let Some(rest) = exe.strip_prefix("/snap/")
        && let Some(pkg) = rest.split('/').next()
        && !pkg.is_empty()
    {
        return (Some(pkg.to_string()), false);
    }

    // 3. Common multi-process browser/editor helper normalization on Linux
    let lower = comm.to_ascii_lowercase();
    if lower.starts_with("chrome") || lower.starts_with("chromium") {
        return (Some("Chromium".into()), false);
    }
    if lower.starts_with("firefox")
        || lower.starts_with("web content")
        || lower.starts_with("isolated web co")
        || lower.starts_with("privileged cont")
    {
        return (Some("Firefox".into()), false);
    }
    if lower == "code" || lower.starts_with("code-") {
        return (Some("VS Code".into()), false);
    }

    (None, false)
}

fn parse_systemd_app_scope(scope: &str) -> Option<String> {
    let trimmed = scope.strip_prefix("app-")?.strip_suffix(".scope")?;
    // Strip known desktop launcher prefixes (`gnome-`, `flatpak-`, `org.kde.`, etc.).
    let without_launcher = trimmed
        .strip_prefix("gnome-")
        .or_else(|| trimmed.strip_prefix("flatpak-"))
        .or_else(|| trimmed.strip_prefix("dbus-"))
        .unwrap_or(trimmed);
    // Strip trailing instance suffix `-<digits>` or `@<uuid>`.
    let core = without_launcher
        .split('@')
        .next()
        .unwrap_or(without_launcher);
    let core = match core.rsplit_once('-') {
        Some((head, tail)) if !head.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => core,
    };
    let leaf = core.rsplit('.').next().unwrap_or(core);
    let leaf = leaf.trim_matches(|c| c == '-' || c == '_');
    (!leaf.is_empty()).then(|| leaf.to_string())
}

fn classify_kind(
    pid: u32,
    uid: u32,
    is_kernel_thread: bool,
    has_window: bool,
    bundle_name: Option<&str>,
) -> ProcessKind {
    if pid <= 2 || is_kernel_thread || uid == 0 || uid < 1000 {
        return ProcessKind::System;
    }
    if has_window || bundle_name.is_some() {
        return ProcessKind::App;
    }
    ProcessKind::Background
}

fn load_passwd_users() -> HashMap<u32, Arc<str>> {
    let mut map = HashMap::with_capacity(64);
    let Ok(content) = fs::read_to_string("/etc/passwd") else {
        return map;
    };
    for line in content.lines() {
        let mut cols = line.split(':');
        let Some(name) = cols.next() else { continue };
        let _pw = cols.next();
        if let Some(uid) = cols.next().and_then(|s| s.parse::<u32>().ok()) {
            map.entry(uid).or_insert_with(|| Arc::<str>::from(name));
        }
    }
    map
}

fn resolve_user_name(uid: u32) -> String {
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let mut buf = vec![0u8; 1024];
    let rc = unsafe {
        libc::getpwuid_r(
            uid,
            &mut pwd,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut result,
        )
    };
    if rc == 0 && !result.is_null() && !pwd.pw_name.is_null() {
        return unsafe { CStr::from_ptr(pwd.pw_name) }
            .to_string_lossy()
            .into_owned();
    }
    uid.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_stat_with_spaces_and_parens() {
        let line = "4242 (Web Content (GPU)) S 1000 4242 1000 0 -1 4194304 123 0 4 0 550 120 0 0 20 0 8 0 987654 104857600 4096 18446744073709551615";
        let p = parse_proc_stat(line).unwrap();
        assert_eq!(p.comm, "Web Content (GPU)");
        assert_eq!(p.state, 'S');
        assert_eq!(p.ppid, 1000);
        assert_eq!(p.utime, 550);
        assert_eq!(p.stime, 120);
        assert_eq!(p.num_threads, 8);
        assert_eq!(p.starttime_ticks, 987654);
        assert_eq!(p.rss_pages, 4096);
    }

    #[test]
    fn extracts_systemd_desktop_scope_name() {
        assert_eq!(
            parse_systemd_app_scope("app-gnome-firefox-12345.scope").as_deref(),
            Some("firefox")
        );
        assert_eq!(
            parse_systemd_app_scope("app-flatpak-org.mozilla.firefox-99.scope").as_deref(),
            Some("firefox")
        );
    }
}

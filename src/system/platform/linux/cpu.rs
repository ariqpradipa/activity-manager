//! Native Linux CPU telemetry via `/proc/stat`, `/proc/cpuinfo`, `/proc/loadavg`,
//! `/proc/uptime`, `/proc/sys/fs/file-nr`, and `/sys/devices/system/cpu/` topology
//! (including Intel hybrid P/E-core and ARM big.LITTLE detection).

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::system::cpu::{CoreKind, CoreUsage, CpuMetrics, CpuTopology};

#[derive(Clone, Copy, Default)]
struct CoreTicks {
    user: u64,
    system: u64,
    idle: u64,
}

impl CoreTicks {
    fn total(self) -> u64 {
        self.user
            .saturating_add(self.system)
            .saturating_add(self.idle)
    }
}

pub struct CpuBackend {
    topology: CpuTopology,
    prev_cores: Vec<CoreTicks>,
}

impl Default for CpuBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuBackend {
    pub fn new() -> Self {
        let topology = probe_topology();
        let prev_cores = read_per_core_ticks();
        Self {
            topology,
            prev_cores,
        }
    }

    pub fn collect(&mut self) -> CpuMetrics {
        let mut metrics = CpuMetrics {
            topology: self.topology.clone(),
            ..Default::default()
        };

        let cur_cores = read_per_core_ticks();
        if !cur_cores.is_empty() {
            let n = cur_cores.len();
            if metrics.topology.logical_cores != n {
                metrics.topology.logical_cores = n;
                metrics.topology.core_kinds.resize(n, CoreKind::Standard);
            }

            let mut total_d_user = 0u64;
            let mut total_d_sys = 0u64;
            let mut total_d_all = 0u64;

            let mut p_sum = 0.0f32;
            let mut p_cnt = 0usize;
            let mut e_sum = 0.0f32;
            let mut e_cnt = 0usize;

            metrics.per_core.reserve(n);

            for (idx, cur) in cur_cores.iter().enumerate() {
                let kind = metrics
                    .topology
                    .core_kinds
                    .get(idx)
                    .copied()
                    .unwrap_or(CoreKind::Standard);

                let (user_pct, sys_pct, tot_pct) = if let Some(prev) = self.prev_cores.get(idx) {
                    let du = cur.user.saturating_sub(prev.user);
                    let ds = cur.system.saturating_sub(prev.system);
                    let di = cur.idle.saturating_sub(prev.idle);
                    let dt = du.saturating_add(ds).saturating_add(di);
                    total_d_user = total_d_user.saturating_add(du);
                    total_d_sys = total_d_sys.saturating_add(ds);
                    total_d_all = total_d_all.saturating_add(dt);
                    if dt > 0 {
                        let inv = 100.0 / (dt as f32);
                        let u = (du as f32 * inv).clamp(0.0, 100.0);
                        let s = (ds as f32 * inv).clamp(0.0, 100.0);
                        (u, s, (u + s).clamp(0.0, 100.0))
                    } else {
                        (0.0, 0.0, 0.0)
                    }
                } else {
                    (0.0, 0.0, 0.0)
                };

                match kind {
                    CoreKind::Performance => {
                        p_sum += tot_pct;
                        p_cnt += 1;
                    }
                    CoreKind::Efficiency => {
                        e_sum += tot_pct;
                        e_cnt += 1;
                    }
                    CoreKind::Standard => {}
                }

                metrics.per_core.push(CoreUsage {
                    index: idx,
                    kind,
                    total_pct: tot_pct,
                    user_pct,
                    system_pct: sys_pct,
                });
            }

            if total_d_all > 0 {
                let inv = 100.0 / (total_d_all as f32);
                metrics.user_pct = (total_d_user as f32 * inv).clamp(0.0, 100.0);
                metrics.system_pct = (total_d_sys as f32 * inv).clamp(0.0, 100.0);
                metrics.total_pct = (metrics.user_pct + metrics.system_pct).clamp(0.0, 100.0);
                metrics.idle_pct = (100.0 - metrics.total_pct).clamp(0.0, 100.0);
            } else {
                metrics.idle_pct = 100.0;
            }

            if p_cnt > 0 {
                metrics.p_core_avg_pct = Some(p_sum / p_cnt as f32);
            }
            if e_cnt > 0 {
                metrics.e_core_avg_pct = Some(e_sum / e_cnt as f32);
            }

            self.prev_cores = cur_cores;
        }

        let (load_avg, running_or_total_threads) = read_loadavg();
        metrics.load_avg = load_avg;
        metrics.kernel_threads = running_or_total_threads;
        metrics.uptime = read_uptime();
        metrics.open_files_system = read_open_files_system();
        // Kernel task count will be reflected in processes list; keep a fast count here if desired.
        metrics.kernel_tasks = read_running_task_count().unwrap_or(0);

        metrics
    }
}

fn read_per_core_ticks() -> Vec<CoreTicks> {
    let Ok(content) = fs::read_to_string("/proc/stat") else {
        return Vec::new();
    };
    parse_per_core_ticks(&content)
}

fn parse_per_core_ticks(content: &str) -> Vec<CoreTicks> {
    let mut cores = Vec::new();
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(cpu_id) = parts.next().and_then(|label| label.strip_prefix("cpu")) else {
            continue;
        };
        // Skip aggregate "cpu " line; keep "cpu0", "cpu1", ...
        if cpu_id.is_empty() || !cpu_id.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(idx) = cpu_id.parse::<usize>() else {
            continue;
        };
        let vals: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
        if vals.len() < 4 {
            continue;
        }
        let user = vals[0].saturating_add(vals[1]); // user + nice
        let system = vals[2]
            .saturating_add(*vals.get(5).unwrap_or(&0)) // irq
            .saturating_add(*vals.get(6).unwrap_or(&0)) // softirq
            .saturating_add(*vals.get(7).unwrap_or(&0)); // steal
        let idle = vals[3].saturating_add(*vals.get(4).unwrap_or(&0)); // idle + iowait

        if idx >= cores.len() {
            cores.resize(idx + 1, CoreTicks::default());
        }
        let ticks = CoreTicks { user, system, idle };
        let _ = ticks.total();
        cores[idx] = ticks;
    }
    cores
}

fn read_loadavg() -> ([f64; 3], usize) {
    let Ok(s) = fs::read_to_string("/proc/loadavg") else {
        return ([0.0; 3], 0);
    };
    let mut parts = s.split_whitespace();
    let l1 = parts
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    let l5 = parts
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    let l15 = parts
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    let threads = parts
        .next()
        .and_then(|v| v.split_once('/'))
        .and_then(|(_, tot)| tot.parse::<usize>().ok())
        .unwrap_or(0);
    ([l1, l5, l15], threads)
}

fn read_uptime() -> Duration {
    let Ok(s) = fs::read_to_string("/proc/uptime") else {
        return Duration::ZERO;
    };
    let secs = s
        .split_whitespace()
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    if secs.is_finite() && secs >= 0.0 {
        Duration::from_secs_f64(secs)
    } else {
        Duration::ZERO
    }
}

fn read_open_files_system() -> usize {
    let Ok(s) = fs::read_to_string("/proc/sys/fs/file-nr") else {
        return 0;
    };
    s.split_whitespace()
        .next()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
}

fn read_running_task_count() -> Option<usize> {
    let mut count = 0usize;
    for entry in fs::read_dir("/proc").ok()?.flatten() {
        let name = entry.file_name();
        if let Some(s) = name.to_str()
            && !s.is_empty()
            && s.bytes().all(|b| b.is_ascii_digit())
        {
            count += 1;
        }
    }
    Some(count)
}

fn probe_topology() -> CpuTopology {
    let logical = read_per_core_ticks().len().max(
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
    );

    let (brand, cpuinfo_cores) = read_cpuinfo_brand_and_cores();
    let model_id = read_machine_model();
    let physical = read_physical_core_count(logical)
        .or(cpuinfo_cores)
        .unwrap_or(logical)
        .max(1);

    let core_kinds = detect_hybrid_core_kinds(logical);
    let performance_cores = core_kinds
        .iter()
        .filter(|&&k| k == CoreKind::Performance)
        .count();
    let efficiency_cores = core_kinds
        .iter()
        .filter(|&&k| k == CoreKind::Efficiency)
        .count();

    CpuTopology {
        brand,
        model_id,
        logical_cores: logical,
        physical_cores: physical,
        performance_cores,
        efficiency_cores,
        core_kinds,
        is_apple_silicon: false,
    }
}

fn read_cpuinfo_brand_and_cores() -> (String, Option<usize>) {
    let Ok(content) = fs::read_to_string("/proc/cpuinfo") else {
        return (default_arch_cpu_name(), None);
    };
    let mut brand: Option<String> = None;
    let mut hardware: Option<String> = None;
    let mut cpu_cores: Option<usize> = None;

    for line in content.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match key {
            "model name" | "Model" if brand.is_none() => brand = Some(val.to_string()),
            "Hardware" if hardware.is_none() => hardware = Some(val.to_string()),
            "cpu cores" if cpu_cores.is_none() => cpu_cores = val.parse::<usize>().ok(),
            _ => {}
        }
    }

    let name = brand
        .or(hardware)
        .or_else(|| read_trimmed_file("/proc/device-tree/compatible"))
        .unwrap_or_else(default_arch_cpu_name);
    (name, cpu_cores)
}

fn default_arch_cpu_name() -> String {
    match std::env::consts::ARCH {
        "aarch64" => "ARM64 Processor".into(),
        "x86_64" => "x86_64 Processor".into(),
        other => format!("{other} Processor"),
    }
}

fn read_machine_model() -> String {
    for path in [
        "/sys/devices/virtual/dmi/id/product_name",
        "/proc/device-tree/model",
        "/sys/devices/virtual/dmi/id/board_name",
    ] {
        if let Some(s) = read_trimmed_file(path) {
            return s;
        }
    }
    "Linux Host".into()
}

fn read_trimmed_file(path: &str) -> Option<String> {
    let raw = fs::read(path).ok()?;
    let trimmed = raw
        .iter()
        .copied()
        .take_while(|&b| b != 0)
        .collect::<Vec<_>>();
    let s = String::from_utf8_lossy(&trimmed).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn read_physical_core_count(logical: usize) -> Option<usize> {
    let mut unique = HashSet::new();
    for i in 0..logical {
        let pkg = read_trimmed_file(&format!(
            "/sys/devices/system/cpu/cpu{i}/topology/physical_package_id"
        ))
        .and_then(|s| s.parse::<i32>().ok());
        let core = read_trimmed_file(&format!("/sys/devices/system/cpu/cpu{i}/topology/core_id"))
            .and_then(|s| s.parse::<i32>().ok());
        if let (Some(p), Some(c)) = (pkg, core) {
            unique.insert((p, c));
        }
    }
    (!unique.is_empty()).then_some(unique.len())
}

fn detect_hybrid_core_kinds(logical: usize) -> Vec<CoreKind> {
    let mut kinds = vec![CoreKind::Standard; logical];

    // 1. Intel hybrid PMU topology (`/sys/devices/cpu_core/cpus` & `cpu_atom/cpus`).
    if Path::new("/sys/devices/cpu_core/cpus").exists()
        && Path::new("/sys/devices/cpu_atom/cpus").exists()
    {
        let p_set = read_trimmed_file("/sys/devices/cpu_core/cpus")
            .map(|s| parse_cpu_list(&s))
            .unwrap_or_default();
        let e_set = read_trimmed_file("/sys/devices/cpu_atom/cpus")
            .map(|s| parse_cpu_list(&s))
            .unwrap_or_default();
        if !p_set.is_empty() && !e_set.is_empty() {
            for idx in p_set {
                if let Some(slot) = kinds.get_mut(idx) {
                    *slot = CoreKind::Performance;
                }
            }
            for idx in e_set {
                if let Some(slot) = kinds.get_mut(idx) {
                    *slot = CoreKind::Efficiency;
                }
            }
            return kinds;
        }
    }

    // 2. ARM big.LITTLE / Asahi heterogeneous `cpu_capacity`.
    let mut caps = Vec::with_capacity(logical);
    for i in 0..logical {
        let cap = read_trimmed_file(&format!("/sys/devices/system/cpu/cpu{i}/cpu_capacity"))
            .and_then(|s| s.parse::<u32>().ok());
        caps.push(cap);
    }
    if caps.iter().all(|c| c.is_some()) {
        let vals: Vec<u32> = caps.into_iter().flatten().collect();
        let min_cap = vals.iter().copied().min().unwrap_or(0);
        let max_cap = vals.iter().copied().max().unwrap_or(0);
        if max_cap > min_cap && min_cap > 0 {
            let midpoint = (min_cap + max_cap) / 2;
            for (idx, cap) in vals.into_iter().enumerate() {
                kinds[idx] = if cap >= midpoint {
                    CoreKind::Performance
                } else {
                    CoreKind::Efficiency
                };
            }
        }
    }

    kinds
}

/// Parses Linux sysfs CPU range strings such as `"0-7,12,14-15"`.
pub fn parse_cpu_list(spec: &str) -> HashSet<usize> {
    let mut out = HashSet::new();
    for part in spec.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((start_s, end_s)) = p.split_once('-') {
            if let (Ok(start), Ok(end)) = (start_s.parse::<usize>(), end_s.parse::<usize>()) {
                for id in start..=end.min(start.saturating_add(1024)) {
                    out.insert(id);
                }
            }
        } else if let Ok(id) = p.parse::<usize>() {
            out.insert(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregate_ticks_are_never_a_core_index() {
        let cores = parse_per_core_ticks(
            "cpu  12345 0 3 5 0 0 0 0\ncpu0 10 2 3 4 0 0 1 0\ncpu1 1 2 3 4 0 0 0 0",
        );
        assert_eq!(cores.len(), 2);
        assert_eq!(cores[0].user, 12);
        assert_eq!(cores[0].system, 4);
        assert_eq!(cores[1].total(), 10);
    }

    #[test]
    fn parses_linux_cpu_list_ranges() {
        let set = parse_cpu_list("0-3,8,10-11");
        assert_eq!(set.len(), 7);
        assert!(set.contains(&0));
        assert!(set.contains(&3));
        assert!(set.contains(&8));
        assert!(set.contains(&11));
        assert!(!set.contains(&4));
    }
}

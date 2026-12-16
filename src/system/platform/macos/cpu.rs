//! Native macOS CPU collector using Mach `host_processor_info`, `processor_set_statistics`,
//! `getloadavg`, `sysctl`, and IOKit `IODeviceTree` cluster topology for exact Apple Silicon
//! Performance (P-core) vs Efficiency (E-core) labeling.

use std::ffi::{CString, c_int};
use std::mem::size_of;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::ffi::{
    self, CfRef, KERN_SUCCESS, MachPort, PROCESSOR_CPU_LOAD_INFO, PROCESSOR_SET_LOAD_INFO,
    PROCESSOR_SET_LOAD_INFO_COUNT, each_io_service, io_property, processor_set_load_info,
    sysctl_int, sysctl_string, sysctl_val,
};
use crate::system::cpu::{CoreKind, CoreUsage, CpuMetrics, CpuTopology};

const CPU_STATE_USER: usize = 0;
const CPU_STATE_SYSTEM: usize = 1;
const CPU_STATE_IDLE: usize = 2;
const CPU_STATE_NICE: usize = 3;

pub struct CpuBackend {
    host: MachPort,
    topology: CpuTopology,
    prev_ticks: Vec<[u32; 4]>,
}

impl CpuBackend {
    pub fn new() -> Self {
        let host = MachPort::host_self();
        let topology = probe_topology();
        let mut collector = Self {
            host,
            topology,
            prev_ticks: Vec::new(),
        };
        // Prime the initial baseline so the first UI tick has real deltas shortly after.
        if let Ok(ticks) = collector.read_core_ticks() {
            collector.prev_ticks = ticks;
        }
        collector
    }

    pub fn topology(&self) -> &CpuTopology {
        &self.topology
    }

    pub fn collect(&mut self) -> CpuMetrics {
        let mut metrics = CpuMetrics {
            topology: self.topology.clone(),
            idle_pct: 100.0,
            ..Default::default()
        };

        // Uptime from kern.boottime
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        if let Some(tv) = sysctl_val::<libc::timeval>(c"kern.boottime") {
            let boot = Duration::from_secs(tv.tv_sec.max(0) as u64)
                + Duration::from_micros(tv.tv_usec.clamp(0, 999_999) as u64);
            metrics.uptime = now.saturating_sub(boot);
        }

        // Load averages
        let mut load = [0.0f64; 3];
        if unsafe { ffi::getloadavg(load.as_mut_ptr(), 3) } == 3 {
            metrics.load_avg = load;
        }

        // System-wide open files
        if let Some(n) = sysctl_val::<c_int>(c"kern.num_files") {
            metrics.open_files_system = n.max(0) as usize;
        }

        // Kernel task & thread totals
        if let Some(pset) = self.read_processor_set_load() {
            metrics.kernel_tasks = pset.task_count.max(0) as usize;
            metrics.kernel_threads = pset.thread_count.max(0) as usize;
        }

        // Per-core CPU tick deltas
        if let Ok(ticks) = self.read_core_ticks() {
            if self.prev_ticks.len() == ticks.len() && !ticks.is_empty() {
                let mut sum_user = 0u64;
                let mut sum_sys = 0u64;
                let mut sum_idle = 0u64;
                let mut p_sum = 0.0f32;
                let mut p_cnt = 0usize;
                let mut e_sum = 0.0f32;
                let mut e_cnt = 0usize;

                let mut per_core = Vec::with_capacity(ticks.len());
                for (idx, (prev, cur)) in self.prev_ticks.iter().zip(ticks.iter()).enumerate() {
                    let du = cur[CPU_STATE_USER].wrapping_sub(prev[CPU_STATE_USER]) as u64
                        + cur[CPU_STATE_NICE].wrapping_sub(prev[CPU_STATE_NICE]) as u64;
                    let ds = cur[CPU_STATE_SYSTEM].wrapping_sub(prev[CPU_STATE_SYSTEM]) as u64;
                    let di = cur[CPU_STATE_IDLE].wrapping_sub(prev[CPU_STATE_IDLE]) as u64;
                    let tot = du + ds + di;

                    sum_user += du;
                    sum_sys += ds;
                    sum_idle += di;

                    let (user_pct, sys_pct, total_pct) = if tot > 0 {
                        let u = (du as f64 / tot as f64 * 100.0) as f32;
                        let s = (ds as f64 / tot as f64 * 100.0) as f32;
                        (u, s, (u + s).clamp(0.0, 100.0))
                    } else {
                        (0.0, 0.0, 0.0)
                    };

                    let kind = self
                        .topology
                        .core_kinds
                        .get(idx)
                        .copied()
                        .unwrap_or(CoreKind::Standard);

                    match kind {
                        CoreKind::Performance => {
                            p_sum += total_pct;
                            p_cnt += 1;
                        }
                        CoreKind::Efficiency => {
                            e_sum += total_pct;
                            e_cnt += 1;
                        }
                        CoreKind::Standard => {}
                    }

                    per_core.push(CoreUsage {
                        index: idx,
                        kind,
                        total_pct,
                        user_pct,
                        system_pct: sys_pct,
                    });
                }

                let grand = sum_user + sum_sys + sum_idle;
                if grand > 0 {
                    metrics.user_pct = (sum_user as f64 / grand as f64 * 100.0) as f32;
                    metrics.system_pct = (sum_sys as f64 / grand as f64 * 100.0) as f32;
                    metrics.total_pct = (metrics.user_pct + metrics.system_pct).clamp(0.0, 100.0);
                    metrics.idle_pct = (100.0 - metrics.total_pct).clamp(0.0, 100.0);
                }
                if p_cnt > 0 {
                    metrics.p_core_avg_pct = Some(p_sum / p_cnt as f32);
                }
                if e_cnt > 0 {
                    metrics.e_core_avg_pct = Some(e_sum / e_cnt as f32);
                }
                metrics.per_core = per_core;
            } else {
                metrics.per_core = (0..ticks.len())
                    .map(|index| CoreUsage {
                        index,
                        kind: self
                            .topology
                            .core_kinds
                            .get(index)
                            .copied()
                            .unwrap_or(CoreKind::Standard),
                        ..Default::default()
                    })
                    .collect();
            }
            self.prev_ticks = ticks;
        }

        metrics
    }

    fn read_core_ticks(&self) -> Result<Vec<[u32; 4]>, i32> {
        let mut num_cpus: ffi::natural_t = 0;
        let mut info: *mut ffi::integer_t = std::ptr::null_mut();
        let mut info_cnt: u32 = 0;

        let kr = unsafe {
            ffi::host_processor_info(
                self.host.0,
                PROCESSOR_CPU_LOAD_INFO,
                &mut num_cpus,
                &mut info,
                &mut info_cnt,
            )
        };
        if kr != KERN_SUCCESS || info.is_null() {
            return Err(kr);
        }

        let slice = unsafe { std::slice::from_raw_parts(info as *const u32, info_cnt as usize) };
        let mut out = Vec::with_capacity(num_cpus as usize);
        for &chunk in slice.as_chunks::<4>().0.iter().take(num_cpus as usize) {
            out.push(chunk);
        }

        // SAFETY: deallocate exact VM region returned by host_processor_info.
        unsafe {
            ffi::vm_deallocate(
                ffi::task_self(),
                info as usize,
                info_cnt as usize * size_of::<ffi::integer_t>(),
            );
        }
        Ok(out)
    }

    fn read_processor_set_load(&self) -> Option<processor_set_load_info> {
        let mut pset_raw: ffi::mach_port_t = 0;
        if unsafe { ffi::processor_set_default(self.host.0, &mut pset_raw) } != KERN_SUCCESS {
            return None;
        }
        let pset = MachPort(pset_raw);
        let mut info = processor_set_load_info::default();
        let mut count = PROCESSOR_SET_LOAD_INFO_COUNT;
        let kr = unsafe {
            ffi::processor_set_statistics(
                pset.0,
                PROCESSOR_SET_LOAD_INFO,
                (&mut info as *mut processor_set_load_info).cast(),
                &mut count,
            )
        };
        (kr == KERN_SUCCESS).then_some(info)
    }
}

impl Default for CpuBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn probe_topology() -> CpuTopology {
    let brand =
        sysctl_string(c"machdep.cpu.brand_string").unwrap_or_else(|| "Apple Silicon".into());
    let model_id = sysctl_string(c"hw.model").unwrap_or_default();
    let logical_cores = sysctl_int(c"hw.logicalcpu")
        .filter(|&n| n > 0)
        .map(|n| n as usize)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
        });
    let physical_cores = sysctl_int(c"hw.physicalcpu")
        .filter(|&n| n > 0)
        .map(|n| n as usize)
        .unwrap_or(logical_cores);
    let is_apple_silicon = sysctl_int(c"hw.optional.arm64") == Some(1);

    let mut performance_cores = 0usize;
    let mut efficiency_cores = 0usize;

    if let Some(nperf) = sysctl_int(c"hw.nperflevels").filter(|&n| n > 0) {
        for lvl in 0..nperf {
            let name_key = CString::new(format!("hw.perflevel{lvl}.name")).ok();
            let count_key = CString::new(format!("hw.perflevel{lvl}.logicalcpu")).ok();
            let name = name_key
                .as_deref()
                .and_then(sysctl_string)
                .unwrap_or_default();
            let cnt = count_key
                .as_deref()
                .and_then(sysctl_int)
                .unwrap_or(0)
                .max(0) as usize;
            if name.eq_ignore_ascii_case("Performance") {
                performance_cores += cnt;
            } else if name.eq_ignore_ascii_case("Efficiency") {
                efficiency_cores += cnt;
            }
        }
    }

    let mut core_kinds = vec![CoreKind::Standard; logical_cores];

    // Query IOKit IOPlatformDevice nodes ("cpu0", "cpu1", ...) for exact "cluster-type" ("E" / "P").
    let key_name = CfRef::string(c"name");
    let key_cluster = CfRef::string(c"cluster-type");
    let mut found_iokit_clusters = 0usize;

    each_io_service(c"IOPlatformDevice", |svc| {
        let Some(name) = io_property(svc, &key_name).and_then(|v| v.as_string()) else {
            return;
        };
        let Some(idx_str) = name.strip_prefix("cpu") else {
            return;
        };
        let Ok(idx) = idx_str.parse::<usize>() else {
            return;
        };
        if idx >= logical_cores {
            return;
        }
        if let Some(cluster) = io_property(svc, &key_cluster).and_then(|v| v.as_string()) {
            match cluster.as_str() {
                "P" => {
                    core_kinds[idx] = CoreKind::Performance;
                    found_iokit_clusters += 1;
                }
                "E" => {
                    core_kinds[idx] = CoreKind::Efficiency;
                    found_iokit_clusters += 1;
                }
                _ => {}
            }
        }
    });

    // Fallback when IODeviceTree cluster properties are absent (on Apple Silicon E-cores come first).
    if found_iokit_clusters == 0 && (performance_cores + efficiency_cores == logical_cores) {
        for (i, slot) in core_kinds.iter_mut().enumerate() {
            *slot = if i < efficiency_cores {
                CoreKind::Efficiency
            } else {
                CoreKind::Performance
            };
        }
    }

    CpuTopology {
        brand,
        model_id,
        logical_cores,
        physical_cores,
        performance_cores,
        efficiency_cores,
        core_kinds,
        is_apple_silicon,
    }
}

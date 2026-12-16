//! Native Windows CPU collector using `NtQuerySystemInformation(SystemProcessorPerformanceInformation)`,
//! `GetLogicalProcessorInformationEx` (exact hybrid P/E-core `EfficiencyClass`), `GetPerformanceInfo`,
//! `GetTickCount64`, and registry CPU metadata.

use std::mem::size_of;
use std::ptr;
use std::time::Duration;

use windows_sys::Wdk::System::SystemInformation::SystemProcessorPerformanceInformation;
use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows_sys::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GetSystemInfo, GetTickCount64, RelationProcessorCore,
    SYSTEM_INFO, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION;

use super::ffi::{nt_query_system_info, reg_read_string};
use crate::system::cpu::{CoreKind, CoreUsage, CpuMetrics, CpuTopology};

#[derive(Clone, Copy, Default)]
struct RawCoreTimes {
    idle: u64,
    kernel_only: u64,
    user: u64,
}

pub struct CpuBackend {
    topology: CpuTopology,
    prev_cores: Vec<RawCoreTimes>,
    scratch: Vec<u8>,
}

impl Default for CpuBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuBackend {
    pub fn new() -> Self {
        let topology = probe_topology();
        let mut scratch = Vec::with_capacity(16 * 1024);
        let prev_cores = read_core_times(&mut scratch);
        Self {
            topology,
            prev_cores,
            scratch,
        }
    }

    pub fn collect(&mut self) -> CpuMetrics {
        let mut metrics = CpuMetrics {
            topology: self.topology.clone(),
            ..Default::default()
        };

        let cur = read_core_times(&mut self.scratch);
        if !cur.is_empty() {
            let n = cur.len();
            if metrics.topology.logical_cores != n {
                metrics.topology.logical_cores = n;
                metrics.topology.core_kinds.resize(n, CoreKind::Standard);
            }

            let mut tot_u = 0u64;
            let mut tot_s = 0u64;
            let mut tot_all = 0u64;
            let mut p_sum = 0.0f32;
            let mut p_cnt = 0usize;
            let mut e_sum = 0.0f32;
            let mut e_cnt = 0usize;

            metrics.per_core.reserve(n);
            for (idx, c) in cur.iter().enumerate() {
                let kind = metrics
                    .topology
                    .core_kinds
                    .get(idx)
                    .copied()
                    .unwrap_or(CoreKind::Standard);

                let (user_pct, sys_pct, total_pct) = if let Some(prev) = self.prev_cores.get(idx) {
                    let du = c.user.saturating_sub(prev.user);
                    let ds = c.kernel_only.saturating_sub(prev.kernel_only);
                    let di = c.idle.saturating_sub(prev.idle);
                    let dt = du.saturating_add(ds).saturating_add(di);
                    tot_u = tot_u.saturating_add(du);
                    tot_s = tot_s.saturating_add(ds);
                    tot_all = tot_all.saturating_add(dt);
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
                        p_sum += total_pct;
                        p_cnt += 1;
                    }
                    CoreKind::Efficiency => {
                        e_sum += total_pct;
                        e_cnt += 1;
                    }
                    CoreKind::Standard => {}
                }

                metrics.per_core.push(CoreUsage {
                    index: idx,
                    kind,
                    total_pct,
                    user_pct,
                    system_pct: sys_pct,
                });
            }

            if tot_all > 0 {
                let inv = 100.0 / (tot_all as f32);
                metrics.user_pct = (tot_u as f32 * inv).clamp(0.0, 100.0);
                metrics.system_pct = (tot_s as f32 * inv).clamp(0.0, 100.0);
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

            self.prev_cores = cur;
        }

        let uptime_ms = unsafe { GetTickCount64() };
        metrics.uptime = Duration::from_millis(uptime_ms);

        let mut perf: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
        perf.cb = size_of::<PERFORMANCE_INFORMATION>() as u32;
        if unsafe { GetPerformanceInfo(&mut perf, perf.cb) } != 0 {
            metrics.kernel_tasks = perf.ProcessCount as usize;
            metrics.kernel_threads = perf.ThreadCount as usize;
            metrics.open_files_system = perf.HandleCount as usize;
        }

        metrics
    }
}

fn read_core_times(scratch: &mut Vec<u8>) -> Vec<RawCoreTimes> {
    let Ok(len) = nt_query_system_info(SystemProcessorPerformanceInformation, scratch) else {
        return Vec::new();
    };
    let elem_size = size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>();
    let count = len / elem_size;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let info = unsafe {
            ptr::read_unaligned(
                scratch
                    .as_ptr()
                    .add(i * elem_size)
                    .cast::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>(),
            )
        };
        let idle = info.IdleTime.max(0) as u64;
        // On Windows, `KernelTime` includes `IdleTime`, so subtract idle for true system time.
        let kernel_only = (info.KernelTime.max(0) as u64).saturating_sub(idle);
        let user = info.UserTime.max(0) as u64;
        out.push(RawCoreTimes {
            idle,
            kernel_only,
            user,
        });
    }
    out
}

fn probe_topology() -> CpuTopology {
    let mut sys_info: SYSTEM_INFO = unsafe { std::mem::zeroed() };
    unsafe { GetSystemInfo(&mut sys_info) };
    let logical_fallback = (sys_info.dwNumberOfProcessors as usize).max(1);

    let brand = reg_read_string(
        HKEY_LOCAL_MACHINE,
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
    .unwrap_or_else(|| "Windows Processor".into());

    let model_id = reg_read_string(
        HKEY_LOCAL_MACHINE,
        r"HARDWARE\DESCRIPTION\System\BIOS",
        "SystemProductName",
    )
    .unwrap_or_else(|| "Windows PC".into());

    let (logical, physical, core_kinds) = probe_windows_cores(logical_fallback);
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

fn probe_windows_cores(fallback_logical: usize) -> (usize, usize, Vec<CoreKind>) {
    let mut len: u32 = 0;
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, ptr::null_mut(), &mut len);
    }
    if len == 0 {
        return (
            fallback_logical,
            fallback_logical,
            vec![CoreKind::Standard; fallback_logical],
        );
    }
    let mut buf = vec![0u8; len as usize];
    if unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buf.as_mut_ptr()
                .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(),
            &mut len,
        )
    } == 0
    {
        return (
            fallback_logical,
            fallback_logical,
            vec![CoreKind::Standard; fallback_logical],
        );
    }

    let mut physical = 0usize;
    let mut efficiency_by_logical: Vec<(usize, u8)> = Vec::new();
    let mut off = 0usize;
    let total = (len as usize).min(buf.len());

    while off + size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() <= total {
        let entry = unsafe {
            &*(buf
                .as_ptr()
                .add(off)
                .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>())
        };
        let sz = entry.Size as usize;
        if sz == 0 || off + sz > total {
            break;
        }
        if entry.Relationship == RelationProcessorCore {
            physical += 1;
            let proc_rel = unsafe { &entry.Anonymous.Processor };
            let eff = proc_rel.EfficiencyClass;
            let mask = proc_rel.GroupMask[0].Mask;
            let group_base = (proc_rel.GroupMask[0].Group as usize) * 64;
            for bit in 0..(usize::BITS as usize) {
                if (mask & (1usize << bit)) != 0 {
                    efficiency_by_logical.push((group_base + bit, eff));
                }
            }
        }
        off += sz;
    }

    let logical = efficiency_by_logical
        .iter()
        .map(|&(idx, _)| idx + 1)
        .max()
        .unwrap_or(fallback_logical)
        .max(fallback_logical);
    let mut kinds = vec![CoreKind::Standard; logical];

    let min_eff = efficiency_by_logical.iter().map(|&(_, e)| e).min();
    let max_eff = efficiency_by_logical.iter().map(|&(_, e)| e).max();
    if let (Some(lo), Some(hi)) = (min_eff, max_eff)
        && hi > lo
    {
        for (idx, eff) in efficiency_by_logical {
            if let Some(slot) = kinds.get_mut(idx) {
                *slot = if eff >= hi {
                    CoreKind::Performance
                } else {
                    CoreKind::Efficiency
                };
            }
        }
    }

    (logical, physical.max(1), kinds)
}

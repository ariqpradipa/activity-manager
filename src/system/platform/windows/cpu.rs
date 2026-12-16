//! Native Windows CPU collector using `NtQuerySystemInformation` / `NtQuerySystemInformationEx`
//! (`SystemProcessorPerformanceInformation`), `GetLogicalProcessorInformationEx` (exact hybrid
//! P/E-core `EfficiencyClass`), `GetPerformanceInfo`, `GetTickCount64`, and registry CPU metadata.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr;
use std::sync::OnceLock;
use std::time::Duration;

use windows_sys::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS, SystemProcessorPerformanceInformation,
};
use windows_sys::Win32::Foundation::{NTSTATUS, STATUS_INFO_LENGTH_MISMATCH};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows_sys::Win32::System::SystemInformation::{
    GROUP_AFFINITY, GetLogicalProcessorInformationEx, GetSystemInfo, GetTickCount64,
    PROCESSOR_RELATIONSHIP, RelationProcessorCore, SYSTEM_INFO,
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows_sys::Win32::System::Threading::{
    ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetActiveProcessorGroupCount,
};
use windows_sys::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION;

use super::ffi::{reg_read_string, to_wide_null};
use crate::system::cpu::{CoreKind, CoreUsage, CpuMetrics, CpuTopology};

const _: () = {
    assert!(size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>() == 48);
    assert!(offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Relationship) == 0);
    assert!(offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size) == 4);
};

type NtQuerySystemInformationExFn = unsafe extern "system" fn(
    SYSTEM_INFORMATION_CLASS,
    *const c_void,
    u32,
    *mut c_void,
    u32,
    *mut u32,
) -> NTSTATUS;

#[derive(Clone, Copy, Default)]
struct RawCoreTimes {
    idle: u64,
    kernel_only: u64,
    user: u64,
}

pub struct CpuBackend {
    topology: CpuTopology,
    prev_cores: Vec<RawCoreTimes>,
    perf_scratch: Vec<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>,
}

impl Default for CpuBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuBackend {
    pub fn new() -> Self {
        let topology = probe_topology();
        let mut perf_scratch = Vec::with_capacity(topology.logical_cores.max(1));
        let prev_cores = read_core_times(&mut perf_scratch, topology.logical_cores);
        Self {
            topology,
            prev_cores,
            perf_scratch,
        }
    }

    pub fn collect(&mut self) -> CpuMetrics {
        let mut metrics = CpuMetrics {
            topology: self.topology.clone(),
            ..Default::default()
        };

        let cur = read_core_times(&mut self.perf_scratch, metrics.topology.logical_cores);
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

fn resolve_nt_query_system_info_ex() -> Option<NtQuerySystemInformationExFn> {
    static FN: OnceLock<Option<NtQuerySystemInformationExFn>> = OnceLock::new();
    *FN.get_or_init(|| {
        let ntdll = to_wide_null("ntdll.dll");
        let module = unsafe { GetModuleHandleW(ntdll.as_ptr()) };
        if module.is_null() {
            return None;
        }
        let proc_fn = unsafe { GetProcAddress(module, c"NtQuerySystemInformationEx".as_ptr().cast()) }?;
        Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, NtQuerySystemInformationExFn>(
                proc_fn,
            )
        })
    })
}

fn push_perf_entries(
    out: &mut Vec<RawCoreTimes>,
    slice: &[SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION],
) {
    for info in slice {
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
}

/// Queries `SystemProcessorPerformanceInformation` using an exact multiple of
/// `size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>()` (48 bytes).
///
/// Windows `ntoskrnl!ExpQuerySystemInformation` rejects buffer lengths that are not
/// exact multiples of 48 bytes with `STATUS_INFO_LENGTH_MISMATCH`.
fn query_perf_entries(
    scratch: &mut Vec<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>,
    expected_cores: usize,
    group: Option<u16>,
    nt_query_ex: Option<NtQuerySystemInformationExFn>,
) -> usize {
    let elem_size = size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>();
    let mut count = expected_cores.max(1);

    for _ in 0..4 {
        scratch.resize(count, SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION::default());
        let byte_len = (scratch.len() * elem_size) as u32;
        let mut ret_len: u32 = 0;
        let status = match (group, nt_query_ex) {
            (Some(group_id), Some(query_ex)) => unsafe {
                query_ex(
                    SystemProcessorPerformanceInformation,
                    (&raw const group_id).cast::<c_void>(),
                    size_of::<u16>() as u32,
                    scratch.as_mut_ptr().cast::<c_void>(),
                    byte_len,
                    &mut ret_len,
                )
            },
            _ => unsafe {
                NtQuerySystemInformation(
                    SystemProcessorPerformanceInformation,
                    scratch.as_mut_ptr().cast::<c_void>(),
                    byte_len,
                    &mut ret_len,
                )
            },
        };

        if status == 0 {
            return ((ret_len as usize) / elem_size).min(scratch.len());
        }
        if status == STATUS_INFO_LENGTH_MISMATCH {
            let returned = (ret_len as usize) / elem_size;
            if returned > 0 && returned != count {
                count = returned;
            } else {
                count = count.saturating_mul(2).min(1024);
            }
            continue;
        }
        break;
    }

    0
}

fn read_core_times(
    scratch: &mut Vec<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>,
    logical_hint: usize,
) -> Vec<RawCoreTimes> {
    let groups = unsafe { GetActiveProcessorGroupCount() };
    if groups > 1
        && let Some(query_ex) = resolve_nt_query_system_info_ex()
    {
        let mut out = Vec::with_capacity(logical_hint.max(groups as usize));
        for group in 0..groups {
            let group_cores = unsafe { GetActiveProcessorCount(group) } as usize;
            if group_cores == 0 {
                continue;
            }
            let n = query_perf_entries(scratch, group_cores, Some(group), Some(query_ex));
            push_perf_entries(&mut out, &scratch[..n]);
        }
        if !out.is_empty() {
            return out;
        }
    }

    let group0_cores = unsafe { GetActiveProcessorCount(0) } as usize;
    let expected = if group0_cores > 0 {
        group0_cores
    } else {
        logical_hint.max(1)
    };
    let n = query_perf_entries(scratch, expected, None, None);
    let mut out = Vec::with_capacity(n);
    push_perf_entries(&mut out, &scratch[..n]);
    out
}

fn probe_topology() -> CpuTopology {
    let active_all = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } as usize;
    let logical_fallback = if active_all > 0 {
        active_all
    } else {
        let mut sys_info: SYSTEM_INFO = unsafe { std::mem::zeroed() };
        unsafe { GetSystemInfo(&mut sys_info) };
        (sys_info.dwNumberOfProcessors as usize).max(1)
    };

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

    let total = (len as usize).min(buf.len());
    parse_processor_core_records(&buf[..total], fallback_logical)
}

fn parse_processor_core_records(
    buf: &[u8],
    fallback_logical: usize,
) -> (usize, usize, Vec<CoreKind>) {
    let header_size = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
    let group_mask_offset = offset_of!(PROCESSOR_RELATIONSHIP, GroupMask);
    let total = buf.len();
    let mut physical = 0usize;
    let mut efficiency_by_logical: Vec<(u16, usize, u8)> = Vec::new();
    let mut off = 0usize;

    while off + header_size <= total {
        let relationship = i32::from_ne_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
        let sz =
            u32::from_ne_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]) as usize;
        if sz < header_size || off + sz > total {
            break;
        }
        if relationship == RelationProcessorCore
            && sz >= header_size + size_of::<PROCESSOR_RELATIONSHIP>()
        {
            physical += 1;
            let proc_rel = unsafe {
                ptr::read_unaligned(
                    buf.as_ptr()
                        .add(off + header_size)
                        .cast::<PROCESSOR_RELATIONSHIP>(),
                )
            };
            let eff = proc_rel.EfficiencyClass;
            let group_count = proc_rel.GroupCount.max(1) as usize;
            let affinity_base = off + header_size + group_mask_offset;
            for g in 0..group_count {
                let g_off = affinity_base + g * size_of::<GROUP_AFFINITY>();
                if g_off + size_of::<GROUP_AFFINITY>() > off + sz {
                    break;
                }
                let affinity = unsafe {
                    ptr::read_unaligned(buf.as_ptr().add(g_off).cast::<GROUP_AFFINITY>())
                };
                let mask = affinity.Mask;
                let group = affinity.Group;
                for bit in 0..(usize::BITS as usize) {
                    if (mask & (1usize << bit)) != 0 {
                        efficiency_by_logical.push((group, bit, eff));
                    }
                }
            }
        }
        off += sz;
    }

    efficiency_by_logical.sort_unstable_by_key(|&(group, bit, _)| (group, bit));
    efficiency_by_logical.dedup_by_key(|e| (e.0, e.1));

    let logical = efficiency_by_logical.len().max(fallback_logical).max(1);
    let mut kinds = vec![CoreKind::Standard; logical];

    let min_eff = efficiency_by_logical.iter().map(|&(_, _, e)| e).min();
    let max_eff = efficiency_by_logical.iter().map(|&(_, _, e)| e).max();
    if let (Some(lo), Some(hi)) = (min_eff, max_eff)
        && hi > lo
    {
        for (idx, &(_, _, eff)) in efficiency_by_logical.iter().enumerate() {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_core_record(group: u16, mask: usize, eff: u8) -> Vec<u8> {
        let header_size = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
        let rec_size = header_size + size_of::<PROCESSOR_RELATIONSHIP>();
        let mut rec = vec![0u8; rec_size];
        rec[0..4].copy_from_slice(&RelationProcessorCore.to_ne_bytes());
        rec[4..8].copy_from_slice(&(rec_size as u32).to_ne_bytes());
        let rel = PROCESSOR_RELATIONSHIP {
            EfficiencyClass: eff,
            GroupCount: 1,
            GroupMask: [GROUP_AFFINITY {
                Mask: mask,
                Group: group,
                Reserved: [0; 3],
            }],
            ..Default::default()
        };
        unsafe {
            ptr::write_unaligned(
                rec.as_mut_ptr()
                    .add(header_size)
                    .cast::<PROCESSOR_RELATIONSHIP>(),
                rel,
            );
        }
        rec
    }

    #[test]
    fn parses_all_48_byte_processor_core_records_without_truncating_tail() {
        // Two 48-byte SMT cores (4 logical cores total = 96 bytes), matching a 4-vCPU runner.
        // Previously checking `off + size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() <= total`
        // (80 bytes) skipped the second core at offset 48.
        let mut buf = Vec::new();
        buf.extend_from_slice(&make_core_record(0, 0b0011, 1));
        buf.extend_from_slice(&make_core_record(0, 0b1100, 0));

        let (logical, physical, kinds) = parse_processor_core_records(&buf, 4);
        assert_eq!(logical, 4);
        assert_eq!(physical, 2);
        assert_eq!(
            kinds,
            vec![
                CoreKind::Performance,
                CoreKind::Performance,
                CoreKind::Efficiency,
                CoreKind::Efficiency,
            ]
        );
    }
}

//! Native Windows memory & commit/pagefile collector via `GlobalMemoryStatusEx`
//! and `GetPerformanceInfo`.

use std::mem::size_of;

use windows_sys::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use crate::system::memory::{MemoryMetrics, MemoryPressure};

pub struct MemoryBackend;

impl Default for MemoryBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryBackend {
    pub fn new() -> Self {
        Self
    }

    pub fn collect(&mut self) -> MemoryMetrics {
        let mut metrics = MemoryMetrics::default();

        let mut mem: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 {
            let total = mem.ullTotalPhys;
            let avail = mem.ullAvailPhys.min(total);
            let used = total.saturating_sub(avail);

            metrics.total_bytes = total;
            metrics.available_bytes = avail;
            metrics.free_bytes = avail;
            metrics.used_bytes = used;
            if total > 0 {
                metrics.used_pct = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
            }

            // Pagefile capacity beyond physical RAM.
            let commit_limit = mem.ullTotalPageFile;
            let commit_avail = mem.ullAvailPageFile.min(commit_limit);
            let commit_used = commit_limit.saturating_sub(commit_avail);
            metrics.swap_total_bytes = commit_limit.saturating_sub(total);
            metrics.swap_used_bytes = commit_used
                .saturating_sub(used)
                .min(metrics.swap_total_bytes);
            metrics.swap_free_bytes = metrics
                .swap_total_bytes
                .saturating_sub(metrics.swap_used_bytes);

            metrics.pressure = if mem.dwMemoryLoad >= 92 {
                MemoryPressure::Critical
            } else if mem.dwMemoryLoad >= 82 {
                MemoryPressure::Warning
            } else {
                MemoryPressure::Normal
            };
        }

        let mut perf: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
        perf.cb = size_of::<PERFORMANCE_INFORMATION>() as u32;
        if unsafe { GetPerformanceInfo(&mut perf, perf.cb) } != 0 {
            let page = perf.PageSize as u64;
            let wired = (perf.KernelNonpaged as u64).saturating_mul(page);
            let cached = (perf.SystemCache as u64).saturating_mul(page);
            metrics.wired_bytes = wired;
            metrics.cached_bytes = cached;
            metrics.app_bytes = metrics.used_bytes.saturating_sub(wired);
        } else {
            metrics.app_bytes = metrics.used_bytes;
        }

        metrics
    }
}

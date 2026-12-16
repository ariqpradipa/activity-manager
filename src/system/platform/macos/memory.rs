//! Native macOS Memory collector matching Apple Activity Monitor's exact VM accounting:
//! - App Memory = (internal - purgeable) * vm_kernel_page_size
//! - Wired Memory = wire_count * vm_kernel_page_size
//! - Compressed Memory = compressor_page_count * vm_kernel_page_size
//! - Cached Files = (external + purgeable) * vm_kernel_page_size
//! - Memory Used = App + Wired + Compressed
//! - Memory Pressure = `kern.memorystatus_vm_pressure_level` (1 Normal, 2 Warning, 4 Critical)
//! - Swap Activity = delta of `swapins + swapouts` pages/sec (distinguishes active thrashing
//!   from harmless cold swap!)

use std::time::Instant;

use super::ffi::{
    self, HOST_VM_INFO64, HOST_VM_INFO64_REV1_COUNT, KERN_SUCCESS, MachPort, kernel_page_size,
    sysctl_int, sysctl_uint, sysctl_val, vm_statistics64,
};
use crate::system::memory::{MemoryMetrics, MemoryPressure};

pub struct MemoryBackend {
    host: MachPort,
    total_bytes: u64,
    page_size: u64,
    prev: Option<(Instant, u64, u64, u64)>, // (timestamp, pageins, pageouts, swapins+swapouts)
}

impl MemoryBackend {
    pub fn new() -> Self {
        Self {
            host: MachPort::host_self(),
            total_bytes: sysctl_uint(c"hw.memsize").unwrap_or(0),
            page_size: kernel_page_size(),
            prev: None,
        }
    }

    pub fn collect(&mut self) -> MemoryMetrics {
        let mut metrics = MemoryMetrics {
            total_bytes: self.total_bytes,
            ..Default::default()
        };

        let mut vm = vm_statistics64::default();
        let mut count = HOST_VM_INFO64_REV1_COUNT;
        let kr = unsafe {
            ffi::host_statistics64(
                self.host.0,
                HOST_VM_INFO64,
                (&mut vm as *mut vm_statistics64).cast(),
                &mut count,
            )
        };

        let now = Instant::now();
        if kr == KERN_SUCCESS && self.total_bytes > 0 {
            let p = self.page_size;
            let app = (vm.internal_page_count as u64)
                .saturating_sub(vm.purgeable_count as u64)
                .saturating_mul(p);
            let wired = (vm.wire_count as u64).saturating_mul(p);
            let compressed = (vm.compressor_page_count as u64).saturating_mul(p);
            let cached =
                ((vm.external_page_count as u64) + (vm.purgeable_count as u64)).saturating_mul(p);
            let free = (vm.free_count as u64).saturating_mul(p);
            let used = app
                .saturating_add(wired)
                .saturating_add(compressed)
                .min(self.total_bytes);
            let available = self.total_bytes.saturating_sub(used);

            metrics.app_bytes = app;
            metrics.wired_bytes = wired;
            metrics.compressed_bytes = compressed;
            metrics.cached_bytes = cached;
            metrics.free_bytes = free;
            metrics.used_bytes = used;
            metrics.available_bytes = available;
            metrics.used_pct = (used as f64 / self.total_bytes as f64 * 100.0) as f32;

            let total_swap_pages = vm.swapins.saturating_add(vm.swapouts);
            if let Some((prev_t, prev_pi, prev_po, prev_sw)) = self.prev {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if dt > 0.05 {
                    metrics.pageins_per_sec = vm.pageins.saturating_sub(prev_pi) as f64 / dt;
                    metrics.pageouts_per_sec = vm.pageouts.saturating_sub(prev_po) as f64 / dt;
                    metrics.swap_pages_per_sec =
                        total_swap_pages.saturating_sub(prev_sw) as f64 / dt;
                }
            }
            self.prev = Some((now, vm.pageins, vm.pageouts, total_swap_pages));
        }

        if let Some(sw) = sysctl_val::<libc::xsw_usage>(c"vm.swapusage") {
            metrics.swap_total_bytes = sw.xsu_total;
            metrics.swap_used_bytes = sw.xsu_used;
            metrics.swap_free_bytes = sw.xsu_avail;
            metrics.swap_encrypted = sw.xsu_encrypted != 0;
        }

        if let Some(level) = sysctl_int(c"kern.memorystatus_vm_pressure_level") {
            metrics.pressure = MemoryPressure::from_kernel_level(level);
        }

        metrics
    }
}

impl Default for MemoryBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_mapping() {
        assert_eq!(MemoryPressure::from_kernel_level(1), MemoryPressure::Normal);
        assert_eq!(
            MemoryPressure::from_kernel_level(2),
            MemoryPressure::Warning
        );
        assert_eq!(
            MemoryPressure::from_kernel_level(4),
            MemoryPressure::Critical
        );
        assert_eq!(MemoryPressure::from_kernel_level(0), MemoryPressure::Normal);
    }
}

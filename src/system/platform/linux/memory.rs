//! Native Linux memory, swap, zram, paging, and PSI (Pressure Stall Information) collector
//! reading `/proc/meminfo`, `/proc/vmstat`, `/proc/pressure/memory`, and `/sys/block/zram*`.

use std::fs;
use std::time::Instant;

use crate::system::memory::{MemoryMetrics, MemoryPressure};

pub struct MemoryBackend {
    prev_vmstat: Option<(Instant, u64, u64, u64)>, // (ts, pgpgin, pgpgout, pswpin+pswpout)
}

impl Default for MemoryBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryBackend {
    pub fn new() -> Self {
        Self { prev_vmstat: None }
    }

    pub fn collect(&mut self) -> MemoryMetrics {
        let mut metrics = MemoryMetrics::default();

        if let Ok(content) = fs::read_to_string("/proc/meminfo") {
            let mut total = 0u64;
            let mut free = 0u64;
            let mut available: Option<u64> = None;
            let mut buffers = 0u64;
            let mut cached = 0u64;
            let mut sreclaimable = 0u64;
            let mut sunreclaim = 0u64;
            let mut kernel_stack = 0u64;
            let mut page_tables = 0u64;
            let mut swap_total = 0u64;
            let mut swap_free = 0u64;
            let mut zswap = 0u64;

            for line in content.lines() {
                let Some((k, rest)) = line.split_once(':') else {
                    continue;
                };
                let val_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                let bytes = val_kb.saturating_mul(1024);
                match k.trim() {
                    "MemTotal" => total = bytes,
                    "MemFree" => free = bytes,
                    "MemAvailable" => available = Some(bytes),
                    "Buffers" => buffers = bytes,
                    "Cached" => cached = bytes,
                    "SReclaimable" => sreclaimable = bytes,
                    "SUnreclaim" => sunreclaim = bytes,
                    "KernelStack" => kernel_stack = bytes,
                    "PageTables" => page_tables = bytes,
                    "SwapTotal" => swap_total = bytes,
                    "SwapFree" => swap_free = bytes,
                    "Zswap" => zswap = bytes,
                    _ => {}
                }
            }

            let avail = available
                .unwrap_or_else(|| {
                    free.saturating_add(buffers)
                        .saturating_add(cached)
                        .saturating_add(sreclaimable)
                })
                .min(total);
            let used = total.saturating_sub(avail);
            let wired = sunreclaim
                .saturating_add(kernel_stack)
                .saturating_add(page_tables);
            let compressed = if zswap > 0 {
                zswap
            } else {
                read_zram_compressed_bytes()
            };
            let cached_files = buffers.saturating_add(cached).saturating_add(sreclaimable);
            let app = used.saturating_sub(wired).saturating_sub(compressed);

            metrics.total_bytes = total;
            metrics.free_bytes = free;
            metrics.available_bytes = avail;
            metrics.used_bytes = used;
            metrics.wired_bytes = wired;
            metrics.compressed_bytes = compressed;
            metrics.cached_bytes = cached_files;
            metrics.app_bytes = app;
            metrics.swap_total_bytes = swap_total;
            metrics.swap_free_bytes = swap_free;
            metrics.swap_used_bytes = swap_total.saturating_sub(swap_free);
            if total > 0 {
                metrics.used_pct = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
            }
        }

        // Paging and swap activity deltas from `/proc/vmstat`.
        let now = Instant::now();
        if let Some((pgpgin, pgpgout, pswp_total)) = read_vmstat_counters() {
            if let Some((prev_t, p_in, p_out, p_swp)) = self.prev_vmstat {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if dt > 0.05 {
                    metrics.pageins_per_sec = pgpgin.saturating_sub(p_in) as f64 / dt;
                    metrics.pageouts_per_sec = pgpgout.saturating_sub(p_out) as f64 / dt;
                    metrics.swap_pages_per_sec = pswp_total.saturating_sub(p_swp) as f64 / dt;
                }
            }
            self.prev_vmstat = Some((now, pgpgin, pgpgout, pswp_total));
        }

        // Kernel PSI memory pressure (`/proc/pressure/memory`) with graceful fallback.
        metrics.pressure = read_psi_memory_pressure(metrics.used_pct, metrics.swap_pages_per_sec);
        metrics
    }
}

fn read_vmstat_counters() -> Option<(u64, u64, u64)> {
    let content = fs::read_to_string("/proc/vmstat").ok()?;
    let mut pgpgin = 0u64;
    let mut pgpgout = 0u64;
    let mut pswpin = 0u64;
    let mut pswpout = 0u64;
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(k) = parts.next() else { continue };
        let Some(v) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        match k {
            "pgpgin" => pgpgin = v,
            "pgpgout" => pgpgout = v,
            "pswpin" => pswpin = v,
            "pswpout" => pswpout = v,
            _ => {}
        }
    }
    Some((pgpgin, pgpgout, pswpin.saturating_add(pswpout)))
}

fn read_zram_compressed_bytes() -> u64 {
    let Ok(entries) = fs::read_dir("/sys/block") else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("zram") {
            continue;
        }
        // `/sys/block/zramX/mm_stat` field #1 is `compr_data_size` (bytes).
        if let Ok(stat) = fs::read_to_string(entry.path().join("mm_stat"))
            && let Some(compr) = stat
                .split_whitespace()
                .nth(1)
                .and_then(|v| v.parse::<u64>().ok())
        {
            total = total.saturating_add(compr);
        }
    }
    total
}

fn read_psi_memory_pressure(used_pct: f32, swap_pages_ps: f64) -> MemoryPressure {
    if let Ok(content) = fs::read_to_string("/proc/pressure/memory") {
        let mut some_avg10 = 0.0f32;
        let mut full_avg10 = 0.0f32;
        for line in content.lines() {
            let avg10 = line
                .split_whitespace()
                .find_map(|tok| tok.strip_prefix("avg10="))
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(0.0);
            if line.starts_with("some ") {
                some_avg10 = avg10;
            } else if line.starts_with("full ") {
                full_avg10 = avg10;
            }
        }
        if full_avg10 >= 10.0 || some_avg10 >= 40.0 || used_pct >= 94.0 {
            return MemoryPressure::Critical;
        }
        if some_avg10 >= 10.0 || used_pct >= 85.0 {
            return MemoryPressure::Warning;
        }
        return MemoryPressure::Normal;
    }

    if used_pct >= 93.0 || (used_pct >= 85.0 && swap_pages_ps >= 500.0) {
        MemoryPressure::Critical
    } else if used_pct >= 84.0 {
        MemoryPressure::Warning
    } else {
        MemoryPressure::Normal
    }
}

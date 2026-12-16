//! Tabular-friendly formatting utilities for memory, throughput, CPU %, and durations.

use std::time::Duration;

/// Formats bytes using binary units (B, KB, MB, GB, TB — macOS memory convention: 1024 base).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;

    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        if b >= 100.0 * MB {
            format!("{:.0} MB", b / MB)
        } else {
            format!("{:.1} MB", b / MB)
        }
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats disk capacities using decimal SI units (macOS Finder storage convention: 1000 base).
pub fn format_storage_bytes(bytes: u64) -> String {
    const KB: f64 = 1000.0;
    const MB: f64 = KB * 1000.0;
    const GB: f64 = MB * 1000.0;
    const TB: f64 = GB * 1000.0;

    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Formats byte throughput (`B/s`, `KB/s`, `MB/s`, `GB/s`).
pub fn format_rate(bps: f64) -> String {
    if !bps.is_finite() || bps < 1.0 {
        return "0 B/s".into();
    }
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    if bps >= GB {
        format!("{:.2} GB/s", bps / GB)
    } else if bps >= MB {
        if bps >= 100.0 * MB {
            format!("{:.0} MB/s", bps / MB)
        } else {
            format!("{:.1} MB/s", bps / MB)
        }
    } else if bps >= KB {
        if bps >= 100.0 * KB {
            format!("{:.0} KB/s", bps / KB)
        } else {
            format!("{:.1} KB/s", bps / KB)
        }
    } else {
        format!("{:.0} B/s", bps)
    }
}

pub fn format_cpu_pct(pct: f32) -> String {
    if !pct.is_finite() || pct < 0.05 {
        "0.0%".into()
    } else if pct >= 100.0 {
        format!("{pct:.0}%")
    } else {
        format!("{pct:.1}%")
    }
}

pub fn format_duration_uptime(d: Duration) -> String {
    let total_secs = d.as_secs();
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let mins = (total_secs % 3_600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m {}s", total_secs % 60)
    }
}

pub fn format_cpu_time_ns(ns: u64) -> String {
    let total_secs = ns / 1_000_000_000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    let tenths = (ns % 1_000_000_000) / 100_000_000;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else if mins > 0 {
        format!("{mins}:{secs:02}.{tenths}")
    } else {
        format!("{secs}.{tenths}s")
    }
}

pub fn format_link_speed(bps: u64) -> String {
    if bps == 0 {
        return "—".into();
    }
    if bps >= 1_000_000_000 {
        format!("{:.1} Gbps", bps as f64 / 1e9)
    } else if bps >= 1_000_000 {
        format!("{:.0} Mbps", bps as f64 / 1e6)
    } else {
        format!("{:.0} Kbps", bps as f64 / 1e3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_formatting() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(15 * 1024 * 1024), "15.0 MB");
        assert_eq!(format_bytes(256 * 1024 * 1024), "256 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    }

    #[test]
    fn rate_formatting() {
        assert_eq!(format_rate(0.0), "0 B/s");
        assert_eq!(format_rate(1536.0), "1.5 KB/s");
        assert_eq!(format_rate(12.5 * 1024.0 * 1024.0), "12.5 MB/s");
    }
}

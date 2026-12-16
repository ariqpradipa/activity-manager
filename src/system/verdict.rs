//! Plain-language System Health Verdict engine.
//!
//! Turns raw kernel counters into concise, actionable diagnoses (e.g., distinguishing active
//! swap thrashing from harmless idle swap, identifying runaway CPU consumers, memory pressure,
//! thermal throttling, or critically low disk space).

use super::SystemSnapshot;
use super::memory::MemoryPressure;
use super::power::ThermalState;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Healthy,
    Advisory,
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerdictTarget {
    Processes,
    Cpu,
    Memory,
    Disk,
    Thermal,
}

#[derive(Clone, Debug)]
pub struct HealthFinding {
    pub severity: Severity,
    pub target: VerdictTarget,
    pub title: String,
    pub detail: String,
    pub focus_pid: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct SystemVerdict {
    pub overall: Severity,
    pub headline: String,
    pub findings: Vec<HealthFinding>,
}

pub fn evaluate(snapshot: &SystemSnapshot) -> SystemVerdict {
    let mut findings = Vec::new();

    // 1. Memory Pressure & active swap thrashing
    match snapshot.memory.pressure {
        MemoryPressure::Critical => {
            let top_mem = snapshot
                .processes
                .iter()
                .filter_map(|p| p.memory_footprint.map(|m| (p, m)))
                .max_by_key(|&(_, m)| m);
            let culprit = top_mem
                .map(|(p, m)| {
                    format!(
                        " Largest: {} ({:.1} GB).",
                        p.name,
                        m as f64 / 1_073_741_824.0
                    )
                })
                .unwrap_or_default();
            findings.push(HealthFinding {
                severity: Severity::Critical,
                target: VerdictTarget::Memory,
                title: "Critical memory pressure".into(),
                detail: format!(
                    "macOS is aggressively compressing and swapping RAM ({:.0} swap pages/s).{culprit}",
                    snapshot.memory.swap_pages_per_sec
                ),
                focus_pid: top_mem.map(|(p, _)| p.pid),
            });
        }
        MemoryPressure::Warning => {
            if snapshot.memory.swap_pages_per_sec > 250.0 {
                findings.push(HealthFinding {
                    severity: Severity::Warning,
                    target: VerdictTarget::Memory,
                    title: "Elevated memory pressure with active swapping".into(),
                    detail: format!(
                        "{:.0} pages/s moving to swap ({:.1} GB swap used). Closing unused memory-heavy apps will restore snappiness.",
                        snapshot.memory.swap_pages_per_sec,
                        snapshot.memory.swap_used_bytes as f64 / 1_073_741_824.0
                    ),
                    focus_pid: None,
                });
            } else {
                findings.push(HealthFinding {
                    severity: Severity::Advisory,
                    target: VerdictTarget::Memory,
                    title: "Elevated memory pressure".into(),
                    detail: format!(
                        "{:.0}% RAM in active/wired/compressed use ({:.1} GB swap on disk, low active paging).",
                        snapshot.memory.used_pct,
                        snapshot.memory.swap_used_bytes as f64 / 1_073_741_824.0
                    ),
                    focus_pid: None,
                });
            }
        }
        MemoryPressure::Normal => {}
    }

    // 2. Thermal state
    match snapshot.power.thermal {
        ThermalState::Critical => findings.push(HealthFinding {
            severity: Severity::Critical,
            target: VerdictTarget::Thermal,
            title: "Critical thermal pressure".into(),
            detail: "macOS is throttling CPU/GPU performance to reduce heat.".into(),
            focus_pid: None,
        }),
        ThermalState::Serious => findings.push(HealthFinding {
            severity: Severity::Warning,
            target: VerdictTarget::Thermal,
            title: "High thermal load".into(),
            detail: "System temperature is elevated; fans or frequency scaling may engage.".into(),
            focus_pid: None,
        }),
        _ => {}
    }

    // 3. Runaway CPU process or saturated CPU
    let cores = snapshot.cpu.topology.logical_cores.max(1) as f32;
    if let Some((top_proc, top_cpu)) = snapshot
        .processes
        .iter()
        .filter_map(|p| p.cpu_pct.map(|c| (p, c)))
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    {
        if top_cpu >= 90.0 && snapshot.cpu.total_pct >= 65.0 {
            findings.push(HealthFinding {
                severity: Severity::Warning,
                target: VerdictTarget::Processes,
                title: format!("{} is using {:.0}% CPU", top_proc.name, top_cpu),
                detail: format!(
                    "System CPU is at {:.0}% across {} logical cores.",
                    snapshot.cpu.total_pct, cores as usize
                ),
                focus_pid: Some(top_proc.pid),
            });
        } else if snapshot.cpu.total_pct >= 85.0 {
            findings.push(HealthFinding {
                severity: Severity::Warning,
                target: VerdictTarget::Cpu,
                title: format!("Heavy CPU utilization ({:.0}%)", snapshot.cpu.total_pct),
                detail: format!(
                    "Load average {:.2}, {:.2}, {:.2}.",
                    snapshot.cpu.load_avg[0], snapshot.cpu.load_avg[1], snapshot.cpu.load_avg[2]
                ),
                focus_pid: None,
            });
        }
    }

    // 4. Low boot volume space
    if let Some(boot) = snapshot.disk.volumes.iter().find(|v| v.is_boot) {
        if boot.used_pct >= 95.0 {
            findings.push(HealthFinding {
                severity: Severity::Critical,
                target: VerdictTarget::Disk,
                title: format!("Boot disk almost full ({:.0}% used)", boot.used_pct),
                detail: format!(
                    "Only {:.1} GB free on {}. macOS needs free space for swap and updates.",
                    boot.available_bytes as f64 / 1_000_000_000.0,
                    boot.name
                ),
                focus_pid: None,
            });
        } else if boot.used_pct >= 90.0 {
            findings.push(HealthFinding {
                severity: Severity::Advisory,
                target: VerdictTarget::Disk,
                title: format!("Low boot disk space ({:.0}% used)", boot.used_pct),
                detail: format!(
                    "{:.1} GB remaining on {}.",
                    boot.available_bytes as f64 / 1_000_000_000.0,
                    boot.name
                ),
                focus_pid: None,
            });
        }
    }

    findings.sort_by_key(|a| std::cmp::Reverse(a.severity));

    let overall = findings
        .first()
        .map(|f| f.severity)
        .unwrap_or(Severity::Healthy);

    let headline = match findings.len() {
        0 => "System running smoothly · Nominal memory & thermal pressure".into(),
        1 => format!("{} — {}", findings[0].title, findings[0].detail),
        n => format!("{} (+{} more)", findings[0].title, n - 1),
    };

    SystemVerdict {
        overall,
        headline,
        findings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::cpu::CpuMetrics;
    use crate::system::disk::{DiskMetrics, VolumeInfo};
    use crate::system::gpu::GpuMetrics;
    use crate::system::memory::MemoryMetrics;
    use crate::system::network::NetworkMetrics;
    use crate::system::power::PowerMetrics;
    use std::time::Duration;

    fn base_snap() -> SystemSnapshot {
        SystemSnapshot {
            seq: 1,
            sweep_duration: Duration::from_millis(3),
            self_uid: 501,
            cpu: CpuMetrics::default(),
            memory: MemoryMetrics {
                total_bytes: 16 * 1024 * 1024 * 1024,
                used_bytes: 8 * 1024 * 1024 * 1024,
                used_pct: 50.0,
                pressure: MemoryPressure::Normal,
                ..Default::default()
            },
            disk: DiskMetrics {
                volumes: vec![VolumeInfo {
                    mount_point: "/".into(),
                    name: "Macintosh HD".into(),
                    fs_type: "apfs".into(),
                    total_bytes: 500_000_000_000,
                    available_bytes: 200_000_000_000,
                    used_bytes: 300_000_000_000,
                    used_pct: 60.0,
                    is_boot: true,
                }],
                ..Default::default()
            },
            network: NetworkMetrics::default(),
            gpu: GpuMetrics::default(),
            power: PowerMetrics::default(),
            processes: Vec::new(),
            verdict: SystemVerdict {
                overall: Severity::Healthy,
                headline: String::new(),
                findings: Vec::new(),
            },
        }
    }

    #[test]
    fn evaluates_healthy_warning_and_critical_states() {
        let mut snap = base_snap();
        let v = evaluate(&snap);
        assert_eq!(v.overall, Severity::Healthy);
        assert!(v.findings.is_empty());

        snap.memory.pressure = MemoryPressure::Warning;
        snap.memory.swap_pages_per_sec = 500.0;
        let v = evaluate(&snap);
        assert_eq!(v.overall, Severity::Warning);
        assert_eq!(v.findings[0].target, VerdictTarget::Memory);

        snap.memory.pressure = MemoryPressure::Critical;
        let v = evaluate(&snap);
        assert_eq!(v.overall, Severity::Critical);

        snap.memory.pressure = MemoryPressure::Normal;
        snap.disk.volumes[0].used_pct = 96.0;
        let v = evaluate(&snap);
        assert_eq!(v.overall, Severity::Critical);
        assert_eq!(v.findings[0].target, VerdictTarget::Disk);
    }
}

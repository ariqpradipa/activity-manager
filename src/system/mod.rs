//! Unified cross-platform native telemetry engine (macOS, Linux, Windows).

pub mod control;
pub mod cpu;
pub mod disk;
pub mod glossary;
pub mod gpu;
pub mod inspect;
pub mod memory;
pub mod network;
pub mod platform;
pub mod ports;
pub mod power;
pub mod process;
pub mod process_net;
pub mod verdict;

use std::collections::VecDeque;
use std::time::Duration;

use cpu::{CpuCollector, CpuMetrics};
use disk::{DiskCollector, DiskMetrics};
use gpu::{GpuCollector, GpuMetrics};
use memory::{MemoryCollector, MemoryMetrics};
use network::{NetworkCollector, NetworkMetrics};
use power::{PowerCollector, PowerMetrics};
use process::{ProcessCollector, ProcessInfo};
use process_net::ProcessNetMonitor;
use verdict::SystemVerdict;

pub use platform::{PLATFORM_META, PlatformMeta};

pub const HISTORY_LEN: usize = 90;

#[derive(Clone, Debug)]
pub struct HistorySeries {
    pub cpu_total: VecDeque<f32>,
    pub cpu_system: VecDeque<f32>,
    pub memory_pct: VecDeque<f32>,
    pub gpu_pct: VecDeque<f32>,
    pub disk_read_mbs: VecDeque<f32>,
    pub disk_write_mbs: VecDeque<f32>,
    pub net_rx_kbs: VecDeque<f32>,
    pub net_tx_kbs: VecDeque<f32>,
}

impl Default for HistorySeries {
    fn default() -> Self {
        Self::new()
    }
}

impl HistorySeries {
    pub fn new() -> Self {
        Self {
            cpu_total: VecDeque::with_capacity(HISTORY_LEN),
            cpu_system: VecDeque::with_capacity(HISTORY_LEN),
            memory_pct: VecDeque::with_capacity(HISTORY_LEN),
            gpu_pct: VecDeque::with_capacity(HISTORY_LEN),
            disk_read_mbs: VecDeque::with_capacity(HISTORY_LEN),
            disk_write_mbs: VecDeque::with_capacity(HISTORY_LEN),
            net_rx_kbs: VecDeque::with_capacity(HISTORY_LEN),
            net_tx_kbs: VecDeque::with_capacity(HISTORY_LEN),
        }
    }

    fn push_capped(buf: &mut VecDeque<f32>, val: f32) {
        if buf.len() >= HISTORY_LEN {
            buf.pop_front();
        }
        buf.push_back(if val.is_finite() { val.max(0.0) } else { 0.0 });
    }

    pub fn record(&mut self, snap: &SystemSnapshot) {
        Self::push_capped(&mut self.cpu_total, snap.cpu.total_pct);
        Self::push_capped(&mut self.cpu_system, snap.cpu.system_pct);
        Self::push_capped(&mut self.memory_pct, snap.memory.used_pct);
        Self::push_capped(&mut self.gpu_pct, snap.gpu.primary_util_pct);
        Self::push_capped(
            &mut self.disk_read_mbs,
            (snap.disk.read_bps / 1_048_576.0) as f32,
        );
        Self::push_capped(
            &mut self.disk_write_mbs,
            (snap.disk.write_bps / 1_048_576.0) as f32,
        );
        Self::push_capped(&mut self.net_rx_kbs, (snap.network.rx_bps / 1024.0) as f32);
        Self::push_capped(&mut self.net_tx_kbs, (snap.network.tx_bps / 1024.0) as f32);
    }
}

#[derive(Clone, Debug)]
pub struct SystemSnapshot {
    pub seq: u64,
    pub sweep_duration: Duration,
    pub self_uid: u32,
    pub cpu: CpuMetrics,
    pub memory: MemoryMetrics,
    pub disk: DiskMetrics,
    pub network: NetworkMetrics,
    pub gpu: GpuMetrics,
    pub power: PowerMetrics,
    pub processes: Vec<ProcessInfo>,
    pub verdict: SystemVerdict,
}

pub struct SystemCollector {
    seq: u64,
    cpu: CpuCollector,
    memory: MemoryCollector,
    disk: DiskCollector,
    network: NetworkCollector,
    gpu: GpuCollector,
    power: PowerCollector,
    process: ProcessCollector,
    process_net: ProcessNetMonitor,
}

impl Default for SystemCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemCollector {
    pub fn new() -> Self {
        Self {
            seq: 0,
            cpu: CpuCollector::new(),
            memory: MemoryCollector::new(),
            disk: DiskCollector::new(),
            network: NetworkCollector::new(),
            gpu: GpuCollector::new(),
            power: PowerCollector::new(),
            process: ProcessCollector::new(),
            process_net: ProcessNetMonitor::new(),
        }
    }

    pub fn set_paused(&self, paused: bool) {
        self.process_net.set_paused(paused);
    }

    pub fn collect(&mut self) -> SystemSnapshot {
        let start = std::time::Instant::now();
        self.seq += 1;

        let cpu = self.cpu.collect();
        let memory = self.memory.collect();
        let disk = self.disk.collect();
        let network = self.network.collect();
        let gpu = self.gpu.collect();
        let power = self.power.collect();
        let mut processes = self.process.collect(cpu.topology.logical_cores);

        let (net_ready, net_by_pid) = self.process_net.snapshot();
        if net_ready {
            for proc in &mut processes {
                if let Some(ns) = net_by_pid.get(&proc.pid) {
                    proc.net_rx_bps = Some(ns.rx_bps);
                    proc.net_tx_bps = Some(ns.tx_bps);
                    proc.net_rx_total = Some(ns.total_rx_bytes);
                    proc.net_tx_total = Some(ns.total_tx_bytes);
                } else {
                    proc.net_rx_bps = Some(0.0);
                    proc.net_tx_bps = Some(0.0);
                    proc.net_rx_total = Some(0);
                    proc.net_tx_total = Some(0);
                }
            }
        }

        let mut snap = SystemSnapshot {
            seq: self.seq,
            sweep_duration: start.elapsed(),
            self_uid: self.process.self_uid(),
            cpu,
            memory,
            disk,
            network,
            gpu,
            power,
            processes,
            verdict: SystemVerdict {
                overall: verdict::Severity::Healthy,
                headline: String::new(),
                findings: Vec::new(),
            },
        };
        snap.verdict = verdict::evaluate(&snap);
        snap.sweep_duration = start.elapsed();
        snap
    }
}

//! Cross-platform process telemetry types and collector facade.

use std::collections::VecDeque;
use std::sync::Arc;

use super::glossary::GlossaryEntry;
use super::platform::current::process as backend;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessStatus {
    Running,
    Sleeping,
    Stopped,
    Idle,
    Unknown,
}

impl ProcessStatus {
    pub fn label(self) -> &'static str {
        match self {
            ProcessStatus::Running => "Running",
            ProcessStatus::Sleeping => "Sleeping",
            ProcessStatus::Stopped => "Paused",
            ProcessStatus::Idle => "Idle",
            ProcessStatus::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessKind {
    App,
    Background,
    System,
}

impl ProcessKind {
    pub fn label(self) -> &'static str {
        match self {
            ProcessKind::App => "App",
            ProcessKind::Background => "Background",
            ProcessKind::System => "System",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessArch {
    /// ARM64 / Apple Silicon (`Apple` on macOS, `ARM64` on Linux/Windows).
    AppleSilicon,
    /// Translated x86_64 running under Rosetta 2 on Apple Silicon.
    Rosetta,
    /// 64-bit x86_64 (`Intel` on macOS, `x86_64` on Linux/Windows).
    Intel,
    /// 32-bit x86 / WOW64 process on Linux or Windows.
    X86,
    Unknown,
}

impl ProcessArch {
    pub fn label(self) -> &'static str {
        #[cfg(target_os = "macos")]
        {
            match self {
                ProcessArch::AppleSilicon => "Apple",
                ProcessArch::Rosetta => "Rosetta",
                ProcessArch::Intel => "Intel",
                ProcessArch::X86 => "x86",
                ProcessArch::Unknown => "—",
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            match self {
                ProcessArch::AppleSilicon => "ARM64",
                ProcessArch::Rosetta => "Rosetta",
                ProcessArch::Intel => "x86_64",
                ProcessArch::X86 => "x86",
                ProcessArch::Unknown => "—",
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub uid: u32,
    pub user: Arc<str>,
    pub name: String,
    pub bundle_name: Option<Arc<str>>,
    pub exe_path: Option<Arc<str>>,
    pub command_line: Option<Arc<str>>,
    pub status: ProcessStatus,
    pub kind: ProcessKind,
    pub arch: ProcessArch,
    pub has_window: bool,
    pub is_restricted: bool,
    pub nice: i32,
    pub start_time_us: u64,

    // Live resource metrics (None when restricted by OS security boundaries)
    /// Activity Monitor-style CPU% (100% = 1 full core, up to `100 * logical_cores`%).
    pub cpu_pct: Option<f32>,
    /// Cumulative CPU time in nanoseconds.
    pub cpu_time_ns: Option<u64>,
    /// Physical memory footprint (macOS `ri_phys_footprint`, Linux RSS/PSS, Windows Private/Working Set).
    pub memory_footprint: Option<u64>,
    /// Lifetime peak memory footprint.
    pub memory_peak: Option<u64>,
    /// Resident Set Size / Working Set.
    pub memory_rss: Option<u64>,
    /// Virtual memory size.
    pub memory_virtual: Option<u64>,
    /// Disk read rate (bytes/sec).
    pub disk_read_bps: Option<f64>,
    /// Disk write rate (bytes/sec).
    pub disk_write_bps: Option<f64>,
    /// Cumulative disk bytes read.
    pub disk_read_total: Option<u64>,
    /// Cumulative disk bytes written.
    pub disk_write_total: Option<u64>,
    /// Live network receive rate (bytes/sec).
    pub net_rx_bps: Option<f64>,
    /// Live network transmit rate (bytes/sec).
    pub net_tx_bps: Option<f64>,
    /// Cumulative network bytes received.
    pub net_rx_total: Option<u64>,
    /// Cumulative network bytes sent.
    pub net_tx_total: Option<u64>,
    /// Idle wakeups per second (power impact indicator on macOS).
    pub idle_wakeups_ps: Option<f32>,
    pub threads: Option<u32>,
    pub open_fds: Option<u32>,
    pub page_faults: Option<u32>,
    pub context_switches: Option<u32>,
    pub glossary: Option<GlossaryEntry>,
}

impl ProcessInfo {
    /// Display name for grouping (app bundle / package / normalized group if present, else process name).
    pub fn group_key(&self) -> &str {
        self.bundle_name.as_deref().unwrap_or(&self.name)
    }

    pub fn disk_total_bps(&self) -> Option<f64> {
        match (self.disk_read_bps, self.disk_write_bps) {
            (Some(r), Some(w)) => Some(r + w),
            (Some(r), None) => Some(r),
            (None, Some(w)) => Some(w),
            (None, None) => None,
        }
    }

    pub fn net_total_bps(&self) -> Option<f64> {
        match (self.net_rx_bps, self.net_tx_bps) {
            (Some(r), Some(t)) => Some(r + t),
            (Some(r), None) => Some(r),
            (None, Some(t)) => Some(t),
            (None, None) => None,
        }
    }

    pub fn net_total_bytes(&self) -> Option<u64> {
        match (self.net_rx_total, self.net_tx_total) {
            (Some(r), Some(t)) => Some(r.saturating_add(t)),
            (Some(r), None) => Some(r),
            (None, Some(t)) => Some(t),
            (None, None) => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProcessHistory {
    pub cpu: VecDeque<f32>,
    pub memory_mb: VecDeque<f32>,
    pub net_kbs: VecDeque<f32>,
}

pub struct ProcessCollector(backend::ProcessBackend);

impl Default for ProcessCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessCollector {
    pub fn new() -> Self {
        Self(backend::ProcessBackend::new())
    }

    pub fn self_uid(&self) -> u32 {
        self.0.self_uid()
    }

    pub fn collect(&mut self, logical_cpus: usize) -> Vec<ProcessInfo> {
        self.0.collect(logical_cpus)
    }
}

/// Normalizes our own executable name (`activity-manager` / `activity-manager.exe`)
/// to `"Activity Manager"` consistently across macOS, Linux, and Windows.
pub(crate) fn normalize_self_display_name(
    raw_name: String,
    bundle_name: Option<Arc<str>>,
) -> (String, Option<Arc<str>>) {
    if raw_name.eq_ignore_ascii_case("activity-manager")
        || raw_name.eq_ignore_ascii_case("activity-manager.exe")
    {
        (
            "Activity Manager".to_string(),
            Some(Arc::from("Activity Manager")),
        )
    } else {
        (raw_name, bundle_name)
    }
}

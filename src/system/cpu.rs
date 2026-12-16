//! Cross-platform CPU telemetry types and collector facade.

use std::time::Duration;

use super::platform::current::cpu as backend;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CoreKind {
    Performance,
    Efficiency,
    #[default]
    Standard,
}

impl CoreKind {
    pub fn short_label(self) -> &'static str {
        match self {
            CoreKind::Performance => "P",
            CoreKind::Efficiency => "E",
            CoreKind::Standard => "C",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CoreUsage {
    pub index: usize,
    pub kind: CoreKind,
    pub total_pct: f32,
    pub user_pct: f32,
    pub system_pct: f32,
}

#[derive(Clone, Debug, Default)]
pub struct CpuTopology {
    pub brand: String,
    pub model_id: String,
    pub logical_cores: usize,
    pub physical_cores: usize,
    pub performance_cores: usize,
    pub efficiency_cores: usize,
    pub core_kinds: Vec<CoreKind>,
    pub is_apple_silicon: bool,
}

#[derive(Clone, Debug, Default)]
pub struct CpuMetrics {
    pub topology: CpuTopology,
    pub total_pct: f32,
    pub user_pct: f32,
    pub system_pct: f32,
    pub idle_pct: f32,
    pub p_core_avg_pct: Option<f32>,
    pub e_core_avg_pct: Option<f32>,
    pub per_core: Vec<CoreUsage>,
    pub load_avg: [f64; 3],
    pub uptime: Duration,
    pub kernel_tasks: usize,
    pub kernel_threads: usize,
    pub open_files_system: usize,
}

pub struct CpuCollector(backend::CpuBackend);

impl Default for CpuCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuCollector {
    pub fn new() -> Self {
        Self(backend::CpuBackend::new())
    }

    pub fn collect(&mut self) -> CpuMetrics {
        self.0.collect()
    }
}

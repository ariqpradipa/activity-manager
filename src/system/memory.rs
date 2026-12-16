//! Cross-platform memory & swap telemetry types and collector facade.

use super::platform::current::memory as backend;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryPressure {
    #[default]
    Normal,
    Warning,
    Critical,
}

impl MemoryPressure {
    pub fn from_kernel_level(level: i64) -> Self {
        match level {
            4 => MemoryPressure::Critical,
            2 => MemoryPressure::Warning,
            _ => MemoryPressure::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MemoryPressure::Normal => "Normal",
            MemoryPressure::Warning => "Warning",
            MemoryPressure::Critical => "Critical",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MemoryMetrics {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub app_bytes: u64,
    pub wired_bytes: u64,
    pub compressed_bytes: u64,
    pub cached_bytes: u64,
    pub free_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_free_bytes: u64,
    pub swap_encrypted: bool,
    pub pressure: MemoryPressure,
    pub used_pct: f32,
    pub pageins_per_sec: f64,
    pub pageouts_per_sec: f64,
    pub swap_pages_per_sec: f64,
}

pub struct MemoryCollector(backend::MemoryBackend);

impl Default for MemoryCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryCollector {
    pub fn new() -> Self {
        Self(backend::MemoryBackend::new())
    }

    pub fn collect(&mut self) -> MemoryMetrics {
        self.0.collect()
    }
}

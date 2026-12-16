//! Cross-platform GPU telemetry types and collector facade.

use super::platform::current::gpu as backend;

#[derive(Clone, Debug, Default)]
pub struct GpuDeviceMetrics {
    pub name: String,
    pub core_count: Option<u32>,
    pub device_util_pct: f32,
    pub renderer_util_pct: Option<f32>,
    pub tiler_util_pct: Option<f32>,
    pub memory_in_use_bytes: u64,
    pub memory_allocated_bytes: u64,
    pub is_unified_memory: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GpuMetrics {
    pub devices: Vec<GpuDeviceMetrics>,
    pub primary_util_pct: f32,
    pub primary_memory_in_use_bytes: u64,
    pub primary_name: String,
}

pub struct GpuCollector(backend::GpuBackend);

impl Default for GpuCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuCollector {
    pub fn new() -> Self {
        Self(backend::GpuBackend::new())
    }

    pub fn collect(&mut self) -> GpuMetrics {
        self.0.collect()
    }
}

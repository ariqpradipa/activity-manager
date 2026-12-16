//! Cross-platform disk I/O & mounted volume types and collector facade.

use super::platform::current::disk as backend;

#[derive(Clone, Debug, Default)]
pub struct DriveStats {
    pub id: u64,
    pub model: String,
    pub read_bps: f64,
    pub write_bps: f64,
    pub read_iops: f64,
    pub write_iops: f64,
    pub active_pct: f32,
    pub total_read_bytes: u64,
    pub total_write_bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct VolumeInfo {
    pub mount_point: String,
    pub name: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_bytes: u64,
    pub used_pct: f32,
    pub is_boot: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DiskMetrics {
    pub read_bps: f64,
    pub write_bps: f64,
    pub read_iops: f64,
    pub write_iops: f64,
    pub active_pct: f32,
    pub drives: Vec<DriveStats>,
    pub volumes: Vec<VolumeInfo>,
}

pub struct DiskCollector(backend::DiskBackend);

impl Default for DiskCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskCollector {
    pub fn new() -> Self {
        Self(backend::DiskBackend::new())
    }

    pub fn collect(&mut self) -> DiskMetrics {
        self.0.collect()
    }
}

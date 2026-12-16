//! Cross-platform per-process network throughput and cumulative transfer facade.

use std::collections::HashMap;

use super::platform::current::process_net as backend;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcessNetStats {
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
}

impl ProcessNetStats {
    #[inline]
    pub fn total_bps(self) -> f64 {
        self.rx_bps + self.tx_bps
    }

    #[inline]
    pub fn total_bytes(self) -> u64 {
        self.total_rx_bytes.saturating_add(self.total_tx_bytes)
    }
}

pub struct ProcessNetMonitor(backend::ProcessNetBackend);

impl Default for ProcessNetMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessNetMonitor {
    pub fn new() -> Self {
        Self(backend::ProcessNetBackend::new())
    }

    /// Pauses or resumes background network telemetry collection (e.g., when paused or minimized).
    pub fn set_paused(&self, paused: bool) {
        self.0.set_paused(paused);
    }

    /// Returns `(is_ready, snapshot_map)` without blocking the UI thread.
    pub fn snapshot(&self) -> (bool, HashMap<u32, ProcessNetStats>) {
        self.0.snapshot()
    }
}

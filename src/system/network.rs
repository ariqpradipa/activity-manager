//! Cross-platform network interface telemetry types and collector facade.

use super::platform::current::network as backend;

#[derive(Clone, Debug, Default)]
pub struct InterfaceStats {
    pub index: u16,
    pub name: String,
    pub is_physical: bool,
    pub is_up: bool,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
    pub rx_packets: u64,
    pub tx_packets: u64,
    pub link_speed_bps: u64,
}

#[derive(Clone, Debug, Default)]
pub struct NetworkMetrics {
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
    pub interfaces: Vec<InterfaceStats>,
}

pub struct NetworkCollector(backend::NetworkBackend);

impl Default for NetworkCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkCollector {
    pub fn new() -> Self {
        Self(backend::NetworkBackend::new())
    }

    pub fn collect(&mut self) -> NetworkMetrics {
        self.0.collect()
    }
}

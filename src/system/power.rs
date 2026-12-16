//! Cross-platform battery & thermal pressure types and collector facade.

use super::platform::current::power as backend;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThermalState {
    #[default]
    Nominal,
    Fair,
    Serious,
    Critical,
}

impl ThermalState {
    pub fn from_iopm_level(level: u32) -> Self {
        match level {
            0 => ThermalState::Nominal,
            1..=4 => ThermalState::Fair,
            5..=9 => ThermalState::Serious,
            _ => ThermalState::Critical,
        }
    }

    pub fn from_celsius(temp_c: f32) -> Self {
        if temp_c >= 94.0 {
            ThermalState::Critical
        } else if temp_c >= 84.0 {
            ThermalState::Serious
        } else if temp_c >= 72.0 {
            ThermalState::Fair
        } else {
            ThermalState::Nominal
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThermalState::Nominal => "Nominal",
            ThermalState::Fair => "Fair",
            ThermalState::Serious => "Serious",
            ThermalState::Critical => "Critical",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BatteryMetrics {
    pub present: bool,
    pub charge_pct: u8,
    pub is_charging: bool,
    pub external_connected: bool,
    pub fully_charged: bool,
    pub time_remaining_mins: Option<u32>,
    pub cycle_count: Option<u32>,
    pub design_cycle_count: Option<u32>,
    pub health_pct: Option<f32>,
    pub temperature_c: Option<f32>,
    pub voltage_v: Option<f32>,
    pub current_a: Option<f32>,
    pub power_watts: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct PowerMetrics {
    pub battery: BatteryMetrics,
    pub thermal: ThermalState,
}

pub struct PowerCollector(backend::PowerBackend);

impl Default for PowerCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerCollector {
    pub fn new() -> Self {
        Self(backend::PowerBackend::new())
    }

    pub fn collect(&mut self) -> PowerMetrics {
        self.0.collect()
    }
}

//! Native macOS Battery (`AppleSmartBattery` via IOKit) and Thermal Pressure telemetry.

use super::ffi::{CfRef, each_io_service, io_property, thermal_warning_level};
use crate::system::power::{BatteryMetrics, PowerMetrics, ThermalState};

struct PowerKeys {
    current_cap: CfRef,
    max_cap: CfRef,
    is_charging: CfRef,
    external_connected: CfRef,
    fully_charged: CfRef,
    time_remaining: CfRef,
    cycle_count: CfRef,
    design_cycles: CfRef,
    design_cap: CfRef,
    nominal_cap: CfRef,
    raw_max_cap: CfRef,
    temperature: CfRef,
    voltage: CfRef,
    instant_amperage: CfRef,
    amperage: CfRef,
}

impl PowerKeys {
    fn new() -> Self {
        Self {
            current_cap: CfRef::string(c"CurrentCapacity"),
            max_cap: CfRef::string(c"MaxCapacity"),
            is_charging: CfRef::string(c"IsCharging"),
            external_connected: CfRef::string(c"ExternalConnected"),
            fully_charged: CfRef::string(c"FullyCharged"),
            time_remaining: CfRef::string(c"TimeRemaining"),
            cycle_count: CfRef::string(c"CycleCount"),
            design_cycles: CfRef::string(c"DesignCycleCount9C"),
            design_cap: CfRef::string(c"DesignCapacity"),
            nominal_cap: CfRef::string(c"NominalChargeCapacity"),
            raw_max_cap: CfRef::string(c"AppleRawMaxCapacity"),
            temperature: CfRef::string(c"Temperature"),
            voltage: CfRef::string(c"Voltage"),
            instant_amperage: CfRef::string(c"InstantAmperage"),
            amperage: CfRef::string(c"Amperage"),
        }
    }
}

pub struct PowerBackend {
    keys: PowerKeys,
}

impl PowerBackend {
    pub fn new() -> Self {
        Self {
            keys: PowerKeys::new(),
        }
    }

    pub fn collect(&self) -> PowerMetrics {
        let thermal = thermal_warning_level()
            .map(ThermalState::from_iopm_level)
            .unwrap_or(ThermalState::Nominal);

        let mut battery = BatteryMetrics::default();
        let k = &self.keys;

        each_io_service(c"AppleSmartBattery", |svc| {
            if battery.present {
                return;
            }
            let cur = io_property(svc, &k.current_cap).and_then(|v| v.as_i64());
            let max = io_property(svc, &k.max_cap).and_then(|v| v.as_i64());
            if let (Some(cur), Some(max)) = (cur, max)
                && max > 0
            {
                battery.present = true;
                battery.charge_pct = ((cur as f64 / max as f64) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u8;
            }
            if !battery.present {
                return;
            }
            battery.is_charging = io_property(svc, &k.is_charging)
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            battery.external_connected = io_property(svc, &k.external_connected)
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            battery.fully_charged = io_property(svc, &k.fully_charged)
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            // TimeRemaining == 65535 means "calculating" in IOKit.
            battery.time_remaining_mins = io_property(svc, &k.time_remaining)
                .and_then(|v| v.as_i64())
                .filter(|&m| m > 0 && m < 60_000)
                .map(|m| m as u32);

            battery.cycle_count = io_property(svc, &k.cycle_count)
                .and_then(|v| v.as_i64())
                .filter(|&n| n >= 0)
                .map(|n| n as u32);
            battery.design_cycle_count = io_property(svc, &k.design_cycles)
                .and_then(|v| v.as_i64())
                .filter(|&n| n > 0)
                .map(|n| n as u32);

            let design = io_property(svc, &k.design_cap)
                .and_then(|v| v.as_i64())
                .filter(|&n| n > 0);
            let nominal = io_property(svc, &k.nominal_cap)
                .and_then(|v| v.as_i64())
                .or_else(|| io_property(svc, &k.raw_max_cap).and_then(|v| v.as_i64()))
                .filter(|&n| n > 0);
            if let (Some(nom), Some(des)) = (nominal, design) {
                battery.health_pct =
                    Some(((nom as f64 / des as f64) * 100.0).clamp(0.0, 110.0) as f32);
            }

            battery.temperature_c = io_property(svc, &k.temperature)
                .and_then(|v| v.as_i64())
                .filter(|&t| t > 0 && t < 15000)
                .map(|t| t as f32 / 100.0);

            let voltage_mv = io_property(svc, &k.voltage)
                .and_then(|v| v.as_i64())
                .filter(|&v| v > 0);
            // InstantAmperage is signed 64-bit mA (negative = discharging, positive = charging).
            let amp_ma = io_property(svc, &k.instant_amperage)
                .and_then(|v| v.as_i64())
                .or_else(|| io_property(svc, &k.amperage).and_then(|v| v.as_i64()));

            if let Some(v_mv) = voltage_mv {
                let v = v_mv as f32 / 1000.0;
                battery.voltage_v = Some(v);
                if let Some(a_ma) = amp_ma {
                    let a = a_ma as f32 / 1000.0;
                    battery.current_a = Some(a);
                    battery.power_watts = Some(v * a);
                }
            }
        });

        PowerMetrics { battery, thermal }
    }
}

impl Default for PowerBackend {
    fn default() -> Self {
        Self::new()
    }
}

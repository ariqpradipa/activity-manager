//! Native Linux battery (`/sys/class/power_supply/*`) and thermal pressure
//! (`/sys/class/thermal/*` + `/sys/class/hwmon/*`) collector.

use std::fs;
use std::path::Path;

use crate::system::power::{BatteryMetrics, PowerMetrics, ThermalState};

pub struct PowerBackend;

impl Default for PowerBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerBackend {
    pub fn new() -> Self {
        Self
    }

    pub fn collect(&mut self) -> PowerMetrics {
        PowerMetrics {
            battery: read_battery(),
            thermal: read_thermal_state(),
        }
    }
}

fn read_battery() -> BatteryMetrics {
    let mut b = BatteryMetrics::default();
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return b;
    };

    let mut mains_online = false;
    let mut bat_path = None;

    for entry in entries.flatten() {
        let p = entry.path();
        let kind = read_trim(&p.join("type")).unwrap_or_default();
        if kind.eq_ignore_ascii_case("Mains") {
            if read_i64(&p.join("online")).unwrap_or(0) == 1 {
                mains_online = true;
            }
        } else if kind.eq_ignore_ascii_case("Battery") && bat_path.is_none() {
            // Skip peripheral HID/Bluetooth batteries (scope == "Device").
            let scope = read_trim(&p.join("scope")).unwrap_or_default();
            if !scope.eq_ignore_ascii_case("Device") {
                bat_path = Some(p);
            }
        }
    }

    let Some(dir) = bat_path else {
        b.external_connected = mains_online;
        return b;
    };

    b.present = true;
    b.external_connected = mains_online;

    let status = read_trim(&dir.join("status")).unwrap_or_default();
    b.is_charging = status.eq_ignore_ascii_case("Charging");
    b.fully_charged = status.eq_ignore_ascii_case("Full");
    if b.is_charging || b.fully_charged {
        b.external_connected = true;
    }

    let energy_now = read_u64(&dir.join("energy_now"));
    let energy_full = read_u64(&dir.join("energy_full"));
    let energy_design = read_u64(&dir.join("energy_full_design"));
    let power_now = read_u64(&dir.join("power_now"));

    let charge_now = read_u64(&dir.join("charge_now"));
    let charge_full = read_u64(&dir.join("charge_full"));
    let charge_design = read_u64(&dir.join("charge_full_design"));
    let current_now = read_i64(&dir.join("current_now"));
    let voltage_now = read_u64(&dir.join("voltage_now"));

    b.charge_pct = read_u64(&dir.join("capacity"))
        .map(|c| c.min(100) as u8)
        .or_else(|| match (energy_now, energy_full) {
            (Some(n), Some(f)) if f > 0 => Some(((n as f64 / f as f64) * 100.0).round() as u8),
            _ => match (charge_now, charge_full) {
                (Some(n), Some(f)) if f > 0 => Some(((n as f64 / f as f64) * 100.0).round() as u8),
                _ => None,
            },
        })
        .unwrap_or(0);

    b.health_pct = match (energy_full, energy_design) {
        (Some(f), Some(d)) if d > 0 => Some(((f as f32 / d as f32) * 100.0).clamp(0.0, 120.0)),
        _ => match (charge_full, charge_design) {
            (Some(f), Some(d)) if d > 0 => Some(((f as f32 / d as f32) * 100.0).clamp(0.0, 120.0)),
            _ => None,
        },
    };

    b.cycle_count = read_u64(&dir.join("cycle_count"))
        .filter(|&c| c > 0)
        .map(|c| c as u32);
    b.voltage_v = voltage_now.filter(|&v| v > 0).map(|uv| uv as f32 / 1e6);
    b.current_a = current_now.map(|ua| ua as f32 / 1e6);
    b.temperature_c = read_i64(&dir.join("temp"))
        .filter(|&t| t > -400 && t < 1500)
        .map(|t| t as f32 / 10.0);

    let watts = power_now
        .filter(|&p| p > 0)
        .map(|uw| uw as f32 / 1e6)
        .or_else(|| match (b.voltage_v, b.current_a) {
            (Some(v), Some(a)) if a.abs() > 0.001 => Some((v * a).abs()),
            _ => None,
        });
    b.power_watts = watts;

    if let Some(w) = watts
        && w > 0.25
    {
        let wh_now =
            energy_now
                .map(|uwh| uwh as f64 / 1e6)
                .or_else(|| match (charge_now, b.voltage_v) {
                    (Some(uah), Some(v)) => Some((uah as f64 / 1e6) * v as f64),
                    _ => None,
                });
        let wh_full =
            energy_full
                .map(|uwh| uwh as f64 / 1e6)
                .or_else(|| match (charge_full, b.voltage_v) {
                    (Some(uah), Some(v)) => Some((uah as f64 / 1e6) * v as f64),
                    _ => None,
                });
        let mins = if b.is_charging {
            match (wh_now, wh_full) {
                (Some(n), Some(f)) if f > n => Some((((f - n) / w as f64) * 60.0) as u32),
                _ => None,
            }
        } else {
            wh_now.map(|n| ((n / w as f64) * 60.0) as u32)
        };
        b.time_remaining_mins = mins.filter(|&m| m > 0 && m < 60 * 48);
    }

    b
}

fn read_thermal_state() -> ThermalState {
    let mut peak_c: Option<f32> = None;

    // 1. Check CPU/SoC hwmon chips (`coretemp`, `k10temp`, `zenpower`, `cpu_thermal`).
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        for entry in entries.flatten() {
            let dir = entry.path();
            let chip = read_trim(&dir.join("name")).unwrap_or_default();
            if !matches!(
                chip.as_str(),
                "coretemp" | "k10temp" | "zenpower" | "cpu_thermal" | "soc_thermal" | "acpitz"
            ) {
                continue;
            }
            if let Ok(files) = fs::read_dir(&dir) {
                for f in files.flatten() {
                    let fname = f.file_name();
                    let s = fname.to_string_lossy();
                    if s.starts_with("temp")
                        && s.ends_with("_input")
                        && let Some(mc) = read_i64(&f.path())
                        && (0..150_000).contains(&mc)
                    {
                        let c = mc as f32 / 1000.0;
                        peak_c = Some(peak_c.map_or(c, |p| p.max(c)));
                    }
                }
            }
        }
    }

    // 2. Fallback to `/sys/class/thermal/thermal_zone*/temp`.
    if peak_c.is_none()
        && let Ok(entries) = fs::read_dir("/sys/class/thermal")
    {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !entry
                .file_name()
                .to_string_lossy()
                .starts_with("thermal_zone")
            {
                continue;
            }
            if let Some(mc) = read_i64(&dir.join("temp"))
                && (0..150_000).contains(&mc)
            {
                let c = mc as f32 / 1000.0;
                peak_c = Some(peak_c.map_or(c, |p| p.max(c)));
            }
        }
    }

    peak_c
        .map(ThermalState::from_celsius)
        .unwrap_or(ThermalState::Nominal)
}

fn read_trim(path: &Path) -> Option<String> {
    let s = fs::read_to_string(path).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn read_u64(path: &Path) -> Option<u64> {
    read_trim(path)?.parse::<u64>().ok()
}

fn read_i64(path: &Path) -> Option<i64> {
    read_trim(path)?.parse::<i64>().ok()
}

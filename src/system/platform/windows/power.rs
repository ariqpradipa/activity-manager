//! Native Windows battery & AC power collector via `GetSystemPowerStatus`.

use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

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
        let mut b = BatteryMetrics::default();
        let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        if unsafe { GetSystemPowerStatus(&mut status) } != 0 {
            let no_battery = (status.BatteryFlag & 128) != 0 || status.BatteryFlag == 255;
            b.external_connected = status.ACLineStatus == 1;
            if !no_battery {
                b.present = true;
                b.charge_pct = if status.BatteryLifePercent <= 100 {
                    status.BatteryLifePercent
                } else {
                    0
                };
                b.is_charging = (status.BatteryFlag & 8) != 0;
                b.fully_charged = b.external_connected && !b.is_charging && b.charge_pct >= 99;
                if status.BatteryLifeTime != u32::MAX && status.BatteryLifeTime > 0 {
                    b.time_remaining_mins = Some(status.BatteryLifeTime / 60);
                }
            }
        }

        PowerMetrics {
            battery: b,
            thermal: ThermalState::Nominal,
        }
    }
}

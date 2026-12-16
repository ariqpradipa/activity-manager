//! Native Windows GPU telemetry via unprivileged PDH `\GPU Engine(*)\Utilization Percentage`
//! and `\GPU Adapter Memory(*)` counters (works across NVIDIA, AMD, Intel, and Qualcomm GPUs
//! on Windows 10 1709+ and Windows 11).

use std::collections::HashMap;
use std::ptr;

use windows_sys::Win32::System::Performance::PDH_HCOUNTER;
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

use super::ffi::{OwnedPdhQuery, reg_read_string};
use crate::system::gpu::{GpuDeviceMetrics, GpuMetrics};

pub struct GpuBackend {
    pdh: Option<OwnedPdhQuery>,
    c_util: PDH_HCOUNTER,
    c_dedicated: PDH_HCOUNTER,
    c_shared: PDH_HCOUNTER,
    adapter_names: Vec<String>,
    primed: bool,
}

// SAFETY: `PDH_HCOUNTER` handles belong exclusively to `self.pdh` and are accessed under `Mutex`.
unsafe impl Send for GpuBackend {}

impl Default for GpuBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuBackend {
    pub fn new() -> Self {
        let adapter_names = read_display_adapter_names();
        let pdh = OwnedPdhQuery::open();
        let (c_util, c_dedicated, c_shared, primed) = if let Some(q) = &pdh {
            let u = q
                .add_english_counter(r"\GPU Engine(*)\Utilization Percentage")
                .unwrap_or(ptr::null_mut());
            let d = q
                .add_english_counter(r"\GPU Adapter Memory(*)\Dedicated Usage")
                .unwrap_or(ptr::null_mut());
            let s = q
                .add_english_counter(r"\GPU Adapter Memory(*)\Shared Usage")
                .unwrap_or(ptr::null_mut());
            let ok = q.collect();
            (u, d, s, ok)
        } else {
            (ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), false)
        };

        Self {
            pdh,
            c_util,
            c_dedicated,
            c_shared,
            adapter_names,
            primed,
        }
    }

    pub fn collect(&mut self) -> GpuMetrics {
        let mut metrics = GpuMetrics::default();
        let mut util_by_luid: HashMap<String, f32> = HashMap::new();
        let mut mem_by_luid: HashMap<String, (u64, u64)> = HashMap::new();

        if let Some(q) = &self.pdh
            && q.collect()
        {
            if self.primed {
                for (inst, val) in OwnedPdhQuery::read_double_array(self.c_util) {
                    let luid = extract_luid_key(&inst);
                    let entry = util_by_luid.entry(luid).or_insert(0.0);
                    *entry = (*entry + (val.max(0.0) as f32)).min(100.0);
                }
                for (inst, val) in OwnedPdhQuery::read_double_array(self.c_dedicated) {
                    let luid = extract_luid_key(&inst);
                    mem_by_luid.entry(luid).or_insert((0, 0)).0 = val.max(0.0) as u64;
                }
                for (inst, val) in OwnedPdhQuery::read_double_array(self.c_shared) {
                    let luid = extract_luid_key(&inst);
                    mem_by_luid.entry(luid).or_insert((0, 0)).1 = val.max(0.0) as u64;
                }
            }
            self.primed = true;
        }

        let mut luids: Vec<String> = util_by_luid
            .keys()
            .chain(mem_by_luid.keys())
            .cloned()
            .collect();
        luids.sort();
        luids.dedup();

        if luids.is_empty() && !self.adapter_names.is_empty() {
            for name in &self.adapter_names {
                metrics.devices.push(GpuDeviceMetrics {
                    name: name.clone(),
                    ..Default::default()
                });
            }
        } else {
            for (idx, luid) in luids.iter().enumerate() {
                let name = self
                    .adapter_names
                    .get(idx)
                    .cloned()
                    .unwrap_or_else(|| format!("GPU Adapter #{idx}"));
                let util = util_by_luid.get(luid).copied().unwrap_or(0.0);
                let (ded, shared) = mem_by_luid.get(luid).copied().unwrap_or((0, 0));
                let is_unified = ded == 0 && shared > 0;
                metrics.devices.push(GpuDeviceMetrics {
                    name,
                    core_count: None,
                    device_util_pct: util,
                    renderer_util_pct: None,
                    tiler_util_pct: None,
                    memory_in_use_bytes: if is_unified { shared } else { ded },
                    memory_allocated_bytes: ded.saturating_add(shared),
                    is_unified_memory: is_unified,
                });
            }
        }

        if let Some(primary) = metrics.devices.first() {
            metrics.primary_util_pct = primary.device_util_pct;
            metrics.primary_memory_in_use_bytes = primary.memory_in_use_bytes;
            metrics.primary_name = primary.name.clone();
        }
        metrics
    }
}

/// Extracts `luid_0x..._0x...` adapter identifier from PDH GPU instance names.
fn extract_luid_key(instance: &str) -> String {
    if let Some(idx) = instance.find("luid_") {
        let rest = &instance[idx..];
        if let Some(phys_idx) = rest.find("_phys_") {
            return rest[..phys_idx].to_string();
        }
        return rest.to_string();
    }
    "primary".into()
}

fn read_display_adapter_names() -> Vec<String> {
    let mut names = Vec::new();
    for i in 0..8 {
        let subkey = format!(
            r"SYSTEM\CurrentControlSet\Control\Class\{{4d36e968-e325-11ce-bfc1-08002be10318}}\{i:04}"
        );
        if let Some(desc) = reg_read_string(HKEY_LOCAL_MACHINE, &subkey, "DriverDesc")
            && !names.contains(&desc)
        {
            names.push(desc);
        }
    }
    names
}

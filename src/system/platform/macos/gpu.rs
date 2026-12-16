//! Native macOS GPU telemetry via IOKit `IOAccelerator` `PerformanceStatistics`.
//!
//! Captures Device, Renderer, and Tiler utilization %, core count, model name,
//! and Apple Silicon unified memory (In-Use & Allocated) or discrete VRAM.

use super::ffi::{CfRef, each_io_service, io_entry_name, io_property};
use crate::system::gpu::{GpuDeviceMetrics, GpuMetrics};

struct GpuKeys {
    model: CfRef,
    gpu_cores: CfRef,
    perf: CfRef,
    device_util: CfRef,
    renderer_util: CfRef,
    tiler_util: CfRef,
    in_use_sys: CfRef,
    alloc_sys: CfRef,
    vram_used: CfRef,
}

impl GpuKeys {
    fn new() -> Self {
        Self {
            model: CfRef::string(c"model"),
            gpu_cores: CfRef::string(c"gpu-core-count"),
            perf: CfRef::string(c"PerformanceStatistics"),
            device_util: CfRef::string(c"Device Utilization %"),
            renderer_util: CfRef::string(c"Renderer Utilization %"),
            tiler_util: CfRef::string(c"Tiler Utilization %"),
            in_use_sys: CfRef::string(c"In use system memory"),
            alloc_sys: CfRef::string(c"Alloc system memory"),
            vram_used: CfRef::string(c"vramUsedBytes"),
        }
    }
}

pub struct GpuBackend {
    keys: GpuKeys,
}

impl GpuBackend {
    pub fn new() -> Self {
        Self {
            keys: GpuKeys::new(),
        }
    }

    pub fn collect(&self) -> GpuMetrics {
        let k = &self.keys;
        let mut devices = Vec::new();

        each_io_service(c"IOAccelerator", |svc| {
            let Some(perf) = io_property(svc, &k.perf) else {
                return;
            };
            let name = io_property(svc, &k.model)
                .and_then(|v| v.as_string())
                .or_else(|| io_entry_name(svc))
                .unwrap_or_else(|| "GPU".into());
            let is_apple = name.starts_with("Apple ") || cfg!(target_arch = "aarch64");
            let core_count = io_property(svc, &k.gpu_cores)
                .and_then(|v| v.as_i64())
                .filter(|&n| n > 0)
                .map(|n| n as u32);

            let device_util = perf
                .dict_f64(&k.device_util)
                .or_else(|| perf.dict_i64(&k.device_util).map(|v| v as f64))
                .unwrap_or(0.0)
                .clamp(0.0, 100.0) as f32;

            let renderer_util = perf
                .dict_f64(&k.renderer_util)
                .or_else(|| perf.dict_i64(&k.renderer_util).map(|v| v as f64))
                .map(|v| v.clamp(0.0, 100.0) as f32);

            let tiler_util = perf
                .dict_f64(&k.tiler_util)
                .or_else(|| perf.dict_i64(&k.tiler_util).map(|v| v as f64))
                .map(|v| v.clamp(0.0, 100.0) as f32);

            let in_use = if is_apple {
                perf.dict_i64(&k.in_use_sys)
            } else {
                perf.dict_i64(&k.vram_used)
                    .or_else(|| perf.dict_i64(&k.in_use_sys))
            }
            .unwrap_or(0)
            .max(0) as u64;

            let allocated = perf.dict_i64(&k.alloc_sys).unwrap_or(0).max(0) as u64;

            devices.push(GpuDeviceMetrics {
                name,
                core_count,
                device_util_pct: device_util,
                renderer_util_pct: renderer_util,
                tiler_util_pct: tiler_util,
                memory_in_use_bytes: in_use,
                memory_allocated_bytes: allocated,
                is_unified_memory: is_apple,
            });
        });

        let primary_util_pct = devices
            .iter()
            .map(|d| d.device_util_pct)
            .fold(0.0f32, f32::max);
        let primary_memory_in_use_bytes = devices.iter().map(|d| d.memory_in_use_bytes).sum();
        let primary_name = devices
            .first()
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Integrated GPU".into());

        GpuMetrics {
            devices,
            primary_util_pct,
            primary_memory_in_use_bytes,
            primary_name,
        }
    }
}

impl Default for GpuBackend {
    fn default() -> Self {
        Self::new()
    }
}

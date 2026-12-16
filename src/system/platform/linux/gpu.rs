//! Native Linux GPU telemetry via `/sys/class/drm/card*/device/` (AMD `amdgpu`, Intel
//! `i915`/`xe`, ARM/VirtIO) plus optional zero-subprocess dynamic `libnvidia-ml.so.1`
//! (`dlopen`) for real-time NVIDIA utilization and VRAM without spawning `nvidia-smi`.

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::fs;
use std::path::Path;

use crate::system::gpu::{GpuDeviceMetrics, GpuMetrics};

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type NvmlDevice = *mut c_void;
type NvmlReturn = c_int;

struct NvmlApi {
    handle: *mut c_void,
    shutdown: unsafe extern "C" fn() -> NvmlReturn,
    get_count: unsafe extern "C" fn(*mut c_uint) -> NvmlReturn,
    get_handle: unsafe extern "C" fn(c_uint, *mut NvmlDevice) -> NvmlReturn,
    get_name: unsafe extern "C" fn(NvmlDevice, *mut c_char, c_uint) -> NvmlReturn,
    get_util: unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> NvmlReturn,
    get_mem: unsafe extern "C" fn(NvmlDevice, *mut NvmlMemory) -> NvmlReturn,
}

// SAFETY: NVML C function pointers and dynamic library handle are thread-safe per NVIDIA docs.
unsafe impl Send for NvmlApi {}

impl NvmlApi {
    fn try_load() -> Option<Self> {
        let handle = unsafe { libc::dlopen(c"libnvidia-ml.so.1".as_ptr(), libc::RTLD_LAZY) };
        if handle.is_null() {
            return None;
        }

        unsafe {
            let init_ptr = libc::dlsym(handle, c"nvmlInit_v2".as_ptr());
            let shutdown_ptr = libc::dlsym(handle, c"nvmlShutdown".as_ptr());
            let count_ptr = libc::dlsym(handle, c"nvmlDeviceGetCount_v2".as_ptr());
            let dev_ptr = libc::dlsym(handle, c"nvmlDeviceGetHandleByIndex_v2".as_ptr());
            let name_ptr = libc::dlsym(handle, c"nvmlDeviceGetName".as_ptr());
            let util_ptr = libc::dlsym(handle, c"nvmlDeviceGetUtilizationRates".as_ptr());
            let mem_ptr = libc::dlsym(handle, c"nvmlDeviceGetMemoryInfo".as_ptr());

            if init_ptr.is_null()
                || shutdown_ptr.is_null()
                || count_ptr.is_null()
                || dev_ptr.is_null()
                || name_ptr.is_null()
                || util_ptr.is_null()
                || mem_ptr.is_null()
            {
                libc::dlclose(handle);
                return None;
            }

            let init =
                std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> NvmlReturn>(init_ptr);
            if init() != 0 {
                libc::dlclose(handle);
                return None;
            }

            Some(Self {
                handle,
                shutdown: std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> NvmlReturn>(
                    shutdown_ptr,
                ),
                get_count: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(*mut c_uint) -> NvmlReturn,
                >(count_ptr),
                get_handle: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(c_uint, *mut NvmlDevice) -> NvmlReturn,
                >(dev_ptr),
                get_name: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(NvmlDevice, *mut c_char, c_uint) -> NvmlReturn,
                >(name_ptr),
                get_util: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> NvmlReturn,
                >(util_ptr),
                get_mem: std::mem::transmute::<
                    *mut c_void,
                    unsafe extern "C" fn(NvmlDevice, *mut NvmlMemory) -> NvmlReturn,
                >(mem_ptr),
            })
        }
    }

    fn collect(&self) -> Vec<GpuDeviceMetrics> {
        let mut out = Vec::new();
        let mut count: c_uint = 0;
        if unsafe { (self.get_count)(&mut count) } != 0 {
            return out;
        }
        for i in 0..count {
            let mut dev: NvmlDevice = std::ptr::null_mut();
            if unsafe { (self.get_handle)(i, &mut dev) } != 0 || dev.is_null() {
                continue;
            }
            let mut name_buf = [0 as c_char; 96];
            let name = if unsafe { (self.get_name)(dev, name_buf.as_mut_ptr(), 96) } == 0 {
                name_buf[95] = 0;
                unsafe { CStr::from_ptr(name_buf.as_ptr()) }
                    .to_string_lossy()
                    .trim()
                    .to_string()
            } else {
                format!("NVIDIA GPU #{i}")
            };

            let mut util = NvmlUtilization::default();
            let util_pct = if unsafe { (self.get_util)(dev, &mut util) } == 0 {
                (util.gpu as f32).clamp(0.0, 100.0)
            } else {
                0.0
            };

            let mut mem = NvmlMemory::default();
            let (mem_used, mem_total) = if unsafe { (self.get_mem)(dev, &mut mem) } == 0 {
                (mem.used, mem.total)
            } else {
                (0, 0)
            };

            out.push(GpuDeviceMetrics {
                name,
                core_count: None,
                device_util_pct: util_pct,
                renderer_util_pct: None,
                tiler_util_pct: None,
                memory_in_use_bytes: mem_used,
                memory_allocated_bytes: mem_total,
                is_unified_memory: false,
            });
        }
        out
    }
}

impl Drop for NvmlApi {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
            libc::dlclose(self.handle);
        }
    }
}

pub struct GpuBackend {
    nvml: Option<NvmlApi>,
}

impl Default for GpuBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuBackend {
    pub fn new() -> Self {
        Self {
            nvml: NvmlApi::try_load(),
        }
    }

    pub fn collect(&mut self) -> GpuMetrics {
        let mut devices = Vec::new();
        let mut has_nvml = false;

        if let Some(nvml) = &self.nvml {
            let nv_devs = nvml.collect();
            if !nv_devs.is_empty() {
                has_nvml = true;
                devices.extend(nv_devs);
            }
        }

        devices.extend(collect_drm_gpus(has_nvml));

        let mut metrics = GpuMetrics {
            devices,
            ..Default::default()
        };
        if let Some(primary) = metrics.devices.first() {
            metrics.primary_util_pct = primary.device_util_pct;
            metrics.primary_memory_in_use_bytes = primary.memory_in_use_bytes;
            metrics.primary_name = primary.name.clone();
        }
        metrics
    }
}

fn collect_drm_gpus(skip_nvidia: bool) -> Vec<GpuDeviceMetrics> {
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    let mut cards: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("card") && n[4..].bytes().all(|b| b.is_ascii_digit()))
        .collect();
    cards.sort();

    let mut out = Vec::new();
    for card in cards {
        let dev_dir = Path::new("/sys/class/drm").join(&card).join("device");
        if !dev_dir.exists() {
            continue;
        }
        let vendor = read_trim(&dev_dir.join("vendor")).unwrap_or_default();
        if skip_nvidia && vendor.eq_ignore_ascii_case("0x10de") {
            continue;
        }

        let driver = fs::read_link(dev_dir.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();

        let vendor_name = match vendor.to_ascii_lowercase().as_str() {
            "0x1002" => "AMD Radeon",
            "0x8086" => "Intel Graphics",
            "0x10de" => "NVIDIA",
            "0x1af4" => "VirtIO GPU",
            _ if !driver.is_empty() => driver.as_str(),
            _ => "Linux GPU",
        };
        let product = read_trim(&dev_dir.join("product_name"));
        let name = match product {
            Some(p) if !p.is_empty() => p,
            _ if !driver.is_empty() => format!("{vendor_name} ({driver})"),
            _ => vendor_name.to_string(),
        };

        // AMD `amdgpu` exposes `gpu_busy_percent` & `mem_info_vram_used` directly in sysfs!
        let busy_pct = read_u64(&dev_dir.join("gpu_busy_percent"))
            .map(|v| (v as f32).clamp(0.0, 100.0))
            .or_else(|| read_intel_freq_util_pct(&card))
            .unwrap_or(0.0);

        let vram_used = read_u64(&dev_dir.join("mem_info_vram_used")).unwrap_or(0);
        let vram_total = read_u64(&dev_dir.join("mem_info_vram_total")).unwrap_or(0);
        let gtt_used = read_u64(&dev_dir.join("mem_info_gtt_used")).unwrap_or(0);
        let (mem_in_use, mem_alloc, unified) = if vram_total > 0 {
            (vram_used, vram_total, false)
        } else {
            (gtt_used, 0, true)
        };

        out.push(GpuDeviceMetrics {
            name,
            core_count: None,
            device_util_pct: busy_pct,
            renderer_util_pct: None,
            tiler_util_pct: None,
            memory_in_use_bytes: mem_in_use,
            memory_allocated_bytes: mem_alloc,
            is_unified_memory: unified,
        });
    }
    out
}

fn read_intel_freq_util_pct(card: &str) -> Option<f32> {
    let base = Path::new("/sys/class/drm").join(card);
    let act = read_u64(&base.join("gt_act_freq_mhz"))
        .or_else(|| read_u64(&base.join("gt/gt0/rps_act_freq_mhz")))?;
    let max = read_u64(&base.join("gt_max_freq_mhz"))
        .or_else(|| read_u64(&base.join("gt/gt0/rps_max_freq_mhz")))?;
    if max == 0 {
        return None;
    }
    Some(((act as f32 / max as f32) * 100.0).clamp(0.0, 100.0))
}

fn read_trim(path: &Path) -> Option<String> {
    let s = fs::read_to_string(path).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn read_u64(path: &Path) -> Option<u64> {
    read_trim(path)?.parse::<u64>().ok()
}

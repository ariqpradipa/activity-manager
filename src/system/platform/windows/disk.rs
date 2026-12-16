//! Native Windows disk throughput / IOPS / active % via unprivileged PDH `\PhysicalDisk(*)`
//! English counters and mounted drives via `GetLogicalDriveStringsW` + `GetDiskFreeSpaceExW`.

use std::collections::HashMap;
use std::ptr;
use std::time::{Duration, Instant};

use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};
use windows_sys::Win32::System::Performance::PDH_HCOUNTER;

use super::ffi::{OwnedPdhQuery, to_wide_null, wide_slice_to_string};
use crate::system::disk::{DiskMetrics, DriveStats, VolumeInfo};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

pub struct DiskBackend {
    pdh: Option<OwnedPdhQuery>,
    c_read_bps: PDH_HCOUNTER,
    c_write_bps: PDH_HCOUNTER,
    c_read_iops: PDH_HCOUNTER,
    c_write_iops: PDH_HCOUNTER,
    c_active_pct: PDH_HCOUNTER,
    primed: bool,
    last_volumes: Vec<VolumeInfo>,
    last_volumes_at: Option<Instant>,
}

// SAFETY: `PDH_HCOUNTER` pointers belong exclusively to `self.pdh` and are only used under `Mutex`.
unsafe impl Send for DiskBackend {}

impl Default for DiskBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskBackend {
    pub fn new() -> Self {
        let pdh = OwnedPdhQuery::open();
        let (c_read_bps, c_write_bps, c_read_iops, c_write_iops, c_active_pct, primed) =
            if let Some(q) = &pdh {
                let rb = q
                    .add_english_counter(r"\PhysicalDisk(*)\Disk Read Bytes/sec")
                    .unwrap_or(ptr::null_mut());
                let wb = q
                    .add_english_counter(r"\PhysicalDisk(*)\Disk Write Bytes/sec")
                    .unwrap_or(ptr::null_mut());
                let ri = q
                    .add_english_counter(r"\PhysicalDisk(*)\Disk Reads/sec")
                    .unwrap_or(ptr::null_mut());
                let wi = q
                    .add_english_counter(r"\PhysicalDisk(*)\Disk Writes/sec")
                    .unwrap_or(ptr::null_mut());
                let act = q
                    .add_english_counter(r"\PhysicalDisk(*)\% Disk Time")
                    .unwrap_or(ptr::null_mut());
                let ok = q.collect();
                (rb, wb, ri, wi, act, ok)
            } else {
                (
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    false,
                )
            };

        Self {
            pdh,
            c_read_bps,
            c_write_bps,
            c_read_iops,
            c_write_iops,
            c_active_pct,
            primed,
            last_volumes: Vec::new(),
            last_volumes_at: None,
        }
    }

    pub fn collect(&mut self) -> DiskMetrics {
        let now = Instant::now();
        let mut metrics = DiskMetrics::default();

        if let Some(q) = &self.pdh
            && q.collect()
        {
            if self.primed {
                let mut by_drive: HashMap<String, DriveStats> = HashMap::new();
                for (name, val) in OwnedPdhQuery::read_double_array(self.c_read_bps) {
                    if name == "_Total" {
                        metrics.read_bps = val.max(0.0);
                    } else {
                        by_drive
                            .entry(name.clone())
                            .or_insert_with(|| DriveStats {
                                model: format!("Disk {name}"),
                                ..Default::default()
                            })
                            .read_bps = val.max(0.0);
                    }
                }
                for (name, val) in OwnedPdhQuery::read_double_array(self.c_write_bps) {
                    if name == "_Total" {
                        metrics.write_bps = val.max(0.0);
                    } else {
                        by_drive
                            .entry(name.clone())
                            .or_insert_with(|| DriveStats {
                                model: format!("Disk {name}"),
                                ..Default::default()
                            })
                            .write_bps = val.max(0.0);
                    }
                }
                for (name, val) in OwnedPdhQuery::read_double_array(self.c_read_iops) {
                    if name == "_Total" {
                        metrics.read_iops = val.max(0.0);
                    } else if let Some(d) = by_drive.get_mut(&name) {
                        d.read_iops = val.max(0.0);
                    }
                }
                for (name, val) in OwnedPdhQuery::read_double_array(self.c_write_iops) {
                    if name == "_Total" {
                        metrics.write_iops = val.max(0.0);
                    } else if let Some(d) = by_drive.get_mut(&name) {
                        d.write_iops = val.max(0.0);
                    }
                }
                for (name, val) in OwnedPdhQuery::read_double_array(self.c_active_pct) {
                    if name == "_Total" {
                        metrics.active_pct = (val as f32).clamp(0.0, 100.0);
                    } else if let Some(d) = by_drive.get_mut(&name) {
                        d.active_pct = (val as f32).clamp(0.0, 100.0);
                    }
                }

                let mut drives: Vec<DriveStats> = by_drive.into_values().collect();
                drives.sort_by(|a, b| a.model.cmp(&b.model));
                for (idx, d) in drives.iter_mut().enumerate() {
                    d.id = idx as u64;
                }
                metrics.drives = drives;
            }
            self.primed = true;
        }

        let should_refresh = self
            .last_volumes_at
            .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5));
        if should_refresh {
            self.last_volumes = read_mounted_volumes();
            self.last_volumes_at = Some(now);
        }
        metrics.volumes = self.last_volumes.clone();
        metrics
    }
}

fn read_mounted_volumes() -> Vec<VolumeInfo> {
    let mut buf = vec![0u16; 512];
    let len = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
    if len == 0 || len > buf.len() {
        return Vec::new();
    }

    let system_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".into())
        .to_ascii_uppercase();

    let mut volumes = Vec::new();
    for root_slice in buf[..len].split(|&c| c == 0) {
        if root_slice.is_empty() {
            continue;
        }
        let mount = String::from_utf16_lossy(root_slice);
        let root_w = to_wide_null(&mount);
        let dtype = unsafe { GetDriveTypeW(root_w.as_ptr()) };
        if dtype != DRIVE_FIXED && dtype != DRIVE_REMOVABLE {
            continue;
        }

        let mut avail: u64 = 0;
        let mut total: u64 = 0;
        let mut free: u64 = 0;
        if unsafe { GetDiskFreeSpaceExW(root_w.as_ptr(), &mut avail, &mut total, &mut free) } == 0
            || total == 0
        {
            continue;
        }

        let mut vol_name = [0u16; 260];
        let mut fs_name = [0u16; 64];
        let ok_info = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                vol_name.as_mut_ptr(),
                vol_name.len() as u32,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                fs_name.as_mut_ptr(),
                fs_name.len() as u32,
            )
        } != 0;

        let label = if ok_info {
            let s = wide_slice_to_string(&vol_name).trim().to_string();
            if s.is_empty() {
                format!("Local Disk ({})", mount.trim_end_matches('\\'))
            } else {
                format!("{s} ({})", mount.trim_end_matches('\\'))
            }
        } else {
            mount.clone()
        };
        let fs_type = if ok_info {
            let f = wide_slice_to_string(&fs_name).trim().to_string();
            if f.is_empty() { "NTFS".into() } else { f }
        } else {
            "NTFS".into()
        };

        let used = total.saturating_sub(free);
        let used_pct = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        let is_boot = mount.to_ascii_uppercase().starts_with(&system_drive);

        volumes.push(VolumeInfo {
            mount_point: mount,
            name: label,
            fs_type,
            total_bytes: total,
            available_bytes: avail,
            used_bytes: used,
            used_pct,
            is_boot,
        });
    }

    volumes.sort_by(|a, b| {
        b.is_boot
            .cmp(&a.is_boot)
            .then(a.mount_point.cmp(&b.mount_point))
    });
    volumes
}

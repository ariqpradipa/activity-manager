//! Native macOS Disk I/O (`IOBlockStorageDriver`) and mounted volumes (`getfsstat`).

use std::collections::HashMap;
use std::mem::size_of;
use std::time::Instant;

use super::ffi::{
    self, CfRef, KERN_SUCCESS, c_buf_to_string, each_io_service, io_parent_property, io_property,
};
use crate::system::disk::{DiskMetrics, DriveStats, VolumeInfo};

#[derive(Clone, Copy, Default)]
struct RawDriveCounters {
    read_bytes: u64,
    write_bytes: u64,
    read_ops: u64,
    write_ops: u64,
    busy_ns: u64,
}

struct DiskKeys {
    statistics: CfRef,
    bytes_read: CfRef,
    bytes_write: CfRef,
    ops_read: CfRef,
    ops_write: CfRef,
    time_read: CfRef,
    time_write: CfRef,
    characteristics: CfRef,
    vendor_name: CfRef,
    product_name: CfRef,
}

impl DiskKeys {
    fn new() -> Self {
        Self {
            statistics: CfRef::string(c"Statistics"),
            bytes_read: CfRef::string(c"Bytes (Read)"),
            bytes_write: CfRef::string(c"Bytes (Write)"),
            ops_read: CfRef::string(c"Operations (Read)"),
            ops_write: CfRef::string(c"Operations (Write)"),
            time_read: CfRef::string(c"Total Time (Read)"),
            time_write: CfRef::string(c"Total Time (Write)"),
            characteristics: CfRef::string(c"Device Characteristics"),
            vendor_name: CfRef::string(c"Vendor Name"),
            product_name: CfRef::string(c"Product Name"),
        }
    }
}

pub struct DiskBackend {
    keys: DiskKeys,
    models: HashMap<u64, String>,
    prev: Option<(Instant, HashMap<u64, RawDriveCounters>)>,
    last_volumes: Vec<VolumeInfo>,
    last_volumes_at: Option<Instant>,
}

impl DiskBackend {
    pub fn new() -> Self {
        Self {
            keys: DiskKeys::new(),
            models: HashMap::new(),
            prev: None,
            last_volumes: Vec::new(),
            last_volumes_at: None,
        }
    }

    pub fn collect(&mut self) -> DiskMetrics {
        let now = Instant::now();
        let k = &self.keys;
        let models = &mut self.models;
        let mut cur: HashMap<u64, RawDriveCounters> = HashMap::new();

        each_io_service(c"IOBlockStorageDriver", |svc| {
            let Some(stats) = io_property(svc, &k.statistics) else {
                return;
            };
            let mut id = 0u64;
            if unsafe { ffi::IORegistryEntryGetRegistryEntryID(svc, &mut id) } != KERN_SUCCESS {
                return;
            }
            let get = |key: &CfRef| stats.dict_i64(key).unwrap_or(0).max(0) as u64;
            cur.insert(
                id,
                RawDriveCounters {
                    read_bytes: get(&k.bytes_read),
                    write_bytes: get(&k.bytes_write),
                    read_ops: get(&k.ops_read),
                    write_ops: get(&k.ops_write),
                    busy_ns: get(&k.time_read).saturating_add(get(&k.time_write)),
                },
            );

            models.entry(id).or_insert_with(|| {
                let chars = io_parent_property(svc, &k.characteristics);
                let vendor = chars
                    .as_ref()
                    .and_then(|c| c.dict_string(&k.vendor_name))
                    .unwrap_or_default();
                let product = chars
                    .as_ref()
                    .and_then(|c| c.dict_string(&k.product_name))
                    .unwrap_or_default();
                let combined = format!("{} {}", vendor.trim(), product.trim())
                    .trim()
                    .to_string();
                if combined.is_empty() {
                    "Internal Storage".to_string()
                } else {
                    combined
                }
            });
        });

        models.retain(|id, _| cur.contains_key(id));

        let mut metrics = DiskMetrics::default();

        if let Some((prev_t, prev_map)) = &self.prev {
            let dt = now.duration_since(*prev_t).as_secs_f64();
            if dt > 0.05 {
                let mut active_sum = 0.0f64;
                let mut active_cnt = 0usize;
                for (&id, c) in &cur {
                    let model = self
                        .models
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| "Storage Drive".into());
                    let (r_bps, w_bps, r_iops, w_iops, act) = if let Some(p) = prev_map.get(&id) {
                        let rb = c.read_bytes.saturating_sub(p.read_bytes) as f64 / dt;
                        let wb = c.write_bytes.saturating_sub(p.write_bytes) as f64 / dt;
                        let ro = c.read_ops.saturating_sub(p.read_ops) as f64 / dt;
                        let wo = c.write_ops.saturating_sub(p.write_ops) as f64 / dt;
                        let busy_frac =
                            (c.busy_ns.saturating_sub(p.busy_ns) as f64 / 1e9 / dt).clamp(0.0, 1.0);
                        active_sum += busy_frac;
                        active_cnt += 1;
                        (rb, wb, ro, wo, (busy_frac * 100.0) as f32)
                    } else {
                        (0.0, 0.0, 0.0, 0.0, 0.0)
                    };

                    metrics.read_bps += r_bps;
                    metrics.write_bps += w_bps;
                    metrics.read_iops += r_iops;
                    metrics.write_iops += w_iops;
                    metrics.drives.push(DriveStats {
                        id,
                        model,
                        read_bps: r_bps,
                        write_bps: w_bps,
                        read_iops: r_iops,
                        write_iops: w_iops,
                        active_pct: act,
                        total_read_bytes: c.read_bytes,
                        total_write_bytes: c.write_bytes,
                    });
                }
                if active_cnt > 0 {
                    metrics.active_pct =
                        ((active_sum / active_cnt as f64) * 100.0).clamp(0.0, 100.0) as f32;
                }
            }
        } else {
            for (&id, c) in &cur {
                let model = self
                    .models
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| "Storage Drive".into());
                metrics.drives.push(DriveStats {
                    id,
                    model,
                    total_read_bytes: c.read_bytes,
                    total_write_bytes: c.write_bytes,
                    ..Default::default()
                });
            }
        }

        metrics.drives.sort_by_key(|d| d.id);
        self.prev = Some((now, cur));

        // Refresh mounted volume space every 5 seconds (statfs is cheap, but volumes change slowly).
        let should_refresh_volumes = self
            .last_volumes_at
            .is_none_or(|t| now.duration_since(t).as_secs() >= 5);
        if should_refresh_volumes {
            self.last_volumes = read_mounted_volumes();
            self.last_volumes_at = Some(now);
        }
        metrics.volumes = self.last_volumes.clone();

        metrics
    }
}

impl Default for DiskBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn read_mounted_volumes() -> Vec<VolumeInfo> {
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count <= 0 {
        return Vec::new();
    }
    let mut entries: Vec<libc::statfs> = vec![unsafe { std::mem::zeroed() }; count as usize + 8];
    let buf_bytes = (entries.len() * size_of::<libc::statfs>()) as libc::c_int;
    let got = unsafe { libc::getfsstat(entries.as_mut_ptr(), buf_bytes, libc::MNT_NOWAIT) };
    if got <= 0 {
        return Vec::new();
    }

    let mut volumes = Vec::new();
    let mut seen_boot = false;

    for fs in &entries[..(got as usize).min(entries.len())] {
        let mount = c_buf_to_string(&fs.f_mntonname);
        let fstype = c_buf_to_string(&fs.f_fstypename);

        // Keep root boot volume (preferring /System/Volumes/Data for real writable capacity, or /)
        // and user-visible /Volumes/* mounts; filter synthetic system mounts (devfs, autofs, etc.).
        let is_boot = mount == "/" || mount == "/System/Volumes/Data";
        let is_external = mount.starts_with("/Volumes/");
        if !is_boot && !is_external {
            continue;
        }
        if matches!(fstype.as_str(), "devfs" | "autofs" | "nullfs" | "vmhgfs") {
            continue;
        }

        let bsize = fs.f_bsize as u64;
        let total = fs.f_blocks.saturating_mul(bsize);
        let avail = fs.f_bavail.saturating_mul(bsize);
        if total == 0 {
            continue;
        }
        let used = total.saturating_sub(avail);
        let used_pct = (used as f64 / total as f64 * 100.0) as f32;

        if is_boot {
            if mount == "/System/Volumes/Data" {
                // Replace any earlier "/" entry with Data volume which matches Finder's usable capacity.
                volumes.retain(|v: &VolumeInfo| !v.is_boot);
                seen_boot = true;
                volumes.insert(
                    0,
                    VolumeInfo {
                        mount_point: "/".into(),
                        name: "Macintosh HD".into(),
                        fs_type: fstype,
                        total_bytes: total,
                        available_bytes: avail,
                        used_bytes: used,
                        used_pct,
                        is_boot: true,
                    },
                );
            } else if !seen_boot {
                seen_boot = true;
                volumes.insert(
                    0,
                    VolumeInfo {
                        mount_point: "/".into(),
                        name: "Macintosh HD".into(),
                        fs_type: fstype,
                        total_bytes: total,
                        available_bytes: avail,
                        used_bytes: used,
                        used_pct,
                        is_boot: true,
                    },
                );
            }
            continue;
        }

        let name = mount
            .strip_prefix("/Volumes/")
            .unwrap_or(&mount)
            .to_string();
        volumes.push(VolumeInfo {
            mount_point: mount,
            name,
            fs_type: fstype,
            total_bytes: total,
            available_bytes: avail,
            used_bytes: used,
            used_pct,
            is_boot: false,
        });
    }

    volumes
}

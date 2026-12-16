//! Native Linux disk I/O (`/proc/diskstats` + `/sys/block`) and mounted volume telemetry
//! (`/proc/mounts` + `libc::statvfs`).

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::system::disk::{DiskMetrics, DriveStats, VolumeInfo};

const SECTOR_BYTES: u64 = 512;

#[derive(Clone, Copy, Default)]
struct RawDiskCounters {
    read_bytes: u64,
    write_bytes: u64,
    read_ops: u64,
    write_ops: u64,
    io_time_ms: u64,
}

pub struct DiskBackend {
    models: HashMap<String, String>,
    prev: Option<(Instant, HashMap<String, RawDiskCounters>)>,
    last_volumes: Vec<VolumeInfo>,
    last_volumes_at: Option<Instant>,
}

impl Default for DiskBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskBackend {
    pub fn new() -> Self {
        Self {
            models: HashMap::new(),
            prev: None,
            last_volumes: Vec::new(),
            last_volumes_at: None,
        }
    }

    pub fn collect(&mut self) -> DiskMetrics {
        let now = Instant::now();
        let current = read_diskstats();
        let mut metrics = DiskMetrics::default();

        let dt = self
            .prev
            .as_ref()
            .map(|(t, _)| now.duration_since(*t).as_secs_f64())
            .filter(|&d| (0.05..=30.0).contains(&d));

        let mut max_active = 0.0f32;
        let mut keys: Vec<String> = current.keys().cloned().collect();
        keys.sort();

        for (idx, dev) in keys.into_iter().enumerate() {
            let Some(&cur) = current.get(&dev) else {
                continue;
            };
            let model = self
                .models
                .entry(dev.clone())
                .or_insert_with(|| read_drive_model(&dev))
                .clone();

            let (read_bps, write_bps, read_iops, write_iops, active_pct) =
                if let (Some((_, prev_map)), Some(dt_s)) = (&self.prev, dt)
                    && let Some(prev) = prev_map.get(&dev)
                {
                    let rb = cur.read_bytes.saturating_sub(prev.read_bytes) as f64 / dt_s;
                    let wb = cur.write_bytes.saturating_sub(prev.write_bytes) as f64 / dt_s;
                    let ri = cur.read_ops.saturating_sub(prev.read_ops) as f64 / dt_s;
                    let wi = cur.write_ops.saturating_sub(prev.write_ops) as f64 / dt_s;
                    let busy_ms = cur.io_time_ms.saturating_sub(prev.io_time_ms) as f64;
                    let act = ((busy_ms / (dt_s * 1000.0)) * 100.0).clamp(0.0, 100.0) as f32;
                    (rb, wb, ri, wi, act)
                } else {
                    (0.0, 0.0, 0.0, 0.0, 0.0)
                };

            metrics.read_bps += read_bps;
            metrics.write_bps += write_bps;
            metrics.read_iops += read_iops;
            metrics.write_iops += write_iops;
            max_active = max_active.max(active_pct);

            metrics.drives.push(DriveStats {
                id: idx as u64,
                model,
                read_bps,
                write_bps,
                read_iops,
                write_iops,
                active_pct,
                total_read_bytes: cur.read_bytes,
                total_write_bytes: cur.write_bytes,
            });
        }

        metrics.active_pct = max_active;
        self.prev = Some((now, current));

        let should_refresh_volumes = self
            .last_volumes_at
            .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(5));
        if should_refresh_volumes {
            self.last_volumes = read_mounted_volumes();
            self.last_volumes_at = Some(now);
        }
        metrics.volumes = self.last_volumes.clone();

        metrics
    }
}

fn is_whole_physical_block_device(dev: &str) -> bool {
    if dev.is_empty()
        || dev.starts_with("loop")
        || dev.starts_with("ram")
        || dev.starts_with("zram")
        || dev.starts_with("dm-")
        || dev.starts_with("md")
        || dev.starts_with("sr")
    {
        return false;
    }
    // Whole disks exist directly under `/sys/block/<dev>` (partitions live under `/sys/block/<disk>/<part>`).
    Path::new("/sys/block").join(dev).exists()
}

fn read_diskstats() -> HashMap<String, RawDiskCounters> {
    let mut out = HashMap::new();
    let Ok(content) = fs::read_to_string("/proc/diskstats") else {
        return out;
    };
    for line in content.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 13 {
            continue;
        }
        let dev = cols[2];
        if !is_whole_physical_block_device(dev) {
            continue;
        }
        let read_ops = cols[3].parse::<u64>().unwrap_or(0);
        let sectors_read = cols[5].parse::<u64>().unwrap_or(0);
        let write_ops = cols[7].parse::<u64>().unwrap_or(0);
        let sectors_written = cols[9].parse::<u64>().unwrap_or(0);
        let io_time_ms = cols[12].parse::<u64>().unwrap_or(0);

        out.insert(
            dev.to_string(),
            RawDiskCounters {
                read_bytes: sectors_read.saturating_mul(SECTOR_BYTES),
                write_bytes: sectors_written.saturating_mul(SECTOR_BYTES),
                read_ops,
                write_ops,
                io_time_ms,
            },
        );
    }
    out
}

fn read_drive_model(dev: &str) -> String {
    let base = Path::new("/sys/block").join(dev).join("device");
    let vendor = fs::read_to_string(base.join("vendor"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let model = fs::read_to_string(base.join("model"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    match (vendor, model) {
        (Some(v), Some(m)) if !m.starts_with(&v) => format!("{v} {m} ({dev})"),
        (_, Some(m)) => format!("{m} ({dev})"),
        _ => dev.to_string(),
    }
}

fn is_pseudo_fs(fstype: &str) -> bool {
    matches!(
        fstype,
        "proc"
            | "sysfs"
            | "tmpfs"
            | "devtmpfs"
            | "devpts"
            | "cgroup"
            | "cgroup2"
            | "overlay"
            | "squashfs"
            | "tracefs"
            | "debugfs"
            | "securityfs"
            | "pstore"
            | "efivarfs"
            | "hugetlbfs"
            | "mqueue"
            | "autofs"
            | "nsfs"
            | "ramfs"
            | "binfmt_misc"
            | "bpf"
            | "rpc_pipefs"
            | "configfs"
            | "fusectl"
            | "fuse.portal"
            | "fuse.gvfsd-fuse"
            | "selinuxfs"
    )
}

fn unescape_mount_path(raw: &str) -> String {
    raw.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

fn read_mounted_volumes() -> Vec<VolumeInfo> {
    let Ok(content) = fs::read_to_string("/proc/mounts") else {
        return Vec::new();
    };
    let mut seen_devices: HashSet<String> = HashSet::new();
    let mut volumes = Vec::new();

    for line in content.lines() {
        let mut cols = line.split_whitespace();
        let Some(dev) = cols.next() else { continue };
        let Some(raw_mount) = cols.next() else {
            continue;
        };
        let Some(fstype) = cols.next() else { continue };

        // An overlay can be the actual root volume on immutable desktops and in containers.
        let overlay_root = raw_mount == "/" && fstype == "overlay";
        if !overlay_root && (is_pseudo_fs(fstype) || !dev.starts_with('/')) {
            continue;
        }
        let mount = unescape_mount_path(raw_mount);
        if mount.starts_with("/snap/")
            || mount.starts_with("/boot/efi")
            || mount.starts_with("/var/lib/docker/")
        {
            continue;
        }

        // Deduplicate Btrfs subvolumes mounted from the same backing block device.
        if mount != "/" && !seen_devices.insert(dev.to_string()) {
            continue;
        }
        if mount == "/" {
            seen_devices.insert(dev.to_string());
        }

        let Ok(c_mount) = CString::new(mount.as_str()) else {
            continue;
        };
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c_mount.as_ptr(), &mut st) } != 0 {
            continue;
        }
        let frsize = if st.f_frsize > 0 {
            st.f_frsize as u64
        } else {
            st.f_bsize as u64
        };
        let total = (st.f_blocks as u64).saturating_mul(frsize);
        if total == 0 {
            continue;
        }
        let avail = (st.f_bavail as u64).saturating_mul(frsize);
        let free = (st.f_bfree as u64).saturating_mul(frsize);
        let used = total.saturating_sub(free);
        let used_pct = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;

        let is_boot = mount == "/";
        let name = if is_boot {
            "Root (/)".to_string()
        } else {
            mount
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(&mount)
                .to_string()
        };

        volumes.push(VolumeInfo {
            mount_point: mount,
            name,
            fs_type: fstype.to_string(),
            total_bytes: total,
            available_bytes: avail,
            used_bytes: used,
            used_pct,
            is_boot,
        });
    }

    volumes.sort_by(|a, b| b.is_boot.cmp(&a.is_boot).then(a.name.cmp(&b.name)));
    volumes
}

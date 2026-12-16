//! Native Linux network interface telemetry via `/proc/net/dev` and `/sys/class/net/*`.
//!
//! Filters virtual, container, bridge, and VPN interfaces from aggregate throughput so
//! Docker/Podman/WireGuard/Tailscale tunnels never double-count physical NIC traffic.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Instant;

use crate::system::network::{InterfaceStats, NetworkMetrics};

const VIRTUAL_PREFIXES: &[&str] = &[
    "lo",
    "docker",
    "br-",
    "veth",
    "virbr",
    "tun",
    "tap",
    "wg",
    "tailscale",
    "zt",
    "utun",
    "dummy",
    "sit",
    "ip6tnl",
    "podman",
    "cni",
    "flannel",
    "cali",
    "kube",
    "vboxnet",
    "vmnet",
];

type PrevIfSample = (Instant, HashMap<String, (u64, u64)>);

pub struct NetworkBackend {
    prev: Option<PrevIfSample>,
}

impl Default for NetworkBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkBackend {
    pub fn new() -> Self {
        Self { prev: None }
    }

    pub fn collect(&mut self) -> NetworkMetrics {
        let now = Instant::now();
        let Ok(content) = fs::read_to_string("/proc/net/dev") else {
            return NetworkMetrics::default();
        };

        let mut metrics = NetworkMetrics::default();
        let mut next_prev = HashMap::new();
        let dt = self
            .prev
            .as_ref()
            .map(|(t, _)| now.duration_since(*t).as_secs_f64())
            .filter(|&d| (0.05..=30.0).contains(&d));

        for line in content.lines().skip(2) {
            let Some((raw_name, rest)) = line.split_once(':') else {
                continue;
            };
            let name = raw_name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            let nums: Vec<u64> = rest
                .split_whitespace()
                .filter_map(|v| v.parse::<u64>().ok())
                .collect();
            if nums.len() < 10 {
                continue;
            }
            let rx_bytes = nums[0];
            let rx_packets = nums[1];
            let tx_bytes = nums[8];
            let tx_packets = nums[9];

            let sys_dir = Path::new("/sys/class/net").join(&name);
            let index = fs::read_to_string(sys_dir.join("ifindex"))
                .ok()
                .and_then(|s| s.trim().parse::<u16>().ok())
                .unwrap_or(0);
            let operstate = fs::read_to_string(sys_dir.join("operstate"))
                .ok()
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_default();
            let carrier = fs::read_to_string(sys_dir.join("carrier"))
                .ok()
                .and_then(|s| s.trim().parse::<u8>().ok())
                .unwrap_or(0);
            let is_up = operstate == "up" || (operstate == "unknown" && carrier == 1);
            let link_speed_bps = fs::read_to_string(sys_dir.join("speed"))
                .ok()
                .and_then(|s| s.trim().parse::<i64>().ok())
                .filter(|&mbps| mbps > 0)
                .map(|mbps| (mbps as u64).saturating_mul(1_000_000))
                .unwrap_or(0);

            let has_hw_device = sys_dir.join("device").exists();
            let is_physical = is_physical_interface(&name, has_hw_device, is_up);

            let (rx_bps, tx_bps) = if let (Some((_, prev_map)), Some(dt_s)) = (&self.prev, dt)
                && let Some(&(prev_rx, prev_tx)) = prev_map.get(&name)
            {
                (
                    rx_bytes.saturating_sub(prev_rx) as f64 / dt_s,
                    tx_bytes.saturating_sub(prev_tx) as f64 / dt_s,
                )
            } else {
                (0.0, 0.0)
            };

            next_prev.insert(name.clone(), (rx_bytes, tx_bytes));

            if is_physical {
                metrics.rx_bps += rx_bps;
                metrics.tx_bps += tx_bps;
                metrics.total_rx_bytes = metrics.total_rx_bytes.saturating_add(rx_bytes);
                metrics.total_tx_bytes = metrics.total_tx_bytes.saturating_add(tx_bytes);
            }

            if is_physical || rx_bytes > 0 || tx_bytes > 0 {
                metrics.interfaces.push(InterfaceStats {
                    index,
                    name,
                    is_physical,
                    is_up,
                    rx_bps,
                    tx_bps,
                    total_rx_bytes: rx_bytes,
                    total_tx_bytes: tx_bytes,
                    rx_packets,
                    tx_packets,
                    link_speed_bps,
                });
            }
        }

        metrics.interfaces.sort_by(|a, b| {
            b.is_physical
                .cmp(&a.is_physical)
                .then(
                    (b.rx_bps + b.tx_bps)
                        .partial_cmp(&(a.rx_bps + a.tx_bps))
                        .unwrap_or(std::cmp::Ordering::Equal),
                )
                .then(a.name.cmp(&b.name))
        });

        self.prev = Some((now, next_prev));
        metrics
    }
}

fn is_physical_interface(name: &str, has_hw_device: bool, is_up: bool) -> bool {
    if !is_up {
        return false;
    }
    if VIRTUAL_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return false;
    }
    has_hw_device
        || name.starts_with("en")
        || name.starts_with("eth")
        || name.starts_with("wl")
        || name.starts_with("ww")
}

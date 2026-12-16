//! Native macOS Network telemetry via `sysctl(NET_RT_IFLIST2)` 64-bit `if_data64` counters.
//!
//! Filters virtual/tunnel/loopback interfaces from the aggregate throughput so VPN tunnels
//! (`utun*`) and AirDrop (`awdl*`) never double-count physical NIC traffic, while preserving
//! per-interface telemetry for inspection.

use std::collections::HashMap;
use std::ffi::c_char;
use std::mem::{offset_of, size_of};
use std::time::Instant;

use super::ffi::c_buf_to_string;
use crate::system::network::{InterfaceStats, NetworkMetrics};

const RTM_IFINFO2: u8 = libc::RTM_IFINFO2 as u8;
const IF_MSGHDR2_LEN: usize = size_of::<libc::if_msghdr2>();
const OFF_FLAGS: usize = offset_of!(libc::if_msghdr2, ifm_flags);
const OFF_INDEX: usize = offset_of!(libc::if_msghdr2, ifm_index);
const OFF_DATA: usize = offset_of!(libc::if_msghdr2, ifm_data);
const OFF_BAUDRATE: usize = OFF_DATA + offset_of!(libc::if_data64, ifi_baudrate);
const OFF_IBYTES: usize = OFF_DATA + offset_of!(libc::if_data64, ifi_ibytes);
const OFF_OBYTES: usize = OFF_DATA + offset_of!(libc::if_data64, ifi_obytes);
const OFF_IPACKETS: usize = OFF_DATA + offset_of!(libc::if_data64, ifi_ipackets);
const OFF_OPACKETS: usize = OFF_DATA + offset_of!(libc::if_data64, ifi_opackets);

const VIRTUAL_PREFIXES: &[&str] = &[
    "lo", "gif", "stf", "utun", "ipsec", "bridge", "awdl", "llw", "anpi", "ap", "vmenet", "feth",
];

#[derive(Clone, Copy)]
struct RawIfCounters {
    index: u16,
    flags: i32,
    baudrate: u64,
    ibytes: u64,
    obytes: u64,
    ipackets: u64,
    opackets: u64,
}

type PrevIfSample = (Instant, HashMap<u16, (u64, u64)>);

pub struct NetworkBackend {
    prev: Option<PrevIfSample>,
}

impl NetworkBackend {
    pub fn new() -> Self {
        Self { prev: None }
    }

    pub fn collect(&mut self) -> NetworkMetrics {
        let now = Instant::now();
        let Some(buf) = fetch_iflist2() else {
            return NetworkMetrics::default();
        };
        let raw_rows = parse_iflist2(&buf);
        let mut metrics = NetworkMetrics::default();
        let mut next_prev = HashMap::with_capacity(raw_rows.len());

        let dt = self
            .prev
            .as_ref()
            .map(|(t, _)| now.duration_since(*t).as_secs_f64())
            .filter(|&d| (0.05..=30.0).contains(&d));

        for row in raw_rows {
            let name = if_name(row.index);
            if name.is_empty() {
                continue;
            }
            let is_up = row.flags & (libc::IFF_UP | libc::IFF_RUNNING)
                == (libc::IFF_UP | libc::IFF_RUNNING);
            let is_physical = is_physical_interface(&name, row.flags);

            let (rx_bps, tx_bps) =
                match (dt, self.prev.as_ref().and_then(|(_, m)| m.get(&row.index))) {
                    (Some(dt), Some(&(prev_rx, prev_tx))) => (
                        row.ibytes.saturating_sub(prev_rx) as f64 / dt,
                        row.obytes.saturating_sub(prev_tx) as f64 / dt,
                    ),
                    _ => (0.0, 0.0),
                };

            next_prev.insert(row.index, (row.ibytes, row.obytes));

            if is_physical && is_up {
                metrics.rx_bps += rx_bps;
                metrics.tx_bps += tx_bps;
                metrics.total_rx_bytes = metrics.total_rx_bytes.saturating_add(row.ibytes);
                metrics.total_tx_bytes = metrics.total_tx_bytes.saturating_add(row.obytes);
            }

            if is_up && (row.ibytes > 0 || row.obytes > 0 || is_physical) {
                metrics.interfaces.push(InterfaceStats {
                    index: row.index,
                    name,
                    is_physical,
                    is_up,
                    rx_bps,
                    tx_bps,
                    total_rx_bytes: row.ibytes,
                    total_tx_bytes: row.obytes,
                    rx_packets: row.ipackets,
                    tx_packets: row.opackets,
                    link_speed_bps: row.baudrate,
                });
            }
        }

        // Physical active interfaces with traffic first.
        metrics.interfaces.sort_by(|a, b| {
            b.is_physical
                .cmp(&a.is_physical)
                .then_with(|| {
                    (b.rx_bps + b.tx_bps)
                        .partial_cmp(&(a.rx_bps + a.tx_bps))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| a.name.cmp(&b.name))
        });

        self.prev = Some((now, next_prev));
        metrics
    }
}

impl Default for NetworkBackend {
    fn default() -> Self {
        Self::new()
    }
}

pub fn is_physical_interface(name: &str, flags: i32) -> bool {
    if flags & libc::IFF_LOOPBACK != 0 {
        return false;
    }
    let is_virt = VIRTUAL_PREFIXES.iter().any(|prefix| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(|c: char| c.is_ascii_digit()))
    });
    !is_virt
}

fn fetch_iflist2() -> Option<Vec<u8>> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    for _ in 0..4 {
        let mut len = 0usize;
        if unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                mib.len() as u32,
                std::ptr::null_mut(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        } != 0
        {
            return None;
        }
        len += len / 8 + 512;
        let mut buf = vec![0u8; len];
        if unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                mib.len() as u32,
                buf.as_mut_ptr().cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        } == 0
        {
            buf.truncate(len);
            return Some(buf);
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOMEM) {
            return None;
        }
    }
    None
}

fn read_u16_ne(buf: &[u8], off: usize) -> u16 {
    buf.get(off..off + 2)
        .and_then(|s| <[u8; 2]>::try_from(s).ok())
        .map_or(0, u16::from_ne_bytes)
}

fn read_i32_ne(buf: &[u8], off: usize) -> i32 {
    buf.get(off..off + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, i32::from_ne_bytes)
}

fn read_u64_ne(buf: &[u8], off: usize) -> u64 {
    buf.get(off..off + 8)
        .and_then(|s| <[u8; 8]>::try_from(s).ok())
        .map_or(0, u64::from_ne_bytes)
}

fn parse_iflist2(buf: &[u8]) -> Vec<RawIfCounters> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 4 <= buf.len() {
        let len = read_u16_ne(buf, off) as usize;
        if len < 4 || off + len > buf.len() {
            break;
        }
        if buf[off + 3] == RTM_IFINFO2 && len >= IF_MSGHDR2_LEN {
            out.push(RawIfCounters {
                index: read_u16_ne(buf, off + OFF_INDEX),
                flags: read_i32_ne(buf, off + OFF_FLAGS),
                baudrate: read_u64_ne(buf, off + OFF_BAUDRATE),
                ibytes: read_u64_ne(buf, off + OFF_IBYTES),
                obytes: read_u64_ne(buf, off + OFF_OBYTES),
                ipackets: read_u64_ne(buf, off + OFF_IPACKETS),
                opackets: read_u64_ne(buf, off + OFF_OPACKETS),
            });
        }
        off += len;
    }
    out
}

fn if_name(index: u16) -> String {
    let mut buf = [0 as c_char; libc::IFNAMSIZ];
    let p = unsafe { libc::if_indextoname(index as u32, buf.as_mut_ptr()) };
    if p.is_null() {
        return String::new();
    }
    c_buf_to_string(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_vs_virtual_interfaces() {
        let up = libc::IFF_UP | libc::IFF_RUNNING;
        assert!(is_physical_interface("en0", up));
        assert!(is_physical_interface("en6", up));
        assert!(!is_physical_interface("lo0", up | libc::IFF_LOOPBACK));
        assert!(!is_physical_interface("utun3", up));
        assert!(!is_physical_interface("awdl0", up));
        assert!(!is_physical_interface("llw0", up));
        assert!(!is_physical_interface("bridge100", up));
    }
}

//! Native Windows network interface telemetry via `GetIfTable2` (64-bit `MIB_IF_ROW2` counters)
//! with RAII `FreeMibTable` cleanup and hardware-interface filtering to prevent VPN/WSL/Hyper-V
//! double-counting.

use std::collections::HashMap;
use std::ptr;
use std::time::Instant;

use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, MIB_IF_TABLE2,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;

use super::ffi::{OwnedMibTable, wide_slice_to_string};
use crate::system::network::{InterfaceStats, NetworkMetrics};

type PrevIfSample = (Instant, HashMap<u32, (u64, u64)>);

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
        let mut raw_ptr: *mut MIB_IF_TABLE2 = ptr::null_mut();
        if unsafe { GetIfTable2(&mut raw_ptr) } != 0 {
            return NetworkMetrics::default();
        }
        let Some(table_guard) = OwnedMibTable::new(raw_ptr) else {
            return NetworkMetrics::default();
        };

        let table = unsafe { &*table_guard.as_ptr() };
        let rows =
            unsafe { std::slice::from_raw_parts(table.Table.as_ptr(), table.NumEntries as usize) };

        let mut metrics = NetworkMetrics::default();
        let mut next_prev = HashMap::with_capacity(rows.len());
        let dt = self
            .prev
            .as_ref()
            .map(|(t, _)| now.duration_since(*t).as_secs_f64())
            .filter(|&d| (0.05..=30.0).contains(&d));

        for row in rows {
            let alias = wide_slice_to_string(&row.Alias).trim().to_string();
            let desc = wide_slice_to_string(&row.Description).trim().to_string();
            let name = if !alias.is_empty() { alias } else { desc };
            if name.is_empty() {
                continue;
            }

            let is_up = row.OperStatus == IfOperStatusUp;
            let is_hw = (row.InterfaceAndOperStatusFlags._bitfield & 0x01) != 0;
            let is_filter = (row.InterfaceAndOperStatusFlags._bitfield & 0x02) != 0;
            let is_physical = is_up
                && is_hw
                && !is_filter
                && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
                && row.Type != IF_TYPE_TUNNEL;

            let rx_bytes = row.InOctets;
            let tx_bytes = row.OutOctets;
            let rx_packets = row.InUcastPkts.saturating_add(row.InNUcastPkts);
            let tx_packets = row.OutUcastPkts.saturating_add(row.OutNUcastPkts);
            let link_speed_bps = row.ReceiveLinkSpeed.max(row.TransmitLinkSpeed);

            let (rx_bps, tx_bps) = if let (Some((_, prev_map)), Some(dt_s)) = (&self.prev, dt)
                && let Some(&(prx, ptx)) = prev_map.get(&row.InterfaceIndex)
            {
                (
                    rx_bytes.saturating_sub(prx) as f64 / dt_s,
                    tx_bytes.saturating_sub(ptx) as f64 / dt_s,
                )
            } else {
                (0.0, 0.0)
            };

            next_prev.insert(row.InterfaceIndex, (rx_bytes, tx_bytes));

            if is_physical {
                metrics.rx_bps += rx_bps;
                metrics.tx_bps += tx_bps;
                metrics.total_rx_bytes = metrics.total_rx_bytes.saturating_add(rx_bytes);
                metrics.total_tx_bytes = metrics.total_tx_bytes.saturating_add(tx_bytes);
            }

            if is_physical || (!is_filter && (rx_bytes > 0 || tx_bytes > 0)) {
                metrics.interfaces.push(InterfaceStats {
                    index: row.InterfaceIndex.min(u16::MAX as u32) as u16,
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

//! Native Windows kernel socket & listening ports scanner via `GetExtendedTcpTable`
//! and `GetExtendedUdpTable` (IPv4 & IPv6, 100% unprivileged, zero subprocesses).

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ptr;

use windows_sys::Win32::Foundation::NO_ERROR;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    MIB_UDP6TABLE_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};

use crate::system::ports::{PortsSnapshot, SocketEntry};
use crate::system::process::ProcessInfo;

pub fn scan_all_ports(processes: &[ProcessInfo]) -> PortsSnapshot {
    let proc_map: HashMap<u32, (&str, Option<&str>)> = processes
        .iter()
        .map(|p| (p.pid, (p.name.as_str(), p.bundle_name.as_deref())))
        .collect();

    let mut snapshot = PortsSnapshot {
        inspected_pids: processes.len(),
        restricted_pids: 0,
        ..Default::default()
    };

    let mut seen_listen = HashSet::new();
    let mut seen_conn = HashSet::new();

    for entry in collect_all_windows_sockets(&proc_map, None) {
        if entry.is_listening {
            let key = (
                entry.pid,
                entry.protocol,
                entry.local_port,
                entry.local_addr.clone(),
            );
            if seen_listen.insert(key) {
                snapshot.listening.push(entry);
            }
        } else if entry.remote_port > 0 {
            let key = (
                entry.pid,
                entry.protocol,
                entry.local_port,
                entry.remote_addr.clone(),
                entry.remote_port,
            );
            if seen_conn.insert(key) {
                snapshot.connections.push(entry);
            }
        }
    }

    snapshot.listening.sort_by(|a, b| {
        a.local_port
            .cmp(&b.local_port)
            .then(a.protocol.cmp(b.protocol))
            .then(a.pid.cmp(&b.pid))
    });
    snapshot.connections.sort_by(|a, b| {
        a.process_name
            .cmp(&b.process_name)
            .then(a.remote_port.cmp(&b.remote_port))
    });

    snapshot
}

pub(crate) fn read_process_sockets(
    pid: u32,
    process_name: &str,
    bundle_name: Option<&str>,
) -> Vec<SocketEntry> {
    let mut map = HashMap::new();
    map.insert(pid, (process_name, bundle_name));
    collect_all_windows_sockets(&map, Some(pid))
}

fn collect_all_windows_sockets(
    proc_map: &HashMap<u32, (&str, Option<&str>)>,
    filter_pid: Option<u32>,
) -> Vec<SocketEntry> {
    let mut out = Vec::new();
    let resolve = |pid: u32| -> (String, Option<String>) {
        proc_map
            .get(&pid)
            .map(|&(n, b)| (n.to_string(), b.map(str::to_string)))
            .unwrap_or_else(|| (format!("pid:{pid}"), None))
    };

    // TCP IPv4
    if let Some(buf) = fetch_tcp_table(AF_INET as u32) {
        let table = unsafe { &*(buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>()) };
        let rows = unsafe {
            std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize)
        };
        for row in rows {
            if filter_pid.is_some_and(|p| p != row.dwOwningPid) {
                continue;
            }
            let (name, bundle) = resolve(row.dwOwningPid);
            let local_port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
            let remote_port = u16::from_be((row.dwRemotePort & 0xFFFF) as u16);
            let is_listening = row.dwState == 2; // MIB_TCP_STATE_LISTEN
            out.push(SocketEntry {
                pid: row.dwOwningPid,
                process_name: name,
                bundle_name: bundle,
                protocol: "TCP",
                family: "IPv4",
                local_addr: Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string(),
                local_port,
                remote_addr: Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()).to_string(),
                remote_port: if is_listening { 0 } else { remote_port },
                state: win_tcp_state(row.dwState),
                is_listening,
            });
        }
    }

    // TCP IPv6
    if let Some(buf) = fetch_tcp_table(AF_INET6 as u32) {
        let table = unsafe { &*(buf.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>()) };
        let rows = unsafe {
            std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize)
        };
        for row in rows {
            if filter_pid.is_some_and(|p| p != row.dwOwningPid) {
                continue;
            }
            let (name, bundle) = resolve(row.dwOwningPid);
            let local_port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
            let remote_port = u16::from_be((row.dwRemotePort & 0xFFFF) as u16);
            let is_listening = row.dwState == 2;
            out.push(SocketEntry {
                pid: row.dwOwningPid,
                process_name: name,
                bundle_name: bundle,
                protocol: "TCP",
                family: "IPv6",
                local_addr: Ipv6Addr::from(row.ucLocalAddr).to_string(),
                local_port,
                remote_addr: Ipv6Addr::from(row.ucRemoteAddr).to_string(),
                remote_port: if is_listening { 0 } else { remote_port },
                state: win_tcp_state(row.dwState),
                is_listening,
            });
        }
    }

    // UDP IPv4
    if let Some(buf) = fetch_udp_table(AF_INET as u32) {
        let table = unsafe { &*(buf.as_ptr().cast::<MIB_UDPTABLE_OWNER_PID>()) };
        let rows = unsafe {
            std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize)
        };
        for row in rows {
            if filter_pid.is_some_and(|p| p != row.dwOwningPid) {
                continue;
            }
            let local_port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
            if local_port == 0 {
                continue;
            }
            let (name, bundle) = resolve(row.dwOwningPid);
            out.push(SocketEntry {
                pid: row.dwOwningPid,
                process_name: name,
                bundle_name: bundle,
                protocol: "UDP",
                family: "IPv4",
                local_addr: Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string(),
                local_port,
                remote_addr: "*".into(),
                remote_port: 0,
                state: "LISTEN",
                is_listening: true,
            });
        }
    }

    // UDP IPv6
    if let Some(buf) = fetch_udp_table(AF_INET6 as u32) {
        let table = unsafe { &*(buf.as_ptr().cast::<MIB_UDP6TABLE_OWNER_PID>()) };
        let rows = unsafe {
            std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize)
        };
        for row in rows {
            if filter_pid.is_some_and(|p| p != row.dwOwningPid) {
                continue;
            }
            let local_port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
            if local_port == 0 {
                continue;
            }
            let (name, bundle) = resolve(row.dwOwningPid);
            out.push(SocketEntry {
                pid: row.dwOwningPid,
                process_name: name,
                bundle_name: bundle,
                protocol: "UDP",
                family: "IPv6",
                local_addr: Ipv6Addr::from(row.ucLocalAddr).to_string(),
                local_port,
                remote_addr: "*".into(),
                remote_port: 0,
                state: "LISTEN",
                is_listening: true,
            });
        }
    }

    out
}

fn fetch_tcp_table(af: u32) -> Option<Vec<u8>> {
    let mut size: u32 = 0;
    unsafe {
        GetExtendedTcpTable(
            ptr::null_mut(),
            &mut size,
            0,
            af,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        );
    }
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize + 1024];
    let mut cap = buf.len() as u32;
    let rc = unsafe {
        GetExtendedTcpTable(
            buf.as_mut_ptr().cast(),
            &mut cap,
            0,
            af,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    (rc == NO_ERROR).then_some(buf)
}

fn fetch_udp_table(af: u32) -> Option<Vec<u8>> {
    let mut size: u32 = 0;
    unsafe {
        GetExtendedUdpTable(ptr::null_mut(), &mut size, 0, af, UDP_TABLE_OWNER_PID, 0);
    }
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize + 1024];
    let mut cap = buf.len() as u32;
    let rc = unsafe {
        GetExtendedUdpTable(
            buf.as_mut_ptr().cast(),
            &mut cap,
            0,
            af,
            UDP_TABLE_OWNER_PID,
            0,
        )
    };
    (rc == NO_ERROR).then_some(buf)
}

fn win_tcp_state(state: u32) -> &'static str {
    match state {
        1 => "CLOSED",
        2 => "LISTEN",
        3 => "SYN_SENT",
        4 => "SYN_RECV",
        5 => "ESTABLISHED",
        6 => "FIN_WAIT_1",
        7 => "FIN_WAIT_2",
        8 => "CLOSE_WAIT",
        9 => "CLOSING",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "UNKNOWN",
    }
}

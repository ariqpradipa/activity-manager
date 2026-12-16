//! Native Linux socket & listening ports scanner reading `/proc/net/{tcp,tcp6,udp,udp6,unix}`
//! correlated with `/proc/<pid>/fd` socket inodes. Zero subprocesses (`ss`/`lsof` never spawned).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::{Ipv4Addr, Ipv6Addr};

use super::process_net::scan_socket_inode_owners;
use crate::system::ports::{PortsSnapshot, SocketEntry};
use crate::system::process::ProcessInfo;

pub fn scan_all_ports(processes: &[ProcessInfo]) -> PortsSnapshot {
    let proc_map: HashMap<u32, (&str, Option<&str>)> = processes
        .iter()
        .map(|p| (p.pid, (p.name.as_str(), p.bundle_name.as_deref())))
        .collect();

    let (inode_to_pid, inspected_pids, restricted_pids) = scan_socket_inode_owners();
    let mut snapshot = PortsSnapshot {
        inspected_pids,
        restricted_pids,
        ..Default::default()
    };

    let mut seen_listen = HashSet::new();
    let mut seen_conn = HashSet::new();

    for (path, protocol, is_v6) in [
        ("/proc/net/tcp", "TCP", false),
        ("/proc/net/tcp6", "TCP", true),
        ("/proc/net/udp", "UDP", false),
        ("/proc/net/udp6", "UDP", true),
    ] {
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        for line in content.lines().skip(1) {
            let Some(parsed) = parse_proc_net_inet_line(line, protocol, is_v6) else {
                continue;
            };
            let pid = inode_to_pid.get(&parsed.inode).copied().unwrap_or(0);
            let (proc_name, bundle_name) = proc_map
                .get(&pid)
                .map(|&(n, b)| (n.to_string(), b.map(str::to_string)))
                .unwrap_or_else(|| {
                    if pid == 0 {
                        ("kernel / protected".into(), None)
                    } else {
                        (format!("pid:{pid}"), None)
                    }
                });

            let entry = SocketEntry {
                pid,
                process_name: proc_name,
                bundle_name,
                protocol,
                family: if is_v6 { "IPv6" } else { "IPv4" },
                local_addr: parsed.local_addr,
                local_port: parsed.local_port,
                remote_addr: parsed.remote_addr,
                remote_port: parsed.remote_port,
                state: parsed.state,
                is_listening: parsed.is_listening,
            };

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
    include_unix: bool,
) -> Vec<SocketEntry> {
    let mut inodes = HashSet::new();
    if let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) {
        for fd_ent in fds.flatten() {
            if let Ok(target) = fs::read_link(fd_ent.path())
                && let Some(s) = target.to_str()
                && let Some(inner) = s.strip_prefix("socket:[").and_then(|x| x.strip_suffix(']'))
                && let Ok(inode) = inner.parse::<u64>()
            {
                inodes.insert(inode);
            }
        }
    }
    if inodes.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for (path, protocol, is_v6) in [
        ("/proc/net/tcp", "TCP", false),
        ("/proc/net/tcp6", "TCP", true),
        ("/proc/net/udp", "UDP", false),
        ("/proc/net/udp6", "UDP", true),
    ] {
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        for line in content.lines().skip(1) {
            let Some(parsed) = parse_proc_net_inet_line(line, protocol, is_v6) else {
                continue;
            };
            if !inodes.contains(&parsed.inode) {
                continue;
            }
            out.push(SocketEntry {
                pid,
                process_name: process_name.to_string(),
                bundle_name: bundle_name.map(str::to_string),
                protocol,
                family: if is_v6 { "IPv6" } else { "IPv4" },
                local_addr: parsed.local_addr,
                local_port: parsed.local_port,
                remote_addr: parsed.remote_addr,
                remote_port: parsed.remote_port,
                state: parsed.state,
                is_listening: parsed.is_listening,
            });
        }
    }

    if include_unix && let Ok(content) = fs::read_to_string("/proc/net/unix") {
        for line in content.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() < 7 {
                continue;
            }
            let Ok(inode) = cols[6].parse::<u64>() else {
                continue;
            };
            if !inodes.contains(&inode) {
                continue;
            }
            let path = cols.get(7).copied().unwrap_or("");
            if path.is_empty() {
                continue;
            }
            out.push(SocketEntry {
                pid,
                process_name: process_name.to_string(),
                bundle_name: bundle_name.map(str::to_string),
                protocol: "UNIX",
                family: "Unix",
                local_addr: path.to_string(),
                local_port: 0,
                remote_addr: String::new(),
                remote_port: 0,
                state: "UNIX",
                is_listening: false,
            });
        }
    }

    out
}

struct ParsedNetLine {
    local_addr: String,
    local_port: u16,
    remote_addr: String,
    remote_port: u16,
    state: &'static str,
    is_listening: bool,
    inode: u64,
}

fn parse_proc_net_inet_line(line: &str, protocol: &str, is_v6: bool) -> Option<ParsedNetLine> {
    let cols: Vec<&str> = line.split_whitespace().collect();
    if cols.len() < 10 {
        return None;
    }
    let (local_addr, local_port) = parse_hex_endpoint(cols[1], is_v6)?;
    let (remote_addr, remote_port) = parse_hex_endpoint(cols[2], is_v6)?;
    let state_hex = u8::from_str_radix(cols[3], 16).ok()?;
    let inode = cols[9].parse::<u64>().ok()?;

    let (state, is_listening) = if protocol == "TCP" {
        (linux_tcp_state(state_hex), state_hex == 0x0A)
    } else {
        let listening = local_port > 0 && remote_port == 0;
        (if listening { "LISTEN" } else { "UDP" }, listening)
    };

    Some(ParsedNetLine {
        local_addr,
        local_port,
        remote_addr,
        remote_port,
        state,
        is_listening,
        inode,
    })
}

pub fn parse_hex_endpoint(s: &str, is_v6: bool) -> Option<(String, u16)> {
    let (ip_hex, port_hex) = s.split_once(':')?;
    let port = u16::from_str_radix(port_hex, 16).ok()?;
    if !is_v6 {
        let raw = u32::from_str_radix(ip_hex, 16).ok()?;
        let addr = Ipv4Addr::from(raw.to_le_bytes());
        Some((addr.to_string(), port))
    } else {
        if ip_hex.len() != 32 {
            return None;
        }
        let mut bytes = [0u8; 16];
        for i in 0..4 {
            let chunk = u32::from_str_radix(&ip_hex[i * 8..(i + 1) * 8], 16).ok()?;
            bytes[i * 4..(i + 1) * 4].copy_from_slice(&chunk.to_le_bytes());
        }
        Some((Ipv6Addr::from(bytes).to_string(), port))
    }
}

fn linux_tcp_state(code: u8) -> &'static str {
    match code {
        0x01 => "ESTABLISHED",
        0x02 => "SYN_SENT",
        0x03 => "SYN_RECV",
        0x04 => "FIN_WAIT_1",
        0x05 => "FIN_WAIT_2",
        0x06 => "TIME_WAIT",
        0x07 => "CLOSE",
        0x08 => "CLOSE_WAIT",
        0x09 => "LAST_ACK",
        0x0A => "LISTEN",
        0x0B => "CLOSING",
        _ => "UNKNOWN",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_proc_net_ipv4_and_ipv6_endpoints() {
        assert_eq!(
            parse_hex_endpoint("0100007F:1F90", false),
            Some(("127.0.0.1".to_string(), 8080))
        );
        assert_eq!(
            parse_hex_endpoint("00000000000000000000000001000000:01BB", true),
            Some(("::1".to_string(), 443))
        );
    }
}

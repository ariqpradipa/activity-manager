//! Direct kernel socket scanner (`PROC_PIDLISTFDS` + `PROC_PIDFDSOCKETINFO`).
//!
//! Zero subprocesses (`lsof`/`netstat` never spawned): walks readable processes directly
//! via `libproc` in under ~8 ms to discover all listening TCP/UDP ports and active TCP connections.
//! Respects macOS security boundaries: system daemons owned by `root` cannot have their FDs
//! enumerated without elevation, which is communicated transparently in the UI.

use std::collections::HashMap;
use std::ffi::c_int;
use std::mem::size_of;
use std::net::{Ipv4Addr, Ipv6Addr};

use super::process::list_all_pids;
use crate::system::ports::{PortsSnapshot, SocketEntry};
use crate::system::process::ProcessInfo;

// Verified against Apple macOS SDK `<sys/proc_info.h>`.
pub const PROC_PIDFDVNODEPATHINFO: c_int = 2;
pub const PROC_PIDFDSOCKETINFO: c_int = 3;
pub const PROX_FDTYPE_VNODE: u32 = 1;
pub const PROX_FDTYPE_SOCKET: u32 = 2;
pub const PROX_FDTYPE_KQUEUE: u32 = 5;
pub const PROX_FDTYPE_PIPE: u32 = 6;

const SOCKINFO_IN: c_int = 1;
const SOCKINFO_TCP: c_int = 2;
const SOCKINFO_UN: c_int = 3;

const INI_IPV4: u8 = 1;
const INI_IPV6: u8 = 2;

const TSI_S_LISTEN: c_int = 1;
const TSI_S_ESTABLISHED: c_int = 4;

const SOCKET_FDINFO_SIZE: usize = 792;
const OFF_SOI_TYPE: usize = 176;
const OFF_SOI_PROTOCOL: usize = 180;
const OFF_SOI_FAMILY: usize = 184;
const OFF_SOI_KIND: usize = 256;
const OFF_INSI_FPORT: usize = 264;
const OFF_INSI_LPORT: usize = 268;
const OFF_INSI_VFLAG: usize = 288;
const OFF_INSI_FADDR6: usize = 296;
const OFF_INSI_FADDR4: usize = 308;
const OFF_INSI_LADDR6: usize = 312;
const OFF_INSI_LADDR4: usize = 324;
const OFF_TCPSI_STATE: usize = 344;
const OFF_SUN_PATH: usize = 282;

pub fn tcp_state_name(state: c_int) -> &'static str {
    match state {
        0 => "CLOSED",
        1 => "LISTEN",
        2 => "SYN_SENT",
        3 => "SYN_RECV",
        4 => "ESTABLISHED",
        5 => "CLOSE_WAIT",
        6 => "FIN_WAIT_1",
        7 => "CLOSING",
        8 => "LAST_ACK",
        9 => "FIN_WAIT_2",
        10 => "TIME_WAIT",
        _ => "UNKNOWN",
    }
}

fn read_i32_ne(buf: &[u8], off: usize) -> i32 {
    buf.get(off..off + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, i32::from_ne_bytes)
}

fn read_bytes_16(buf: &[u8], off: usize) -> Option<[u8; 16]> {
    buf.get(off..off + 16)?.try_into().ok()
}

pub fn parse_socket_fdinfo(
    pid: u32,
    process_name: &str,
    bundle_name: Option<&str>,
    buf: &[u8; SOCKET_FDINFO_SIZE],
) -> Option<SocketEntry> {
    let kind = read_i32_ne(buf, OFF_SOI_KIND);
    let family_raw = read_i32_ne(buf, OFF_SOI_FAMILY);
    let sock_type = read_i32_ne(buf, OFF_SOI_TYPE);
    let proto_raw = read_i32_ne(buf, OFF_SOI_PROTOCOL);

    match kind {
        SOCKINFO_TCP | SOCKINFO_IN => {
            let vflag = buf[OFF_INSI_VFLAG];
            let is_ipv6 = (vflag & INI_IPV6 != 0) || family_raw == libc::AF_INET6;
            let is_ipv4 = (vflag & INI_IPV4 != 0) || (!is_ipv6 && family_raw == libc::AF_INET);

            let local_port = u16::from_be((read_i32_ne(buf, OFF_INSI_LPORT) & 0xFFFF) as u16);
            let remote_port = u16::from_be((read_i32_ne(buf, OFF_INSI_FPORT) & 0xFFFF) as u16);

            let (family, local_addr, remote_addr) = if is_ipv4 {
                let l = Ipv4Addr::new(
                    buf[OFF_INSI_LADDR4],
                    buf[OFF_INSI_LADDR4 + 1],
                    buf[OFF_INSI_LADDR4 + 2],
                    buf[OFF_INSI_LADDR4 + 3],
                );
                let f = Ipv4Addr::new(
                    buf[OFF_INSI_FADDR4],
                    buf[OFF_INSI_FADDR4 + 1],
                    buf[OFF_INSI_FADDR4 + 2],
                    buf[OFF_INSI_FADDR4 + 3],
                );
                ("IPv4", l.to_string(), f.to_string())
            } else if is_ipv6 {
                let l_bytes = read_bytes_16(buf, OFF_INSI_LADDR6)?;
                let f_bytes = read_bytes_16(buf, OFF_INSI_FADDR6)?;
                (
                    "IPv6",
                    Ipv6Addr::from(l_bytes).to_string(),
                    Ipv6Addr::from(f_bytes).to_string(),
                )
            } else {
                return None;
            };

            if kind == SOCKINFO_TCP {
                let st = read_i32_ne(buf, OFF_TCPSI_STATE);
                Some(SocketEntry {
                    pid,
                    process_name: process_name.to_string(),
                    bundle_name: bundle_name.map(str::to_string),
                    protocol: "TCP",
                    family,
                    local_addr,
                    local_port,
                    remote_addr,
                    remote_port,
                    state: tcp_state_name(st),
                    is_listening: st == TSI_S_LISTEN,
                })
            } else {
                let protocol = if proto_raw == libc::IPPROTO_UDP || sock_type == libc::SOCK_DGRAM {
                    "UDP"
                } else {
                    "IP"
                };
                if local_port == 0 && remote_port == 0 {
                    return None;
                }
                Some(SocketEntry {
                    pid,
                    process_name: process_name.to_string(),
                    bundle_name: bundle_name.map(str::to_string),
                    protocol,
                    family,
                    local_addr,
                    local_port,
                    remote_addr,
                    remote_port,
                    state: if remote_port == 0 {
                        "BOUND"
                    } else {
                        "CONNECTED"
                    },
                    is_listening: protocol == "UDP" && local_port > 0 && remote_port == 0,
                })
            }
        }
        SOCKINFO_UN => {
            let slice = &buf[OFF_SUN_PATH..(OFF_SUN_PATH + 104).min(buf.len())];
            let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            let path = String::from_utf8_lossy(&slice[..end]).into_owned();
            if path.is_empty() {
                return None;
            }
            Some(SocketEntry {
                pid,
                process_name: process_name.to_string(),
                bundle_name: bundle_name.map(str::to_string),
                protocol: "UNIX",
                family: "Unix",
                local_addr: path,
                local_port: 0,
                remote_addr: String::new(),
                remote_port: 0,
                state: "UNIX",
                is_listening: false,
            })
        }
        _ => None,
    }
}

pub fn read_process_sockets(
    pid: u32,
    process_name: &str,
    bundle_name: Option<&str>,
    include_unix: bool,
) -> Option<Vec<SocketEntry>> {
    let ipid = pid as i32;
    let buf_size =
        unsafe { libc::proc_pidinfo(ipid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if buf_size <= 0 {
        return None;
    }
    let count = (buf_size as usize) / size_of::<libc::proc_fdinfo>();
    let mut fds: Vec<libc::proc_fdinfo> = vec![unsafe { std::mem::zeroed() }; count + 16];
    let filled = unsafe {
        libc::proc_pidinfo(
            ipid,
            libc::PROC_PIDLISTFDS,
            0,
            fds.as_mut_ptr().cast(),
            (fds.len() * size_of::<libc::proc_fdinfo>()) as c_int,
        )
    };
    if filled < 0 {
        return None;
    }
    let n = (filled as usize / size_of::<libc::proc_fdinfo>()).min(fds.len());

    let mut out = Vec::new();
    let mut sock_buf = [0u8; SOCKET_FDINFO_SIZE];

    for fd in &fds[..n] {
        if fd.proc_fdtype != PROX_FDTYPE_SOCKET {
            continue;
        }
        let rc = unsafe {
            libc::proc_pidfdinfo(
                ipid,
                fd.proc_fd,
                PROC_PIDFDSOCKETINFO,
                sock_buf.as_mut_ptr().cast(),
                SOCKET_FDINFO_SIZE as c_int,
            )
        };
        if rc as usize != SOCKET_FDINFO_SIZE {
            continue;
        }
        if let Some(entry) = parse_socket_fdinfo(pid, process_name, bundle_name, &sock_buf) {
            if !include_unix && entry.protocol == "UNIX" {
                continue;
            }
            out.push(entry);
        }
    }

    Some(out)
}

/// Scans all readable processes for listening ports and established TCP connections.
pub fn scan_all_ports(processes: &[ProcessInfo]) -> PortsSnapshot {
    let proc_map: HashMap<u32, (&str, Option<&str>)> = processes
        .iter()
        .map(|p| (p.pid, (p.name.as_str(), p.bundle_name.as_deref())))
        .collect();

    let pids = if !processes.is_empty() {
        processes.iter().map(|p| p.pid as i32).collect()
    } else {
        list_all_pids().unwrap_or_default()
    };

    let mut snap = PortsSnapshot::default();
    let mut seen_listen = std::collections::HashSet::new();

    for pid in pids {
        if pid <= 0 {
            continue;
        }
        let upid = pid as u32;
        let (name, bundle) = proc_map.get(&upid).copied().unwrap_or(("Unknown", None));

        match read_process_sockets(upid, name, bundle, false) {
            Some(sockets) => {
                snap.inspected_pids += 1;
                for s in sockets {
                    if s.is_listening {
                        let dedup = (s.pid, s.protocol, s.local_port, s.family);
                        if seen_listen.insert(dedup) {
                            snap.listening.push(s);
                        }
                    } else if s.protocol == "TCP" && s.state == tcp_state_name(TSI_S_ESTABLISHED) {
                        snap.connections.push(s);
                    }
                }
            }
            None => {
                snap.restricted_pids += 1;
            }
        }
    }

    snap.listening.sort_by(|a, b| {
        a.local_port
            .cmp(&b.local_port)
            .then_with(|| a.protocol.cmp(b.protocol))
            .then_with(|| a.pid.cmp(&b.pid))
    });

    snap.connections.sort_by(|a, b| {
        a.process_name
            .to_ascii_lowercase()
            .cmp(&b.process_name.to_ascii_lowercase())
            .then_with(|| a.remote_port.cmp(&b.remote_port))
    });

    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synthetic_tcp_listen_and_established_sockets() {
        let mut buf = [0u8; SOCKET_FDINFO_SIZE];
        buf[OFF_SOI_FAMILY..OFF_SOI_FAMILY + 4].copy_from_slice(&libc::AF_INET.to_ne_bytes());
        buf[OFF_SOI_KIND..OFF_SOI_KIND + 4].copy_from_slice(&SOCKINFO_TCP.to_ne_bytes());
        buf[OFF_INSI_VFLAG] = INI_IPV4;
        // Port 8080 in network byte order
        let lport_nbo = (8080u16.to_be()) as i32;
        buf[OFF_INSI_LPORT..OFF_INSI_LPORT + 4].copy_from_slice(&lport_nbo.to_ne_bytes());
        // Local IP 127.0.0.1
        buf[OFF_INSI_LADDR4..OFF_INSI_LADDR4 + 4].copy_from_slice(&[127, 0, 0, 1]);
        buf[OFF_TCPSI_STATE..OFF_TCPSI_STATE + 4].copy_from_slice(&TSI_S_LISTEN.to_ne_bytes());

        let entry = parse_socket_fdinfo(1234, "node", None, &buf).unwrap();
        assert_eq!(entry.protocol, "TCP");
        assert_eq!(entry.family, "IPv4");
        assert_eq!(entry.local_addr, "127.0.0.1");
        assert_eq!(entry.local_port, 8080);
        assert_eq!(entry.state, "LISTEN");
        assert!(entry.is_listening);

        // Switch to ESTABLISHED to 1.1.1.1:443
        let fport_nbo = (443u16.to_be()) as i32;
        buf[OFF_INSI_FPORT..OFF_INSI_FPORT + 4].copy_from_slice(&fport_nbo.to_ne_bytes());
        buf[OFF_INSI_FADDR4..OFF_INSI_FADDR4 + 4].copy_from_slice(&[1, 1, 1, 1]);
        buf[OFF_TCPSI_STATE..OFF_TCPSI_STATE + 4].copy_from_slice(&TSI_S_ESTABLISHED.to_ne_bytes());

        let conn = parse_socket_fdinfo(1234, "node", None, &buf).unwrap();
        assert_eq!(conn.remote_addr, "1.1.1.1");
        assert_eq!(conn.remote_port, 443);
        assert_eq!(conn.state, "ESTABLISHED");
        assert!(!conn.is_listening);
    }
}

//! Native Linux per-process network usage via kernel `NETLINK_SOCK_DIAG` (`AF_NETLINK`)
//! requesting `INET_DIAG_INFO` (`struct tcp_info` `tcpi_bytes_acked` & `tcpi_bytes_received`)
//! correlated with `/proc/<pid>/fd` socket inodes.
//!
//! Zero subprocesses, works identically across all Linux distros (kernel 4.2+).
//! Unprivileged users automatically track all of their own processes' TCP throughput;
//! granting `CAP_NET_ADMIN` or running as root tracks all system processes as well.

use std::collections::HashMap;
use std::fs;
use std::mem::{offset_of, size_of};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::system::process_net::ProcessNetStats;

const NETLINK_SOCK_DIAG: libc::c_int = 4;
const SOCK_DIAG_BY_FAMILY: u16 = 20;
const NLM_F_REQUEST: u16 = 0x01;
const NLM_F_DUMP: u16 = 0x300;
const NLMSG_DONE: u16 = 3;
const NLMSG_ERROR: u16 = 2;
const INET_DIAG_INFO: u16 = 2;
const EXT_INET_DIAG_INFO: u8 = 1 << (INET_DIAG_INFO - 1);

#[repr(C)]
#[derive(Clone, Copy)]
struct NlMsgHdr {
    nlmsg_len: u32,
    nlmsg_type: u16,
    nlmsg_flags: u16,
    nlmsg_seq: u32,
    nlmsg_pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InetDiagSockId {
    idiag_sport: u16,
    idiag_dport: u16,
    idiag_src: [u32; 4],
    idiag_dst: [u32; 4],
    idiag_if: u32,
    idiag_cookie: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InetDiagReqV2 {
    sdiag_family: u8,
    sdiag_protocol: u8,
    idiag_ext: u8,
    pad: u8,
    idiag_states: u32,
    id: InetDiagSockId,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InetDiagMsg {
    idiag_family: u8,
    idiag_state: u8,
    idiag_timer: u8,
    idiag_retrans: u8,
    id: InetDiagSockId,
    idiag_expires: u32,
    idiag_rqueue: u32,
    idiag_wqueue: u32,
    idiag_uid: u32,
    idiag_inode: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RtAttr {
    rta_len: u16,
    rta_type: u16,
}

/// Stable Linux kernel UAPI prefix of `struct tcp_info` through `tcpi_bytes_received` (Linux 4.2+).
#[repr(C)]
#[derive(Clone, Copy)]
struct TcpInfoPrefix {
    bytes_hdr: [u8; 8],
    u32_metrics: [u32; 24],
    tcpi_pacing_rate: u64,
    tcpi_max_pacing_rate: u64,
    tcpi_bytes_acked: u64,
    tcpi_bytes_received: u64,
}

const _: () = {
    assert!(size_of::<NlMsgHdr>() == 16);
    assert!(size_of::<InetDiagReqV2>() == 56);
    assert!(size_of::<InetDiagMsg>() == 72);
    assert!(offset_of!(TcpInfoPrefix, tcpi_bytes_acked) == 120);
    assert!(offset_of!(TcpInfoPrefix, tcpi_bytes_received) == 128);
    assert!(size_of::<TcpInfoPrefix>() == 136);
};

#[derive(Default)]
struct SharedNetState {
    ready: bool,
    by_pid: HashMap<u32, ProcessNetStats>,
}

pub struct ProcessNetBackend {
    state: Arc<Mutex<SharedNetState>>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Default for ProcessNetBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessNetBackend {
    pub fn new() -> Self {
        let state = Arc::new(Mutex::new(SharedNetState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let w_state = state.clone();
        let w_stop = stop.clone();
        let w_paused = paused.clone();

        let worker = thread::Builder::new()
            .name("sock-diag-net".into())
            .spawn(move || run_sock_diag_loop(w_state, w_stop, w_paused))
            .ok();

        Self {
            state,
            stop,
            paused,
            worker,
        }
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    pub fn snapshot(&self) -> (bool, HashMap<u32, ProcessNetStats>) {
        match self.state.lock() {
            Ok(guard) => (guard.ready, guard.by_pid.clone()),
            Err(_) => (false, HashMap::new()),
        }
    }
}

impl Drop for ProcessNetBackend {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn open_netlink_sock_diag() -> Option<OwnedFd> {
    let raw = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            NETLINK_SOCK_DIAG,
        )
    };
    if raw < 0 {
        return None;
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };

    // Set a short receive timeout so shutdown never blocks indefinitely.
    let tv = libc::timeval {
        tv_sec: 1,
        tv_usec: 0,
    };
    unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&tv as *const libc::timeval).cast(),
            size_of::<libc::timeval>() as libc::socklen_t,
        );
    }
    Some(fd)
}

fn query_tcp_socket_bytes(fd: &OwnedFd, family: u8, seq: u32, out: &mut HashMap<u64, (u64, u64)>) {
    #[repr(C)]
    struct ReqPacket {
        hdr: NlMsgHdr,
        req: InetDiagReqV2,
    }

    let pkt = ReqPacket {
        hdr: NlMsgHdr {
            nlmsg_len: size_of::<ReqPacket>() as u32,
            nlmsg_type: SOCK_DIAG_BY_FAMILY,
            nlmsg_flags: NLM_F_REQUEST | NLM_F_DUMP,
            nlmsg_seq: seq,
            nlmsg_pid: 0,
        },
        req: InetDiagReqV2 {
            sdiag_family: family,
            sdiag_protocol: libc::IPPROTO_TCP as u8,
            idiag_ext: EXT_INET_DIAG_INFO,
            pad: 0,
            idiag_states: 0xFFFF_FFFF,
            id: InetDiagSockId {
                idiag_sport: 0,
                idiag_dport: 0,
                idiag_src: [0; 4],
                idiag_dst: [0; 4],
                idiag_if: 0,
                idiag_cookie: [0; 2],
            },
        },
    };

    let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as u16;

    let sent = unsafe {
        libc::sendto(
            fd.as_raw_fd(),
            (&pkt as *const ReqPacket).cast(),
            size_of::<ReqPacket>(),
            0,
            (&addr as *const libc::sockaddr_nl).cast(),
            size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if sent < 0 {
        return;
    }

    let mut buf = vec![0u8; 32 * 1024];
    loop {
        let n = unsafe { libc::recv(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n <= 0 {
            break;
        }
        let data = &buf[..(n as usize).min(buf.len())];
        let mut off = 0usize;
        let mut done = false;

        while off + size_of::<NlMsgHdr>() <= data.len() {
            let hdr =
                unsafe { std::ptr::read_unaligned(data.as_ptr().add(off).cast::<NlMsgHdr>()) };
            let msg_len = hdr.nlmsg_len as usize;
            if msg_len < size_of::<NlMsgHdr>() || off + msg_len > data.len() {
                break;
            }
            if hdr.nlmsg_type == NLMSG_DONE || hdr.nlmsg_type == NLMSG_ERROR {
                done = true;
                break;
            }
            if hdr.nlmsg_type == SOCK_DIAG_BY_FAMILY
                && msg_len >= size_of::<NlMsgHdr>() + size_of::<InetDiagMsg>()
            {
                let msg_off = off + size_of::<NlMsgHdr>();
                let diag = unsafe {
                    std::ptr::read_unaligned(data.as_ptr().add(msg_off).cast::<InetDiagMsg>())
                };
                if diag.idiag_inode > 0 {
                    let mut rta_off = msg_off + size_of::<InetDiagMsg>();
                    let msg_end = off + msg_len;
                    while rta_off + size_of::<RtAttr>() <= msg_end {
                        let rta = unsafe {
                            std::ptr::read_unaligned(data.as_ptr().add(rta_off).cast::<RtAttr>())
                        };
                        let rta_len = rta.rta_len as usize;
                        if rta_len < size_of::<RtAttr>() || rta_off + rta_len > msg_end {
                            break;
                        }
                        if rta.rta_type == INET_DIAG_INFO
                            && rta_len >= size_of::<RtAttr>() + size_of::<TcpInfoPrefix>()
                        {
                            let info_ptr = unsafe {
                                data.as_ptr()
                                    .add(rta_off + size_of::<RtAttr>())
                                    .cast::<TcpInfoPrefix>()
                            };
                            let info = unsafe { std::ptr::read_unaligned(info_ptr) };
                            out.insert(
                                diag.idiag_inode as u64,
                                (info.tcpi_bytes_received, info.tcpi_bytes_acked),
                            );
                            break;
                        }
                        let aligned = (rta_len + 3) & !3;
                        if aligned == 0 {
                            break;
                        }
                        rta_off += aligned;
                    }
                }
            }
            let aligned_msg = (msg_len + 3) & !3;
            if aligned_msg == 0 {
                break;
            }
            off += aligned_msg;
        }
        if done {
            break;
        }
    }
}

/// Scans readable `/proc/<pid>/fd/*` symlinks to map `socket:[inode]` -> owning `pid`.
pub(crate) fn scan_socket_inode_owners() -> (HashMap<u64, u32>, usize, usize) {
    let mut inode_to_pid = HashMap::with_capacity(256);
    let mut inspected = 0usize;
    let mut restricted = 0usize;

    let Ok(entries) = fs::read_dir("/proc") else {
        return (inode_to_pid, inspected, restricted);
    };
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(pid_str) = fname.to_str() else {
            continue;
        };
        if pid_str.is_empty() || !pid_str.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        match fs::read_dir(entry.path().join("fd")) {
            Ok(fds) => {
                inspected += 1;
                for fd_ent in fds.flatten() {
                    if let Ok(target) = fs::read_link(fd_ent.path())
                        && let Some(s) = target.to_str()
                        && let Some(inner) =
                            s.strip_prefix("socket:[").and_then(|x| x.strip_suffix(']'))
                        && let Ok(inode) = inner.parse::<u64>()
                    {
                        inode_to_pid.entry(inode).or_insert(pid);
                    }
                }
            }
            Err(_) => {
                restricted += 1;
            }
        }
    }

    (inode_to_pid, inspected, restricted)
}

fn run_sock_diag_loop(
    state: Arc<Mutex<SharedNetState>>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
) {
    let Some(nl_fd) = open_netlink_sock_diag() else {
        return;
    };

    let mut seq = 1u32;
    let mut prev_sock_bytes: HashMap<u64, (u64, u64)> = HashMap::new();
    let mut pid_totals: HashMap<u32, (u64, u64)> = HashMap::new();
    let mut prev_time: Option<Instant> = None;

    while !stop.load(Ordering::Relaxed) {
        if paused.load(Ordering::Relaxed) {
            prev_time = None;
            sleep_interruptible(&stop, Duration::from_millis(200));
            continue;
        }
        let now = Instant::now();
        let mut cur_socks: HashMap<u64, (u64, u64)> = HashMap::new();
        query_tcp_socket_bytes(&nl_fd, libc::AF_INET as u8, seq, &mut cur_socks);
        seq = seq.wrapping_add(1);
        query_tcp_socket_bytes(&nl_fd, libc::AF_INET6 as u8, seq, &mut cur_socks);
        seq = seq.wrapping_add(1);

        let (inode_to_pid, _, _) = scan_socket_inode_owners();
        let dt = prev_time
            .map(|t| now.duration_since(t).as_secs_f64())
            .filter(|&s| (0.05..=30.0).contains(&s));

        let mut pid_delta: HashMap<u32, (u64, u64)> = HashMap::new();
        let mut pid_baseline: HashMap<u32, (u64, u64)> = HashMap::new();

        for (&inode, &(rx, tx)) in &cur_socks {
            let Some(&pid) = inode_to_pid.get(&inode) else {
                continue;
            };
            let base = pid_baseline.entry(pid).or_insert((0, 0));
            base.0 = base.0.saturating_add(rx);
            base.1 = base.1.saturating_add(tx);

            if let Some(&(p_rx, p_tx)) = prev_sock_bytes.get(&inode) {
                let d_rx = rx.saturating_sub(p_rx);
                let d_tx = tx.saturating_sub(p_tx);
                let d = pid_delta.entry(pid).or_insert((0, 0));
                d.0 = d.0.saturating_add(d_rx);
                d.1 = d.1.saturating_add(d_tx);
            } else if prev_time.is_some() {
                // Newly opened socket since the last tick: count its initial bytes as delta.
                let d = pid_delta.entry(pid).or_insert((0, 0));
                d.0 = d.0.saturating_add(rx);
                d.1 = d.1.saturating_add(tx);
            }
        }

        let mut published = HashMap::with_capacity(pid_baseline.len());
        for (&pid, &(base_rx, base_tx)) in &pid_baseline {
            let (d_rx, d_tx) = pid_delta.get(&pid).copied().unwrap_or((0, 0));
            let totals = pid_totals.entry(pid).or_insert((base_rx, base_tx));
            totals.0 = totals.0.saturating_add(d_rx).max(base_rx);
            totals.1 = totals.1.saturating_add(d_tx).max(base_tx);

            let (rx_bps, tx_bps) = match dt {
                Some(s) => (d_rx as f64 / s, d_tx as f64 / s),
                None => (0.0, 0.0),
            };
            published.insert(
                pid,
                ProcessNetStats {
                    rx_bps,
                    tx_bps,
                    total_rx_bytes: totals.0,
                    total_tx_bytes: totals.1,
                },
            );
        }

        // Retain cumulative totals only for PIDs that still exist in `/proc`.
        pid_totals.retain(|pid, _| {
            published.contains_key(pid) || fs::metadata(format!("/proc/{pid}")).is_ok()
        });
        prev_sock_bytes = cur_socks;
        prev_time = Some(now);

        if let Ok(mut guard) = state.lock() {
            guard.ready = true;
            guard.by_pid = published;
        }

        sleep_interruptible(&stop, Duration::from_secs(1));
    }
}

fn sleep_interruptible(stop: &AtomicBool, total: Duration) {
    let start = Instant::now();
    while start.elapsed() < total && !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(50));
    }
}

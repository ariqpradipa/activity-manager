//! Native Windows per-process TCP network throughput via IP Helper
//! `GetExtendedTcpTable` + `SetPerTcpConnectionEStats` / `GetPerTcpConnectionEStats`.
//!
//! Note on Windows security boundaries: Windows restricts enabling per-connection EStats
//! (`SetPerTcpConnectionEStats`) to elevated (Administrator) processes. When running as a
//! standard user, `ERROR_ACCESS_DENIED` is detected once and the monitor cleanly idles with
//! zero CPU overhead while system-wide network and per-process sockets remain fully active.

use std::collections::{HashMap, HashSet};
use std::mem::{offset_of, size_of};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetPerTcp6ConnectionEStats, GetPerTcpConnectionEStats, MIB_TCP6ROW,
    MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_LH, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, SetPerTcp6ConnectionEStats, SetPerTcpConnectionEStats,
    TCP_ESTATS_DATA_ROD_v0, TCP_ESTATS_DATA_RW_v0, TCP_TABLE_OWNER_PID_ALL,
    TcpConnectionEstatsData,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, IN6_ADDR};

use crate::system::process_net::ProcessNetStats;

#[derive(Hash, PartialEq, Eq, Clone)]
enum ConnKey {
    V4(u32, u32, u32, u32),
    V6([u8; 16], u32, [u8; 16], u32),
}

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
            .name("win-estats-net".into())
            .spawn(move || run_estats_loop(w_state, w_stop, w_paused))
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

fn run_estats_loop(
    state: Arc<Mutex<SharedNetState>>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
) {
    let mut enabled: HashSet<ConnKey> = HashSet::new();
    let mut prev_conn_bytes: HashMap<ConnKey, (u64, u64)> = HashMap::new();
    let mut pid_totals: HashMap<u32, (u64, u64)> = HashMap::new();
    let mut prev_time: Option<Instant> = None;

    while !stop.load(Ordering::Relaxed) {
        if paused.load(Ordering::Relaxed) {
            prev_time = None;
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(200) && !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(50));
            }
            continue;
        }
        let now = Instant::now();
        let mut cur_conns: HashMap<ConnKey, (u32, u64, u64)> = HashMap::new();
        let mut access_denied = false;

        collect_v4_estats(&mut enabled, &mut cur_conns, &mut access_denied);
        if !access_denied {
            collect_v6_estats(&mut enabled, &mut cur_conns, &mut access_denied);
        }

        if access_denied && cur_conns.is_empty() {
            // Unprivileged standard user: exit background worker cleanly with zero idle CPU.
            return;
        }

        let dt = prev_time
            .map(|t| now.duration_since(t).as_secs_f64())
            .filter(|&s| (0.05..=30.0).contains(&s));

        let mut pid_delta: HashMap<u32, (u64, u64)> = HashMap::new();
        let mut pid_base: HashMap<u32, (u64, u64)> = HashMap::new();

        for (key, &(pid, rx, tx)) in &cur_conns {
            let b = pid_base.entry(pid).or_insert((0, 0));
            b.0 = b.0.saturating_add(rx);
            b.1 = b.1.saturating_add(tx);

            if let Some(&(prx, ptx)) = prev_conn_bytes.get(key) {
                let d = pid_delta.entry(pid).or_insert((0, 0));
                d.0 = d.0.saturating_add(rx.saturating_sub(prx));
                d.1 = d.1.saturating_add(tx.saturating_sub(ptx));
            } else if prev_time.is_some() {
                let d = pid_delta.entry(pid).or_insert((0, 0));
                d.0 = d.0.saturating_add(rx);
                d.1 = d.1.saturating_add(tx);
            }
        }

        let mut published = HashMap::with_capacity(pid_base.len());
        for (&pid, &(brx, btx)) in &pid_base {
            let (drx, dtx) = pid_delta.get(&pid).copied().unwrap_or((0, 0));
            let tot = pid_totals.entry(pid).or_insert((brx, btx));
            tot.0 = tot.0.saturating_add(drx).max(brx);
            tot.1 = tot.1.saturating_add(dtx).max(btx);
            let (rx_bps, tx_bps) = match dt {
                Some(s) => (drx as f64 / s, dtx as f64 / s),
                None => (0.0, 0.0),
            };
            published.insert(
                pid,
                ProcessNetStats {
                    rx_bps,
                    tx_bps,
                    total_rx_bytes: tot.0,
                    total_tx_bytes: tot.1,
                },
            );
        }

        enabled.retain(|k| cur_conns.contains_key(k));
        prev_conn_bytes = cur_conns
            .into_iter()
            .map(|(k, (_, r, t))| (k, (r, t)))
            .collect();
        prev_time = Some(now);

        if let Ok(mut guard) = state.lock() {
            guard.ready = true;
            guard.by_pid = published;
        }

        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(1) && !stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(50));
        }
    }
}

fn collect_v4_estats(
    enabled: &mut HashSet<ConnKey>,
    out: &mut HashMap<ConnKey, (u32, u64, u64)>,
    access_denied: &mut bool,
) {
    let mut size: u32 = 0;
    unsafe {
        GetExtendedTcpTable(
            ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        );
    }
    if size == 0 {
        return;
    }
    let mut buf = vec![0u8; (size as usize).saturating_add(1024)];
    let mut cap = buf.len() as u32;
    if unsafe {
        GetExtendedTcpTable(
            buf.as_mut_ptr().cast(),
            &mut cap,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    } != NO_ERROR
    {
        return;
    }

    let table_offset = offset_of!(MIB_TCPTABLE_OWNER_PID, table);
    if buf.len() < size_of::<u32>() || buf.len() < table_offset {
        return;
    }
    let count = (u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize)
        .min((buf.len() - table_offset) / size_of::<MIB_TCPROW_OWNER_PID>());
    let rw = TCP_ESTATS_DATA_RW_v0 {
        EnableCollection: 1,
    };

    for idx in 0..count {
        let row = unsafe {
            ptr::read_unaligned(
                buf.as_ptr()
                    .add(table_offset + idx * size_of::<MIB_TCPROW_OWNER_PID>())
                    .cast::<MIB_TCPROW_OWNER_PID>(),
            )
        };
        // Only established/active data connections carry EStats counters (MIB_TCP_STATE_ESTAB == 5).
        if row.dwState != 5 {
            continue;
        }
        let mut lh: MIB_TCPROW_LH = unsafe { std::mem::zeroed() };
        lh.Anonymous.dwState = row.dwState;
        lh.dwLocalAddr = row.dwLocalAddr;
        lh.dwLocalPort = row.dwLocalPort;
        lh.dwRemoteAddr = row.dwRemoteAddr;
        lh.dwRemotePort = row.dwRemotePort;

        let key = ConnKey::V4(
            row.dwLocalAddr,
            row.dwLocalPort,
            row.dwRemoteAddr,
            row.dwRemotePort,
        );
        if !enabled.contains(&key) {
            let rc = unsafe {
                SetPerTcpConnectionEStats(
                    &lh,
                    TcpConnectionEstatsData,
                    (&rw as *const TCP_ESTATS_DATA_RW_v0).cast(),
                    0,
                    size_of::<TCP_ESTATS_DATA_RW_v0>() as u32,
                    0,
                )
            };
            if rc == ERROR_ACCESS_DENIED {
                *access_denied = true;
                return;
            }
            if rc != NO_ERROR {
                continue;
            }
            enabled.insert(key.clone());
        }

        let mut rod: TCP_ESTATS_DATA_ROD_v0 = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            GetPerTcpConnectionEStats(
                &lh,
                TcpConnectionEstatsData,
                ptr::null_mut(),
                0,
                0,
                ptr::null_mut(),
                0,
                0,
                (&mut rod as *mut TCP_ESTATS_DATA_ROD_v0).cast(),
                0,
                size_of::<TCP_ESTATS_DATA_ROD_v0>() as u32,
            )
        };
        if rc == NO_ERROR {
            out.insert(key, (row.dwOwningPid, rod.DataBytesIn, rod.DataBytesOut));
        }
    }
}

fn collect_v6_estats(
    enabled: &mut HashSet<ConnKey>,
    out: &mut HashMap<ConnKey, (u32, u64, u64)>,
    access_denied: &mut bool,
) {
    let mut size: u32 = 0;
    unsafe {
        GetExtendedTcpTable(
            ptr::null_mut(),
            &mut size,
            0,
            AF_INET6 as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        );
    }
    if size == 0 {
        return;
    }
    let mut buf = vec![0u8; (size as usize).saturating_add(1024)];
    let mut cap = buf.len() as u32;
    if unsafe {
        GetExtendedTcpTable(
            buf.as_mut_ptr().cast(),
            &mut cap,
            0,
            AF_INET6 as u32,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    } != NO_ERROR
    {
        return;
    }

    let table_offset = offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
    if buf.len() < size_of::<u32>() || buf.len() < table_offset {
        return;
    }
    let count = (u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize)
        .min((buf.len() - table_offset) / size_of::<MIB_TCP6ROW_OWNER_PID>());
    let rw = TCP_ESTATS_DATA_RW_v0 {
        EnableCollection: 1,
    };

    for idx in 0..count {
        let row = unsafe {
            ptr::read_unaligned(
                buf.as_ptr()
                    .add(table_offset + idx * size_of::<MIB_TCP6ROW_OWNER_PID>())
                    .cast::<MIB_TCP6ROW_OWNER_PID>(),
            )
        };
        if row.dwState != 5 {
            continue;
        }
        let mut r6: MIB_TCP6ROW = unsafe { std::mem::zeroed() };
        r6.State = row.dwState as i32;
        r6.LocalAddr = IN6_ADDR {
            u: windows_sys::Win32::Networking::WinSock::IN6_ADDR_0 {
                Byte: row.ucLocalAddr,
            },
        };
        r6.dwLocalScopeId = row.dwLocalScopeId;
        r6.dwLocalPort = row.dwLocalPort;
        r6.RemoteAddr = IN6_ADDR {
            u: windows_sys::Win32::Networking::WinSock::IN6_ADDR_0 {
                Byte: row.ucRemoteAddr,
            },
        };
        r6.dwRemoteScopeId = row.dwRemoteScopeId;
        r6.dwRemotePort = row.dwRemotePort;

        let key = ConnKey::V6(
            row.ucLocalAddr,
            row.dwLocalPort,
            row.ucRemoteAddr,
            row.dwRemotePort,
        );
        if !enabled.contains(&key) {
            let rc = unsafe {
                SetPerTcp6ConnectionEStats(
                    &r6,
                    TcpConnectionEstatsData,
                    (&rw as *const TCP_ESTATS_DATA_RW_v0).cast(),
                    0,
                    size_of::<TCP_ESTATS_DATA_RW_v0>() as u32,
                    0,
                )
            };
            if rc == ERROR_ACCESS_DENIED {
                *access_denied = true;
                return;
            }
            if rc != NO_ERROR {
                continue;
            }
            enabled.insert(key.clone());
        }

        let mut rod: TCP_ESTATS_DATA_ROD_v0 = unsafe { std::mem::zeroed() };
        let rc = unsafe {
            GetPerTcp6ConnectionEStats(
                &r6,
                TcpConnectionEstatsData,
                ptr::null_mut(),
                0,
                0,
                ptr::null_mut(),
                0,
                0,
                (&mut rod as *mut TCP_ESTATS_DATA_ROD_v0).cast(),
                0,
                size_of::<TCP_ESTATS_DATA_ROD_v0>() as u32,
            )
        };
        if rc == NO_ERROR {
            out.insert(key, (row.dwOwningPid, rod.DataBytesIn, rod.DataBytesOut));
        }
    }
}

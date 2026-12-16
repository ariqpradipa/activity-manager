//! Per-process macOS network throughput and cumulative transfer monitor.
//!
//! macOS restricts direct access to `NetworkStatistics.framework` behind Apple's private
//! `com.apple.private.network.statistics` entitlement. Apple's signed `/usr/bin/nettop`
//! utility is the sanctioned macOS interface and supports a single persistent CSV streaming
//! session (`-P -x -n -L 0 -s 1 -J bytes_in,bytes_out`), avoiding repeated fork/exec overhead
//! while reporting accurate TCP + UDP `bytes_in` / `bytes_out` for every active process
//! (including root/system daemons) without elevation.
//!
//! Important Darwin detail: when `nettop`'s stdout is a plain pipe, libc switches stdout to
//! 4 KB block buffering, delaying frames by 3–5 seconds. Attaching stdout to a lightweight
//! POSIX PTY (`openpty`) keeps libc line-buffered so every 1-second frame flushes in ~30 ms.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::system::process_net::ProcessNetStats;

#[derive(Default)]
struct SharedNetState {
    ready: bool,
    by_pid: HashMap<u32, ProcessNetStats>,
}

pub struct ProcessNetBackend {
    state: Arc<Mutex<SharedNetState>>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    child_handle: Arc<Mutex<Option<Child>>>,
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
        let child_handle: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let worker_state = state.clone();
        let worker_stop = stop.clone();
        let worker_paused = paused.clone();
        let worker_child = child_handle.clone();

        let worker = thread::Builder::new()
            .name("nettop-stream".into())
            .spawn(move || {
                run_stream_loop(worker_state, worker_stop, worker_paused, worker_child);
            })
            .ok();

        Self {
            state,
            stop,
            paused,
            child_handle,
            worker,
        }
    }

    pub fn set_paused(&self, paused: bool) {
        let prev = self.paused.swap(paused, Ordering::SeqCst);
        if prev != paused && paused {
            // Cleanly stop `nettop` while paused/minimized so background CPU drops to 0.0%.
            if let Ok(mut guard) = self.child_handle.lock()
                && let Some(mut child) = guard.take()
            {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    /// Returns `(is_ready, snapshot_map)` without blocking on I/O.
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
        if let Ok(mut guard) = self.child_handle.lock()
            && let Some(mut child) = guard.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

/// Allocates a POSIX PTY `(master, slave)` with `FD_CLOEXEC` and raw output so `nettop`
/// flushes every CSV line immediately without 4 KB pipe buffering.
fn open_line_buffered_pty() -> Option<(OwnedFd, OwnedFd)> {
    let mut master_raw: libc::c_int = -1;
    let mut slave_raw: libc::c_int = -1;
    let rc = unsafe {
        libc::openpty(
            &mut master_raw,
            &mut slave_raw,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if rc != 0 || master_raw < 0 || slave_raw < 0 {
        return None;
    }

    // SAFETY: `openpty` returned fresh owned file descriptors.
    let master = unsafe { OwnedFd::from_raw_fd(master_raw) };
    let slave = unsafe { OwnedFd::from_raw_fd(slave_raw) };

    unsafe {
        libc::fcntl(master_raw, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(slave_raw, libc::F_SETFD, libc::FD_CLOEXEC);

        // Disable OPOST (\n -> \r\n translation) for cleaner parsing.
        let mut tio: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(slave_raw, &mut tio) == 0 {
            tio.c_oflag &= !libc::OPOST;
            libc::tcsetattr(slave_raw, libc::TCSANOW, &tio);
        }
    }

    Some((master, slave))
}

fn run_stream_loop(
    state: Arc<Mutex<SharedNetState>>,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    child_slot: Arc<Mutex<Option<Child>>>,
) {
    let mut tracker = FrameTracker::default();

    while !stop.load(Ordering::Relaxed) {
        if paused.load(Ordering::Relaxed) {
            tracker.prev_time = None;
            sleep_interruptible(&stop, Duration::from_millis(200));
            continue;
        }
        let Some((master_fd, slave_fd)) = open_line_buffered_pty() else {
            sleep_interruptible(&stop, Duration::from_secs(5));
            continue;
        };

        // IMPORTANT: Keep `stdin` attached to an open idle pipe (NOT `/dev/null`).
        // `/usr/bin/nettop` registers a libdispatch `EVFILT_READ` source on fd 0 even in `-L 0`
        // CSV mode; `/dev/null` is permanently readable (EOF) and causes nettop to spin at 100%+ CPU.
        // Holding the pipe write end open on `Child` keeps nettop asleep at ~0.1% CPU.
        let mut cmd = Command::new("/usr/bin/nettop");
        cmd.args([
            "-P",
            "-x",
            "-n",
            "-L",
            "0",
            "-s",
            "1",
            "-J",
            "bytes_in,bytes_out",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::from(slave_fd))
        .stderr(Stdio::null());

        // Make the PTY slave `nettop`'s controlling terminal so the macOS kernel immediately
        // delivers SIGHUP to `nettop` whenever Activity Manager exits (even on SIGTERM/SIGKILL).
        // SAFETY: `setsid` and `ioctl(TIOCSCTTY)` are async-signal-safe in pre_exec.
        unsafe {
            cmd.pre_exec(move || {
                let _ = libc::setsid();
                let _ = libc::ioctl(libc::STDOUT_FILENO, libc::TIOCSCTTY as libc::c_ulong, 0);
                Ok(())
            });
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => {
                sleep_interruptible(&stop, Duration::from_secs(5));
                continue;
            }
        };

        // Atomically check `stop` / `paused` under `child_slot` to close the `Drop` race window.
        if let Ok(mut slot) = child_slot.lock() {
            if stop.load(Ordering::SeqCst) || paused.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                continue;
            }
            *slot = Some(child);
        } else {
            let _ = child.kill();
            let _ = child.wait();
            continue;
        }

        // `slave_fd` was moved into `Command::stdout` and closed in the parent after spawn,
        // so killing the child closes the slave end and immediately terminates reads on `master_fd`.
        let master_file = File::from(master_fd);
        let reader = BufReader::new(master_file);
        let mut frame: HashMap<u32, (u64, u64)> = HashMap::new();
        let mut saw_header = false;

        for line_res in reader.lines() {
            if stop.load(Ordering::Relaxed) || paused.load(Ordering::Relaxed) {
                break;
            }
            let Ok(line) = line_res else {
                break;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if is_nettop_header(trimmed) {
                if saw_header {
                    let published = tracker.commit_frame(Instant::now(), &frame);
                    if let Ok(mut guard) = state.lock() {
                        guard.ready = true;
                        guard.by_pid = published;
                    }
                    frame.clear();
                }
                saw_header = true;
                continue;
            }
            if let Some((pid, rx, tx)) = parse_nettop_row(trimmed) {
                let entry = frame.entry(pid).or_insert((0, 0));
                entry.0 = entry.0.saturating_add(rx);
                entry.1 = entry.1.saturating_add(tx);
            }
        }

        if let Ok(mut slot) = child_slot.lock()
            && let Some(mut c) = slot.take()
        {
            let _ = c.kill();
            let _ = c.wait();
        }

        if !stop.load(Ordering::Relaxed) && !paused.load(Ordering::Relaxed) {
            sleep_interruptible(&stop, Duration::from_secs(2));
        }
    }
}

fn sleep_interruptible(stop: &AtomicBool, total: Duration) {
    let start = Instant::now();
    while start.elapsed() < total && !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(50));
    }
}

/// Detects the CSV frame delimiter emitted by `nettop -L 0 -J bytes_in,bytes_out`.
#[inline]
pub fn is_nettop_header(line: &str) -> bool {
    line.starts_with(",bytes_in") || line.starts_with("time,")
}

/// Parses a `nettop -P -x -L 0 -J bytes_in,bytes_out` CSV row such as:
/// `io.tailscale.ip.53530,44887,154820,` -> `Some((53530, 44887, 154820))`.
///
/// Splits the process column on the LAST `.` so dotted bundle/process names parse accurately.
pub fn parse_nettop_row(line: &str) -> Option<(u32, u64, u64)> {
    let mut parts = line.split(',');
    let proc_col = parts.next()?.trim();
    let rx_col = parts.next()?.trim();
    let tx_col = parts.next()?.trim();

    let (_, pid_str) = proc_col.rsplit_once('.')?;
    let pid = pid_str.parse::<u32>().ok()?;
    let rx = rx_col.parse::<u64>().ok()?;
    let tx = tx_col.parse::<u64>().ok()?;
    Some((pid, rx, tx))
}

#[derive(Default)]
struct PidTrack {
    last_raw_rx: u64,
    last_raw_tx: u64,
    monotonic_rx: u64,
    monotonic_tx: u64,
}

#[derive(Default)]
struct FrameTracker {
    prev_time: Option<Instant>,
    tracked: HashMap<u32, PidTrack>,
}

impl FrameTracker {
    fn commit_frame(
        &mut self,
        now: Instant,
        frame: &HashMap<u32, (u64, u64)>,
    ) -> HashMap<u32, ProcessNetStats> {
        let dt = self
            .prev_time
            .map(|t| now.duration_since(t).as_secs_f64())
            .filter(|&s| (0.05..=30.0).contains(&s));

        let mut out = HashMap::with_capacity(frame.len());

        for (&pid, &(raw_rx, raw_tx)) in frame {
            let (rx_bps, tx_bps, total_rx, total_tx) = match self.tracked.get_mut(&pid) {
                Some(t) => {
                    let d_rx = raw_rx.saturating_sub(t.last_raw_rx);
                    let d_tx = raw_tx.saturating_sub(t.last_raw_tx);
                    t.last_raw_rx = raw_rx;
                    t.last_raw_tx = raw_tx;
                    t.monotonic_rx = t.monotonic_rx.saturating_add(d_rx);
                    t.monotonic_tx = t.monotonic_tx.saturating_add(d_tx);
                    let (r_rate, t_rate) = match dt {
                        Some(secs) => (d_rx as f64 / secs, d_tx as f64 / secs),
                        None => (0.0, 0.0),
                    };
                    (r_rate, t_rate, t.monotonic_rx, t.monotonic_tx)
                }
                None => {
                    self.tracked.insert(
                        pid,
                        PidTrack {
                            last_raw_rx: raw_rx,
                            last_raw_tx: raw_tx,
                            monotonic_rx: raw_rx,
                            monotonic_tx: raw_tx,
                        },
                    );
                    (0.0, 0.0, raw_rx, raw_tx)
                }
            };

            out.insert(
                pid,
                ProcessNetStats {
                    rx_bps,
                    tx_bps,
                    total_rx_bytes: total_rx,
                    total_tx_bytes: total_tx,
                },
            );
        }

        self.tracked.retain(|pid, _| frame.contains_key(pid));
        self.prev_time = Some(now);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nettop_rows_including_dotted_names() {
        assert!(is_nettop_header(",bytes_in,bytes_out,"));
        assert!(!is_nettop_header("apsd.383,100,200,"));

        assert_eq!(
            parse_nettop_row("io.tailscale.ip.53530,44887,154820,"),
            Some((53530, 44887, 154820))
        );
        assert_eq!(
            parse_nettop_row("Code Helper.49456,88093,5225,"),
            Some((49456, 88093, 5225))
        );
        assert_eq!(parse_nettop_row("launchd.1,0,0,"), Some((1, 0, 0)));
        assert_eq!(parse_nettop_row("malformed"), None);
    }

    #[test]
    fn frame_tracker_computes_rates_and_monotonic_totals() {
        let mut tracker = FrameTracker::default();
        let t0 = Instant::now();

        let mut f1 = HashMap::new();
        f1.insert(100, (1000, 500));
        let s1 = tracker.commit_frame(t0, &f1);
        assert_eq!(s1[&100].rx_bps, 0.0);
        assert_eq!(s1[&100].total_rx_bytes, 1000);
        assert_eq!(s1[&100].total_tx_bytes, 500);

        let mut f2 = HashMap::new();
        f2.insert(100, (3000, 1500));
        let s2 = tracker.commit_frame(t0 + Duration::from_secs(2), &f2);
        assert!((s2[&100].rx_bps - 1000.0).abs() < 0.01);
        assert!((s2[&100].tx_bps - 500.0).abs() < 0.01);
        assert_eq!(s2[&100].total_rx_bytes, 3000);
        assert_eq!(s2[&100].total_tx_bytes, 1500);

        // Simulated socket close where raw counter dips: rate stays 0, monotonic total preserved!
        let mut f3 = HashMap::new();
        f3.insert(100, (2000, 1000));
        let s3 = tracker.commit_frame(t0 + Duration::from_secs(3), &f3);
        assert_eq!(s3[&100].rx_bps, 0.0);
        assert_eq!(s3[&100].total_rx_bytes, 3000);
    }
}

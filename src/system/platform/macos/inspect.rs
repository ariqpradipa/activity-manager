//! On-demand deep process inspector (zero overhead during normal background polling).
//!
//! Fetches rich diagnostics for the currently selected process:
//! - Working directory (`PROC_PIDVNODEPATHINFO`)
//! - Full argument vector & environment variables (`KERN_PROCARGS2`)
//! - Open files (`PROC_PIDFDVNODEPATHINFO`), sockets (`PROC_PIDFDSOCKETINFO`), pipes, kqueues
//! - Lineage (parent chain up to `launchd` + child processes)
//! - Explicit macOS security boundary notes when inspecting restricted/other-user processes

use std::cell::RefCell;
use std::ffi::c_int;
use std::mem::size_of;

use super::ports::{
    PROC_PIDFDVNODEPATHINFO, PROX_FDTYPE_KQUEUE, PROX_FDTYPE_PIPE, PROX_FDTYPE_SOCKET,
    PROX_FDTYPE_VNODE, read_process_sockets,
};
use super::process::{parse_procargs2_args_and_env, read_procargs2_raw};
use crate::system::inspect::{FdBreakdown, OsProcessDetails};
use crate::system::process::ProcessInfo;

// Verified against Apple SDK `<sys/proc_info.h>`.
const VNODE_FDINFOWITHPATH_SIZE: usize = 1200;
const OFF_VIP_PATH: usize = 176;
const MAX_OPEN_FILES_SHOWN: usize = 120;

thread_local! {
    /// Reusable `KERN_PROCARGS2` scratch buffer so inspector refreshes avoid allocating 1 MB each click.
    static INSPECT_ARGS_BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn collect_os_details(target: &ProcessInfo) -> OsProcessDetails {
    let pid = target.pid;
    let ipid = pid as i32;

    let cwd = read_cwd(ipid);

    let (args, env) = INSPECT_ARGS_BUF.with(|cell| {
        let mut args_buf = cell.borrow_mut();
        read_procargs2_raw(ipid, &mut args_buf)
            .and_then(|len| parse_procargs2_args_and_env(&args_buf[..len]))
            .unwrap_or_default()
    });

    let (fd_breakdown, open_files) = read_open_files_and_counts(ipid).unwrap_or_default();
    let sockets = read_process_sockets(pid, &target.name, target.bundle_name.as_deref(), true)
        .unwrap_or_default();

    let restriction_note = if target.is_restricted {
        Some(format!(
            "macOS security boundary: Process {} (owner: {}) is protected by Darwin privilege separation or System Integrity Protection (SIP). Basic identity and state are visible, while per-process CPU/memory counters, open files, arguments, and signals require elevated privileges.",
            pid, target.user
        ))
    } else {
        None
    };

    OsProcessDetails {
        cwd,
        args,
        env,
        fd_breakdown,
        open_files,
        sockets,
        restriction_note,
    }
}

fn read_cwd(pid: i32) -> Option<String> {
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut info as *mut libc::proc_vnodepathinfo).cast(),
            size_of::<libc::proc_vnodepathinfo>() as c_int,
        )
    };
    if n <= 0 {
        return None;
    }
    let raw_bytes: &[u8] = unsafe {
        std::slice::from_raw_parts(
            info.pvi_cdir.vip_path.as_ptr().cast::<u8>(),
            size_of::<[[libc::c_char; 32]; 32]>(),
        )
    };
    let end = raw_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(raw_bytes.len());
    let path = String::from_utf8_lossy(&raw_bytes[..end]).into_owned();
    (!path.is_empty()).then_some(path)
}

fn read_open_files_and_counts(pid: i32) -> Option<(FdBreakdown, Vec<String>)> {
    let buf_size =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if buf_size <= 0 {
        return None;
    }
    let count = (buf_size as usize) / size_of::<libc::proc_fdinfo>();
    let mut fds: Vec<libc::proc_fdinfo> = vec![unsafe { std::mem::zeroed() }; count + 16];
    let filled = unsafe {
        libc::proc_pidinfo(
            pid,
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

    let mut breakdown = FdBreakdown {
        total: n,
        ..Default::default()
    };
    let mut files = Vec::new();
    let mut vnode_buf = [0u8; VNODE_FDINFOWITHPATH_SIZE];

    for fd in &fds[..n] {
        match fd.proc_fdtype {
            PROX_FDTYPE_VNODE => {
                breakdown.files += 1;
                if files.len() < MAX_OPEN_FILES_SHOWN {
                    let rc = unsafe {
                        libc::proc_pidfdinfo(
                            pid,
                            fd.proc_fd,
                            PROC_PIDFDVNODEPATHINFO,
                            vnode_buf.as_mut_ptr().cast(),
                            VNODE_FDINFOWITHPATH_SIZE as c_int,
                        )
                    };
                    if rc as usize == VNODE_FDINFOWITHPATH_SIZE {
                        let path_slice = &vnode_buf[OFF_VIP_PATH..];
                        let end = path_slice
                            .iter()
                            .position(|&b| b == 0)
                            .unwrap_or(path_slice.len());
                        let path = String::from_utf8_lossy(&path_slice[..end]).into_owned();
                        if !path.is_empty() && !files.contains(&path) {
                            files.push(path);
                        }
                    }
                }
            }
            PROX_FDTYPE_SOCKET => breakdown.sockets += 1,
            PROX_FDTYPE_PIPE => breakdown.pipes += 1,
            PROX_FDTYPE_KQUEUE => breakdown.kqueues += 1,
            _ => breakdown.other += 1,
        }
    }

    files.sort();
    Some((breakdown, files))
}

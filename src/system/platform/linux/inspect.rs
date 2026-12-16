//! Native Linux on-demand deep process inspector reading `/proc/<pid>/{cwd,cmdline,environ,fd}`.

use std::fs;
use std::path::PathBuf;

use super::ports::read_process_sockets;
use super::process::read_cmdline_args;
use crate::system::inspect::{FdBreakdown, OsProcessDetails};
use crate::system::process::ProcessInfo;

const MAX_OPEN_FILES_SHOWN: usize = 120;

pub(crate) fn collect_os_details(target: &ProcessInfo) -> OsProcessDetails {
    let proc_dir = PathBuf::from(format!("/proc/{}", target.pid));

    let cwd = fs::read_link(proc_dir.join("cwd"))
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    let args = read_cmdline_args(&proc_dir.join("cmdline"));
    let env = read_environ(&proc_dir.join("environ"));
    let (fd_breakdown, open_files) = read_open_files(&proc_dir.join("fd"));
    let sockets = read_process_sockets(
        target.pid,
        &target.name,
        target.bundle_name.as_deref(),
        true,
    );

    let restriction_note = if target.is_restricted {
        Some(format!(
            "Linux permission boundary: Process {} (owner: {}) is owned by another user or restricted by kernel ptrace permissions (kernel.yama.ptrace_scope). Open files, environment variables, disk I/O, and signaling require elevated privileges.",
            target.pid, target.user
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

fn read_environ(path: &PathBuf) -> Vec<(String, String)> {
    let Ok(raw) = fs::read(path) else {
        return Vec::new();
    };
    let mut env = Vec::new();
    for entry in raw.split(|&b| b == 0) {
        if entry.is_empty() || env.len() >= 256 {
            continue;
        }
        let s = String::from_utf8_lossy(entry);
        if let Some((k, v)) = s.split_once('=')
            && !k.is_empty()
        {
            env.push((k.to_string(), v.to_string()));
        }
    }
    env
}

fn read_open_files(fd_dir: &PathBuf) -> (FdBreakdown, Vec<String>) {
    let Ok(entries) = fs::read_dir(fd_dir) else {
        return (FdBreakdown::default(), Vec::new());
    };
    let mut breakdown = FdBreakdown::default();
    let mut files = Vec::new();

    for entry in entries.flatten() {
        breakdown.total += 1;
        let Ok(target) = fs::read_link(entry.path()) else {
            breakdown.other += 1;
            continue;
        };
        let s = target.to_string_lossy();
        if s.starts_with("socket:[") {
            breakdown.sockets += 1;
        } else if s.starts_with("pipe:[") {
            breakdown.pipes += 1;
        } else if s.starts_with("anon_inode:") {
            breakdown.kqueues += 1;
        } else if s.starts_with('/') {
            breakdown.files += 1;
            if files.len() < MAX_OPEN_FILES_SHOWN {
                files.push(s.into_owned());
            }
        } else {
            breakdown.other += 1;
        }
    }

    files.sort();
    files.dedup();
    (breakdown, files)
}

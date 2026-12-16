//! Cross-platform on-demand deep process inspector (zero overhead during background polling).

use std::collections::HashMap;

use super::platform::current::inspect as backend;
use super::ports::SocketEntry;
use super::process::ProcessInfo;

#[derive(Clone, Debug, Default)]
pub struct FdBreakdown {
    pub total: usize,
    pub files: usize,
    pub sockets: usize,
    pub pipes: usize,
    pub kqueues: usize,
    pub other: usize,
}

#[derive(Clone, Debug)]
pub struct LineageNode {
    pub pid: u32,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct ProcessDetails {
    pub pid: u32,
    pub cwd: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub fd_breakdown: FdBreakdown,
    pub open_files: Vec<String>,
    pub sockets: Vec<SocketEntry>,
    pub parent_chain: Vec<LineageNode>,
    pub children: Vec<LineageNode>,
    pub restriction_note: Option<String>,
}

/// OS-collected deep diagnostic details merged with the shared lineage builder.
#[derive(Default)]
pub(crate) struct OsProcessDetails {
    pub cwd: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub fd_breakdown: FdBreakdown,
    pub open_files: Vec<String>,
    pub sockets: Vec<SocketEntry>,
    pub restriction_note: Option<String>,
}

pub fn inspect_process(target: &ProcessInfo, all_processes: &[ProcessInfo]) -> ProcessDetails {
    let os = backend::collect_os_details(target);

    // Build parent chain and direct children from the current snapshot (shared across all OSes).
    let by_pid: HashMap<u32, &ProcessInfo> = all_processes.iter().map(|p| (p.pid, p)).collect();
    let mut parent_chain = Vec::new();
    let mut cursor = target.ppid;
    let mut hops = 0;
    while cursor > 0 && hops < 16 {
        let Some(p) = by_pid.get(&cursor) else {
            break;
        };
        parent_chain.push(LineageNode {
            pid: p.pid,
            name: p.name.clone(),
        });
        if p.ppid == cursor || p.pid == 1 {
            break;
        }
        cursor = p.ppid;
        hops += 1;
    }

    let mut children: Vec<LineageNode> = all_processes
        .iter()
        .filter(|p| p.ppid == target.pid && p.pid != target.pid)
        .map(|p| LineageNode {
            pid: p.pid,
            name: p.name.clone(),
        })
        .collect();
    children.sort_by_key(|c| c.pid);

    ProcessDetails {
        pid: target.pid,
        cwd: os.cwd,
        args: os.args,
        env: os.env,
        fd_breakdown: os.fd_breakdown,
        open_files: os.open_files,
        sockets: os.sockets,
        parent_chain,
        children,
        restriction_note: os.restriction_note,
    }
}

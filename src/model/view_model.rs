//! View-model transformations for the process table:
//! - Category filtering (All, My Processes, Apps, Background, System, Rosetta, Windowed)
//! - Deterministic sorting with PID tie-breaking
//! - Three first-class display modes: Flat, Grouped (App + Helpers), and Tree (Parent-Child)

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use super::query::ParsedQuery;
use crate::system::process::{ProcessArch, ProcessInfo, ProcessKind, ProcessStatus};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProcessViewMode {
    #[default]
    Flat,
    Grouped,
    Tree,
}

impl ProcessViewMode {
    pub fn label(self) -> &'static str {
        match self {
            ProcessViewMode::Flat => "Flat",
            ProcessViewMode::Grouped => "Grouped",
            ProcessViewMode::Tree => "Tree",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProcessCategoryFilter {
    #[default]
    All,
    MyProcesses,
    Apps,
    Background,
    System,
    Rosetta,
}

impl ProcessCategoryFilter {
    pub fn label(self) -> &'static str {
        match self {
            ProcessCategoryFilter::All => "All",
            ProcessCategoryFilter::MyProcesses => "Mine",
            ProcessCategoryFilter::Apps => "Apps",
            ProcessCategoryFilter::Background => "Background",
            ProcessCategoryFilter::System => "System",
            ProcessCategoryFilter::Rosetta => "Rosetta",
        }
    }

    pub const ALL_OPTIONS: [ProcessCategoryFilter; 6] = [
        ProcessCategoryFilter::All,
        ProcessCategoryFilter::MyProcesses,
        ProcessCategoryFilter::Apps,
        ProcessCategoryFilter::Background,
        ProcessCategoryFilter::System,
        ProcessCategoryFilter::Rosetta,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortColumn {
    Name,
    Pid,
    #[default]
    Cpu,
    Memory,
    DiskIo,
    Network,
    Threads,
    User,
    Kind,
    Arch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    #[default]
    Descending,
}

impl SortDirection {
    pub fn toggle(self) -> Self {
        match self {
            SortDirection::Ascending => SortDirection::Descending,
            SortDirection::Descending => SortDirection::Ascending,
        }
    }
}

#[derive(Clone, Debug)]
pub enum TableRowItem {
    /// A single process row referencing `processes[proc_idx]` (zero per-tick ProcessInfo clones!).
    Process {
        proc_idx: usize,
        pid: u32,
        depth: usize,
        has_children: bool,
        expanded: bool,
    },
    /// An aggregated App + Helpers group header row (in Grouped mode).
    Group {
        key: String,
        member_count: usize,
        lead_pid: u32,
        user: String,
        kind: ProcessKind,
        arch: ProcessArch,
        has_window: bool,
        cpu_pct: f32,
        memory_footprint: u64,
        disk_total_bps: f64,
        net_rx_bps: f64,
        net_tx_bps: f64,
        net_total_bytes: u64,
        threads: u32,
        expanded: bool,
    },
}

impl TableRowItem {
    pub fn pid(&self) -> u32 {
        match self {
            TableRowItem::Process { pid, .. } => *pid,
            TableRowItem::Group { lead_pid, .. } => *lead_pid,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_table_rows(
    processes: &[ProcessInfo],
    self_uid: u32,
    category: ProcessCategoryFilter,
    query: &ParsedQuery,
    sort_col: SortColumn,
    sort_dir: SortDirection,
    view_mode: ProcessViewMode,
    expanded_groups: &HashSet<String>,
    collapsed_tree_pids: &HashSet<u32>,
) -> Vec<TableRowItem> {
    let matches_filter = |p: &ProcessInfo| -> bool {
        let cat_ok = match category {
            ProcessCategoryFilter::All => true,
            ProcessCategoryFilter::MyProcesses => p.uid == self_uid,
            ProcessCategoryFilter::Apps => p.kind == ProcessKind::App || p.has_window,
            ProcessCategoryFilter::Background => p.kind == ProcessKind::Background,
            ProcessCategoryFilter::System => p.kind == ProcessKind::System,
            ProcessCategoryFilter::Rosetta => p.arch == ProcessArch::Rosetta,
        };
        cat_ok && query.match_score(p).is_some()
    };

    match view_mode {
        ProcessViewMode::Flat => {
            let mut filtered: Vec<(usize, &ProcessInfo)> = processes
                .iter()
                .enumerate()
                .filter(|(_, p)| matches_filter(p))
                .collect();
            sort_indexed_processes(&mut filtered, sort_col, sort_dir);
            filtered
                .into_iter()
                .map(|(proc_idx, p)| TableRowItem::Process {
                    proc_idx,
                    pid: p.pid,
                    depth: 0,
                    has_children: false,
                    expanded: false,
                })
                .collect()
        }
        ProcessViewMode::Grouped => build_grouped_rows(
            processes,
            &matches_filter,
            sort_col,
            sort_dir,
            expanded_groups,
        ),
        ProcessViewMode::Tree => build_tree_rows(
            processes,
            &matches_filter,
            !query.is_empty() || category != ProcessCategoryFilter::All,
            sort_col,
            sort_dir,
            collapsed_tree_pids,
        ),
    }
}

fn build_grouped_rows(
    processes: &[ProcessInfo],
    matches_filter: &impl Fn(&ProcessInfo) -> bool,
    sort_col: SortColumn,
    sort_dir: SortDirection,
    expanded_groups: &HashSet<String>,
) -> Vec<TableRowItem> {
    let mut groups: HashMap<&str, Vec<(usize, &ProcessInfo)>> = HashMap::new();
    for (idx, p) in processes.iter().enumerate() {
        if !matches_filter(p) {
            continue;
        }
        groups.entry(p.group_key()).or_default().push((idx, p));
    }

    struct GroupEntry<'a> {
        key: String,
        members: Vec<(usize, &'a ProcessInfo)>,
        lead_pid: u32,
        user: String,
        kind: ProcessKind,
        arch: ProcessArch,
        has_window: bool,
        cpu_pct: f32,
        memory_footprint: u64,
        disk_total_bps: f64,
        net_rx_bps: f64,
        net_tx_bps: f64,
        net_total_bytes: u64,
        threads: u32,
    }

    let mut entries: Vec<GroupEntry<'_>> = groups
        .into_iter()
        .map(|(key_str, mut members)| {
            sort_indexed_processes(&mut members, sort_col, sort_dir);
            let lead = members
                .iter()
                .copied()
                .find(|(_, p)| p.has_window && p.name == key_str)
                .or_else(|| members.iter().copied().find(|(_, p)| p.has_window))
                .or_else(|| members.iter().copied().find(|(_, p)| p.name == key_str))
                .unwrap_or(members[0])
                .1;

            let cpu_pct: f32 = members.iter().filter_map(|(_, p)| p.cpu_pct).sum();
            let memory_footprint: u64 = members
                .iter()
                .filter_map(|(_, p)| p.memory_footprint)
                .fold(0u64, u64::saturating_add);
            let disk_total_bps: f64 = members.iter().filter_map(|(_, p)| p.disk_total_bps()).sum();
            let net_rx_bps: f64 = members.iter().filter_map(|(_, p)| p.net_rx_bps).sum();
            let net_tx_bps: f64 = members.iter().filter_map(|(_, p)| p.net_tx_bps).sum();
            let net_total_bytes: u64 = members
                .iter()
                .filter_map(|(_, p)| p.net_total_bytes())
                .fold(0u64, u64::saturating_add);
            let threads: u32 = members
                .iter()
                .filter_map(|(_, p)| p.threads)
                .fold(0u32, u32::saturating_add);
            let has_window = members.iter().any(|(_, p)| p.has_window);
            let arch = if members.iter().any(|(_, p)| p.arch == ProcessArch::Rosetta) {
                ProcessArch::Rosetta
            } else {
                lead.arch
            };

            GroupEntry {
                key: key_str.to_string(),
                members,
                lead_pid: lead.pid,
                user: lead.user.to_string(),
                kind: lead.kind,
                arch,
                has_window,
                cpu_pct,
                memory_footprint,
                disk_total_bps,
                net_rx_bps,
                net_tx_bps,
                net_total_bytes,
                threads,
            }
        })
        .collect();

    entries.sort_by(|a, b| {
        let ord = match sort_col {
            SortColumn::Name => a.key.to_ascii_lowercase().cmp(&b.key.to_ascii_lowercase()),
            SortColumn::Pid => a.lead_pid.cmp(&b.lead_pid),
            SortColumn::Cpu => cmp_f32(a.cpu_pct, b.cpu_pct),
            SortColumn::Memory => a.memory_footprint.cmp(&b.memory_footprint),
            SortColumn::DiskIo => cmp_f64(a.disk_total_bps, b.disk_total_bps),
            SortColumn::Network => {
                cmp_f64(a.net_rx_bps + a.net_tx_bps, b.net_rx_bps + b.net_tx_bps)
                    .then_with(|| a.net_total_bytes.cmp(&b.net_total_bytes))
            }
            SortColumn::Threads => a.threads.cmp(&b.threads),
            SortColumn::User => a.user.cmp(&b.user),
            SortColumn::Kind => a.kind.label().cmp(b.kind.label()),
            SortColumn::Arch => a.arch.label().cmp(b.arch.label()),
        };
        let ord = match sort_dir {
            SortDirection::Ascending => ord,
            SortDirection::Descending => ord.reverse(),
        };
        ord.then_with(|| a.lead_pid.cmp(&b.lead_pid))
    });

    let mut rows = Vec::with_capacity(entries.len() * 2);
    for g in entries {
        if g.members.len() == 1 {
            let (proc_idx, p) = g.members[0];
            rows.push(TableRowItem::Process {
                proc_idx,
                pid: p.pid,
                depth: 0,
                has_children: false,
                expanded: false,
            });
        } else {
            let expanded = expanded_groups.contains(&g.key);
            rows.push(TableRowItem::Group {
                key: g.key,
                member_count: g.members.len(),
                lead_pid: g.lead_pid,
                user: g.user,
                kind: g.kind,
                arch: g.arch,
                has_window: g.has_window,
                cpu_pct: g.cpu_pct,
                memory_footprint: g.memory_footprint,
                disk_total_bps: g.disk_total_bps,
                net_rx_bps: g.net_rx_bps,
                net_tx_bps: g.net_tx_bps,
                net_total_bytes: g.net_total_bytes,
                threads: g.threads,
                expanded,
            });
            if expanded {
                for (proc_idx, p) in g.members {
                    rows.push(TableRowItem::Process {
                        proc_idx,
                        pid: p.pid,
                        depth: 1,
                        has_children: false,
                        expanded: false,
                    });
                }
            }
        }
    }
    rows
}

fn build_tree_rows(
    processes: &[ProcessInfo],
    matches_filter: &impl Fn(&ProcessInfo) -> bool,
    has_active_filter: bool,
    sort_col: SortColumn,
    sort_dir: SortDirection,
    collapsed_pids: &HashSet<u32>,
) -> Vec<TableRowItem> {
    let by_pid: HashMap<u32, (usize, &ProcessInfo)> = processes
        .iter()
        .enumerate()
        .map(|(i, p)| (p.pid, (i, p)))
        .collect();

    let mut visible: HashSet<u32> = HashSet::with_capacity(processes.len());
    for p in processes {
        if matches_filter(p) {
            visible.insert(p.pid);
            if has_active_filter {
                let mut cur = p.ppid;
                let mut hops = 0;
                while cur > 0 && hops < 24 {
                    if !visible.insert(cur) {
                        break;
                    }
                    let Some(&(_, parent)) = by_pid.get(&cur) else {
                        break;
                    };
                    if parent.ppid == cur {
                        break;
                    }
                    cur = parent.ppid;
                    hops += 1;
                }
            }
        }
    }

    let mut children_map: HashMap<u32, Vec<(usize, &ProcessInfo)>> = HashMap::new();
    let mut roots: Vec<(usize, &ProcessInfo)> = Vec::new();

    for (idx, p) in processes.iter().enumerate() {
        if !visible.contains(&p.pid) {
            continue;
        }
        if p.ppid != p.pid && visible.contains(&p.ppid) && by_pid.contains_key(&p.ppid) {
            children_map.entry(p.ppid).or_default().push((idx, p));
        } else {
            roots.push((idx, p));
        }
    }

    sort_indexed_processes(&mut roots, sort_col, sort_dir);
    for list in children_map.values_mut() {
        sort_indexed_processes(list, sort_col, sort_dir);
    }

    fn walk<'a>(
        proc_idx: usize,
        node: &'a ProcessInfo,
        depth: usize,
        children_map: &HashMap<u32, Vec<(usize, &'a ProcessInfo)>>,
        collapsed_pids: &HashSet<u32>,
        out: &mut Vec<TableRowItem>,
    ) {
        let kids = children_map.get(&node.pid);
        let has_children = kids.is_some_and(|k| !k.is_empty());
        let expanded = has_children && !collapsed_pids.contains(&node.pid);
        out.push(TableRowItem::Process {
            proc_idx,
            pid: node.pid,
            depth,
            has_children,
            expanded,
        });
        if expanded
            && depth < 12
            && let Some(kids) = kids
        {
            for &(child_idx, child) in kids {
                walk(
                    child_idx,
                    child,
                    depth + 1,
                    children_map,
                    collapsed_pids,
                    out,
                );
            }
        }
    }

    let mut rows = Vec::with_capacity(visible.len());
    for (root_idx, root) in roots {
        walk(root_idx, root, 0, &children_map, collapsed_pids, &mut rows);
    }
    rows
}

fn sort_indexed_processes(list: &mut [(usize, &ProcessInfo)], col: SortColumn, dir: SortDirection) {
    list.sort_by(|(_, a), (_, b)| {
        let ord = match col {
            SortColumn::Name => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
            SortColumn::Pid => a.pid.cmp(&b.pid),
            SortColumn::Cpu => cmp_opt_f32(a.cpu_pct, b.cpu_pct),
            SortColumn::Memory => cmp_opt_u64(a.memory_footprint, b.memory_footprint),
            SortColumn::DiskIo => cmp_opt_f64(a.disk_total_bps(), b.disk_total_bps()),
            SortColumn::Network => cmp_opt_f64(a.net_total_bps(), b.net_total_bps())
                .then_with(|| cmp_opt_u64(a.net_total_bytes(), b.net_total_bytes())),
            SortColumn::Threads => cmp_opt_u32(a.threads, b.threads),
            SortColumn::User => a.user.cmp(&b.user),
            SortColumn::Kind => a.kind.label().cmp(b.kind.label()),
            SortColumn::Arch => a.arch.label().cmp(b.arch.label()),
        };
        let ord = match dir {
            SortDirection::Ascending => ord,
            SortDirection::Descending => ord.reverse(),
        };
        ord.then_with(|| a.pid.cmp(&b.pid))
    });
}

#[inline]
fn cmp_f32(a: f32, b: f32) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

#[inline]
fn cmp_f64(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

#[inline]
fn cmp_opt_f32(a: Option<f32>, b: Option<f32>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => cmp_f32(x, y),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

#[inline]
fn cmp_opt_f64(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => cmp_f64(x, y),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

#[inline]
fn cmp_opt_u64(a: Option<u64>, b: Option<u64>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

#[inline]
fn cmp_opt_u32(a: Option<u32>, b: Option<u32>) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    }
}

/// Helper to summarize status counts for the footer bar.
pub fn count_statuses(processes: &[ProcessInfo]) -> (usize, usize, usize, usize) {
    let mut apps = 0;
    let mut running = 0;
    let mut restricted = 0;
    let mut rosetta = 0;
    for p in processes {
        if p.kind == ProcessKind::App || p.has_window {
            apps += 1;
        }
        if p.status == ProcessStatus::Running {
            running += 1;
        }
        if p.is_restricted {
            restricted += 1;
        }
        if p.arch == ProcessArch::Rosetta {
            rosetta += 1;
        }
    }
    (apps, running, restricted, rosetta)
}

#[derive(Clone, Debug)]
pub struct TopNetworkGroup {
    pub name: String,
    pub lead_pid: u32,
    pub process_count: usize,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
}

impl TopNetworkGroup {
    pub fn total_bps(&self) -> f64 {
        self.rx_bps + self.tx_bps
    }

    pub fn total_bytes(&self) -> u64 {
        self.total_rx_bytes.saturating_add(self.total_tx_bytes)
    }
}

/// Aggregates network usage by App/Group (combining helpers like Chrome/WebKit/Electron)
/// and returns the top `limit` consumers ordered by live bandwidth, then total transferred.
pub fn top_network_groups(processes: &[ProcessInfo], limit: usize) -> Vec<TopNetworkGroup> {
    let mut map: HashMap<&str, TopNetworkGroup> = HashMap::new();
    for p in processes {
        let rx_bps = p.net_rx_bps.unwrap_or(0.0);
        let tx_bps = p.net_tx_bps.unwrap_or(0.0);
        let rx_tot = p.net_rx_total.unwrap_or(0);
        let tx_tot = p.net_tx_total.unwrap_or(0);
        if rx_bps < 0.5 && tx_bps < 0.5 && rx_tot == 0 && tx_tot == 0 {
            continue;
        }
        let key = p.group_key();
        let entry = map.entry(key).or_insert_with(|| TopNetworkGroup {
            name: key.to_string(),
            lead_pid: p.pid,
            process_count: 0,
            rx_bps: 0.0,
            tx_bps: 0.0,
            total_rx_bytes: 0,
            total_tx_bytes: 0,
        });
        if p.has_window && p.name == key {
            entry.lead_pid = p.pid;
        }
        entry.process_count += 1;
        entry.rx_bps += rx_bps;
        entry.tx_bps += tx_bps;
        entry.total_rx_bytes = entry.total_rx_bytes.saturating_add(rx_tot);
        entry.total_tx_bytes = entry.total_tx_bytes.saturating_add(tx_tot);
    }
    let mut list: Vec<TopNetworkGroup> = map.into_values().collect();
    list.sort_by(|a, b| {
        cmp_f64(b.total_bps(), a.total_bps())
            .then_with(|| b.total_bytes().cmp(&a.total_bytes()))
            .then_with(|| a.lead_pid.cmp(&b.lead_pid))
    });
    list.truncate(limit);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(
        pid: u32,
        ppid: u32,
        name: &str,
        bundle: Option<&str>,
        cpu: f32,
        mem_mb: u64,
    ) -> ProcessInfo {
        ProcessInfo {
            pid,
            ppid,
            uid: 501,
            user: "encore".into(),
            name: name.into(),
            bundle_name: bundle.map(std::sync::Arc::<str>::from),
            exe_path: None,
            command_line: None,
            status: ProcessStatus::Running,
            kind: if bundle.is_some() {
                ProcessKind::App
            } else {
                ProcessKind::Background
            },
            arch: ProcessArch::AppleSilicon,
            has_window: bundle == Some(name),
            is_restricted: false,
            nice: 0,
            start_time_us: 100,
            cpu_pct: Some(cpu),
            cpu_time_ns: Some(1_000_000),
            memory_footprint: Some(mem_mb * 1024 * 1024),
            memory_peak: Some(mem_mb * 1024 * 1024),
            memory_rss: Some(mem_mb * 1024 * 1024),
            memory_virtual: Some(mem_mb * 2 * 1024 * 1024),
            disk_read_bps: Some(0.0),
            disk_write_bps: Some(0.0),
            disk_read_total: Some(0),
            disk_write_total: Some(0),
            net_rx_bps: Some(1024.0),
            net_tx_bps: Some(512.0),
            net_rx_total: Some(10_000),
            net_tx_total: Some(5_000),
            idle_wakeups_ps: Some(0.0),
            threads: Some(4),
            open_fds: Some(16),
            page_faults: Some(0),
            context_switches: Some(0),
            glossary: None,
        }
    }

    #[test]
    fn grouped_mode_aggregates_and_expands_helpers() {
        let procs = vec![
            mk(10, 1, "Chrome", Some("Chrome"), 5.0, 200),
            mk(
                11,
                10,
                "Chrome Helper (Renderer)",
                Some("Chrome"),
                15.0,
                400,
            ),
            mk(12, 10, "Chrome Helper (GPU)", Some("Chrome"), 3.0, 100),
            mk(20, 1, "zsh", None, 0.5, 10),
        ];
        let q = ParsedQuery::default();
        let collapsed = build_table_rows(
            &procs,
            501,
            ProcessCategoryFilter::All,
            &q,
            SortColumn::Memory,
            SortDirection::Descending,
            ProcessViewMode::Grouped,
            &HashSet::new(),
            &HashSet::new(),
        );
        assert_eq!(collapsed.len(), 2);
        match &collapsed[0] {
            TableRowItem::Group {
                key,
                member_count,
                cpu_pct,
                memory_footprint,
                net_rx_bps,
                net_tx_bps,
                net_total_bytes,
                threads,
                expanded,
                ..
            } => {
                assert_eq!(key, "Chrome");
                assert_eq!(*member_count, 3);
                assert!((*cpu_pct - 23.0).abs() < 0.01);
                assert_eq!(*memory_footprint, 700 * 1024 * 1024);
                assert!((*net_rx_bps - 3072.0).abs() < 0.01);
                assert!((*net_tx_bps - 1536.0).abs() < 0.01);
                assert_eq!(*net_total_bytes, 45_000);
                assert_eq!(*threads, 12);
                assert!(!*expanded);
            }
            _ => panic!("expected aggregated group row first"),
        }

        let mut expanded_set = HashSet::new();
        expanded_set.insert("Chrome".to_string());
        let expanded = build_table_rows(
            &procs,
            501,
            ProcessCategoryFilter::All,
            &q,
            SortColumn::Memory,
            SortDirection::Descending,
            ProcessViewMode::Grouped,
            &expanded_set,
            &HashSet::new(),
        );
        assert_eq!(expanded.len(), 5);
    }

    #[test]
    fn tree_mode_builds_hierarchy_and_supports_collapse() {
        let procs = vec![
            mk(1, 0, "launchd", None, 0.1, 10),
            mk(100, 1, "Terminal", Some("Terminal"), 2.0, 80),
            mk(200, 100, "zsh", None, 0.2, 8),
            mk(300, 200, "cargo", None, 50.0, 300),
        ];
        let q = ParsedQuery::default();
        let full = build_table_rows(
            &procs,
            501,
            ProcessCategoryFilter::All,
            &q,
            SortColumn::Cpu,
            SortDirection::Descending,
            ProcessViewMode::Tree,
            &HashSet::new(),
            &HashSet::new(),
        );
        assert_eq!(full.len(), 4);
        let depths: Vec<usize> = full
            .iter()
            .map(|r| match r {
                TableRowItem::Process { depth, .. } => *depth,
                _ => 99,
            })
            .collect();
        assert_eq!(depths, vec![0, 1, 2, 3]);

        // Collapse PID 100 -> hides 200 and 300
        let mut collapsed = HashSet::new();
        collapsed.insert(100);
        let pruned = build_table_rows(
            &procs,
            501,
            ProcessCategoryFilter::All,
            &q,
            SortColumn::Cpu,
            SortDirection::Descending,
            ProcessViewMode::Tree,
            &HashSet::new(),
            &collapsed,
        );
        assert_eq!(pruned.len(), 2);

        // Searching "cargo" in tree mode preserves ancestor chain launchd -> Terminal -> zsh -> cargo
        let filtered = build_table_rows(
            &procs,
            501,
            ProcessCategoryFilter::All,
            &ParsedQuery::parse("cargo"),
            SortColumn::Cpu,
            SortDirection::Descending,
            ProcessViewMode::Tree,
            &HashSet::new(),
            &HashSet::new(),
        );
        assert_eq!(filtered.len(), 4);
    }
}

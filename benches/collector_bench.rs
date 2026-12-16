//! Performance & latency benchmarks for Activity Manager's macOS telemetry engine,
//! smart query filter, and view-model builders.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use activity_manager::model::query::ParsedQuery;
use activity_manager::model::view_model::{
    ProcessCategoryFilter, ProcessViewMode, SortColumn, SortDirection, build_table_rows,
};
use activity_manager::system::SystemCollector;
use activity_manager::system::inspect::inspect_process;
use activity_manager::system::ports::scan_all_ports;

fn summarize(label: &str, mut samples: Vec<Duration>) {
    samples.sort();
    let n = samples.len();
    let p50 = samples[n / 2];
    let p95 = samples[(n * 95) / 100];
    let max = samples[n - 1];
    let avg = samples.iter().sum::<Duration>() / n as u32;
    println!(
        "{label:<36} n={n:<4} avg={:>7.3}ms  p50={:>7.3}ms  p95={:>7.3}ms  max={:>7.3}ms",
        avg.as_secs_f64() * 1000.0,
        p50.as_secs_f64() * 1000.0,
        p95.as_secs_f64() * 1000.0,
        max.as_secs_f64() * 1000.0,
    );
}

fn main() {
    println!("=== Activity Manager macOS Telemetry & Query Benchmarks ===");

    let mut collector = SystemCollector::new();
    // Warmup sweep (populates identity cache)
    let _ = collector.collect();

    // 1. Steady-state full system + all processes sweep
    let mut sweep_times = Vec::with_capacity(40);
    let mut last_snap = collector.collect();
    for _ in 0..40 {
        let t0 = Instant::now();
        last_snap = collector.collect();
        sweep_times.push(t0.elapsed());
    }
    println!(
        "Host: {} ({} cores) | Live processes: {}",
        last_snap.cpu.topology.brand,
        last_snap.cpu.topology.logical_cores,
        last_snap.processes.len()
    );
    summarize("Full system + process sweep", sweep_times);

    // 2. Direct kernel socket/ports scan
    let mut port_times = Vec::with_capacity(20);
    for _ in 0..20 {
        let t0 = Instant::now();
        let _ = std::hint::black_box(scan_all_ports(&last_snap.processes));
        port_times.push(t0.elapsed());
    }
    summarize("Kernel socket/ports scan (libproc)", port_times);

    // 3. On-demand deep process inspection (self process)
    let self_pid = std::process::id();
    if let Some(me) = last_snap.processes.iter().find(|p| p.pid == self_pid) {
        let mut insp_times = Vec::with_capacity(40);
        for _ in 0..40 {
            let t0 = Instant::now();
            let _ = std::hint::black_box(inspect_process(me, &last_snap.processes));
            insp_times.push(t0.elapsed());
        }
        summarize("Deep process inspection (on-demand)", insp_times);
    }

    // 4. Flat, Grouped, Tree view-model builds with smart query
    let empty_q = ParsedQuery::parse("");
    let smart_q = ParsedQuery::parse("app cpu>0 mem>10m");
    let empty_groups = HashSet::new();
    let empty_tree = HashSet::new();

    for (name, mode, query) in [
        ("Table build: Flat (all)", ProcessViewMode::Flat, &empty_q),
        (
            "Table build: Grouped (all)",
            ProcessViewMode::Grouped,
            &empty_q,
        ),
        ("Table build: Tree (all)", ProcessViewMode::Tree, &empty_q),
        (
            "Table build: Smart query filter",
            ProcessViewMode::Flat,
            &smart_q,
        ),
    ] {
        let mut times = Vec::with_capacity(200);
        for _ in 0..200 {
            let t0 = Instant::now();
            let rows = build_table_rows(
                &last_snap.processes,
                last_snap.self_uid,
                ProcessCategoryFilter::All,
                query,
                SortColumn::Cpu,
                SortDirection::Descending,
                mode,
                &empty_groups,
                &empty_tree,
            );
            std::hint::black_box(rows);
            times.push(t0.elapsed());
        }
        summarize(name, times);
    }
}

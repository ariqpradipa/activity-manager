use std::collections::HashSet;
use std::time::{Duration, Instant};

use activity_manager::model::query::ParsedQuery;
use activity_manager::model::view_model::{
    ProcessCategoryFilter, ProcessViewMode, SortColumn, SortDirection, build_table_rows,
};
use activity_manager::system::SystemCollector;
use activity_manager::system::inspect::inspect_process;
use activity_manager::system::ports::scan_all_ports;

#[test]
fn live_system_telemetry_and_process_discovery() {
    let mut collector = SystemCollector::new();
    let _first = collector.collect();

    // Generate slight CPU activity so second sample observes real ticks.
    let start = Instant::now();
    let mut acc = 0u64;
    while start.elapsed() < Duration::from_millis(180) {
        acc = std::hint::black_box(acc.wrapping_mul(6364136223846793005).wrapping_add(1));
    }

    let snap = collector.collect();
    eprintln!(
        "Sweep #{}: {:?} | CPU: {} ({}L / {}P+{}E) total={:.1}% user={:.1}% sys={:.1}%",
        snap.seq,
        snap.sweep_duration,
        snap.cpu.topology.brand,
        snap.cpu.topology.logical_cores,
        snap.cpu.topology.performance_cores,
        snap.cpu.topology.efficiency_cores,
        snap.cpu.total_pct,
        snap.cpu.user_pct,
        snap.cpu.system_pct
    );
    eprintln!(
        "Memory: used={:.2} GB / {:.2} GB (app={:.2}, wired={:.2}, comp={:.2}, cached={:.2}, swap={:.2} GB) pressure={:?}",
        snap.memory.used_bytes as f64 / 1e9,
        snap.memory.total_bytes as f64 / 1e9,
        snap.memory.app_bytes as f64 / 1e9,
        snap.memory.wired_bytes as f64 / 1e9,
        snap.memory.compressed_bytes as f64 / 1e9,
        snap.memory.cached_bytes as f64 / 1e9,
        snap.memory.swap_used_bytes as f64 / 1e9,
        snap.memory.pressure
    );
    eprintln!(
        "GPU: {} util={:.1}% in_use={:.1} MB devices={} | Disk drives={} volumes={} | Net ifs={}",
        snap.gpu.primary_name,
        snap.gpu.primary_util_pct,
        snap.gpu.primary_memory_in_use_bytes as f64 / 1_048_576.0,
        snap.gpu.devices.len(),
        snap.disk.drives.len(),
        snap.disk.volumes.len(),
        snap.network.interfaces.len()
    );
    eprintln!(
        "Processes discovered: {} (restricted: {}, windowed: {}) | Verdict: {:?} - {}",
        snap.processes.len(),
        snap.processes.iter().filter(|p| p.is_restricted).count(),
        snap.processes.iter().filter(|p| p.has_window).count(),
        snap.verdict.overall,
        snap.verdict.headline
    );

    // Core invariants
    assert!(!snap.cpu.topology.brand.is_empty());
    assert!(snap.cpu.topology.logical_cores >= 1);
    assert_eq!(snap.cpu.per_core.len(), snap.cpu.topology.logical_cores);
    assert!(snap.cpu.total_pct > 0.0 && snap.cpu.total_pct <= 100.0);
    assert!(snap.cpu.uptime.as_secs() > 1);
    assert!(snap.memory.total_bytes > 0);
    assert!(snap.memory.used_bytes > 0 && snap.memory.used_bytes <= snap.memory.total_bytes);
    assert!(!snap.disk.volumes.is_empty());
    assert!(
        snap.processes.len() >= 10,
        "should discover system & background processes too (found {})",
        snap.processes.len()
    );

    // Verify our own test process is discovered with full unrestricted details
    let my_pid = std::process::id();
    let me = snap
        .processes
        .iter()
        .find(|p| p.pid == my_pid)
        .expect("current process must be discovered");
    assert!(!me.is_restricted);
    assert!(me.memory_footprint.unwrap_or(0) > 0);
    assert!(me.threads.unwrap_or(0) >= 1);
    assert!(me.exe_path.is_some());

    // Verify deep inspection on self process
    let details = inspect_process(me, &snap.processes);
    assert_eq!(details.pid, my_pid);
    assert!(details.cwd.is_some());
    assert!(details.restriction_note.is_none());

    // Verify OS init / core system process is discovered (comprehensive process discovery!)
    #[cfg(target_os = "macos")]
    {
        let launchd = snap
            .processes
            .iter()
            .find(|p| p.pid == 1)
            .expect("launchd (PID 1) must be discovered");
        assert_eq!(launchd.name, "launchd");
    }
    #[cfg(target_os = "linux")]
    {
        assert!(
            snap.processes.iter().any(|p| p.pid == 1),
            "PID 1 init/systemd process must be discovered"
        );
    }
    #[cfg(target_os = "windows")]
    {
        assert!(
            snap.processes.iter().any(|p| p.pid == 4),
            "Windows System (PID 4) process must be discovered"
        );
    }

    // Verify port scanner runs quickly without error
    let t_ports = Instant::now();
    let ports = scan_all_ports(&snap.processes);
    eprintln!(
        "Ports scan: {:?} | listening={} established={} inspected={} restricted={}",
        t_ports.elapsed(),
        ports.listening.len(),
        ports.connections.len(),
        ports.inspected_pids,
        ports.restricted_pids
    );
    assert!(ports.inspected_pids > 0);

    // Verify Flat, Grouped, and Tree view-model builders
    let q = ParsedQuery::parse("");
    let flat = build_table_rows(
        &snap.processes,
        snap.self_uid,
        ProcessCategoryFilter::All,
        &q,
        SortColumn::Cpu,
        SortDirection::Descending,
        ProcessViewMode::Flat,
        &HashSet::new(),
        &HashSet::new(),
    );
    assert_eq!(flat.len(), snap.processes.len());

    let grouped = build_table_rows(
        &snap.processes,
        snap.self_uid,
        ProcessCategoryFilter::All,
        &q,
        SortColumn::Memory,
        SortDirection::Descending,
        ProcessViewMode::Grouped,
        &HashSet::new(),
        &HashSet::new(),
    );
    assert!(!grouped.is_empty() && grouped.len() <= flat.len());

    let tree = build_table_rows(
        &snap.processes,
        snap.self_uid,
        ProcessCategoryFilter::All,
        &q,
        SortColumn::Cpu,
        SortDirection::Descending,
        ProcessViewMode::Tree,
        &HashSet::new(),
        &HashSet::new(),
    );
    assert_eq!(tree.len(), flat.len());

    // Repeated sweeps (50 iterations) must not leak Mach ports or file descriptors.
    #[cfg(target_os = "macos")]
    let ports_before = macos_mach_port_count();
    #[cfg(unix)]
    let fds_before = unix_open_fd_count();

    for _ in 0..50 {
        let s = collector.collect();
        assert!(!s.processes.is_empty());
    }

    #[cfg(target_os = "macos")]
    {
        let ports_after = macos_mach_port_count();
        eprintln!("Mach port soak (50 sweeps): before={ports_before} after={ports_after}");
        assert!(
            ports_after <= ports_before + 4,
            "Mach port leak detected: {ports_before} -> {ports_after}"
        );
    }
    #[cfg(unix)]
    {
        let fds_after = unix_open_fd_count();
        eprintln!("FD soak (50 sweeps): before={fds_before} after={fds_after}");
        assert!(
            fds_after <= fds_before + 2,
            "File descriptor leak detected: {fds_before} -> {fds_after}"
        );
    }

    // Wait briefly for per-process network telemetry on platforms where it runs unprivileged.
    #[cfg(target_os = "macos")]
    {
        let net_wait_start = Instant::now();
        let mut saw_net_data = false;
        while net_wait_start.elapsed() < Duration::from_secs(3) {
            let s = collector.collect();
            let with_net = s
                .processes
                .iter()
                .filter(|p| p.net_total_bytes().is_some_and(|b| b > 0))
                .count();
            if with_net > 0 {
                let top = activity_manager::model::view_model::top_network_groups(&s.processes, 5);
                eprintln!(
                    "Per-process network ready: {} procs with traffic | top groups: {:?}",
                    with_net,
                    top.iter()
                        .map(|g| format!(
                            "{} ({}p, {:.1} KB/s, {} B)",
                            g.name,
                            g.process_count,
                            g.total_bps() / 1024.0,
                            g.total_bytes()
                        ))
                        .collect::<Vec<_>>()
                );
                saw_net_data = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        // Idle CI VMs may legitimately have zero network packets during a 3-second window.
        if std::env::var_os("CI").is_none() {
            assert!(
                saw_net_data,
                "expected per-process network stream to report at least one process with bytes"
            );
        }
    }
}

#[cfg(unix)]
fn unix_open_fd_count() -> usize {
    for dir in ["/dev/fd", "/proc/self/fd"] {
        if let Ok(entries) = std::fs::read_dir(dir) {
            return entries.count();
        }
    }
    0
}

#[cfg(target_os = "macos")]
fn macos_mach_port_count() -> u32 {
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn mach_port_names(
            task: u32,
            names: *mut *mut u32,
            names_cnt: *mut u32,
            types: *mut *mut u32,
            types_cnt: *mut u32,
        ) -> i32;
        fn vm_deallocate(target_task: u32, address: usize, size: usize) -> i32;
    }

    let mut names: *mut u32 = std::ptr::null_mut();
    let mut names_cnt: u32 = 0;
    let mut types: *mut u32 = std::ptr::null_mut();
    let mut types_cnt: u32 = 0;
    let task = unsafe { mach_task_self_ };
    let kr =
        unsafe { mach_port_names(task, &mut names, &mut names_cnt, &mut types, &mut types_cnt) };
    if kr == 0 {
        unsafe {
            if !names.is_null() && names_cnt > 0 {
                vm_deallocate(task, names as usize, (names_cnt as usize) * 4);
            }
            if !types.is_null() && types_cnt > 0 {
                vm_deallocate(task, types as usize, (types_cnt as usize) * 4);
            }
        }
        names_cnt
    } else {
        0
    }
}

/// The Windows shell and GPUI need the icon inside the PE, even when the
/// executable is moved out of the portable distribution.
#[cfg(windows)]
#[test]
fn windows_executable_includes_gpui_icon() {
    use windows_sys::Win32::{
        Foundation::FreeLibrary,
        System::LibraryLoader::{FindResourceW, LOAD_LIBRARY_AS_DATAFILE, LoadLibraryExW},
        UI::WindowsAndMessaging::RT_GROUP_ICON,
    };
    let path: Vec<_> = env!("CARGO_BIN_EXE_activity-manager")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: the path is terminated, and FindResourceW accepts an integer ID
    // in the low word of its name argument. No executable code is loaded.
    unsafe {
        let module = LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_AS_DATAFILE,
        );
        assert!(!module.is_null(), "{}", std::io::Error::last_os_error());
        let found =
            !FindResourceW(module, std::ptr::without_provenance(1), RT_GROUP_ICON).is_null();
        FreeLibrary(module);
        assert!(found, "Missing icon group with resource ID 1");
    }
}

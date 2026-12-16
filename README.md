# Activity Manager

A next-generation, native cross-platform Activity Monitor for **macOS**, **Linux** (Debian, Ubuntu, RHEL, Rocky, Fedora, Arch, openSUSE, Alpine, NixOS — Wayland & X11), and **Windows 10/11**, built with **Rust** (`1.100+`, Edition 2024) and **GPUI** (`0.3.0`, GPU-accelerated via Metal on macOS, Vulkan/wgpu on Linux, and Direct3D 11 on Windows).

Designed to be faster, more accurate, more informative, and lower-overhead than built-in OS task managers and WebView-based monitors — backed directly by native OS kernel APIs with clean zero-cost platform isolation.

## Native Platform Architecture

Each operating system gets a dedicated, zero-bloat native backend under `src/system/platform/` selected at compile time (only the target OS's dependencies are linked):

| Subsystem | macOS (`platform/macos`) | Linux (`platform/linux`) | Windows (`platform/windows`) |
| --- | --- | --- | --- |
| **Renderer & Windowing** | GPUI Metal · Native traffic lights · Blurred vibrancy · Dock reopen | GPUI wgpu (Vulkan) · Wayland & X11 · Adaptive CSD/SSD & GNOME/KDE button layout | GPUI Direct3D 11 · Native Win11 Mica backdrop · `WindowControlArea` Snap Layouts |
| **CPU & Topology** | Mach `host_processor_info` + IOKit `IODeviceTree` Apple Silicon P/E cores | `/proc/stat`, `/proc/cpuinfo`, `/sys/devices/system/cpu` Intel hybrid & ARM big.LITTLE P/E cores | `NtQuerySystemInformation(SystemProcessorPerformanceInformation)` + `GetLogicalProcessorInformationEx` (`EfficiencyClass` P/E cores) |
| **Memory & Pressure** | `host_statistics64` (exact Apple Activity Monitor formula) + `memorystatus_vm_pressure_level` | `/proc/meminfo`, `/proc/vmstat`, `zram`, kernel PSI (`/proc/pressure/memory`) | `GlobalMemoryStatusEx` + `GetPerformanceInfo` |
| **GPU** | IOKit `IOAccelerator` (Device/Renderer/Tiler %, unified memory / VRAM) | `/sys/class/drm` (`amdgpu`, `i915`/`xe`, VirtIO) + optional dynamic `dlopen(libnvidia-ml.so.1)` | Unprivileged PDH `\GPU Engine(*)` & `\GPU Adapter Memory(*)` (NVIDIA, AMD, Intel, Qualcomm) |
| **Disk & Volumes** | IOKit `IOBlockStorageDriver` + APFS `getfsstat` | `/proc/diskstats` + `/sys/block` models + `/proc/mounts` + `statvfs` (Btrfs subvolume dedup) | Unprivileged PDH `\PhysicalDisk(*)` + `GetLogicalDriveStringsW` / `GetDiskFreeSpaceExW` |
| **Network Interfaces** | `sysctl(NET_RT_IFLIST2)` 64-bit `if_data64` (filters virtual/VPN) | `/proc/net/dev` + `/sys/class/net/*` (filters Docker/Podman/VPN/bridge) | `GetIfTable2` + `FreeMibTable` (`HardwareInterface` filter) |
| **Per-Process Network** | Single persistent `/usr/bin/nettop` CSV PTY stream (`~0.06%` CPU, instant `SIGHUP` teardown) | Pure kernel `AF_NETLINK` `NETLINK_SOCK_DIAG` (`tcp_info.tcpi_bytes_received/acked`) + `/proc/<pid>/fd` | IP Helper `GetExtendedTcpTable` + `GetPerTcpConnectionEStats` (when elevated; clean zero-CPU idle when standard user) |
| **Processes** | `libproc` + `rusage_info_v4` (`ri_phys_footprint`) + `kinfo_proc` + `CGWindowListCopyWindowInfo` | `/proc/[pid]/{stat,status,io,cmdline,exe,fd,cgroup}` + ELF arch + Flatpak/Snap/systemd scope grouping | `NtQuerySystemInformation(SystemProcessInformation)` + `QueryFullProcessImageNameW` + `IsWow64Process2` + `EnumWindows` |
| **Ports & Sockets** | Direct `PROC_PIDLISTFDS` + `PROC_PIDFDSOCKETINFO` (zero `lsof`) | `/proc/net/{tcp,tcp6,udp,udp6,unix}` + `/proc/<pid>/fd` inodes (zero `ss`/`lsof`) | Unprivileged `GetExtendedTcpTable` + `GetExtendedUdpTable` (IPv4 & IPv6) |
| **Deep Inspector & Control** | `PROC_PIDVNODEPATHINFO`, `KERN_PROCARGS2`, `kill(2)`, `open -R` (Finder) | `/proc/<pid>/{cwd,cmdline,environ,fd}`, `kill(2)`, `xdg-open` | PEB `ReadProcessMemory` command line, `WM_CLOSE` / `TerminateProcess` / `NtSuspendProcess`, `explorer.exe /select` |

## Shared Core Capabilities

- **Three Process Views**: **Flat**, **Grouped (Apps & Helpers)** (aggregates multi-process browsers, IDEs, Flatpaks, and `.app` bundles with summed CPU, RAM, Disk I/O, Network throughput/totals, and threads), and **Process Tree** (parent-child hierarchy with collapse/expand).
- **Resizable Columns**: Drag any header divider to widen/narrow columns freely (widen `Process Name` up to `900px` with synced horizontal scroll) or double-click a divider to auto-fit (`View → Reset Column Widths` restores defaults).
- **Smart Search Syntax**: Fuzzy text search combined with structured filters:
  - `pid:123` · `user:root` · `arch:arm64|apple|x86_64|intel|x86|rosetta` · `kind:app|bg|system` · `state:paused|running`
  - `cpu>10` · `mem>500m` · `mem>1g` · `disk>1m` · `net>10k` · `nettotal>50m` · `is:windowed` · `is:restricted`
- **Plain-Language Diagnostics**: Cross-platform **System Health Verdict** banner and a built-in **macOS + Linux + Windows Process Glossary** explaining cryptic system daemons (`launchd`, `WindowServer`, `systemd`, `dbus-daemon`, `pipewire`, `svchost.exe`, `dwm.exe`, `lsass.exe`, etc.).
- **Honest OS Security Boundaries**: Never bypasses SIP, Unix permissions, `ptrace_scope`, or Windows UAC/PPL. Protected processes remain visible and are clearly marked as **Protected** rather than showing misleading zeros.

## Benchmarks (Apple M4 · macOS 26.5 · Release Build)

| Workload | p50 | p95 | Notes |
| --- | ---: | ---: | --- |
| Full system + all processes sweep (~500 procs) | `4.05 ms` | `6.80 ms` | CPU, RAM, GPU, Disk, Net, Battery, all processes |
| Direct kernel socket/ports scan | `0.71 ms` | `0.95 ms` | Zero subprocesses |
| On-demand deep process inspection | `0.029 ms` | `0.035 ms` | CWD, args, env, open files, sockets, lineage |
| Table build: Flat / Tree / Grouped | `0.014` / `0.035` / `0.063 ms` | — | Zero-clone `proc_idx` rows |
| Smart query filter | `0.001 ms` | `0.001 ms` | Single-pass structured + fuzzy matcher |
| Live GUI steady-state CPU (@ 1s refresh) | `~0.72%` (`+0.06%` nettop) | — | `<0.1%` total M4 capacity; zero leaks in Apple `leaks` check |

## Keyboard Shortcuts

| macOS | Linux & Windows | Action |
| --- | --- | --- |
| `⌘F` or `/` | `Ctrl+F` or `/` | Focus process / port search |
| `↑` / `↓` | `↑` / `↓` | Move process selection |
| `Enter` / `⌘I` | `Enter` / `Ctrl+I` | Open / toggle Process Inspector |
| `Space` | `Space` | Expand or collapse Group / Tree row |
| `⌘1` / `⌘2` / `⌘3` | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` | Switch Flat / Grouped / Tree view |
| `⌘⇧1` / `⌘⇧2` / `⌘⇧3` | `Alt+1` / `Alt+2` / `Alt+3` | Switch Processes / Performance / Ports |
| `⌘⌫` | `Delete` / `Ctrl+Backspace` | Quit / End selected process (with confirmation) |
| `⌘⇧⌫` | `Shift+Delete` | Force Quit selected process (with confirmation) |
| `⌘P` | `Ctrl+P` | Pause / resume live updates |
| `⌘R` | `Ctrl+R` or `F5` | Immediate refresh |
| `⌘⇧T` | `Ctrl+Shift+T` | Cycle appearance (`Auto` / `Dark` / `Light`) |
| `Esc` | `Esc` | Clear search or dismiss modal |

## Architecture

```text
src/
├── main.rs                    # Cross-platform GPUI bootstrap, window options, menus & lifecycle
├── lib.rs                     # Public modules for integration tests & benchmarks
├── system/                    # Zero-UI telemetry facade + shared models
│   ├── mod.rs                 # SystemCollector, SystemSnapshot, HistorySeries, PlatformMeta
│   ├── {cpu,memory,disk,network,gpu,power,process,process_net,ports,inspect,control}.rs
│   ├── glossary.rs            # Built-in macOS, Linux & Windows process glossary
│   ├── verdict.rs             # Cross-platform System Health Verdict engine
│   └── platform/
│       ├── mod.rs             # Zero-cost compile-time backend selector + PLATFORM_META
│       ├── macos/             # Mach, IOKit, CoreFoundation, CoreGraphics, libproc, PTY nettop
│       ├── linux/             # /proc, /sys, statvfs, AF_NETLINK SOCK_DIAG, DRM + dlopen NVML
│       └── windows/           # NtQuerySystemInformation, PDH, IP Helper, Win32, PEB inspector
├── model/                     # Pure query parser, zero-clone view models & formatters
└── ui/                        # Pure GPUI 0.3.0 adaptive desktop interface
```

## Build & Run

### Common Prerequisite

- **Rust stable (`1.100+`)**: `rustup update stable`

### macOS

```bash
# One-time Xcode Metal shader toolchain
xcodebuild -downloadComponent MetalToolchain

# Run directly or build the native .app bundle
cargo run --release
./scripts/bundle-app.sh && open "target/release/Activity Manager.app"
```

### Linux (Debian / Ubuntu / RHEL / Fedora / Arch / openSUSE / NixOS)

Install GPUI's standard Linux desktop build libraries (Wayland + X11 + Vulkan + Fontconfig):

```bash
# Debian / Ubuntu
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev \
  libxcb1-dev libx11-dev libfontconfig1-dev libfreetype-dev libvulkan-dev

# Fedora / RHEL / Rocky / Alma
sudo dnf install gcc pkg-config wayland-devel libxkbcommon-devel \
  libxcb-devel libX11-devel fontconfig-devel freetype-devel vulkan-loader-devel

# Arch / Manjaro
sudo pacman -S base-devel pkgconf wayland libxkbcommon libxcb libx11 fontconfig freetype2 vulkan-icd-loader

# Build & run (automatically selects Wayland when WAYLAND_DISPLAY is set, else X11)
cargo run --release
```

### Windows 10 / 11

- Install **Visual Studio Build Tools** (Desktop development with C++ + Windows 10/11 SDK) and Rust (`x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`).

```powershell
cargo run --release
```

### Quality Checks

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo bench
```

## CI/CD & Release Management

- **Continuous Integration** ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)): Runs `rustfmt`, strict `clippy -D warnings`, and native unit + OS integration tests on every push and pull request across **macOS**, **Ubuntu Linux**, and **Windows**.
- **Automated Multi-OS Releases** ([`.github/workflows/release.yml`](.github/workflows/release.yml)): Triggered automatically on SemVer tags (`v*.*.*`) or manually via `workflow_dispatch`. Builds native release artifacts for all 6 targets, generates a unified `SHA256SUMS.txt` manifest and SLSA build provenance attestations, and publishes atomically to **GitHub Releases**:
  - **macOS**: `Activity-Manager-<ver>-macos-{arm64,x86_64}.dmg`
  - **Linux**: `.deb` (Debian/Ubuntu), `.rpm` (Fedora/RHEL/Rocky/openSUSE), and portable `.tar.gz` (Arch/NixOS/any distro) for both `x86_64` and `arm64`
  - **Windows**: `Activity-Manager-<ver>-windows-{x86_64,arm64}.zip`

### Cutting a Release

```bash
# 1. Bumps Cargo.toml + Cargo.lock, runs fmt/clippy/tests, commits, and creates annotated tag v1.0.0
./scripts/release.sh 1.0.0

# 2. Push commit + tag to trigger the automated multi-OS GitHub Release workflow
git push origin main --follow-tags
```

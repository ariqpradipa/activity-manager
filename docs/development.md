# Developing Activity Manager

[Back to the README](../README.md) · [Build from source](../README.md#build-from-source)

## How a sample reaches the screen

1. [The app view](../src/ui/app_view.rs) schedules a background sample at the selected refresh interval. It pauses periodic sampling while the window is hidden. The Ports & Sockets view also requests a socket scan.
2. [SystemCollector](../src/system/mod.rs) asks the native collectors for a snapshot. [The platform module](../src/system/platform/mod.rs) selects the backend at compile time and supplies the interface with OS-specific names and capabilities.
3. [The query parser](../src/model/query.rs) matches processes against search terms and filters. [The view model](../src/model/view_model.rs) sorts and groups the results, using indices into the snapshot for individual rows.
4. [The process table](../src/ui/process_table.rs) draws visible rows. [The resource strip](../src/ui/telemetry.rs) and [Performance](../src/ui/performance_view.rs) use recent samples for their charts. Opening [Inspector](../src/ui/inspector_panel.rs) requests details for the selected process.

[System health checks](../src/system/verdict.rs) identify resource pressure and link to the relevant view. [The process glossary](../src/system/glossary.rs) supplies descriptions for known OS services and makes those descriptions searchable.

## Platform backends

| Component | [macOS](../src/system/platform/macos) | [Linux](../src/system/platform/linux) | [Windows](../src/system/platform/windows) |
| --- | --- | --- | --- |
| Window and rendering | Metal, native traffic lights, Dock reopen | wgpu, Wayland and X11, client or server decorations | Direct3D, Mica and native caption hit testing |
| CPU | Mach processor counters and IOKit topology | `/proc/stat`, `/proc/cpuinfo` and sysfs topology | NT processor counters and `GetLogicalProcessorInformationEx` |
| Memory | Mach VM statistics and memory pressure | `/proc/meminfo`, VM statistics, zram and PSI | `GlobalMemoryStatusEx` and `GetPerformanceInfo` |
| GPU | IOKit accelerator counters | DRM in sysfs and optional NVIDIA NVML | PDH GPU engine and adapter counters |
| Disks and volumes | IOKit block storage and `getfsstat` | Disk statistics, sysfs, mount table and `statvfs` | PDH physical disk counters and Win32 volume calls |
| Network interfaces | Routing statistics from `sysctl` | `/proc/net/dev` and sysfs | IP Helper interface tables |
| Per-process traffic | A persistent `nettop` stream | TCP socket diagnostics and file descriptor ownership | TCP extended statistics through IP Helper |
| Processes | `libproc`, resource usage and Core Graphics windows | procfs, ELF metadata and cgroups | NT process information, Win32 paths and windows |
| Ports | Socket descriptors through `libproc` | Socket tables in procfs mapped to descriptor inodes | Extended TCP and UDP tables |
| Inspector and actions | Process arguments, signals and Finder | procfs, signals and the desktop file manager | Process command lines, window messages, process controls and Explorer |

The [window setup](../src/main.rs) and [title bar](../src/ui/titlebar.rs) handle platform-specific controls. The [icon loader](../src/ui/icons.rs) uses application bundles on macOS, desktop entries on Linux and executable resources on Windows. The shared vector icons cover processes without an application icon.

## Checks

Run these commands from the repository root on each target OS.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo bench --locked --bench collector_bench
```

[CI](../.github/workflows/ci.yml) checks formatting, lints and tests on changes to `main`. The [integration tests](../tests/system_integration.rs) sample the host OS. The Windows test also checks the icon group in the built executable.

## Performance measurements

These are historical release-build results from an Apple M4 running macOS 26.5 with about 500 processes. Hardware, permissions and the active workload affect timings. Use the [collector benchmark](../benches/collector_bench.rs) for a local comparison.

| Workload | Median | 95th percentile |
| --- | ---: | ---: |
| System and process sample | 4.05 ms | 6.80 ms |
| Socket scan | 0.71 ms | 0.95 ms |
| Process inspection | 0.029 ms | 0.035 ms |
| Flat / tree / grouped table construction | 0.014 / 0.035 / 0.063 ms | — |
| Search filter | 0.001 ms | 0.001 ms |

A separate steady-state GUI measurement at a one-second refresh interval recorded about 0.72% CPU for the app and 0.06% for `nettop`.

## Packaging and releases

The platform scripts build a [macOS app and disk image](../scripts/bundle-app.sh), [Linux packages](../scripts/package-linux.sh) and a [Windows ZIP](../scripts/package-windows.ps1). The [release workflow](../.github/workflows/release.yml) targets x86-64 and ARM64 on each OS, publishes checksums and SLSA build provenance alongside the downloads, and updates both the [Homebrew Cask](../Casks/activity-manager.rb) and [Nix Flake release manifest](../nix/release.json) automatically on stable releases.

Optional macOS Developer ID signing and Apple notarization activate automatically in the release workflow when these repository secrets are configured: `MACOS_CERTIFICATE_P12_BASE64`, `MACOS_CERTIFICATE_PASSWORD`, `MACOS_SIGN_IDENTITY`, `APPLE_ID`, `APPLE_TEAM_ID`, and `APPLE_APP_PASSWORD`. Without them, CI falls back to ad-hoc signing.

To prepare a release, start with a clean working tree and substitute the intended version below. [The release script](../scripts/release.sh) updates the Cargo files, runs checks, commits the version change and creates an annotated tag.

```sh
./scripts/release.sh 1.0.0
```

When ready to publish, push the commit and tag with `git push origin main --follow-tags`. The workflow also supports a manual draft release.

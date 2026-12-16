<p align="center">
  <img src="assets/icon.png" width="88" height="88" alt="">
</p>

<h1 align="center">Activity Manager</h1>

<p align="center">
  A native system monitor for <strong>macOS</strong>, <strong>Linux</strong> and <strong>Windows</strong>.<br>
  Find what’s using memory, follow a CPU spike or see which process owns a port.
</p>

<p align="center">
  <a href="https://github.com/ariqpradipa/activity-manager/releases">Releases</a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="docs/development.md">Developer guide</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/performance-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/performance-light.png">
  <img src="docs/screenshots/performance-dark.png" width="100%" alt="Activity Manager on macOS showing live CPU, memory, GPU, disk I/O and network charts in the Performance overview">
</picture>

<p align="center">
  Performance on macOS ·
  <a href="docs/screenshots/performance-light.png">Light</a> ·
  <a href="docs/screenshots/performance-dark.png">Dark</a>
</p>

## Get started

Choose the package for your OS and processor from [GitHub Releases](https://github.com/ariqpradipa/activity-manager/releases), or [run the current source](#build-from-source). Packages target ARM64 and x86-64.

| Platform | Installation |
| --- | --- |
| **macOS** | Install with Homebrew Cask (below), or open the `.dmg` for Apple silicon or Intel and drag Activity Manager to Applications. |
| **Linux** | Install the `.deb` or `.rpm` with your package manager. For the portable `.tar.gz`, extract it and run `./activity-manager`. The included `./install.sh` adds a desktop entry under `~/.local`. |
| **Windows 10 and 11** | Extract the `.zip` and launch `Activity Manager.exe`. |

### Homebrew (macOS)

```bash
brew tap ariqpradipa/activity-manager https://github.com/ariqpradipa/activity-manager
# Homebrew 7+ requires trusting third-party taps once before installing:
brew trust --tap ariqpradipa/activity-manager
brew install --cask ariqpradipa/activity-manager/activity-manager
```

> **macOS Gatekeeper note:** Pre-built releases are currently ad-hoc signed rather than Apple-notarized, so macOS will ask you to allow the app once on first launch under **System Settings → Privacy & Security → Open Anyway**. Every release includes `SHA256SUMS.txt` and GitHub SLSA build provenance attestations (`gh attestation verify Activity-Manager-<ver>-macos-arm64.dmg --owner ariqpradipa`), or you can [build locally from source](#build-from-source) with `./scripts/bundle-app.sh` (locally compiled apps do not trigger Gatekeeper).

### Nix Flake (NixOS, Linux & macOS)

```bash
# Run directly (builds from source on Linux; uses pre-built .app on macOS)
nix run github:ariqpradipa/activity-manager

# Or install the pre-built release package into your profile
nix profile install github:ariqpradipa/activity-manager#activity-manager-bin
```

To add Activity Manager to a NixOS, Home Manager or `nix-darwin` configuration, include `inputs.activity-manager.url = "github:ariqpradipa/activity-manager";` and use `inputs.activity-manager.packages.${pkgs.stdenv.hostPlatform.system}.default` (or `overlays.default`). A Rust + GPUI development shell is available via `nix develop`.

### Three ways to investigate

- **Which app is using the most memory?** Open **Processes**, choose **Grouped** and click **Memory**. Expand an app to see its helpers. **Flat** lists individual processes and **Tree** follows parent and child processes.
- **What changed when the machine slowed down?** Click a chart above the process list to open its history in **Performance**. Check individual CPU cores, memory pressure, storage, network interfaces or power and temperature readings.
- **What’s listening on port 3000?** Open **Ports & Sockets**, choose **Listening** and search for `3000`. Click a result to inspect its process. Switch to **Established** to see active connections.

Click **Live** to pause sampling while you read a busy table. Click the clock to sample every 0.5, 1, 2 or 5 seconds. Drag a column divider to resize it or double-click to fit the contents. Activity Manager remembers the appearance, refresh interval, process view, sort order, inspector visibility and column widths.

## Screenshots

These screenshots show live readings on Linux and macOS. Select one to open it at full resolution.

| Processes · Wayland | Inspector · X11 |
| :---: | :---: |
| [![Light process list with live resource charts and sortable columns](docs/screenshots/processes-linux-wayland.png)](docs/screenshots/processes-linux-wayland.png) | [![Dark process table beside the selected process’s CPU history, memory footprint and resource details](docs/screenshots/inspector-linux-x11.png)](docs/screenshots/inspector-linux-x11.png) |
| **CPU detail · macOS** | **Ports & Sockets · macOS** |
| [![CPU history and utilization for each efficiency and performance core](docs/screenshots/cpu-macos.png)](docs/screenshots/cpu-macos.png) | [![Listening TCP and UDP sockets filtered to the loopback address 127.0.0.1](docs/screenshots/ports-macos.png)](docs/screenshots/ports-macos.png) |

## Search processes

Press `/` to search by name, PID, user, executable path or command line. Search also matches descriptions in the built-in process glossary. Separate terms with spaces to require every condition.

| Try | Find |
| --- | --- |
| `chrome mem>500m` | Chrome matches using at least 500 MiB of memory |
| `kind:app cpu>10` | Apps using at least 10% CPU |
| `user:root disk>1m` | Processes owned by root doing at least 1 MiB/s of disk I/O |
| `net>10k` | Processes transferring at least 10 KiB/s |
| `nettotal>50m` | Processes with at least 50 MiB of cumulative network traffic |
| `pid:123` | PIDs starting with `123` |
| `arch:x86_64 is:windowed` | x86-64 processes with a window |
| `kind:bg state:paused` | Suspended background processes |
| `is:restricted` | Processes with limited access |

Size suffixes `k`, `m` and `g` use powers of 1024. Both `>` and `>=` include the threshold. **Ports & Sockets** has a separate search for a port, address, protocol, process name or PID.

## Keyboard shortcuts

| Action | macOS | Linux and Windows |
| --- | --- | --- |
| Focus search | `⌘F` or `/` | `Ctrl+F` or `/` |
| Select a process | `↑` / `↓` | `↑` / `↓` |
| Open Inspector | `Enter` | `Enter` |
| Toggle Inspector | `⌘I` | `Ctrl+I` |
| Expand or collapse a group or branch | `Space` | `Space` |
| Flat, Grouped, Tree | `⌘1` / `⌘2` / `⌘3` | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` |
| Processes, Performance, Ports & Sockets | `⌘⇧1` / `⌘⇧2` / `⌘⇧3` | `Alt+1` / `Alt+2` / `Alt+3` |
| Pause or resume sampling | `⌘P` | `Ctrl+P` |
| Refresh now | `⌘R` | `Ctrl+R` or `F5` |
| Cycle Auto, Dark and Light | `⌘⇧T` | `Ctrl+Shift+T` |
| Request quit or end task | `⌘⌫` | `Delete` or `Ctrl+Backspace` |
| Request force quit | `⌘⇧⌫` | `Shift+Delete` |
| Clear search or dismiss a confirmation | `Esc` | `Esc` |

## Platform differences

Activity Manager uses the host OS’s process and hardware APIs. Available readings depend on permissions, drivers and hardware. Protected processes can still appear in the table even when their details or controls are unavailable.

- **macOS** shows Apple silicon core types and identifies translated processes on supported Macs. Per-process traffic comes from `nettop`.
- **Linux** supports Wayland and X11. GPU readings come from DRM or NVIDIA’s NVML library when available.
- **Windows** shows handles, nonpaged pool memory and page file estimates. Per-process network counters can require Administrator privileges.

The inspector can show command arguments, environment variables, files, sockets and process ancestry where the OS exposes them. Check for sensitive values before sharing screenshots. Ending a process requires confirmation and can discard unsaved work.

## Build from source

Use stable Rust 1.100 or later and the native build tools for your platform. The [Cargo manifest](Cargo.toml) lists GPUI 0.3.0 and the dependencies for each OS.

```sh
git clone https://github.com/ariqpradipa/activity-manager.git
cd activity-manager
```

### macOS

Install Xcode. If the Metal compiler is missing, run `xcodebuild -downloadComponent MetalToolchain`. To build and open the application bundle, run the following commands.

```sh
./scripts/bundle-app.sh
open "target/release/Activity Manager.app"
```

### Linux

Install the development libraries for your distribution, then run `cargo run --release --locked` from a Wayland or X11 session.

```sh
# Debian and Ubuntu
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libxcb1-dev libx11-dev libfontconfig1-dev libfreetype-dev libvulkan-dev

# Fedora, RHEL, Rocky and AlmaLinux
sudo dnf install gcc gcc-c++ pkg-config wayland-devel libxkbcommon-devel libxkbcommon-x11-devel \
  libxcb-devel libX11-devel fontconfig-devel freetype-devel vulkan-loader-devel

# Arch and Manjaro
sudo pacman -S base-devel pkgconf wayland libxkbcommon libxkbcommon-x11 libxcb \
  libx11 fontconfig freetype2 vulkan-icd-loader
```

### Windows

Install Visual Studio Build Tools with **Desktop development with C++** and the Windows SDK. Use the Rust MSVC toolchain for your processor and run the app from PowerShell.

```powershell
cargo run --release --locked
```

## Development

The [developer guide](docs/development.md) covers the native backends, test commands, benchmark results, packaging and release process.

Licensed under the [GNU General Public License v3.0](LICENSE) (`GPL-3.0-or-later`). Forks and modified distributions must remain open source under the same license.

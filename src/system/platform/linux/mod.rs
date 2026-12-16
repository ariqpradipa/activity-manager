//! Native Linux telemetry backend powered purely by kernel interfaces
//! (`/proc`, `/sys`, `statvfs`, `AF_NETLINK` `SOCK_DIAG`, and optional `dlopen` NVML).
//!
//! Zero external command dependencies — works identically across Debian, Ubuntu,
//! RHEL, Rocky, Alma, Fedora, Arch, Manjaro, openSUSE, Alpine, Gentoo, and NixOS.

pub mod control;
pub mod cpu;
pub mod disk;
pub mod gpu;
pub mod inspect;
pub mod memory;
pub mod network;
pub mod ports;
pub mod power;
pub mod process;
pub mod process_net;

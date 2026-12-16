//! Native Windows (Win32 / NT / PDH / IP Helper) telemetry backend.
//!
//! Zero PowerShell/WMIC/CLI subprocesses: reads directly from `ntdll.dll`, `kernel32.dll`,
//! `psapi.dll`, `iphlpapi.dll`, `pdh.dll`, `advapi32.dll`, and `user32.dll`.

pub mod control;
pub mod cpu;
pub mod disk;
pub mod ffi;
pub mod gpu;
pub mod inspect;
pub mod memory;
pub mod network;
pub mod ports;
pub mod power;
pub mod process;
pub mod process_net;

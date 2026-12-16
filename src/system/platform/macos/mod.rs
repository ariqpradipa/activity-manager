//! Native macOS (Darwin / Mach / IOKit / CoreGraphics / libproc) telemetry backend.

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

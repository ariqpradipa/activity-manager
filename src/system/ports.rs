//! Cross-platform kernel socket & listening ports scanner facade.

use super::platform::current::ports as backend;
use super::process::ProcessInfo;

#[derive(Clone, Debug)]
pub struct SocketEntry {
    pub pid: u32,
    pub process_name: String,
    pub bundle_name: Option<String>,
    pub protocol: &'static str, // "TCP", "UDP", "UNIX"
    pub family: &'static str,   // "IPv4", "IPv6", "Unix"
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: String,
    pub remote_port: u16,
    pub state: &'static str,
    pub is_listening: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PortsSnapshot {
    pub listening: Vec<SocketEntry>,
    pub connections: Vec<SocketEntry>,
    pub inspected_pids: usize,
    pub restricted_pids: usize,
}

pub fn scan_all_ports(processes: &[ProcessInfo]) -> PortsSnapshot {
    backend::scan_all_ports(processes)
}

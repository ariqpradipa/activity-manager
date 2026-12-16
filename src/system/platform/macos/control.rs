//! Safe macOS process management (`SIGTERM`, `SIGKILL`, `SIGSTOP`, `SIGCONT`, Reveal in Finder)
//! with explicit critical-system-process safety guards and human-friendly permission errors.

use std::process::Command;

use crate::system::control::{ProcessSignal, SafetyTier};

const CRITICAL_DAEMONS: &[&str] = &[
    "kernel_task",
    "launchd",
    "WindowServer",
    "loginwindow",
    "Finder",
    "Dock",
    "SystemUIServer",
    "coreaudiod",
    "opendirectoryd",
    "notifyd",
    "configd",
    "mDNSResponder",
    "securityd",
    "trustd",
    "diskarbitrationd",
    "fseventsd",
    "logd",
    "UserEventAgent",
    "powerd",
    "thermald",
    "thermalmonitord",
    "runningboardd",
    "tccd",
    "cfprefsd",
];

pub fn classify_safety(pid: u32, name: &str, uid: u32) -> SafetyTier {
    if pid <= 1 {
        return SafetyTier::Blocked;
    }
    if pid == std::process::id() {
        return SafetyTier::SelfProcess;
    }
    if CRITICAL_DAEMONS.contains(&name) || uid == 0 {
        return SafetyTier::CriticalSystem;
    }
    SafetyTier::Normal
}

pub fn send_signal(pid: u32, name: &str, signal: ProcessSignal) -> Result<String, String> {
    if pid <= 1 {
        return Err(format!(
            "Blocked: PID {pid} ({name}) is essential to macOS and cannot be signaled."
        ));
    }
    let ipid = i32::try_from(pid).map_err(|_| format!("Invalid PID {pid}"))?;
    let rc = unsafe { libc::kill(ipid, signal.raw_signal()) };
    if rc == 0 {
        Ok(format!("Sent {} to {name} (PID {pid})", signal.label()))
    } else {
        let err = std::io::Error::last_os_error();
        let reason = match err.raw_os_error() {
            Some(libc::EPERM | libc::EACCES) => format!(
                "Permission denied by macOS: {name} (PID {pid}) is owned by another user or protected by System Integrity Protection (SIP)."
            ),
            Some(libc::ESRCH) => format!("{name} (PID {pid}) has already exited."),
            _ => format!("Failed to signal {name} (PID {pid}): {err}"),
        };
        Err(reason)
    }
}

/// Reveals the process binary (or enclosing `.app` bundle) in Finder.
pub fn reveal_in_file_manager(path: &str) -> Result<(), String> {
    // If inside an .app bundle, reveal the .app bundle itself for better macOS UX.
    let target = if let Some(idx) = path.find(".app/Contents/") {
        &path[..idx + 4]
    } else {
        path
    };
    Command::new("/usr/bin/open")
        .arg("-R")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open Finder: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safety_classification_protects_core_processes() {
        assert_eq!(classify_safety(0, "kernel_task", 0), SafetyTier::Blocked);
        assert_eq!(classify_safety(1, "launchd", 0), SafetyTier::Blocked);
        assert_eq!(
            classify_safety(std::process::id(), "activity-manager", 501),
            SafetyTier::SelfProcess
        );
        assert_eq!(
            classify_safety(142, "WindowServer", 88),
            SafetyTier::CriticalSystem
        );
        assert_eq!(classify_safety(55000, "node", 501), SafetyTier::Normal);
    }

    #[test]
    fn refuses_to_signal_pid_0_or_1() {
        assert!(send_signal(0, "kernel_task", ProcessSignal::Terminate).is_err());
        assert!(send_signal(1, "launchd", ProcessSignal::ForceQuit).is_err());
    }
}

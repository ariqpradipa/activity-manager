//! Safe Linux process management (`SIGTERM`, `SIGKILL`, `SIGSTOP`, `SIGCONT`, xdg-open)
//! with critical-daemon protection and clear Linux permission diagnostics.

use std::path::Path;
use std::process::Command;

use crate::system::control::{ProcessSignal, SafetyTier};

const CRITICAL_DAEMONS: &[&str] = &[
    "systemd",
    "init",
    "kthreadd",
    "dbus-daemon",
    "dbus-broker",
    "systemd-journald",
    "systemd-udevd",
    "systemd-logind",
    "systemd-resolved",
    "NetworkManager",
    "Xorg",
    "Xwayland",
    "gnome-shell",
    "kwin_wayland",
    "kwin_x11",
    "sway",
    "Hyprland",
    "mutter",
    "wayfire",
    "pipewire",
    "wireplumber",
    "pulseaudio",
    "polkitd",
    "sshd",
    "sddm",
    "gdm",
    "gdm3",
    "lightdm",
    "containerd",
    "dockerd",
];

pub fn classify_safety(pid: u32, name: &str, uid: u32) -> SafetyTier {
    if pid <= 2 {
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
    if pid <= 2 {
        return Err(format!(
            "Blocked: PID {pid} ({name}) is essential to Linux and cannot be signaled."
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
                "Permission denied by Linux: {name} (PID {pid}) is owned by another user or requires elevated privileges."
            ),
            Some(libc::ESRCH) => format!("{name} (PID {pid}) has already exited."),
            _ => format!("Failed to signal {name} (PID {pid}): {err}"),
        };
        Err(reason)
    }
}

/// Opens the containing folder of the binary in the user's desktop file manager via `xdg-open`.
pub fn reveal_in_file_manager(path: &str) -> Result<(), String> {
    let target = Path::new(path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new(path));
    Command::new("xdg-open")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not launch file manager via xdg-open: {e}"))
}

//! OS-specific native telemetry backends.
//!
//! Only the backend matching the current compilation target is compiled and linked,
//! giving zero-cost static dispatch and zero cross-platform dependency bloat.

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos as current;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub use linux as current;

#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
pub use windows as current;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
compile_error!("Activity Manager currently supports macOS, Linux, and Windows targets.");

/// Static platform-native UI metadata and capability hints so views stay tidy and
/// avoid scattering `#[cfg(target_os = "...")]` branches throughout presentation code.
#[derive(Clone, Copy, Debug)]
pub struct PlatformMeta {
    pub os_name: &'static str,
    pub file_manager_name: &'static str,
    pub reveal_action_label: &'static str,
    pub revealed_toast_label: &'static str,
    pub security_tag_label: &'static str,
    pub security_boundary_summary: &'static str,
    pub power_source_label: &'static str,
    pub battery_source_label: &'static str,
    pub net_source_label: &'static str,
    pub net_loading_label: &'static str,
    pub shortcut_mod: &'static str,
    pub search_shortcut_hint: &'static str,
    pub footer_shortcuts_hint: &'static str,
    pub open_resource_label: &'static str,
    pub kernel_memory_label: &'static str,
    pub system_font_family: &'static str,
    pub supports_rosetta: bool,
    pub supports_unix_signals: bool,
}

#[cfg(target_os = "macos")]
pub const PLATFORM_META: PlatformMeta = PlatformMeta {
    os_name: "macOS",
    file_manager_name: "Finder",
    reveal_action_label: "Reveal in Finder",
    revealed_toast_label: "Revealed in Finder",
    security_tag_label: "SIP / Protected",
    security_boundary_summary: "system/root processes protected by macOS privilege boundaries",
    power_source_label: "Reported natively by macOS IOKit Power Management",
    battery_source_label: "Apple Smart Battery",
    net_source_label: "macOS nettop stream",
    net_loading_label: "Collecting per-process network usage from macOS nettop…",
    shortcut_mod: "⌘",
    search_shortcut_hint: "⌘F",
    footer_shortcuts_hint: "⌘F Search · ↑↓ Select · Space Expand · ⌘1/2/3 View · ⌘I Inspector · ⌘⌫ Quit · ⌘P Pause",
    open_resource_label: "Open Files",
    kernel_memory_label: "Wired",
    system_font_family: ".SystemUIFont",
    supports_rosetta: true,
    supports_unix_signals: true,
};

#[cfg(target_os = "linux")]
pub const PLATFORM_META: PlatformMeta = PlatformMeta {
    os_name: "Linux",
    file_manager_name: "File Manager",
    reveal_action_label: "Open Containing Folder",
    revealed_toast_label: "Opened in File Manager",
    security_tag_label: "Protected / Root",
    security_boundary_summary: "root or ptrace-restricted processes protected by Linux permissions",
    power_source_label: "Reported natively via Linux sysfs & hwmon",
    battery_source_label: "System Battery (sysfs)",
    net_source_label: "Linux kernel sock_diag (TCP)",
    net_loading_label: "Collecting per-process TCP throughput via Linux netlink sock_diag…",
    shortcut_mod: "Ctrl+",
    search_shortcut_hint: "Ctrl+F",
    footer_shortcuts_hint: "Ctrl+F Search · ↑↓ Select · Space Expand · Ctrl+1/2/3 View · Ctrl+I Inspector · Del Quit · Ctrl+P Pause",
    open_resource_label: "Open Files",
    kernel_memory_label: "Kernel",
    system_font_family: "sans-serif",
    supports_rosetta: false,
    supports_unix_signals: true,
};

#[cfg(target_os = "windows")]
pub const PLATFORM_META: PlatformMeta = PlatformMeta {
    os_name: "Windows",
    file_manager_name: "Explorer",
    reveal_action_label: "Show in Explorer",
    revealed_toast_label: "Revealed in File Explorer",
    security_tag_label: "Protected / System",
    security_boundary_summary: "elevated or Protected Process Light (PPL) services restricted by Windows security",
    power_source_label: "Reported natively via Windows Power Management",
    battery_source_label: "System Battery",
    net_source_label: "Windows IP Helper (TCP EStats)",
    net_loading_label: "Per-process network byte counters require Administrator elevation on Windows",
    shortcut_mod: "Ctrl+",
    search_shortcut_hint: "Ctrl+F",
    footer_shortcuts_hint: "Ctrl+F Search · ↑↓ Select · Space Expand · Ctrl+1/2/3 View · Ctrl+I Inspector · Del End Task · Ctrl+P Pause",
    open_resource_label: "Handles",
    kernel_memory_label: "Nonpaged Pool",
    system_font_family: "Segoe UI",
    supports_rosetta: false,
    supports_unix_signals: false,
};

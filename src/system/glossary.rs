//! Curated macOS process glossary explaining cryptic system daemons, Apple services,
//! XPC helpers, and popular developer tools in plain English.

#[derive(Clone, Copy, Debug)]
pub struct GlossaryEntry {
    pub label: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
}

pub fn lookup(process_name: &str) -> Option<GlossaryEntry> {
    // Strip common suffixes or exact match first
    if let Some(entry) = exact_lookup(process_name) {
        return Some(entry);
    }
    let lower = process_name.to_ascii_lowercase();
    if lower.starts_with("com.apple.webkit.") {
        return Some(GlossaryEntry {
            label: "WebKit Engine",
            category: "Browser / Web",
            summary: "Sandboxed Safari/WebKit helper rendering web content, networking, or GPU compositing.",
        });
    }
    if lower.contains("chrome helper") || lower.contains("chromium helper") {
        return Some(GlossaryEntry {
            label: "Chromium Helper",
            category: "Browser / Web",
            summary: "Sandboxed Chromium process handling a tab renderer, GPU acceleration, extension, or network stack.",
        });
    }
    if lower.contains("electron helper") || lower.contains("code helper") {
        return Some(GlossaryEntry {
            label: "Electron Helper",
            category: "Application",
            summary: "Sandboxed helper process for an Electron desktop application (renderer, GPU, or plugin host).",
        });
    }
    if lower.starts_with("mdworker") {
        return Some(GlossaryEntry {
            label: "Spotlight Worker",
            category: "Indexing",
            summary: "Extracts text and metadata from files so Spotlight search stays up to date.",
        });
    }
    if lower.starts_with("mtlcompiler") {
        return Some(GlossaryEntry {
            label: "Metal Shader Compiler",
            category: "Graphics",
            summary: "Compiles Metal GPU shaders on demand for apps and games.",
        });
    }
    None
}

fn exact_lookup(name: &str) -> Option<GlossaryEntry> {
    let e = match name {
        "kernel_task" => GlossaryEntry {
            label: "macOS Kernel",
            category: "Core OS",
            summary: "The Darwin XNU kernel managing memory, hardware drivers, scheduling, and thermal protection. High CPU can indicate thermal throttling or heavy I/O.",
        },
        "launchd" => GlossaryEntry {
            label: "System Service Manager",
            category: "Core OS",
            summary: "PID 1 root process that starts, supervises, and restarts every macOS daemon, agent, and app.",
        },
        "WindowServer" => GlossaryEntry {
            label: "Display Compositor",
            category: "Graphics",
            summary: "Composites every window, shadow, animation, and display frame on your Mac via Metal.",
        },
        "loginwindow" => GlossaryEntry {
            label: "Login Session Manager",
            category: "Core OS",
            summary: "Manages your macOS login session, screen lock, Fast User Switching, and Force Quit dialog.",
        },
        "Finder" => GlossaryEntry {
            label: "Finder",
            category: "Desktop",
            summary: "macOS desktop environment, file browser, and volume manager.",
        },
        "Dock" => GlossaryEntry {
            label: "Dock & Mission Control",
            category: "Desktop",
            summary: "Runs the macOS Dock, Mission Control, Exposé, Stage Manager, and wallpaper transitions.",
        },
        "SystemUIServer" => GlossaryEntry {
            label: "Menu Bar Host",
            category: "Desktop",
            summary: "Hosts built-in macOS menu bar items and system UI overlays.",
        },
        "ControlCenter" => GlossaryEntry {
            label: "Control Center",
            category: "Desktop",
            summary: "Manages the macOS Control Center panel and status bar modules (Wi-Fi, Sound, Focus).",
        },
        "NotificationCenter" => GlossaryEntry {
            label: "Notification Center",
            category: "Desktop",
            summary: "Displays banners, alerts, and desktop widgets.",
        },
        "Spotlight" => GlossaryEntry {
            label: "Spotlight Search UI",
            category: "Desktop",
            summary: "System-wide search interface (Command+Space).",
        },
        "mds" => GlossaryEntry {
            label: "Spotlight Metadata Server",
            category: "Indexing",
            summary: "Coordinates Spotlight indexing and search queries across mounted volumes.",
        },
        "mds_stores" => GlossaryEntry {
            label: "Spotlight Index Store",
            category: "Indexing",
            summary: "Maintains the on-disk Spotlight search index database. Spikes briefly after large file updates.",
        },
        "oahd" | "oahd-helper" => GlossaryEntry {
            label: "Rosetta 2 Translator",
            category: "Compatibility",
            summary: "Translates Intel x86_64 binaries to run natively on Apple Silicon.",
        },
        "coreaudiod" => GlossaryEntry {
            label: "Core Audio Daemon",
            category: "Audio",
            summary: "Handles all system audio routing, mixing, microphones, and Bluetooth/USB audio devices.",
        },
        "CoreAudio" | "audiomxd" => GlossaryEntry {
            label: "Audio Session Manager",
            category: "Audio",
            summary: "Coordinates audio routing and media playback sessions.",
        },
        "bluetoothd" => GlossaryEntry {
            label: "Bluetooth Daemon",
            category: "Hardware",
            summary: "Manages Bluetooth radios, AirPods, keyboards, mice, and BLE peripherals.",
        },
        "airportd" | "WiFiAgent" => GlossaryEntry {
            label: "Wi-Fi Daemon",
            category: "Networking",
            summary: "Manages Wi-Fi scanning, network association, and roaming.",
        },
        "mDNSResponder" | "mDNSResponderHelper" => GlossaryEntry {
            label: "DNS & Bonjour Resolver",
            category: "Networking",
            summary: "Resolves domain names (DNS) and discovers local Bonjour/mDNS devices and printers.",
        },
        "configd" => GlossaryEntry {
            label: "System Configuration Daemon",
            category: "Networking",
            summary: "Monitors network interfaces, DHCP/IP changes, proxies, and system configuration state.",
        },
        "netbiosd" => GlossaryEntry {
            label: "SMB / NetBIOS Service",
            category: "Networking",
            summary: "Discovers Windows/SMB file shares on the local network.",
        },
        "nsurlsessiond" => GlossaryEntry {
            label: "Background Transfers Daemon",
            category: "Networking",
            summary: "Performs background HTTP/HTTPS downloads and uploads for macOS, iCloud, and apps.",
        },
        "bird" => GlossaryEntry {
            label: "iCloud Drive Sync",
            category: "iCloud",
            summary: "Synchronizes Desktop, Documents, and app files with iCloud Drive.",
        },
        "cloudd" => GlossaryEntry {
            label: "CloudKit Daemon",
            category: "iCloud",
            summary: "Synchronizes app databases and settings via Apple CloudKit.",
        },
        "fileproviderd" => GlossaryEntry {
            label: "Cloud File Provider",
            category: "Storage",
            summary: "Integrates cloud drives (iCloud Drive, Dropbox, OneDrive, Google Drive) with Finder.",
        },
        "photolibraryd" => GlossaryEntry {
            label: "Photos Library Daemon",
            category: "Media",
            summary: "Manages the Apple Photos library and iCloud Photos sync.",
        },
        "photoanalysisd" => GlossaryEntry {
            label: "Photos Vision Analysis",
            category: "Media",
            summary: "Runs on-device machine learning to index faces, objects, scenes, and Memories in Photos.",
        },
        "mediaanalysisd" => GlossaryEntry {
            label: "Media Intelligence Daemon",
            category: "Media",
            summary: "Analyzes photos and videos for Live Text, Visual Look Up, and Spotlight search.",
        },
        "backupd" | "backupd-helper" => GlossaryEntry {
            label: "Time Machine Backup",
            category: "Backup",
            summary: "Performs local APFS snapshots and Time Machine backups.",
        },
        "fseventsd" => GlossaryEntry {
            label: "File System Events Daemon",
            category: "Core OS",
            summary: "Records file system changes for Time Machine, Spotlight, IDEs, and file watchers.",
        },
        "diskarbitrationd" => GlossaryEntry {
            label: "Disk Arbitration Daemon",
            category: "Storage",
            summary: "Handles mounting, unmounting, and ejecting internal and external storage volumes.",
        },
        "apfsd" => GlossaryEntry {
            label: "APFS Daemon",
            category: "Storage",
            summary: "Manages Apple File System volumes, snapshots, and disk encryption.",
        },
        "logd" => GlossaryEntry {
            label: "Unified Logging Daemon",
            category: "Core OS",
            summary: "Collects and compresses structured system and application logs (Console.app).",
        },
        "notifyd" => GlossaryEntry {
            label: "Darwin Notification Server",
            category: "Core OS",
            summary: "Delivers lightweight inter-process notifications across macOS services.",
        },
        "distnoted" => GlossaryEntry {
            label: "Distributed Notifications",
            category: "Core OS",
            summary: "Broadcasts NSDistributedNotification events between apps (e.g., Dark Mode toggles).",
        },
        "cfprefsd" => GlossaryEntry {
            label: "Preferences Daemon",
            category: "Core OS",
            summary: "Caches and persists application and system preference `.plist` files.",
        },
        "opendirectoryd" => GlossaryEntry {
            label: "Directory Services",
            category: "Security",
            summary: "Handles user accounts, authentication, groups, and directory lookups.",
        },
        "securityd" | "secd" => GlossaryEntry {
            label: "Keychain & Security Daemon",
            category: "Security",
            summary: "Manages macOS Keychain, cryptographic keys, code signatures, and authorization.",
        },
        "trustd" => GlossaryEntry {
            label: "Certificate Trust Evaluator",
            category: "Security",
            summary: "Verifies TLS/SSL certificates, code-signing chains, and OCSP/revocation checks.",
        },
        "syspolicyd" => GlossaryEntry {
            label: "Gatekeeper Policy Daemon",
            category: "Security",
            summary: "Verifies notarization and malware checks when launching newly downloaded apps.",
        },
        "endpointsecurityd" => GlossaryEntry {
            label: "Endpoint Security Daemon",
            category: "Security",
            summary: "Coordinates macOS Endpoint Security extensions (antivirus, EDR, audit tools).",
        },
        "tccd" => GlossaryEntry {
            label: "Privacy Permissions (TCC)",
            category: "Security",
            summary: "Enforces Camera, Microphone, Screen Recording, and Full Disk Access permissions.",
        },
        "coreduetd" | "duetexpertd" => GlossaryEntry {
            label: "Activity & Energy Scheduler",
            category: "Power",
            summary: "Schedules background tasks during idle/charging windows and powers Siri suggestions.",
        },
        "powerd" => GlossaryEntry {
            label: "Power Management Daemon",
            category: "Power",
            summary: "Controls sleep/wake assertions, battery alerts, lid events, and Power Nap.",
        },
        "thermald" | "thermalmonitord" => GlossaryEntry {
            label: "Thermal Monitor",
            category: "Power",
            summary: "Monitors hardware temperature sensors and coordinates fan speed and thermal protection.",
        },
        "UserEventAgent" => GlossaryEntry {
            label: "User Event Agent",
            category: "Core OS",
            summary: "Loads background system plugins reacting to hardware, network, and power events.",
        },
        "rapportd" => GlossaryEntry {
            label: "Continuity & Handoff",
            category: "Continuity",
            summary: "Powers Universal Clipboard, Handoff, AirDrop discovery, and Apple Watch unlock.",
        },
        "sharingd" => GlossaryEntry {
            label: "AirDrop & Sharing Daemon",
            category: "Continuity",
            summary: "Handles AirDrop, Shared Computers, Handoff, and Instant Hotspot.",
        },
        "ecosystemd" => GlossaryEntry {
            label: "Apple Ecosystem Continuity",
            category: "Continuity",
            summary: "Coordinates cross-device Continuity features between your Mac, iPhone, and iPad.",
        },
        "UniversalControl" => GlossaryEntry {
            label: "Universal Control",
            category: "Continuity",
            summary: "Shares your keyboard and pointer seamlessly with nearby Macs and iPads.",
        },
        "Siri" | "assistantd" | "siriactionsd" | "corespeechd" => GlossaryEntry {
            label: "Siri & Voice Services",
            category: "Apple Services",
            summary: "Processes Siri voice recognition, dictation, and App Shortcuts.",
        },
        "biometrickitd" => GlossaryEntry {
            label: "Touch ID Daemon",
            category: "Security",
            summary: "Communicates with the Secure Enclave for Touch ID fingerprint authentication.",
        },
        "runningboardd" => GlossaryEntry {
            label: "App Lifecycle Manager",
            category: "Core OS",
            summary: "Manages App Nap, background resource assertions, and app suspension.",
        },
        "lsd" => GlossaryEntry {
            label: "Launch Services Daemon",
            category: "Core OS",
            summary: "Tracks installed apps, file type associations, and URL scheme handlers.",
        },
        "iconservicesagent" | "iconservicesd" => GlossaryEntry {
            label: "Icon Cache Service",
            category: "Desktop",
            summary: "Renders and caches application and document icons for Finder and Dock.",
        },
        "fontd" => GlossaryEntry {
            label: "Font Registration Server",
            category: "Desktop",
            summary: "Provides installed system and user fonts to apps via CoreText.",
        },
        "CoreServicesUIAgent" => GlossaryEntry {
            label: "Core Services UI",
            category: "Desktop",
            summary: "Displays system dialogs such as quarantine prompts and app verification alerts.",
        },
        "softwareupdated" => GlossaryEntry {
            label: "macOS Software Update",
            category: "Updates",
            summary: "Checks for and downloads macOS and security updates.",
        },
        "XProtect" | "XProtectRemediator" | "MRT" => GlossaryEntry {
            label: "Apple XProtect",
            category: "Security",
            summary: "Built-in macOS anti-malware scanner and remediation engine.",
        },
        "SourceKitService" | "sourcekit-lsp" => GlossaryEntry {
            label: "Swift Language Server",
            category: "Developer",
            summary: "Provides indexing, autocomplete, and diagnostics for Swift code.",
        },
        "rust-analyzer" => GlossaryEntry {
            label: "Rust Language Server",
            category: "Developer",
            summary: "Indexes Rust crates and provides real-time IDE code intelligence.",
        },
        "rustc" | "cargo" => GlossaryEntry {
            label: "Rust Compiler Toolchain",
            category: "Developer",
            summary: "Compiles and links Rust packages.",
        },
        "clang" | "clangd" | "swift-frontend" | "ld" => GlossaryEntry {
            label: "Native Compiler / Linker",
            category: "Developer",
            summary: "Compiles or links C/C++/Objective-C/Swift native binaries.",
        },
        "node" | "bun" | "deno" => GlossaryEntry {
            label: "JavaScript Runtime",
            category: "Developer",
            summary: "Executes JavaScript/TypeScript tooling, dev servers, or language servers.",
        },
        "python3" | "Python" => GlossaryEntry {
            label: "Python Interpreter",
            category: "Developer",
            summary: "Runs Python scripts, ML workloads, or developer tools.",
        },
        "dockerd"
        | "com.docker.backend"
        | "com.docker.virtualization"
        | "OrbStack"
        | "orbstack-helper"
        | "limactl" => GlossaryEntry {
            label: "Container / Linux VM Engine",
            category: "Virtualization",
            summary: "Runs Linux virtual machines and Docker containers on macOS.",
        },
        "Virtualization" | "com.apple.Virtualization.VirtualMachine" => GlossaryEntry {
            label: "Apple Virtualization VM",
            category: "Virtualization",
            summary: "Runs a hardware-accelerated macOS or Linux virtual machine.",
        },
        "Activity Manager" | "activity-manager" | "activity-manager.exe" => GlossaryEntry {
            label: "Activity Manager",
            category: "System Monitor",
            summary: "This application — native cross-platform Rust + GPUI system monitor.",
        },

        // --- Linux core daemons, compositors & system services ---
        "systemd" | "init" => GlossaryEntry {
            label: "Linux Init / Service Manager",
            category: "Core OS",
            summary: "PID 1 system and service manager responsible for booting Linux, supervising services, and managing user sessions.",
        },
        "kthreadd" => GlossaryEntry {
            label: "Linux Kernel Thread Daemon",
            category: "Core OS",
            summary: "PID 2 kernel thread that spawns and manages all kernel worker threads.",
        },
        "systemd-journald" => GlossaryEntry {
            label: "Systemd Journal Logger",
            category: "Core OS",
            summary: "Collects and indexes structured kernel, boot, and system service logs.",
        },
        "systemd-udevd" => GlossaryEntry {
            label: "Linux Device Manager (udev)",
            category: "Core OS",
            summary: "Manages dynamic `/dev` device nodes and hardware hotplug events.",
        },
        "systemd-logind" => GlossaryEntry {
            label: "Login & Session Manager",
            category: "Core OS",
            summary: "Tracks user login sessions, seat hardware access, power buttons, and sleep inhibition.",
        },
        "systemd-resolved" => GlossaryEntry {
            label: "Systemd DNS Resolver",
            category: "Network",
            summary: "Provides local DNS caching, DNSSEC validation, and mDNS/LLMNR resolution.",
        },
        "dbus-daemon" | "dbus-broker" => GlossaryEntry {
            label: "D-Bus Message Broker",
            category: "Core OS",
            summary: "Inter-process communication bus connecting desktop apps, portals, and Linux system services.",
        },
        "NetworkManager" => GlossaryEntry {
            label: "Linux NetworkManager",
            category: "Network",
            summary: "Manages Ethernet, Wi-Fi, VPN, and mobile broadband connections automatically.",
        },
        "gnome-shell" | "mutter" => GlossaryEntry {
            label: "GNOME Desktop Compositor",
            category: "Graphics",
            summary: "Renders the GNOME desktop shell, Wayland/X11 windows, overview, and extensions.",
        },
        "kwin_wayland" | "kwin_x11" | "plasmashell" => GlossaryEntry {
            label: "KDE Plasma Compositor / Shell",
            category: "Graphics",
            summary: "Renders KDE Plasma desktop windows, panels, effects, and Wayland/X11 surfaces.",
        },
        "Xorg" | "Xwayland" => GlossaryEntry {
            label: "X11 Display Server",
            category: "Graphics",
            summary: "Provides X11 display rendering and compatibility for X11 applications.",
        },
        "sway" | "Hyprland" | "wayfire" | "cosmic-comp" => GlossaryEntry {
            label: "Wayland Compositor",
            category: "Graphics",
            summary: "Native Wayland window manager and GPU compositor.",
        },
        "pipewire" | "wireplumber" | "pipewire-pulse" | "pulseaudio" => GlossaryEntry {
            label: "Linux Audio / Media Server",
            category: "Audio & Media",
            summary: "Routes low-latency audio and video streams between apps and hardware devices.",
        },
        "polkitd" => GlossaryEntry {
            label: "PolicyKit Authorization",
            category: "Security",
            summary: "Controls privileged system-wide actions for unprivileged desktop applications.",
        },
        "udisksd" => GlossaryEntry {
            label: "Disk & Mount Service",
            category: "Storage",
            summary: "Monitors storage devices and handles safe mounting/unmounting of removable media.",
        },
        "sshd" => GlossaryEntry {
            label: "OpenSSH Server",
            category: "Network",
            summary: "Accepts encrypted remote SSH shell and SFTP connections.",
        },
        "containerd" | "podman" => GlossaryEntry {
            label: "Container Runtime",
            category: "Virtualization",
            summary: "Manages OCI container images, lifecycles, and namespaces.",
        },
        "xdg-desktop-portal" | "xdg-desktop-portal-gtk" | "xdg-desktop-portal-kde" => {
            GlossaryEntry {
                label: "Desktop Sandbox Portal",
                category: "Desktop",
                summary: "Provides sandboxed apps (Flatpak/Snap) secure access to file pickers, screenshots, and themes.",
            }
        }

        // --- Windows core services & desktop components ---
        "System" => GlossaryEntry {
            label: "Windows NT Kernel",
            category: "Core OS",
            summary: "PID 4 kernel-mode system process hosting Windows kernel threads and device drivers.",
        },
        "System Idle Process" => GlossaryEntry {
            label: "CPU Idle Time Placeholder",
            category: "Core OS",
            summary: "PID 0 placeholder representing unused CPU capacity across processor cores.",
        },
        "Registry" => GlossaryEntry {
            label: "Windows Registry Store",
            category: "Core OS",
            summary: "Minimal kernel process holding Windows Registry hive memory pages.",
        },
        "Memory Compression" => GlossaryEntry {
            label: "Windows Memory Compression",
            category: "Core OS",
            summary: "Stores compressed RAM pages in memory to avoid slower disk paging.",
        },
        "smss.exe" => GlossaryEntry {
            label: "Session Manager Subsystem",
            category: "Core OS",
            summary: "First user-mode Windows process; initializes sessions, environment variables, and Win32 subsystems.",
        },
        "csrss.exe" => GlossaryEntry {
            label: "Client Server Runtime",
            category: "Core OS",
            summary: "Essential Windows user-mode subsystem process; terminating it causes a system stop error.",
        },
        "wininit.exe" | "winlogon.exe" => GlossaryEntry {
            label: "Windows Startup / Logon",
            category: "Core OS",
            summary: "Initializes core background services and manages interactive user sign-in and screen lock.",
        },
        "services.exe" => GlossaryEntry {
            label: "Service Control Manager",
            category: "Core OS",
            summary: "Starts, stops, and coordinates all Windows background system services.",
        },
        "lsass.exe" => GlossaryEntry {
            label: "Local Security Authority",
            category: "Security",
            summary: "Enforces Windows login authentication, security tokens, and credential policies.",
        },
        "svchost.exe" => GlossaryEntry {
            label: "Windows Service Host",
            category: "Core OS",
            summary: "Shared host process that runs one or more DLL-based Windows system services.",
        },
        "dwm.exe" => GlossaryEntry {
            label: "Desktop Window Manager",
            category: "Graphics",
            summary: "GPU-accelerated Windows compositor rendering windows, Mica/Acrylic blur, and animations.",
        },
        "explorer.exe" => GlossaryEntry {
            label: "Windows Explorer Shell",
            category: "Desktop",
            summary: "Provides the Windows desktop, taskbar, Start menu, and File Explorer windows.",
        },
        "MsMpEng.exe" => GlossaryEntry {
            label: "Microsoft Defender Antivirus",
            category: "Security",
            summary: "Built-in Windows real-time malware protection and scanning engine.",
        },
        "SearchIndexer.exe" => GlossaryEntry {
            label: "Windows Search Indexer",
            category: "Indexing",
            summary: "Indexes local files, emails, and settings for instant Windows Search results.",
        },
        "RuntimeBroker.exe" => GlossaryEntry {
            label: "App Permission Broker",
            category: "Desktop",
            summary: "Mediates camera, location, and file permissions for Microsoft Store / UWP apps.",
        },
        "audiodg.exe" => GlossaryEntry {
            label: "Windows Audio Graph",
            category: "Audio & Media",
            summary: "Isolated Windows audio engine processing DSP effects and audio streams.",
        },
        "WmiPrvSE.exe" => GlossaryEntry {
            label: "WMI Provider Host",
            category: "Core OS",
            summary: "Handles Windows Management Instrumentation telemetry and administrative queries.",
        },
        "vmmem" | "VmmemWSL" | "wsl.exe" => GlossaryEntry {
            label: "WSL2 / Hyper-V Virtual Machine",
            category: "Virtualization",
            summary: "Represents CPU and memory consumed by running WSL2 Linux distributions or Hyper-V VMs.",
        },
        "spoolsv.exe" => GlossaryEntry {
            label: "Print Spooler Service",
            category: "Core OS",
            summary: "Manages print queues and communicates with local and network printers.",
        },
        _ => return None,
    };
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_and_pattern_glossary_lookups() {
        assert_eq!(lookup("oahd").unwrap().label, "Rosetta 2 Translator");
        assert_eq!(lookup("WindowServer").unwrap().category, "Graphics");
        assert_eq!(
            lookup("com.apple.WebKit.WebContent").unwrap().label,
            "WebKit Engine"
        );
        assert_eq!(lookup("mdworker_shared").unwrap().label, "Spotlight Worker");
        assert_eq!(
            lookup("Google Chrome Helper (GPU)").unwrap().label,
            "Chromium Helper"
        );
        assert!(lookup("some_custom_unknown_binary_xyz").is_none());
    }
}

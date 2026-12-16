//! Cross-platform safe process management (graceful quit, force quit, suspend/resume,
//! and reveal in OS file manager) with explicit critical-system-process safety guards.

use super::platform::current::control as backend;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessSignal {
    /// Graceful quit (`SIGTERM` on Unix, `WM_CLOSE` / terminate on Windows).
    Terminate,
    /// Immediate termination (`SIGKILL` on Unix, `TerminateProcess` on Windows).
    ForceQuit,
    /// Pause execution (`SIGSTOP` on Unix, `NtSuspendProcess` on Windows).
    Suspend,
    /// Resume execution (`SIGCONT` on Unix, `NtResumeProcess` on Windows).
    Resume,
}

impl ProcessSignal {
    pub fn label(self) -> &'static str {
        #[cfg(unix)]
        {
            match self {
                ProcessSignal::Terminate => "Quit (SIGTERM)",
                ProcessSignal::ForceQuit => "Force Quit (SIGKILL)",
                ProcessSignal::Suspend => "Pause (SIGSTOP)",
                ProcessSignal::Resume => "Resume (SIGCONT)",
            }
        }
        #[cfg(windows)]
        {
            match self {
                ProcessSignal::Terminate => "End Task",
                ProcessSignal::ForceQuit => "Force Terminate",
                ProcessSignal::Suspend => "Suspend",
                ProcessSignal::Resume => "Resume",
            }
        }
    }

    #[cfg(unix)]
    pub fn raw_signal(self) -> libc::c_int {
        match self {
            ProcessSignal::Terminate => libc::SIGTERM,
            ProcessSignal::ForceQuit => libc::SIGKILL,
            ProcessSignal::Suspend => libc::SIGSTOP,
            ProcessSignal::Resume => libc::SIGCONT,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SafetyTier {
    /// Core kernel/init process — signaling blocked to protect the OS.
    Blocked,
    /// Critical OS desktop/system daemon — requires explicit high-visibility warning.
    CriticalSystem,
    /// Current Activity Manager process itself.
    SelfProcess,
    /// Normal user or background process.
    Normal,
}

pub fn classify_safety(pid: u32, name: &str, uid: u32) -> SafetyTier {
    backend::classify_safety(pid, name, uid)
}

pub fn send_signal(pid: u32, name: &str, signal: ProcessSignal) -> Result<String, String> {
    backend::send_signal(pid, name, signal)
}

/// Reveals the executable or its containing directory in the OS file manager
/// (Finder on macOS, File Explorer on Windows, default xdg file manager on Linux).
pub fn reveal_in_file_manager(path: &str) -> Result<(), String> {
    backend::reveal_in_file_manager(path)
}

/// Backwards-compatible alias for [`reveal_in_file_manager`].
pub fn reveal_in_finder(path: &str) -> Result<(), String> {
    reveal_in_file_manager(path)
}

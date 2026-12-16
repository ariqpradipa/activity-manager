//! Lightweight, zero-dependency structured diagnostic logging for Activity Manager.
//!
//! Controlled via `ACTIVITY_MANAGER_LOG=error|warn|info|debug|off` (defaults to `warn`).
//! Emits clean, structured lines to stderr with subsystem tags without adding runtime bloat.

use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Off = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Off => "OFF",
            Level::Error => "ERROR",
            Level::Warn => "WARN",
            Level::Info => "INFO",
            Level::Debug => "DEBUG",
        }
    }
}

fn max_level() -> Level {
    static MAX: OnceLock<Level> = OnceLock::new();
    *MAX.get_or_init(|| {
        let raw = std::env::var("ACTIVITY_MANAGER_LOG").unwrap_or_default();
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "0" => Level::Off,
            "error" => Level::Error,
            "info" => Level::Info,
            "debug" | "trace" => Level::Debug,
            _ => Level::Warn,
        }
    })
}

pub fn log(level: Level, subsystem: &str, message: std::fmt::Arguments<'_>) {
    if level == Level::Off || level > max_level() {
        return;
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    eprintln!(
        "[{secs}][activity-manager][{}][{subsystem}] {message}",
        level.tag()
    );
}

#[macro_export]
macro_rules! diag_warn {
    ($sub:expr, $($arg:tt)+) => {
        $crate::diag::log($crate::diag::Level::Warn, $sub, format_args!($($arg)+))
    };
}

#[macro_export]
macro_rules! diag_info {
    ($sub:expr, $($arg:tt)+) => {
        $crate::diag::log($crate::diag::Level::Info, $sub, format_args!($($arg)+))
    };
}

#[macro_export]
macro_rules! diag_error {
    ($sub:expr, $($arg:tt)+) => {
        $crate::diag::log($crate::diag::Level::Error, $sub, format_args!($($arg)+))
    };
}

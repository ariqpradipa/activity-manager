//! Cross-platform atomic user preferences persistence (`config.toml`).
//!
//! Stores user-selected theme, refresh cadence, process view mode, sort order,
//! inspector state, and custom column widths in the standard OS configuration directory:
//! - macOS: `~/Library/Application Support/Activity Manager/config.toml`
//! - Linux: `$XDG_CONFIG_HOME/activity-manager/config.toml` (or `~/.config/activity-manager/config.toml`)
//! - Windows: `%APPDATA%\Activity Manager\config.toml`
//!
//! Zero external serialization dependencies; writes atomically via temp file + rename.

use std::fs;
use std::path::{Path, PathBuf};

use crate::diag_warn;
use crate::model::view_model::{ProcessViewMode, SortColumn, SortDirection};
use crate::ui::state::{ColumnWidths, RefreshCadence, ResizableColumn};
use crate::ui::theme::ThemePreference;

#[derive(Clone, Copy, Debug)]
pub struct AppConfig {
    pub theme_pref: ThemePreference,
    pub cadence: RefreshCadence,
    pub view_mode: ProcessViewMode,
    pub sort_col: SortColumn,
    pub sort_dir: SortDirection,
    pub inspector_open: bool,
    pub col_widths: ColumnWidths,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme_pref: ThemePreference::System,
            cadence: RefreshCadence::Normal,
            view_mode: ProcessViewMode::Flat,
            sort_col: SortColumn::Cpu,
            sort_dir: SortDirection::Descending,
            inspector_open: false,
            col_widths: ColumnWidths::default(),
        }
    }
}

impl AppConfig {
    /// Returns the OS-standard path for `config.toml`, if a user config directory can be resolved.
    pub fn default_path() -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            let home = std::env::var_os("HOME")?;
            Some(
                PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("Activity Manager")
                    .join("config.toml"),
            )
        }
        #[cfg(target_os = "linux")]
        {
            if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
                && !xdg.is_empty()
            {
                return Some(
                    PathBuf::from(xdg)
                        .join("activity-manager")
                        .join("config.toml"),
                );
            }
            let home = std::env::var_os("HOME")?;
            Some(
                PathBuf::from(home)
                    .join(".config")
                    .join("activity-manager")
                    .join("config.toml"),
            )
        }
        #[cfg(target_os = "windows")]
        {
            let appdata =
                std::env::var_os("APPDATA").or_else(|| std::env::var_os("USERPROFILE"))?;
            Some(
                PathBuf::from(appdata)
                    .join("Activity Manager")
                    .join("config.toml"),
            )
        }
    }

    /// Loads saved settings from disk, cleanly falling back to defaults for missing or invalid keys.
    pub fn load() -> Self {
        let Some(path) = Self::default_path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                diag_warn!("config", "failed to read {}: {e}", path.display());
                Self::default()
            }
        }
    }

    /// Persists settings atomically to the OS-standard config file (temp file + rename).
    pub fn save(&self) {
        let Some(path) = Self::default_path() else {
            return;
        };
        if let Err(e) = self.save_to(&path) {
            diag_warn!("config", "failed to save {}: {e}", path.display());
        }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, self.serialize())?;
        // On Windows `rename` can fail if destination exists, so remove target first when needed.
        #[cfg(windows)]
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        fs::rename(&tmp, path)
    }

    pub fn serialize(&self) -> String {
        let theme = match self.theme_pref {
            ThemePreference::System => "system",
            ThemePreference::Dark => "dark",
            ThemePreference::Light => "light",
        };
        let cadence = match self.cadence {
            RefreshCadence::Fast => "fast",
            RefreshCadence::Normal => "normal",
            RefreshCadence::Relaxed => "relaxed",
            RefreshCadence::Low => "low",
        };
        let view_mode = match self.view_mode {
            ProcessViewMode::Flat => "flat",
            ProcessViewMode::Grouped => "grouped",
            ProcessViewMode::Tree => "tree",
        };
        let sort_col = match self.sort_col {
            SortColumn::Name => "name",
            SortColumn::Pid => "pid",
            SortColumn::Cpu => "cpu",
            SortColumn::Memory => "memory",
            SortColumn::DiskIo => "disk",
            SortColumn::Network => "network",
            SortColumn::Threads => "threads",
            SortColumn::User => "user",
            SortColumn::Kind => "kind",
            SortColumn::Arch => "arch",
        };
        let sort_dir = match self.sort_dir {
            SortDirection::Ascending => "asc",
            SortDirection::Descending => "desc",
        };
        let w = self.col_widths;

        format!(
            "# Activity Manager configuration\n\
             theme = \"{theme}\"\n\
             cadence = \"{cadence}\"\n\
             view_mode = \"{view_mode}\"\n\
             sort_col = \"{sort_col}\"\n\
             sort_dir = \"{sort_dir}\"\n\
             inspector_open = {}\n\
             \n\
             [columns]\n\
             name = {:.1}\n\
             pid = {:.1}\n\
             cpu = {:.1}\n\
             memory = {:.1}\n\
             disk = {:.1}\n\
             network = {:.1}\n\
             threads = {:.1}\n\
             arch = {:.1}\n\
             user = {:.1}\n",
            self.inspector_open,
            w.name,
            w.pid,
            w.cpu,
            w.memory,
            w.disk,
            w.network,
            w.threads,
            w.arch,
            w.user,
        )
    }

    pub fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        let mut in_columns = false;

        for raw_line in text.lines() {
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_columns = line == "[columns]";
                continue;
            }
            let Some((raw_k, raw_v)) = line.split_once('=') else {
                continue;
            };
            let key = raw_k.trim();
            let val = raw_v.trim().trim_matches('"');

            if in_columns {
                if let Ok(width) = val.parse::<f32>()
                    && width.is_finite()
                {
                    let col = match key {
                        "name" => Some(ResizableColumn::Name),
                        "pid" => Some(ResizableColumn::Pid),
                        "cpu" => Some(ResizableColumn::Cpu),
                        "memory" => Some(ResizableColumn::Memory),
                        "disk" => Some(ResizableColumn::Disk),
                        "network" => Some(ResizableColumn::Network),
                        "threads" => Some(ResizableColumn::Threads),
                        "arch" => Some(ResizableColumn::Arch),
                        "user" => Some(ResizableColumn::User),
                        _ => None,
                    };
                    if let Some(c) = col {
                        cfg.col_widths.set(c, width);
                    }
                }
                continue;
            }

            match key {
                "theme" => {
                    cfg.theme_pref = match val {
                        "dark" => ThemePreference::Dark,
                        "light" => ThemePreference::Light,
                        _ => ThemePreference::System,
                    };
                }
                "cadence" => {
                    cfg.cadence = match val {
                        "fast" => RefreshCadence::Fast,
                        "relaxed" => RefreshCadence::Relaxed,
                        "low" => RefreshCadence::Low,
                        _ => RefreshCadence::Normal,
                    };
                }
                "view_mode" => {
                    cfg.view_mode = match val {
                        "grouped" => ProcessViewMode::Grouped,
                        "tree" => ProcessViewMode::Tree,
                        _ => ProcessViewMode::Flat,
                    };
                }
                "sort_col" => {
                    cfg.sort_col = match val {
                        "name" => SortColumn::Name,
                        "pid" => SortColumn::Pid,
                        "memory" => SortColumn::Memory,
                        "disk" => SortColumn::DiskIo,
                        "network" => SortColumn::Network,
                        "threads" => SortColumn::Threads,
                        "user" => SortColumn::User,
                        "kind" => SortColumn::Kind,
                        "arch" => SortColumn::Arch,
                        _ => SortColumn::Cpu,
                    };
                }
                "sort_dir" => {
                    cfg.sort_dir = match val {
                        "asc" => SortDirection::Ascending,
                        _ => SortDirection::Descending,
                    };
                }
                "inspector_open" => {
                    if let Ok(b) = val.parse::<bool>() {
                        cfg.inspector_open = b;
                    }
                }
                _ => {}
            }
        }

        cfg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_config_and_clamps_corrupt_widths() {
        let mut cfg = AppConfig {
            theme_pref: ThemePreference::Dark,
            cadence: RefreshCadence::Fast,
            view_mode: ProcessViewMode::Grouped,
            sort_col: SortColumn::Network,
            sort_dir: SortDirection::Ascending,
            inspector_open: false,
            col_widths: ColumnWidths::default(),
        };
        cfg.col_widths.set(ResizableColumn::Name, 520.0);
        cfg.col_widths.set(ResizableColumn::Network, 180.0);

        let serialized = cfg.serialize();
        let parsed = AppConfig::parse(&serialized);

        assert_eq!(parsed.theme_pref, ThemePreference::Dark);
        assert_eq!(parsed.cadence, RefreshCadence::Fast);
        assert_eq!(parsed.view_mode, ProcessViewMode::Grouped);
        assert_eq!(parsed.sort_col, SortColumn::Network);
        assert_eq!(parsed.sort_dir, SortDirection::Ascending);
        assert!(!parsed.inspector_open);
        assert!((parsed.col_widths.name - 520.0).abs() < 0.1);
        assert!((parsed.col_widths.network - 180.0).abs() < 0.1);

        // Corrupt/extreme input must clamp safely without panicking.
        let hostile = "theme = \"invalid\"\n[columns]\nname = 999999.0\npid = -50.0\ncpu = NaN\n";
        let safe = AppConfig::parse(hostile);
        assert_eq!(safe.theme_pref, ThemePreference::System);
        assert_eq!(safe.col_widths.name, 900.0);
        assert_eq!(safe.col_widths.pid, 48.0);
        assert_eq!(safe.col_widths.cpu, ColumnWidths::default().cpu);
    }

    #[test]
    fn atomic_save_and_load_file() {
        let tmp_dir =
            std::env::temp_dir().join(format!("activity_manager_cfg_test_{}", std::process::id()));
        let path = tmp_dir.join("config.toml");
        let mut cfg = AppConfig::default();
        cfg.col_widths.set(ResizableColumn::Name, 444.0);
        cfg.save_to(&path).expect("atomic save succeeds");

        let loaded = AppConfig::load_from(&path);
        assert!((loaded.col_widths.name - 444.0).abs() < 0.1);

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}

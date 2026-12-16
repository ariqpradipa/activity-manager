//! Shared UI navigation and interaction state types.

use std::time::Duration;

use gpui::Pixels;

use crate::system::control::{ProcessSignal, SafetyTier};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizableColumn {
    Name,
    Pid,
    Cpu,
    Memory,
    Disk,
    Network,
    Threads,
    Arch,
    User,
}

#[derive(Clone, Copy, Debug)]
pub struct ColumnWidths {
    pub name: f32,
    pub pid: f32,
    pub cpu: f32,
    pub memory: f32,
    pub disk: f32,
    pub network: f32,
    pub threads: f32,
    pub arch: f32,
    pub user: f32,
}

impl Default for ColumnWidths {
    fn default() -> Self {
        Self {
            name: 260.0,
            pid: 60.0,
            cpu: 82.0,
            memory: 90.0,
            disk: 84.0,
            network: 112.0,
            threads: 62.0,
            arch: 62.0,
            user: 82.0,
        }
    }
}

impl ColumnWidths {
    pub fn bounds(col: ResizableColumn) -> (f32, f32) {
        match col {
            ResizableColumn::Name => (140.0, 900.0),
            ResizableColumn::Pid => (48.0, 120.0),
            ResizableColumn::Cpu => (64.0, 160.0),
            ResizableColumn::Memory => (72.0, 180.0),
            ResizableColumn::Disk => (68.0, 180.0),
            ResizableColumn::Network => (84.0, 240.0),
            ResizableColumn::Threads => (48.0, 120.0),
            ResizableColumn::Arch => (48.0, 130.0),
            ResizableColumn::User => (56.0, 200.0),
        }
    }

    pub fn get(&self, col: ResizableColumn) -> f32 {
        match col {
            ResizableColumn::Name => self.name,
            ResizableColumn::Pid => self.pid,
            ResizableColumn::Cpu => self.cpu,
            ResizableColumn::Memory => self.memory,
            ResizableColumn::Disk => self.disk,
            ResizableColumn::Network => self.network,
            ResizableColumn::Threads => self.threads,
            ResizableColumn::Arch => self.arch,
            ResizableColumn::User => self.user,
        }
    }

    pub fn set(&mut self, col: ResizableColumn, width: f32) {
        let (min, max) = Self::bounds(col);
        let clamped = width.clamp(min, max);
        match col {
            ResizableColumn::Name => self.name = clamped,
            ResizableColumn::Pid => self.pid = clamped,
            ResizableColumn::Cpu => self.cpu = clamped,
            ResizableColumn::Memory => self.memory = clamped,
            ResizableColumn::Disk => self.disk = clamped,
            ResizableColumn::Network => self.network = clamped,
            ResizableColumn::Threads => self.threads = clamped,
            ResizableColumn::Arch => self.arch = clamped,
            ResizableColumn::User => self.user = clamped,
        }
    }

    /// Apply layout space to a copy. Drag deltas remain one-to-one with the
    /// pointer, and opening the inspector never changes a saved column width.
    pub(super) fn for_viewport(mut self, available: f32) -> Self {
        let extra = (available - Self::default().total_width()).max(0.).floor();
        // Four shares for names and one for each other column. Round cumulative
        // offsets so a one-pixel window resize doesn't make the name jump.
        let mut previous = 0.;
        for (i, width) in [
            &mut self.name,
            &mut self.pid,
            &mut self.cpu,
            &mut self.memory,
            &mut self.disk,
            &mut self.network,
            &mut self.threads,
            &mut self.arch,
            &mut self.user,
        ]
        .into_iter()
        .enumerate()
        {
            let end = (extra * (i + 4) as f32 / 12.).round();
            *width += end - previous;
            previous = end;
        }
        self
    }

    /// Sum of all column widths plus left/right table padding (`24px`).
    pub fn total_width(&self) -> f32 {
        self.name
            + self.pid
            + self.cpu
            + self.memory
            + self.disk
            + self.network
            + self.threads
            + self.arch
            + self.user
            + 24.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ColumnResizeDrag {
    pub col: ResizableColumn,
    pub start_x: Pixels,
    pub start_width: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavSection {
    #[default]
    Processes,
    Performance,
    Ports,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PerfTab {
    #[default]
    Overview,
    Cpu,
    Memory,
    Gpu,
    Disk,
    Network,
    Power,
}

impl PerfTab {
    pub const ALL: [PerfTab; 7] = [
        PerfTab::Overview,
        PerfTab::Cpu,
        PerfTab::Memory,
        PerfTab::Gpu,
        PerfTab::Disk,
        PerfTab::Network,
        PerfTab::Power,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PerfTab::Overview => "Overview",
            PerfTab::Cpu => "CPU",
            PerfTab::Memory => "Memory",
            PerfTab::Gpu => "GPU",
            PerfTab::Disk => "Disk",
            PerfTab::Network => "Network",
            PerfTab::Power => "Power",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorTab {
    #[default]
    Overview,
    FilesAndSockets,
    ArgsAndEnv,
    Lineage,
}

impl InspectorTab {
    pub const ALL: [InspectorTab; 4] = [
        InspectorTab::Overview,
        InspectorTab::FilesAndSockets,
        InspectorTab::ArgsAndEnv,
        InspectorTab::Lineage,
    ];

    pub fn label(self) -> &'static str {
        match self {
            InspectorTab::Overview => "Overview",
            InspectorTab::FilesAndSockets => {
                if cfg!(windows) {
                    "Handles"
                } else {
                    "Files & Net"
                }
            }
            InspectorTab::ArgsAndEnv => "Args & Env",
            InspectorTab::Lineage => "Lineage",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PortsSubTab {
    #[default]
    Listening,
    Connections,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RefreshCadence {
    Fast, // 500 ms
    #[default]
    Normal, // 1000 ms
    Relaxed, // 2000 ms
    Low,  // 5000 ms
}

impl RefreshCadence {
    pub fn duration(self) -> Duration {
        match self {
            RefreshCadence::Fast => Duration::from_millis(500),
            RefreshCadence::Normal => Duration::from_millis(1000),
            RefreshCadence::Relaxed => Duration::from_millis(2000),
            RefreshCadence::Low => Duration::from_millis(5000),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RefreshCadence::Fast => "0.5s",
            RefreshCadence::Normal => "1s",
            RefreshCadence::Relaxed => "2s",
            RefreshCadence::Low => "5s",
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            RefreshCadence::Fast => RefreshCadence::Normal,
            RefreshCadence::Normal => RefreshCadence::Relaxed,
            RefreshCadence::Relaxed => RefreshCadence::Low,
            RefreshCadence::Low => RefreshCadence::Fast,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PendingSignalConfirm {
    pub pid: u32,
    pub name: String,
    pub user: String,
    pub signal: ProcessSignal,
    pub safety: SafetyTier,
}

#[derive(Clone, Debug)]
pub struct ToastNotice {
    pub message: String,
    pub is_error: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_fills_window_and_scrolls_after_resize() {
        let widths = ColumnWidths::default();
        for available in [604., 960., 964., 1320., 1321., 1920.] {
            let layout = widths.for_viewport(available);
            assert_eq!(layout.total_width(), available.max(widths.total_width()));
            let mut custom = widths;
            custom.set(ResizableColumn::Name, widths.name + 80.);
            let resized = custom.for_viewport(available);
            assert_eq!(resized.name, layout.name + 80.);
            assert_eq!(resized.pid, layout.pid);
            assert_eq!(custom.name, widths.name + 80.);
        }
    }
}

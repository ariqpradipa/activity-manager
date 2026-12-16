//! Root `ActivityManagerView` coordinating background telemetry, live history,
//! visibility-aware polling, persistent settings, keyboard shortcuts, inspector drawer,
//! and overlays.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    App, Context, Entity, FocusHandle, Focusable, KeyBinding, MouseButton, MouseMoveEvent,
    MouseUpEvent, Pixels, Render, ScrollStrategy, Task, UniformListScrollHandle, Window, actions,
    div, prelude::*,
};

use crate::config::AppConfig;
use crate::diag_info;
use crate::model::query::ParsedQuery;
use crate::model::view_model::{
    ProcessCategoryFilter, ProcessViewMode, SortColumn, SortDirection, TableRowItem,
    build_table_rows,
};
use crate::system::PLATFORM_META;
use crate::system::control::{ProcessSignal, SafetyTier, classify_safety, send_signal};
use crate::system::inspect::{ProcessDetails, inspect_process};
use crate::system::ports::{PortsSnapshot, scan_all_ports};
use crate::system::process::ProcessHistory;
use crate::system::{HistorySeries, SystemCollector, SystemSnapshot};

use super::chrome::{render_footer, render_toast, render_verdict_banner};
use super::confirm_modal::render_confirm_modal;
use super::inspector_panel::{INSPECTOR_WIDTH, render_inspector_panel};
use super::performance_view::render_performance_view;
use super::ports_view::render_ports_view;
use super::process_table::render_processes_workspace;
use super::search_input::{SearchInput, SearchInputEvent};
use super::state::{
    ColumnResizeDrag, ColumnWidths, InspectorTab, NavSection, PendingSignalConfirm, PerfTab,
    PortsSubTab, RefreshCadence, ResizableColumn, ToastNotice,
};
use super::telemetry::render_telemetry;
use super::theme::{Theme, ThemePreference};
use super::titlebar::render_titlebar;

actions!(
    activity_manager,
    [
        QuitApp,
        FocusSearch,
        TogglePause,
        RefreshNow,
        ToggleInspector,
        SelectNextRow,
        SelectPrevRow,
        ViewFlat,
        ViewGrouped,
        ViewTree,
        ShowProcesses,
        ShowPerformance,
        ShowPorts,
        QuitSelected,
        ForceQuitSelected,
        CycleTheme,
        DismissOverlay,
        OpenSelectedInspector,
        ToggleSelectedExpand,
        ResetColumns,
    ]
);

pub fn bind_app_keys(cx: &mut App) {
    let app_ctx = gpui::KeyBindingContextPredicate::parse("ActivityManager")
        .ok()
        .map(std::rc::Rc::new);

    let mut bindings = vec![
        KeyBinding::new("/", FocusSearch, Some("ActivityManager")),
        KeyBinding::new("down", SelectNextRow, Some("ActivityManager")),
        KeyBinding::new("up", SelectPrevRow, Some("ActivityManager")),
        KeyBinding::new("enter", OpenSelectedInspector, Some("ActivityManager")),
        KeyBinding::new("space", ToggleSelectedExpand, Some("ActivityManager")),
        KeyBinding::new("escape", DismissOverlay, Some("ActivityManager")),
        // Universal Windows/Linux desktop shortcuts (also convenient on macOS):
        KeyBinding::new("f5", RefreshNow, None),
        KeyBinding::new("delete", QuitSelected, Some("ActivityManager")),
        KeyBinding::new("shift-delete", ForceQuitSelected, Some("ActivityManager")),
        KeyBinding::new("alt-1", ShowProcesses, None),
        KeyBinding::new("alt-2", ShowPerformance, None),
        KeyBinding::new("alt-3", ShowPorts, None),
    ];

    // Resolve `secondary-` natively (`cmd-` on macOS, `ctrl-` on Linux & Windows).
    let secondary_global: [(&str, Box<dyn gpui::Action>); 12] = [
        ("secondary-q", Box::new(QuitApp)),
        ("secondary-f", Box::new(FocusSearch)),
        ("secondary-p", Box::new(TogglePause)),
        ("secondary-r", Box::new(RefreshNow)),
        ("secondary-i", Box::new(ToggleInspector)),
        ("secondary-1", Box::new(ViewFlat)),
        ("secondary-2", Box::new(ViewGrouped)),
        ("secondary-3", Box::new(ViewTree)),
        ("secondary-shift-1", Box::new(ShowProcesses)),
        ("secondary-shift-2", Box::new(ShowPerformance)),
        ("secondary-shift-3", Box::new(ShowPorts)),
        ("secondary-shift-t", Box::new(CycleTheme)),
    ];
    for (stroke, action) in secondary_global {
        if let Ok(kb) = KeyBinding::load(stroke, action, None, false, None, cx) {
            bindings.push(kb);
        }
    }

    let secondary_scoped: [(&str, Box<dyn gpui::Action>); 2] = [
        ("secondary-backspace", Box::new(QuitSelected)),
        ("secondary-shift-backspace", Box::new(ForceQuitSelected)),
    ];
    for (stroke, action) in secondary_scoped {
        if let Ok(kb) = KeyBinding::load(stroke, action, app_ctx.clone(), false, None, cx) {
            bindings.push(kb);
        }
    }

    cx.bind_keys(bindings);
}

fn interface_font(cx: &gpui::App) -> &'static str {
    if cfg!(target_os = "linux") {
        // GPUI expects concrete family names, not fontconfig aliases like sans-serif.
        let names = cx.text_system().all_font_names();
        for family in [
            "Inter",
            "Adwaita Sans",
            "Cantarell",
            "Ubuntu",
            "Noto Sans",
            "Liberation Sans",
            "DejaVu Sans",
        ] {
            if names.iter().any(|name| name == family) {
                return family;
            }
        }
    }
    PLATFORM_META.system_font_family
}

pub struct ActivityManagerView {
    system_font: &'static str,
    pub focus_handle: FocusHandle,
    pub theme_pref: ThemePreference,

    // Navigation & layout
    pub nav: NavSection,
    pub perf_tab: PerfTab,
    pub inspector_tab: InspectorTab,
    pub ports_tab: PortsSubTab,
    pub inspector_open: bool,
    pub verdict_dismissed: bool,

    // Sampling & live telemetry
    collector: Arc<Mutex<SystemCollector>>,
    pub snapshot: Arc<SystemSnapshot>,
    pub history: HistorySeries,
    pub ports: PortsSnapshot,
    pub cadence: RefreshCadence,
    pub paused: bool,
    window_visible: bool,
    _poll_task: Task<()>,

    // Process table state
    pub search_input: Entity<SearchInput>,
    pub ports_search_input: Entity<SearchInput>,
    pub query: ParsedQuery,
    pub ports_filter: String,
    pub category: ProcessCategoryFilter,
    pub view_mode: ProcessViewMode,
    pub sort_col: SortColumn,
    pub sort_dir: SortDirection,
    pub expanded_groups: HashSet<String>,
    pub collapsed_tree_pids: HashSet<u32>,
    pub rows: Vec<TableRowItem>,
    pub table_scroll_handle: UniformListScrollHandle,
    pub col_widths: ColumnWidths,
    pub column_resize: Option<ColumnResizeDrag>,

    // Selection, Inspector & Safety Modal
    pub selected_pid: Option<u32>,
    pub selected_history: Option<(u32, ProcessHistory)>,
    pub inspected_details: Option<ProcessDetails>,
    pub pending_confirm: Option<PendingSignalConfirm>,
    pub toast: Option<ToastNotice>,
    _toast_task: Option<Task<()>>,
}

impl Focusable for ActivityManagerView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ActivityManagerView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cfg = AppConfig::load();
        let theme = Theme::resolve(cfg.theme_pref, window.appearance());
        let mut collector = SystemCollector::new();
        let initial_snapshot = collector.collect();
        let mut history = HistorySeries::new();
        history.record(&initial_snapshot);

        diag_info!(
            "startup",
            "initialized on {} ({} cores, {} processes)",
            PLATFORM_META.os_name,
            initial_snapshot.cpu.topology.logical_cores,
            initial_snapshot.processes.len()
        );

        let search_input = cx.new(|cx| SearchInput::new("Search name, PID, cpu>10", theme, cx));
        let ports_search_input =
            cx.new(|cx| SearchInput::new("Search port, address, process…", theme, cx));

        cx.subscribe(&search_input, |this, _, event: &SearchInputEvent, cx| {
            if let SearchInputEvent::Changed(text) = event {
                this.query = ParsedQuery::parse(text);
                this.rebuild_rows();
                cx.notify();
            }
        })
        .detach();

        cx.subscribe(
            &ports_search_input,
            |this, _, event: &SearchInputEvent, cx| {
                if let SearchInputEvent::Changed(text) = event {
                    this.ports_filter = text.clone();
                    cx.notify();
                }
            },
        )
        .detach();

        // Automatically adapt when OS Light/Dark appearance switches live.
        cx.observe_window_appearance(window, |this, window, cx| {
            let t = Theme::resolve(this.theme_pref, window.appearance());
            this.search_input.update(cx, |s, _| s.set_theme(t));
            this.ports_search_input.update(cx, |s, _| s.set_theme(t));
            cx.notify();
        })
        .detach();

        // Pause background polling & network streams while minimized, occluded, or sleeping.
        let weak_vis = cx.entity().downgrade();
        window
            .observe_window_visibility(move |visibility, _window, cx| {
                let visible = visibility.is_visible();
                let _ = weak_vis.update(cx, |this, cx| {
                    this.set_window_visible(visible, cx);
                });
            })
            .detach();

        let collector = Arc::new(Mutex::new(collector));
        let poll_collector = collector.clone();

        let poll_task = cx.spawn(async move |this, cx| {
            // Short initial warmup sample (350ms) so CPU % populates immediately on launch.
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;

            loop {
                let (should_poll, cadence, need_ports) = match this.read_with(cx, |v, _| {
                    (
                        !v.paused && v.window_visible,
                        v.cadence.duration(),
                        v.nav == NavSection::Ports,
                    )
                }) {
                    Ok(state) => state,
                    Err(_) => break,
                };

                if should_poll {
                    let c = poll_collector.clone();
                    let sample_res = cx
                        .background_spawn(async move {
                            let snap = c.lock().ok()?.collect();
                            let ports = if need_ports {
                                Some(scan_all_ports(&snap.processes))
                            } else {
                                None
                            };
                            Some((snap, ports))
                        })
                        .await;

                    if let Some((snap, maybe_ports)) = sample_res {
                        let ok = this.update(cx, |view, cx| {
                            view.apply_snapshot(snap, maybe_ports, cx);
                        });
                        if ok.is_err() {
                            break;
                        }
                    }
                }

                cx.background_executor().timer(cadence).await;
            }
        });

        let mut view = Self {
            system_font: interface_font(cx),
            focus_handle: cx.focus_handle(),
            theme_pref: cfg.theme_pref,
            nav: NavSection::Processes,
            perf_tab: PerfTab::Overview,
            inspector_tab: InspectorTab::Overview,
            ports_tab: PortsSubTab::Listening,
            inspector_open: cfg.inspector_open,
            verdict_dismissed: false,
            collector,
            snapshot: Arc::new(initial_snapshot),
            history,
            ports: PortsSnapshot::default(),
            cadence: cfg.cadence,
            paused: false,
            window_visible: window.is_visible(),
            _poll_task: poll_task,
            search_input,
            ports_search_input,
            query: ParsedQuery::default(),
            ports_filter: String::new(),
            category: ProcessCategoryFilter::All,
            view_mode: cfg.view_mode,
            sort_col: cfg.sort_col,
            sort_dir: cfg.sort_dir,
            expanded_groups: HashSet::new(),
            collapsed_tree_pids: HashSet::new(),
            rows: Vec::new(),
            table_scroll_handle: UniformListScrollHandle::new(),
            col_widths: cfg.col_widths,
            column_resize: None,
            selected_pid: None,
            selected_history: None,
            inspected_details: None,
            pending_confirm: None,
            toast: None,
            _toast_task: None,
        };

        view.rebuild_rows();
        if let Some(first) = view.rows.first() {
            let pid = first.pid();
            view.selected_pid = Some(pid);
            if view.inspector_open {
                view.refresh_inspector(cx);
            }
        }
        window.focus(&view.focus_handle, cx);
        view
    }

    pub fn persist_config(&self) {
        let cfg = AppConfig {
            theme_pref: self.theme_pref,
            cadence: self.cadence,
            view_mode: self.view_mode,
            sort_col: self.sort_col,
            sort_dir: self.sort_dir,
            inspector_open: self.inspector_open,
            col_widths: self.col_widths,
        };
        cfg.save();
    }

    fn sync_collector_pause(&self) {
        let quiet = self.paused || !self.window_visible;
        if let Ok(c) = self.collector.lock() {
            c.set_paused(quiet);
        }
    }

    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        self.paused = paused;
        self.sync_collector_pause();
        cx.notify();
    }

    fn set_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.window_visible == visible {
            return;
        }
        self.window_visible = visible;
        self.sync_collector_pause();
        if visible && !self.paused {
            self.trigger_manual_refresh(cx);
        }
    }

    pub fn cycle_cadence(&mut self, cx: &mut Context<Self>) {
        self.cadence = self.cadence.cycle();
        self.persist_config();
        cx.notify();
    }

    pub fn toggle_inspector_panel(&mut self, cx: &mut Context<Self>) {
        self.inspector_open = !self.inspector_open;
        if self.inspector_open {
            self.refresh_inspector(cx);
        }
        self.persist_config();
        cx.notify();
    }

    fn apply_snapshot(
        &mut self,
        snap: SystemSnapshot,
        maybe_ports: Option<PortsSnapshot>,
        cx: &mut Context<Self>,
    ) {
        self.history.record(&snap);

        // Update live sparkline history for the currently selected process (zero `.unwrap()`).
        if let Some(sel_pid) = self.selected_pid
            && let Some(p) = snap.processes.iter().find(|p| p.pid == sel_pid)
        {
            let cpu = p.cpu_pct.unwrap_or(0.0);
            let mem_mb = p.memory_footprint.unwrap_or(0) as f32 / 1_048_576.0;
            let net_kbs = (p.net_total_bps().unwrap_or(0.0) / 1024.0) as f32;
            let entry = match &mut self.selected_history {
                Some((pid, hist)) if *pid == sel_pid => hist,
                slot => &mut slot.insert((sel_pid, ProcessHistory::default())).1,
            };
            if entry.cpu.len() >= 48 {
                entry.cpu.pop_front();
            }
            if entry.memory_mb.len() >= 48 {
                entry.memory_mb.pop_front();
            }
            if entry.net_kbs.len() >= 48 {
                entry.net_kbs.pop_front();
            }
            entry.cpu.push_back(cpu);
            entry.memory_mb.push_back(mem_mb);
            entry.net_kbs.push_back(net_kbs);
        }

        // Prune exited PIDs and closed app groups so multi-week uptime stays O(live_procs).
        if !self.collapsed_tree_pids.is_empty() {
            let live_pids: HashSet<u32> = snap.processes.iter().map(|p| p.pid).collect();
            self.collapsed_tree_pids
                .retain(|pid| live_pids.contains(pid));
        }
        if !self.expanded_groups.is_empty() {
            let live_groups: HashSet<&str> = snap.processes.iter().map(|p| p.group_key()).collect();
            self.expanded_groups
                .retain(|k| live_groups.contains(k.as_str()));
        }

        self.snapshot = Arc::new(snap);
        if let Some(ports) = maybe_ports {
            self.ports = ports;
        }
        self.rebuild_rows();
        cx.notify();
    }

    pub fn rebuild_rows(&mut self) {
        self.rows = build_table_rows(
            &self.snapshot.processes,
            self.snapshot.self_uid,
            self.category,
            &self.query,
            self.sort_col,
            self.sort_dir,
            self.view_mode,
            &self.expanded_groups,
            &self.collapsed_tree_pids,
        );
    }

    pub fn toggle_sort(&mut self, col: SortColumn) {
        if self.sort_col == col {
            self.sort_dir = self.sort_dir.toggle();
        } else {
            self.sort_col = col;
            self.sort_dir = match col {
                SortColumn::Name | SortColumn::User | SortColumn::Arch | SortColumn::Kind => {
                    SortDirection::Ascending
                }
                _ => SortDirection::Descending,
            };
        }
        self.rebuild_rows();
        self.persist_config();
    }

    pub fn toggle_group(&mut self, key: &str) {
        if !self.expanded_groups.remove(key) {
            self.expanded_groups.insert(key.to_string());
        }
        self.rebuild_rows();
    }

    pub fn toggle_tree_node(&mut self, pid: u32) {
        if !self.collapsed_tree_pids.remove(&pid) {
            self.collapsed_tree_pids.insert(pid);
        }
        self.rebuild_rows();
    }

    pub fn begin_column_resize(&mut self, col: ResizableColumn, start_x: Pixels) {
        self.column_resize = Some(ColumnResizeDrag {
            col,
            start_x,
            start_width: self.col_widths.get(col),
        });
    }

    pub fn auto_fit_column(&mut self, col: ResizableColumn) {
        match col {
            ResizableColumn::Name => {
                let max_est = self
                    .rows
                    .iter()
                    .map(|row| match row {
                        TableRowItem::Process {
                            proc_idx, depth, ..
                        } => {
                            let Some(p) = self.snapshot.processes.get(*proc_idx) else {
                                return 220.0f32;
                            };
                            let mut chars = p.name.chars().count();
                            if let Some(g) = p.glossary {
                                chars += g.label.chars().count() + 3;
                            }
                            let mut extra = (*depth as f32) * 16.0 + 44.0;
                            if p.is_restricted {
                                extra += 64.0;
                            }
                            if p.arch == crate::system::process::ProcessArch::Rosetta {
                                extra += 54.0;
                            }
                            (chars as f32) * 6.9 + extra
                        }
                        TableRowItem::Group { key, .. } => {
                            (key.chars().count() as f32) * 7.2 + 110.0
                        }
                    })
                    .fold(240.0f32, f32::max);
                self.col_widths.set(ResizableColumn::Name, max_est);
            }
            other => {
                let defaults = ColumnWidths::default();
                self.col_widths.set(other, defaults.get(other));
            }
        }
        self.persist_config();
    }

    fn on_window_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.column_resize {
            if !event.dragging() {
                self.column_resize = None;
                self.persist_config();
                cx.notify();
                return;
            }
            let delta = f32::from(event.position.x - drag.start_x);
            self.col_widths.set(drag.col, drag.start_width + delta);
            cx.notify();
        }
    }

    fn on_window_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.column_resize.is_some() {
            self.column_resize = None;
            self.persist_config();
            cx.notify();
        }
    }

    fn on_reset_columns(&mut self, _: &ResetColumns, _: &mut Window, cx: &mut Context<Self>) {
        self.col_widths = ColumnWidths::default();
        self.persist_config();
        self.show_toast("Reset column widths to defaults", false, cx);
    }

    pub fn select_pid(&mut self, pid: u32, cx: &mut Context<Self>) {
        let changed = self.selected_pid != Some(pid);
        self.selected_pid = Some(pid);
        if changed {
            self.selected_history = Some((pid, ProcessHistory::default()));
            if let Some(p) = self.snapshot.processes.iter().find(|p| p.pid == pid)
                && let Some((_, ref mut hist)) = self.selected_history
            {
                hist.cpu.push_back(p.cpu_pct.unwrap_or(0.0));
                hist.memory_mb
                    .push_back(p.memory_footprint.unwrap_or(0) as f32 / 1_048_576.0);
                hist.net_kbs
                    .push_back((p.net_total_bps().unwrap_or(0.0) / 1024.0) as f32);
            }
            if self.inspector_open {
                self.refresh_inspector(cx);
            }
        }
    }

    pub fn refresh_inspector(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.selected_pid else {
            self.inspected_details = None;
            return;
        };
        let Some(proc_idx) = self.snapshot.processes.iter().position(|p| p.pid == pid) else {
            self.inspected_details = None;
            return;
        };
        let snap = self.snapshot.clone();
        cx.spawn(async move |this, cx| {
            let details = cx
                .background_spawn(async move {
                    inspect_process(&snap.processes[proc_idx], &snap.processes)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.selected_pid == Some(details.pid) {
                    view.inspected_details = Some(details);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn trigger_ports_scan(&mut self, cx: &mut Context<Self>) {
        let snap = self.snapshot.clone();
        cx.spawn(async move |this, cx| {
            let ports = cx
                .background_spawn(async move { scan_all_ports(&snap.processes) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.ports = ports;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn trigger_manual_refresh(&mut self, cx: &mut Context<Self>) {
        let c = self.collector.clone();
        let need_ports = self.nav == NavSection::Ports;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_spawn(async move {
                    let snap = c.lock().ok()?.collect();
                    let ports = if need_ports {
                        Some(scan_all_ports(&snap.processes))
                    } else {
                        None
                    };
                    Some((snap, ports))
                })
                .await;
            if let Some((snap, ports)) = res {
                let _ = this.update(cx, |view, cx| {
                    view.apply_snapshot(snap, ports, cx);
                    if view.inspector_open {
                        view.refresh_inspector(cx);
                    }
                });
            }
        })
        .detach();
    }

    pub fn request_signal(
        &mut self,
        pid: u32,
        name: String,
        user: String,
        signal: ProcessSignal,
        safety: SafetyTier,
        cx: &mut Context<Self>,
    ) {
        if safety == SafetyTier::Blocked {
            self.show_toast(
                format!(
                    "Blocked: PID {pid} ({name}) is essential to {}.",
                    PLATFORM_META.os_name
                ),
                true,
                cx,
            );
            return;
        }
        self.pending_confirm = Some(PendingSignalConfirm {
            pid,
            name,
            user,
            signal,
            safety,
        });
        cx.notify();
    }

    pub fn execute_signal_now(
        &mut self,
        pid: u32,
        name: &str,
        signal: ProcessSignal,
        cx: &mut Context<Self>,
    ) {
        match send_signal(pid, name, signal) {
            Ok(msg) => {
                self.show_toast(msg, false, cx);
                self.trigger_manual_refresh(cx);
            }
            Err(err) => self.show_toast(err, true, cx),
        }
    }

    pub fn show_toast(
        &mut self,
        message: impl Into<String>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.toast = Some(ToastNotice {
            message: message.into(),
            is_error,
        });
        self._toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |view, cx| {
                view.toast = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let current_idx = self
            .selected_pid
            .and_then(|pid| self.rows.iter().position(|r| r.pid() == pid));
        let next_idx = match current_idx {
            Some(i) => (i as isize + delta).clamp(0, self.rows.len() as isize - 1) as usize,
            None => 0,
        };
        let pid = self.rows[next_idx].pid();
        self.select_pid(pid, cx);
        self.table_scroll_handle
            .scroll_to_item(next_idx, ScrollStrategy::Nearest);
        cx.notify();
    }

    // Keyboard & menu action handlers
    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        match self.nav {
            NavSection::Ports => {
                self.ports_search_input
                    .update(cx, |s, cx| s.focus(window, cx));
            }
            _ => {
                self.nav = NavSection::Processes;
                self.search_input.update(cx, |s, cx| s.focus(window, cx));
            }
        }
        cx.notify();
    }

    fn on_toggle_pause(&mut self, _: &TogglePause, _: &mut Window, cx: &mut Context<Self>) {
        let next = !self.paused;
        self.set_paused(next, cx);
        self.show_toast(
            if next {
                "Monitoring paused"
            } else {
                "Monitoring resumed"
            },
            false,
            cx,
        );
    }

    fn on_refresh_now(&mut self, _: &RefreshNow, _: &mut Window, cx: &mut Context<Self>) {
        self.trigger_manual_refresh(cx);
    }

    fn on_toggle_inspector(&mut self, _: &ToggleInspector, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_inspector_panel(cx);
    }

    fn on_select_next(&mut self, _: &SelectNextRow, _: &mut Window, cx: &mut Context<Self>) {
        if self.nav == NavSection::Processes && self.pending_confirm.is_none() {
            self.move_selection(1, cx);
        }
    }

    fn on_select_prev(&mut self, _: &SelectPrevRow, _: &mut Window, cx: &mut Context<Self>) {
        if self.nav == NavSection::Processes && self.pending_confirm.is_none() {
            self.move_selection(-1, cx);
        }
    }

    pub fn set_view_mode(&mut self, mode: ProcessViewMode, cx: &mut Context<Self>) {
        self.nav = NavSection::Processes;
        self.view_mode = mode;
        self.rebuild_rows();
        self.persist_config();
        cx.notify();
    }

    fn on_quit_selected(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(pid) = self.selected_pid else {
            return;
        };
        let Some(proc) = self
            .snapshot
            .processes
            .iter()
            .find(|p| p.pid == pid)
            .cloned()
        else {
            return;
        };
        let safety = classify_safety(proc.pid, &proc.name, proc.uid);
        self.request_signal(
            proc.pid,
            proc.name,
            proc.user.to_string(),
            if force {
                ProcessSignal::ForceQuit
            } else {
                ProcessSignal::Terminate
            },
            safety,
            cx,
        );
    }

    pub fn on_cycle_theme(&mut self, _: &CycleTheme, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_pref = self.theme_pref.cycle();
        let t = Theme::resolve(self.theme_pref, window.appearance());
        self.search_input.update(cx, |s, _| s.set_theme(t));
        self.ports_search_input.update(cx, |s, _| s.set_theme(t));
        self.persist_config();
        cx.notify();
    }

    fn on_dismiss_overlay(&mut self, _: &DismissOverlay, _: &mut Window, cx: &mut Context<Self>) {
        if self.pending_confirm.is_some() {
            self.pending_confirm = None;
            cx.notify();
        }
    }

    fn on_open_selected_inspector(
        &mut self,
        _: &OpenSelectedInspector,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav == NavSection::Processes && self.selected_pid.is_some() {
            self.inspector_open = true;
            self.refresh_inspector(cx);
            self.persist_config();
            cx.notify();
        }
    }

    fn on_toggle_selected_expand(
        &mut self,
        _: &ToggleSelectedExpand,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav != NavSection::Processes {
            return;
        }
        let Some(pid) = self.selected_pid else {
            return;
        };
        if let Some(row) = self.rows.iter().find(|r| r.pid() == pid).cloned() {
            match row {
                TableRowItem::Group { key, .. } => {
                    self.toggle_group(&key);
                    cx.notify();
                }
                TableRowItem::Process {
                    has_children: true, ..
                } => {
                    self.toggle_tree_node(pid);
                    cx.notify();
                }
                _ => {}
            }
        }
    }
}

impl Render for ActivityManagerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::resolve(self.theme_pref, window.appearance());
        let show_inspector = self.inspector_open && self.nav == NavSection::Processes;

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.window_bg)
            .text_color(theme.text_primary)
            .font_family(self.system_font)
            .font_features(gpui::FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
            .key_context("ActivityManager")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_toggle_pause))
            .on_action(cx.listener(Self::on_refresh_now))
            .on_action(cx.listener(Self::on_toggle_inspector))
            .on_action(cx.listener(Self::on_select_next))
            .on_action(cx.listener(Self::on_select_prev))
            .on_action(cx.listener(Self::on_open_selected_inspector))
            .on_action(cx.listener(Self::on_toggle_selected_expand))
            .on_action(cx.listener(Self::on_reset_columns))
            .on_mouse_move(cx.listener(Self::on_window_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_window_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_window_mouse_up))
            .on_action(cx.listener(|this, _: &ViewFlat, _, cx| {
                this.set_view_mode(ProcessViewMode::Flat, cx);
            }))
            .on_action(cx.listener(|this, _: &ViewGrouped, _, cx| {
                this.set_view_mode(ProcessViewMode::Grouped, cx);
            }))
            .on_action(cx.listener(|this, _: &ViewTree, _, cx| {
                this.set_view_mode(ProcessViewMode::Tree, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowProcesses, _, cx| {
                this.nav = NavSection::Processes;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowPerformance, _, cx| {
                this.nav = NavSection::Performance;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowPorts, _, cx| {
                this.nav = NavSection::Ports;
                this.trigger_ports_scan(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &QuitSelected, _, cx| {
                this.on_quit_selected(false, cx);
            }))
            .on_action(cx.listener(|this, _: &ForceQuitSelected, _, cx| {
                this.on_quit_selected(true, cx);
            }))
            .on_action(cx.listener(Self::on_cycle_theme))
            .on_action(cx.listener(Self::on_dismiss_overlay))
            .child(render_titlebar(self, window, theme, cx))
            .when(self.nav != NavSection::Performance, |el| {
                el.child(render_telemetry(
                    self,
                    window.viewport_size().height < gpui::px(720.),
                    window.viewport_size().width < gpui::px(1140.),
                    theme,
                    cx,
                ))
            })
            .children(render_verdict_banner(self, theme, cx))
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(match self.nav {
                                NavSection::Processes => render_processes_workspace(
                                    self,
                                    f32::from(window.viewport_size().width)
                                        - if show_inspector { INSPECTOR_WIDTH } else { 0. },
                                    theme,
                                    cx,
                                )
                                .into_any_element(),
                                NavSection::Performance => {
                                    render_performance_view(self, theme, cx).into_any_element()
                                }
                                NavSection::Ports => {
                                    render_ports_view(self, theme, cx).into_any_element()
                                }
                            }),
                    )
                    .when(show_inspector, |el| {
                        el.child(render_inspector_panel(self, theme, cx))
                    }),
            )
            .child(render_footer(
                self,
                window.viewport_size().width >= gpui::px(1240.),
                theme,
                cx,
            ))
            .when_some(self.toast.as_ref(), |el, toast| {
                el.child(render_toast(toast, theme))
            })
            .when(cfg!(target_os = "linux"), |el| {
                el.children(super::titlebar::resize_edges(window))
            })
            .when_some(self.pending_confirm.as_ref(), |el, pending| {
                el.child(render_confirm_modal(pending, theme, cx))
            })
    }
}

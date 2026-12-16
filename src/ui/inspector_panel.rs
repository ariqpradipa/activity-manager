//! Right-side Process Inspector drawer with live per-process sparklines, macOS glossary,
//! on-demand open files/sockets/args/env/lineage, and safe process management controls.

use gpui::{ClipboardItem, Context, FontWeight, SharedString, div, prelude::*, px};

use crate::model::format::{format_bytes, format_cpu_pct, format_cpu_time_ns, format_rate};
use crate::system::PLATFORM_META;
use crate::system::control::{ProcessSignal, SafetyTier, classify_safety, reveal_in_file_manager};
use crate::system::process::{ProcessInfo, ProcessStatus};

use super::app_view::ActivityManagerView;
use super::charts::area_chart;
use super::icons::{Icon, icon, process_icon};
use super::state::InspectorTab;
use super::theme::Theme;

pub(super) const INSPECTOR_WIDTH: f32 = 356.;

pub fn render_inspector_panel(
    view: &ActivityManagerView,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let selected = view
        .selected_pid
        .and_then(|pid| view.snapshot.processes.iter().find(|p| p.pid == pid));

    div()
        .w(px(INSPECTOR_WIDTH))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .bg(theme.sidebar_bg)
        .border_l_1()
        .border_color(theme.border)
        .child(match selected {
            None => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1p5()
                .px_6()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child("No Process Selected"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child("Select any process to inspect live CPU, memory, open files, sockets, and actions."),
                )
                .into_any_element(),
            Some(proc) => render_selected_inspector(view, proc, theme, cx).into_any_element(),
        })
}

fn copy_pid(pid: u32, theme: Theme, cx: &mut Context<ActivityManagerView>) -> impl IntoElement {
    div()
        .id("insp-copy-pid")
        .flex()
        .items_center()
        .gap_1()
        .cursor_pointer()
        .text_color(theme.text_secondary)
        .hover(|s| s.text_color(theme.accent))
        .tooltip(super::chrome::hint("Copy PID", theme))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(pid.to_string()));
            this.show_toast(format!("Copied PID {pid}"), false, cx);
        }))
        .child(format!("PID {pid}"))
        .child(icon(Icon::Restore, 13., theme.text_muted))
}

fn render_selected_inspector(
    view: &ActivityManagerView,
    proc: &ProcessInfo,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let pid = proc.pid;
    let name = proc.name.clone();
    let user = proc.user.clone();
    let path_opt = proc.exe_path.clone();
    let safety = classify_safety(pid, &name, proc.uid);
    let is_paused = proc.status == ProcessStatus::Stopped;
    let details = view.inspected_details.as_ref().filter(|d| d.pid == pid);
    let proc_hist = view.selected_history.as_ref().filter(|(p, _)| *p == pid);

    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        // Header
        .child(
            div()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(theme.border)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .child(process_icon(proc, 36., theme))
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .flex_1()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .text_size(px(16.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .truncate()
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1p5()
                                        .text_size(px(11.0))
                                        .text_color(theme.text_muted)
                                        .child(copy_pid(pid, theme, cx))
                                        .child("·")
                                        .child(format!("PPID {}", proc.ppid))
                                        .child("·")
                                        .child(SharedString::from(&proc.user)),
                                ),
                        )
                        .child(
                            div()
                                .id("insp-close")
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .text_size(px(13.0))
                                .text_color(theme.text_muted)
                                .hover(|s| s.bg(theme.badge_bg).text_color(theme.text_primary))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_inspector_panel(cx);
                                }))
                                .child(icon(Icon::Close,16.,theme.text_secondary)),
                        ),
                )
                // Identity badges
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_1p5()
                        .child(tag(proc.kind.label(), theme.accent, theme.accent_soft))
                        .child(tag(proc.arch.label(), theme.text_secondary, theme.badge_bg))
                        .child(tag(
                            proc.status.label(),
                            if is_paused {
                                theme.warning
                            } else {
                                theme.success
                            },
                            if is_paused {
                                theme.warning_soft
                            } else {
                                theme.success_soft
                            },
                        ))
                        .when(proc.is_restricted, |el| {
                            el.child(tag(
                                PLATFORM_META.security_tag_label,
                                theme.warning,
                                theme.warning_soft,
                            ))
                        }),
                )
                // Safe Process Management Action Bar
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_1p5()
                        .pt_0p5()
                        .child(action_btn(
                            "insp-quit",
                            if cfg!(windows) { "End Task" } else { "Quit" },
                            safety == SafetyTier::Blocked,
                            false,
                            theme,
                            {
                                let name = name.clone();
                                let user = user.clone();
                                cx.listener(move |this, _, _, cx| {
                                    this.request_signal(
                                        pid,
                                        name.clone(),
                                        user.to_string(),
                                        ProcessSignal::Terminate,
                                        safety,
                                        cx,
                                    );
                                })
                            },
                        ))
                        .child(action_btn(
                            "insp-force-quit",
                            if cfg!(windows) { "Force End" } else { "Force Quit" },
                            safety == SafetyTier::Blocked,
                            true,
                            theme,
                            {
                                let name = name.clone();
                                let user = user.clone();
                                cx.listener(move |this, _, _, cx| {
                                    this.request_signal(
                                        pid,
                                        name.clone(),
                                        user.to_string(),
                                        ProcessSignal::ForceQuit,
                                        safety,
                                        cx,
                                    );
                                })
                            },
                        ))
                        .child(action_btn(
                            "insp-pause-resume",
                            if is_paused { "Resume" } else if cfg!(windows) { "Suspend" } else { "Pause" },
                            safety == SafetyTier::Blocked || safety == SafetyTier::SelfProcess,
                            false,
                            theme,
                            {
                                let name = name.clone();
                                let sig = if is_paused {
                                    ProcessSignal::Resume
                                } else {
                                    ProcessSignal::Suspend
                                };
                                cx.listener(move |this, _, _, cx| {
                                    this.execute_signal_now(pid, &name, sig, cx);
                                })
                            },
                        ))
                        .when_some(path_opt.clone(), |el, path| {
                            el.child(action_btn(
                                "insp-reveal",
                                "Reveal",
                                false,
                                false,
                                theme,
                                cx.listener(move |this, _, _, cx| {
                                    match reveal_in_file_manager(&path) {
                                        Ok(()) => this.show_toast(
                                            PLATFORM_META.revealed_toast_label,
                                            false,
                                            cx,
                                        ),
                                        Err(e) => this.show_toast(e, true, cx),
                                    }
                                }),
                            ))
                        }),
                ),
        )
        // Sub-tabs
        .child(
            div()
                .px_3()
                .py_1p5()
                .border_b_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_row()
                .gap_1()
                .children(InspectorTab::ALL.into_iter().map(|tab| {
                    let active = view.inspector_tab == tab;
                    div()
                        .id(SharedString::from(format!("insp-tab-{}", tab.label())))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .text_size(px(11.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .bg(if active {
                            theme.accent_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .text_color(if active {
                            theme.accent
                        } else {
                            theme.text_secondary
                        })
                        .hover(|s| {
                            if active {
                                s
                            } else {
                                s.bg(theme.row_hover).text_color(theme.text_primary)
                            }
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.inspector_tab = tab;
                            if tab != InspectorTab::Overview {
                                this.refresh_inspector(cx);
                            }
                            cx.notify();
                        }))
                        .child(tab.label())
                })),
        )
        // Scrollable Body
        .child(
            div()
                .id("insp-body-scroll")
                .flex_1()
                .overflow_y_scroll()
                .p_3p5()
                .flex()
                .flex_col()
                .gap_3()
                // Glossary explanation if available
                .when_some(proc.glossary, |el, g| {
                    el.child(
                        div()
                            .p_2p5()
                            .rounded_lg()
                            .bg(theme.accent_soft)
                            .border_1()
                            .border_color(theme.row_selected_border)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent)
                                    .child(g.label)
                                    .child(g.category),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_primary)
                                    .child(g.summary),
                            ),
                    )
                })
                // Honest OS security boundary notice
                .when(proc.is_restricted, |el| {
                    let note = details
                        .and_then(|d| d.restriction_note.clone())
                        .unwrap_or_else(|| {
                            format!(
                                "{} security boundary: Process {pid} ({}) is protected by OS privilege separation. Detailed telemetry, open files, and termination may require elevated privileges.",
                                PLATFORM_META.os_name, proc.user
                            )
                        });
                    el.child(
                        div()
                            .p_2p5()
                            .rounded_lg()
                            .bg(theme.warning_soft)
                            .border_1()
                            .border_color(Theme::with_alpha(theme.warning, 0.45))
                            .text_size(px(11.0))
                            .text_color(theme.text_primary)
                            .child(note),
                    )
                })
                // Tab content
                .child(match view.inspector_tab {
                    InspectorTab::Overview => {
                        render_overview_tab(proc, proc_hist.map(|(_, h)| h), details, theme)
                            .into_any_element()
                    }
                    InspectorTab::FilesAndSockets => {
                        render_files_sockets_tab(details, theme, cx).into_any_element()
                    }
                    InspectorTab::ArgsAndEnv => {
                        render_args_env_tab(proc, details, theme, cx).into_any_element()
                    }
                    InspectorTab::Lineage => {
                        render_lineage_tab(details, theme, cx).into_any_element()
                    }
                }),
        )
}

fn render_overview_tab(
    proc: &ProcessInfo,
    history: Option<&crate::system::process::ProcessHistory>,
    details: Option<&crate::system::inspect::ProcessDetails>,
    theme: Theme,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_3()
        // Live Process CPU + Memory Sparklines
        .when_some(history, |el, h| {
            let max_cpu = h.cpu.iter().copied().fold(10.0f32, f32::max).max(10.0);
            let max_mem = h
                .memory_mb
                .iter()
                .copied()
                .fold(32.0f32, f32::max)
                .max(32.0);
            el.child(
                div()
                    .p_2p5()
                    .rounded_lg()
                    .bg(theme.surface_bg)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_between()
                            .text_size(px(11.0))
                            .child(div().text_color(theme.text_muted).child("Live CPU History"))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.cpu_user)
                                    .child(
                                        proc.cpu_pct
                                            .map(format_cpu_pct)
                                            .unwrap_or_else(|| "—".into()),
                                    ),
                            ),
                    )
                    .child(area_chart(
                        &h.cpu,
                        max_cpu * 1.15,
                        theme.cpu_user,
                        Some(theme.border_subtle),
                        px(44.0),
                        1.5,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_between()
                            .text_size(px(11.0))
                            .pt_1()
                            .child(
                                div()
                                    .text_color(theme.text_muted)
                                    .child("Physical Footprint"),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.mem_app)
                                    .child(
                                        proc.memory_footprint
                                            .map(format_bytes)
                                            .unwrap_or_else(|| "—".into()),
                                    ),
                            ),
                    )
                    .child(area_chart(
                        &h.memory_mb,
                        max_mem * 1.15,
                        theme.mem_app,
                        Some(theme.border_subtle),
                        px(40.0),
                        1.5,
                    ))
                    .when(
                        h.net_kbs.iter().any(|&v| v > 0.05)
                            || proc.net_total_bytes().is_some_and(|t| t > 0),
                        |el| {
                            let max_net =
                                h.net_kbs.iter().copied().fold(16.0f32, f32::max).max(16.0);
                            el.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_between()
                                    .text_size(px(11.0))
                                    .pt_1()
                                    .child(div().text_color(theme.text_muted).child("Network I/O"))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.net_rx)
                                            .child(
                                                proc.net_total_bps()
                                                    .map(format_rate)
                                                    .unwrap_or_else(|| "—".into()),
                                            ),
                                    ),
                            )
                            .child(area_chart(
                                &h.net_kbs,
                                max_net * 1.15,
                                theme.net_rx,
                                Some(theme.border_subtle),
                                px(36.0),
                                1.5,
                            ))
                        },
                    ),
            )
        })
        // Memory & CPU breakdown
        .child(kv_section(
            "Resources",
            vec![
                (
                    "CPU Usage",
                    proc.cpu_pct
                        .map(format_cpu_pct)
                        .unwrap_or_else(|| "Protected".into()),
                ),
                (
                    "CPU Time",
                    proc.cpu_time_ns
                        .map(format_cpu_time_ns)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Physical Footprint",
                    proc.memory_footprint
                        .map(format_bytes)
                        .unwrap_or_else(|| "Protected".into()),
                ),
                (
                    "Peak Footprint",
                    proc.memory_peak
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Resident (RSS)",
                    proc.memory_rss
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Virtual Memory",
                    proc.memory_virtual
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Idle Wakeups/s",
                    proc.idle_wakeups_ps
                        .map(|w| format!("{w:.1}/s"))
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Threads",
                    proc.threads
                        .map(|t| t.to_string())
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    if cfg!(windows) {
                        "Handles"
                    } else {
                        "Open Descriptors"
                    },
                    proc.open_fds
                        .map(|f| f.to_string())
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    if cfg!(windows) {
                        "Priority"
                    } else {
                        "Nice Priority"
                    },
                    proc.nice.to_string(),
                ),
            ],
            theme,
        ))
        // Disk I/O breakdown
        .child(kv_section(
            "Disk I/O",
            vec![
                (
                    "Read Rate",
                    proc.disk_read_bps
                        .map(format_rate)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Write Rate",
                    proc.disk_write_bps
                        .map(format_rate)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Total Read",
                    proc.disk_read_total
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Total Written",
                    proc.disk_write_total
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
            ],
            theme,
        ))
        // Network I/O breakdown (per-process via macOS nettop stream)
        .child(kv_section(
            "Network I/O",
            vec![
                (
                    "Download Rate",
                    proc.net_rx_bps
                        .map(format_rate)
                        .unwrap_or_else(|| "Warming up…".into()),
                ),
                (
                    "Upload Rate",
                    proc.net_tx_bps
                        .map(format_rate)
                        .unwrap_or_else(|| "Warming up…".into()),
                ),
                (
                    "Total Received",
                    proc.net_rx_total
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
                (
                    "Total Sent",
                    proc.net_tx_total
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".into()),
                ),
            ],
            theme,
        ))
        .when_some(details, |el, d| {
            el.child(kv_section(
                if cfg!(windows) {
                    "Handle Summary"
                } else {
                    "Descriptor Summary"
                },
                if cfg!(windows) {
                    vec![
                        ("Sockets", d.fd_breakdown.sockets.to_string()),
                        ("Other handles", d.fd_breakdown.other.to_string()),
                    ]
                } else {
                    vec![
                        ("Files", d.fd_breakdown.files.to_string()),
                        ("Sockets", d.fd_breakdown.sockets.to_string()),
                        ("Pipes", d.fd_breakdown.pipes.to_string()),
                        (
                            if cfg!(target_os = "linux") {
                                "Anonymous inodes"
                            } else {
                                "Kqueues"
                            },
                            d.fd_breakdown.kqueues.to_string(),
                        ),
                    ]
                },
                theme,
            ))
        })
}

fn render_files_sockets_tab(
    details: Option<&crate::system::inspect::ProcessDetails>,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let Some(d) = details else {
        return div()
            .text_size(px(12.0))
            .text_color(theme.text_muted)
            .child("Loading descriptors...")
            .into_any_element();
    };

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(format!("Sockets ({})", d.sockets.len())),
                )
                .child(
                    div()
                        .id("insp-refresh-fds")
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(theme.surface_bg)
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(10.5))
                        .text_color(theme.text_secondary)
                        .hover(|s| s.text_color(theme.text_primary))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.refresh_inspector(cx);
                        }))
                        .child("Refresh"),
                ),
        )
        .child(if d.sockets.is_empty() {
            div()
                .text_size(px(11.0))
                .text_color(theme.text_muted)
                .child("No readable sockets.")
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .children(d.sockets.iter().take(40).map(|s| {
                    let desc = if s.protocol == "UNIX" {
                        format!("UNIX {}", s.local_addr)
                    } else if s.remote_port > 0 {
                        format!(
                            "{} {}:{} → {}:{} ({})",
                            s.protocol,
                            s.local_addr,
                            s.local_port,
                            s.remote_addr,
                            s.remote_port,
                            s.state
                        )
                    } else {
                        format!(
                            "{} {}:{} ({})",
                            s.protocol, s.local_addr, s.local_port, s.state
                        )
                    };
                    div()
                        .px_2()
                        .py_1()
                        .rounded_sm()
                        .bg(theme.surface_bg)
                        .text_size(px(10.5))
                        .text_color(theme.text_secondary)
                        .truncate()
                        .child(desc)
                }))
                .into_any_element()
        })
        .when(cfg!(windows), |el| {
            el.child(format!("{} open handles", d.fd_breakdown.total))
        })
        .when(!cfg!(windows), |el| {
            el.child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(format!("Open Files ({})", d.open_files.len())),
            )
            .child(if d.open_files.is_empty() {
                div()
                    .text_size(px(11.0))
                    .text_color(theme.text_muted)
                    .child("No readable open file paths.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(d.open_files.iter().take(60).map(|f| {
                        div()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(theme.surface_bg)
                            .text_size(px(10.5))
                            .text_color(theme.text_secondary)
                            .truncate()
                            .child(f.clone())
                    }))
                    .into_any_element()
            })
        })
        .into_any_element()
}

fn render_args_env_tab(
    proc: &ProcessInfo,
    details: Option<&crate::system::inspect::ProcessDetails>,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let exe_path = proc.exe_path.clone();

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child("Executable Path"),
                        )
                        .when_some(exe_path.clone(), |el, p| {
                            el.child(
                                div()
                                    .id("insp-copy-path")
                                    .text_size(px(10.5))
                                    .text_color(theme.accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            p.to_string(),
                                        ));
                                        this.show_toast("Copied executable path", false, cx);
                                    }))
                                    .child("Copy"),
                            )
                        }),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_md()
                        .bg(theme.surface_bg)
                        .text_size(px(11.0))
                        .text_color(theme.text_secondary)
                        .child(
                            exe_path
                                .as_ref()
                                .map(SharedString::from)
                                .unwrap_or_else(|| SharedString::from("Unavailable")),
                        ),
                ),
        )
        .when_some(details.and_then(|d| d.cwd.clone()), |el, cwd| {
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("Working Directory"),
                    )
                    .child(
                        div()
                            .p_2()
                            .rounded_md()
                            .bg(theme.surface_bg)
                            .text_size(px(11.0))
                            .text_color(theme.text_secondary)
                            .child(cwd),
                    ),
            )
        })
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child("Command Line"),
                )
                .child(
                    div()
                        .p_2()
                        .rounded_md()
                        .bg(theme.surface_bg)
                        .text_size(px(11.0))
                        .text_color(theme.text_secondary)
                        .child(
                            proc.command_line
                                .as_ref()
                                .map(SharedString::from)
                                .unwrap_or_else(|| {
                                    SharedString::from("Unavailable (protected process)")
                                }),
                        ),
                ),
        )
        .when_some(details.filter(|d| !d.env.is_empty()), |el, d| {
            el.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(format!("Environment ({})", d.env.len())),
                    )
                    .children(d.env.iter().take(40).map(|(k, v)| {
                        div()
                            .px_2()
                            .py_1()
                            .rounded_sm()
                            .bg(theme.surface_bg)
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent)
                                    .child(k.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme.text_secondary)
                                    .truncate()
                                    .child(v.clone()),
                            )
                    })),
            )
        })
}

fn render_lineage_tab(
    details: Option<&crate::system::inspect::ProcessDetails>,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let Some(d) = details else {
        return div()
            .text_size(px(12.0))
            .text_color(theme.text_muted)
            .child("Loading hierarchy...")
            .into_any_element();
    };

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child("Parent Chain"),
                )
                .child(if d.parent_chain.is_empty() {
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.text_muted)
                        .child("Root process (no parent).")
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(d.parent_chain.iter().map(|node| {
                            let target_pid = node.pid;
                            div()
                                .id(SharedString::from(format!("lin-p-{target_pid}")))
                                .px_2p5()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.surface_bg)
                                .hover(|s| s.bg(theme.surface_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_pid(target_pid, cx);
                                    this.refresh_inspector(cx);
                                    cx.notify();
                                }))
                                .flex()
                                .flex_row()
                                .justify_between()
                                .text_size(px(12.0))
                                .child(
                                    div()
                                        .text_color(theme.text_primary)
                                        .child(node.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_color(theme.text_muted)
                                        .child(format!("PID {target_pid}")),
                                )
                        }))
                        .into_any_element()
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(format!("Child Processes ({})", d.children.len())),
                )
                .child(if d.children.is_empty() {
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.text_muted)
                        .child("No child processes.")
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(d.children.iter().take(50).map(|node| {
                            let target_pid = node.pid;
                            div()
                                .id(SharedString::from(format!("lin-c-{target_pid}")))
                                .px_2p5()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.surface_bg)
                                .hover(|s| s.bg(theme.surface_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_pid(target_pid, cx);
                                    this.refresh_inspector(cx);
                                    cx.notify();
                                }))
                                .flex()
                                .flex_row()
                                .justify_between()
                                .text_size(px(12.0))
                                .child(
                                    div()
                                        .text_color(theme.text_primary)
                                        .child(node.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_color(theme.text_muted)
                                        .child(format!("PID {target_pid}")),
                                )
                        }))
                        .into_any_element()
                }),
        )
        .into_any_element()
}

fn kv_section(
    title: &'static str,
    rows: Vec<(&'static str, String)>,
    theme: Theme,
) -> impl IntoElement {
    div()
        .px_1()
        .py_2()
        .border_t_1()
        .border_color(theme.border)
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .text_size(px(13.))
                .pb_1()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title),
        )
        .children(rows.into_iter().map(|(k, v)| {
            div()
                .flex()
                .flex_row()
                .justify_between()
                .items_center()
                .text_size(px(12.0))
                .child(div().text_color(theme.text_secondary).child(k))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child(v),
                )
        }))
}

fn tag(label: &'static str, fg: gpui::Hsla, bg: gpui::Hsla) -> impl IntoElement {
    div()
        .px_2()
        .py(px(1.5))
        .rounded_full()
        .bg(bg)
        .text_size(px(10.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label)
}

fn action_btn(
    id: &'static str,
    label: &'static str,
    disabled: bool,
    danger: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let base = div()
        .id(id)
        .when(id == "insp-reveal", |el| {
            el.tooltip(super::chrome::hint(
                PLATFORM_META.reveal_action_label,
                theme,
            ))
        })
        .flex_1()
        .flex()
        .justify_center()
        .whitespace_nowrap()
        .py_1p5()
        .rounded_md()
        .border_1()
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .bg(if disabled {
            theme.badge_bg
        } else if danger {
            theme.danger_soft
        } else {
            theme.surface_bg
        })
        .border_color(if disabled {
            theme.border_subtle
        } else if danger {
            Theme::with_alpha(theme.danger, 0.45)
        } else {
            theme.border
        })
        .text_color(if disabled {
            theme.text_muted
        } else if danger {
            theme.danger
        } else {
            theme.text_primary
        })
        .child(label);

    if disabled {
        base
    } else {
        base.cursor_pointer()
            .hover(|s| {
                s.bg(if danger {
                    Theme::with_alpha(theme.danger, 0.28)
                } else {
                    theme.surface_hover
                })
            })
            .on_click(on_click)
    }
}

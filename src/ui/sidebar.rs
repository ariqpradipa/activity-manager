//! Native macOS vibrant left sidebar with navigation and live Metal mini-sparklines.

use gpui::{Context, FontWeight, SharedString, div, prelude::*, px};

use crate::model::format::{format_bytes, format_cpu_pct, format_duration_uptime, format_rate};
use crate::system::verdict::Severity;

use super::app_view::ActivityManagerView;
use super::charts::{area_chart, auto_scale_max, dual_area_chart};
use super::state::{NavSection, PerfTab};
use super::theme::Theme;

pub fn render_sidebar(
    view: &ActivityManagerView,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let snap = &view.snapshot;
    let hist = &view.history;

    let proc_count = snap.processes.len();
    let listen_count = view.ports.listening.len();

    let verdict_color = match snap.verdict.overall {
        Severity::Healthy => theme.success,
        Severity::Advisory => theme.accent,
        Severity::Warning => theme.warning,
        Severity::Critical => theme.danger,
    };
    let verdict_label = match snap.verdict.overall {
        Severity::Healthy => "System Healthy",
        Severity::Advisory => "Advisory",
        Severity::Warning => "Attention Needed",
        Severity::Critical => "Critical Pressure",
    };

    div()
        .w(px(222.0))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .justify_between()
        .bg(theme.sidebar_bg)
        .border_r_1()
        .border_color(theme.border)
        .px_2p5()
        .py_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .overflow_hidden()
                // Primary Navigation
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(section_heading("MONITOR", theme))
                        .child(nav_item(
                            "nav-processes",
                            "Processes",
                            Some(proc_count.to_string()),
                            view.nav == NavSection::Processes,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.nav = NavSection::Processes;
                                cx.notify();
                            }),
                        ))
                        .child(nav_item(
                            "nav-performance",
                            "Performance",
                            None,
                            view.nav == NavSection::Performance,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.nav = NavSection::Performance;
                                cx.notify();
                            }),
                        ))
                        .child(nav_item(
                            "nav-ports",
                            "Ports & Sockets",
                            (listen_count > 0).then(|| listen_count.to_string()),
                            view.nav == NavSection::Ports,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.nav = NavSection::Ports;
                                this.trigger_ports_scan(cx);
                                cx.notify();
                            }),
                        )),
                )
                // Live Telemetry Cards
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(section_heading("LIVE TELEMETRY", theme))
                        .child(telemetry_card(
                            "sb-cpu",
                            "CPU",
                            format_cpu_pct(snap.cpu.total_pct),
                            format!(
                                "{}L · {:.2} load",
                                snap.cpu.topology.logical_cores, snap.cpu.load_avg[0]
                            ),
                            view.nav == NavSection::Performance && view.perf_tab == PerfTab::Cpu,
                            theme.cpu_user,
                            theme,
                            dual_area_chart(
                                &hist.cpu_total,
                                &hist.cpu_system,
                                100.0,
                                theme.cpu_user,
                                theme.cpu_system,
                                None,
                                px(26.0),
                            ),
                            cx.listener(|this, _, _, cx| {
                                this.nav = NavSection::Performance;
                                this.perf_tab = PerfTab::Cpu;
                                cx.notify();
                            }),
                        ))
                        .child(telemetry_card(
                            "sb-mem",
                            "Memory",
                            format!("{:.0}%", snap.memory.used_pct),
                            format!(
                                "{} / {}",
                                format_bytes(snap.memory.used_bytes),
                                format_bytes(snap.memory.total_bytes)
                            ),
                            view.nav == NavSection::Performance && view.perf_tab == PerfTab::Memory,
                            theme.mem_app,
                            theme,
                            area_chart(&hist.memory_pct, 100.0, theme.mem_app, None, px(26.0), 1.5),
                            cx.listener(|this, _, _, cx| {
                                this.nav = NavSection::Performance;
                                this.perf_tab = PerfTab::Memory;
                                cx.notify();
                            }),
                        ))
                        .child(telemetry_card(
                            "sb-gpu",
                            "GPU",
                            format!("{:.0}%", snap.gpu.primary_util_pct),
                            format_bytes(snap.gpu.primary_memory_in_use_bytes),
                            view.nav == NavSection::Performance && view.perf_tab == PerfTab::Gpu,
                            theme.gpu,
                            theme,
                            area_chart(&hist.gpu_pct, 100.0, theme.gpu, None, px(26.0), 1.5),
                            cx.listener(|this, _, _, cx| {
                                this.nav = NavSection::Performance;
                                this.perf_tab = PerfTab::Gpu;
                                cx.notify();
                            }),
                        ))
                        .child(telemetry_card(
                            "sb-disk",
                            "Disk I/O",
                            format_rate(snap.disk.read_bps + snap.disk.write_bps),
                            format!(
                                "R {} · W {}",
                                format_rate(snap.disk.read_bps),
                                format_rate(snap.disk.write_bps)
                            ),
                            view.nav == NavSection::Performance && view.perf_tab == PerfTab::Disk,
                            theme.disk_read,
                            theme,
                            dual_area_chart(
                                &hist.disk_read_mbs,
                                &hist.disk_write_mbs,
                                auto_scale_max(&hist.disk_read_mbs, &hist.disk_write_mbs, 5.0),
                                theme.disk_read,
                                theme.disk_write,
                                None,
                                px(24.0),
                            ),
                            cx.listener(|this, _, _, cx| {
                                this.nav = NavSection::Performance;
                                this.perf_tab = PerfTab::Disk;
                                cx.notify();
                            }),
                        ))
                        .child(telemetry_card(
                            "sb-net",
                            "Network",
                            format_rate(snap.network.rx_bps + snap.network.tx_bps),
                            format!(
                                "↓ {} · ↑ {}",
                                format_rate(snap.network.rx_bps),
                                format_rate(snap.network.tx_bps)
                            ),
                            view.nav == NavSection::Performance
                                && view.perf_tab == PerfTab::Network,
                            theme.net_rx,
                            theme,
                            dual_area_chart(
                                &hist.net_rx_kbs,
                                &hist.net_tx_kbs,
                                auto_scale_max(&hist.net_rx_kbs, &hist.net_tx_kbs, 64.0),
                                theme.net_rx,
                                theme.net_tx,
                                None,
                                px(24.0),
                            ),
                            cx.listener(|this, _, _, cx| {
                                this.nav = NavSection::Performance;
                                this.perf_tab = PerfTab::Network;
                                cx.notify();
                            }),
                        ))
                        .when(snap.power.battery.present, |el| {
                            let bat = &snap.power.battery;
                            let status = if bat.is_charging {
                                "Charging"
                            } else if bat.external_connected {
                                "AC Power"
                            } else {
                                "Battery"
                            };
                            el.child(
                                div()
                                    .id("sb-power")
                                    .px_2p5()
                                    .py_2()
                                    .rounded_lg()
                                    .bg(
                                        if view.nav == NavSection::Performance
                                            && view.perf_tab == PerfTab::Power
                                        {
                                            theme.row_selected
                                        } else {
                                            theme.surface_bg
                                        },
                                    )
                                    .border_1()
                                    .border_color(
                                        if view.nav == NavSection::Performance
                                            && view.perf_tab == PerfTab::Power
                                        {
                                            theme.row_selected_border
                                        } else {
                                            theme.border_subtle
                                        },
                                    )
                                    .hover(|s| s.bg(theme.surface_hover))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.nav = NavSection::Performance;
                                        this.perf_tab = PerfTab::Power;
                                        cx.notify();
                                    }))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child("Battery"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .text_color(theme.text_muted)
                                                    .child(status),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(
                                                if bat.charge_pct <= 15 && !bat.is_charging {
                                                    theme.danger
                                                } else if bat.is_charging {
                                                    theme.success
                                                } else {
                                                    theme.text_primary
                                                },
                                            )
                                            .child(format!("{}%", bat.charge_pct)),
                                    ),
                            )
                        }),
                ),
        )
        // Bottom System Status Card
        .child(
            div()
                .mt_2()
                .pt_2p5()
                .border_t_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(div().size(px(7.0)).rounded_full().bg(verdict_color))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(verdict_label),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(10.0))
                        .text_color(theme.text_muted)
                        .child(format!("Up {}", format_duration_uptime(snap.cpu.uptime)))
                        .child(format!(
                            "{:.1}ms",
                            snap.sweep_duration.as_secs_f64() * 1000.0
                        )),
                ),
        )
}

fn section_heading(label: &'static str, theme: Theme) -> impl IntoElement {
    div()
        .px_2()
        .pb_1()
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_muted)
        .child(label)
}

fn nav_item(
    id: &'static str,
    label: &'static str,
    badge: Option<String>,
    active: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(30.0))
        .px_2p5()
        .rounded_md()
        .cursor_pointer()
        .bg(if active {
            theme.accent_soft
        } else {
            gpui::transparent_black()
        })
        .hover(|s| if active { s } else { s.bg(theme.row_hover) })
        .on_click(on_click)
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    theme.accent
                } else {
                    theme.text_primary
                })
                .child(label),
        )
        .when_some(badge, |el, b| {
            el.child(
                div()
                    .px_1p5()
                    .py(px(1.0))
                    .rounded_full()
                    .bg(if active {
                        Theme::with_alpha(theme.accent, 0.22)
                    } else {
                        theme.badge_bg
                    })
                    .text_size(px(10.0))
                    .text_color(if active {
                        theme.accent
                    } else {
                        theme.text_secondary
                    })
                    .child(b),
            )
        })
}

#[allow(clippy::too_many_arguments)]
fn telemetry_card(
    id: &'static str,
    title: &'static str,
    value: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    active: bool,
    accent: gpui::Hsla,
    theme: Theme,
    sparkline: impl IntoElement,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2p5()
        .py_1p5()
        .rounded_lg()
        .bg(if active {
            theme.row_selected
        } else {
            theme.surface_bg
        })
        .border_1()
        .border_color(if active {
            theme.row_selected_border
        } else {
            theme.border_subtle
        })
        .hover(|s| if active { s } else { s.bg(theme.surface_hover) })
        .cursor_pointer()
        .on_click(on_click)
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .child(div().size(px(6.0)).rounded_full().bg(accent))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(title),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(value.into()),
                ),
        )
        .child(sparkline)
        .child(
            div()
                .text_size(px(10.0))
                .text_color(theme.text_muted)
                .truncate()
                .child(subtitle.into()),
        )
}

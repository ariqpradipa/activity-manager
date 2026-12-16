//! Dedicated Performance & Hardware Telemetry Dashboard.
//!
//! Includes Overview grid + deep dives for CPU (P-core/E-core matrix), Memory (Activity Monitor
//! exact composition + pressure + active swap rate), GPU (Device/Renderer/Tiler + unified memory),
//! Disk (Read/Write IOPS + mounted volumes), Network (interfaces + throughput), and Power & Thermal.

use gpui::{Context, FontWeight, SharedString, div, prelude::*, px};

use crate::model::format::{
    format_bytes, format_cpu_pct, format_duration_uptime, format_link_speed, format_rate,
    format_storage_bytes,
};
use crate::model::view_model::{ProcessViewMode, SortColumn, SortDirection, top_network_groups};
use crate::system::PLATFORM_META;
use crate::system::cpu::CoreKind;
use crate::system::memory::MemoryPressure;
use crate::system::power::ThermalState;

use super::app_view::ActivityManagerView;
use super::charts::{area_chart, auto_scale_max, dual_area_chart, progress_bar, stacked_bar};
use super::icons::{Icon, icon};
use super::state::{NavSection, PerfTab};
use super::theme::Theme;

pub fn render_performance_view(
    view: &ActivityManagerView,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    div()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(theme.window_bg)
        // Sub-navigation strip
        .child(
            div()
                .px_5()
                .py_4()
                .flex_shrink_0()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.panel_bg)
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .child(
                    div()
                        .flex_1()
                        .text_size(px(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Performance"),
                )
                .children(PerfTab::ALL.into_iter().map(|tab| {
                    let active = view.perf_tab == tab;
                    div()
                        .id(SharedString::from(format!("perf-tab-{}", tab.label())))
                        .px_2p5()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .py_1p5()
                        .rounded_md()
                        .text_size(px(12.0))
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
                            this.perf_tab = tab;
                            cx.notify();
                        }))
                        .child(icon(
                            tab.glyph(),
                            16.,
                            if active {
                                theme.accent
                            } else {
                                theme.text_secondary
                            },
                        ))
                        .child(tab.label())
                })),
        )
        // Scrollable detail canvas
        .child(
            div()
                .id("perf-scroll-body")
                .flex_1()
                .overflow_y_scroll()
                .p_5()
                .child(match view.perf_tab {
                    PerfTab::Overview => render_overview(view, theme, cx).into_any_element(),
                    PerfTab::Cpu => render_cpu_detail(view, theme).into_any_element(),
                    PerfTab::Memory => render_memory_detail(view, theme).into_any_element(),
                    PerfTab::Gpu => render_gpu_detail(view, theme).into_any_element(),
                    PerfTab::Disk => render_disk_detail(view, theme).into_any_element(),
                    PerfTab::Network => render_network_detail(view, theme, cx).into_any_element(),
                    PerfTab::Power => render_power_detail(view, theme).into_any_element(),
                }),
        )
}

fn render_overview(
    view: &ActivityManagerView,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let snap = &view.snapshot;
    let hist = &view.history;

    let mem_tot = snap.memory.total_bytes.max(1) as f32;
    let disk_ceil = auto_scale_max(&hist.disk_read_mbs, &hist.disk_write_mbs, 5.0);
    let net_ceil = auto_scale_max(&hist.net_rx_kbs, &hist.net_tx_kbs, 64.0);

    div()
        .flex()
        .flex_col()
        .gap_4()
        // Row 1: CPU + Memory cards
        .child(
            div()
                .flex()
                .flex_row()
                .gap_3()
                .child(
                    card(theme)
                        .id("ov-cpu")
                        .hover(|s| s.border_color(theme.border_strong).bg(theme.sidebar_bg))
                        .flex_1()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.perf_tab = PerfTab::Cpu;
                            cx.notify();
                        }))
                        .child(card_header(
                            "CPU",
                            &snap.cpu.topology.brand,
                            format_cpu_pct(snap.cpu.total_pct),
                            theme.cpu_user,
                            theme,
                        ))
                        .child(dual_area_chart(
                            &hist.cpu_total,
                            &hist.cpu_system,
                            100.0,
                            theme.cpu_user,
                            theme.cpu_system,
                            Some(theme.border_subtle),
                            px(131.),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .text_size(px(12.))
                                .text_color(theme.text_secondary)
                                .child(format!(
                                    "User {:.1}% · Sys {:.1}%",
                                    snap.cpu.user_pct, snap.cpu.system_pct
                                ))
                                .child(if cfg!(windows) {
                                    format!("{} threads", snap.cpu.kernel_threads)
                                } else {
                                    format!(
                                        "Load {:.2} / {:.2} / {:.2}",
                                        snap.cpu.load_avg[0],
                                        snap.cpu.load_avg[1],
                                        snap.cpu.load_avg[2]
                                    )
                                }),
                        ),
                )
                .child(
                    card(theme)
                        .id("ov-mem")
                        .hover(|s| s.border_color(theme.border_strong).bg(theme.sidebar_bg))
                        .flex_1()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.perf_tab = PerfTab::Memory;
                            cx.notify();
                        }))
                        .child(card_header(
                            "Memory",
                            format!("Pressure: {}", snap.memory.pressure.label()),
                            format!(
                                "{} / {}",
                                format_bytes(snap.memory.used_bytes),
                                format_bytes(snap.memory.total_bytes)
                            ),
                            pressure_color(snap.memory.pressure, theme),
                            theme,
                        ))
                        .child(area_chart(
                            &hist.memory_pct,
                            100.0,
                            theme.mem_app,
                            Some(theme.border_subtle),
                            px(111.),
                            1.75,
                        ))
                        .child(stacked_bar(
                            &[
                                (snap.memory.app_bytes as f32 / mem_tot, theme.mem_app),
                                (snap.memory.wired_bytes as f32 / mem_tot, theme.mem_wired),
                                (
                                    snap.memory.compressed_bytes as f32 / mem_tot,
                                    theme.mem_compressed,
                                ),
                                (snap.memory.cached_bytes as f32 / mem_tot, theme.mem_cached),
                            ],
                            theme.badge_bg,
                            px(8.0),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .text_size(px(12.))
                                .text_color(theme.text_secondary)
                                .child(format!(
                                    "App {} · {} {}{}",
                                    format_bytes(snap.memory.app_bytes),
                                    PLATFORM_META.kernel_memory_label,
                                    format_bytes(snap.memory.wired_bytes),
                                    if cfg!(windows) {
                                        String::new()
                                    } else {
                                        format!(
                                            " · Comp {}",
                                            format_bytes(snap.memory.compressed_bytes)
                                        )
                                    }
                                ))
                                .child(format!(
                                    "{} {}",
                                    if cfg!(windows) { "Page file" } else { "Swap" },
                                    format_bytes(snap.memory.swap_used_bytes)
                                )),
                        ),
                ),
        )
        // Row 2: GPU + Disk + Network cards
        .child(
            div()
                .flex()
                .flex_row()
                .gap_3()
                .child(
                    card(theme)
                        .id("ov-gpu")
                        .hover(|s| s.border_color(theme.border_strong).bg(theme.sidebar_bg))
                        .flex_1()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.perf_tab = PerfTab::Gpu;
                            cx.notify();
                        }))
                        .when(snap.gpu.devices.is_empty(), |el| {
                            el.child(gpu_unavailable(theme))
                        })
                        .when(!snap.gpu.devices.is_empty(), |el| {
                            el.child(card_header(
                                "GPU",
                                &snap.gpu.primary_name,
                                format!("{:.0}%", snap.gpu.primary_util_pct),
                                theme.gpu,
                                theme,
                            ))
                            .child(area_chart(
                                &hist.gpu_pct,
                                100.0,
                                theme.gpu,
                                Some(theme.border_subtle),
                                px(98.),
                                1.75,
                            ))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.text_secondary)
                                    .child(format!(
                                        "{} in use",
                                        format_bytes(snap.gpu.primary_memory_in_use_bytes)
                                    )),
                            )
                        }),
                )
                .child(
                    card(theme)
                        .id("ov-disk")
                        .hover(|s| s.border_color(theme.border_strong).bg(theme.sidebar_bg))
                        .flex_1()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.perf_tab = PerfTab::Disk;
                            cx.notify();
                        }))
                        .child(card_header(
                            "Disk I/O",
                            format!("Active {:.0}%", snap.disk.active_pct),
                            format_rate(snap.disk.read_bps + snap.disk.write_bps),
                            theme.disk_read,
                            theme,
                        ))
                        .child(dual_area_chart(
                            &hist.disk_read_mbs,
                            &hist.disk_write_mbs,
                            disk_ceil,
                            theme.disk_read,
                            theme.disk_write,
                            Some(theme.border_subtle),
                            px(98.),
                        ))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.text_secondary)
                                .child(format!(
                                    "R {} · W {}",
                                    format_rate(snap.disk.read_bps),
                                    format_rate(snap.disk.write_bps)
                                )),
                        ),
                )
                .child(
                    card(theme)
                        .id("ov-net")
                        .hover(|s| s.border_color(theme.border_strong).bg(theme.sidebar_bg))
                        .flex_1()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.perf_tab = PerfTab::Network;
                            cx.notify();
                        }))
                        .child(card_header(
                            "Network",
                            match snap.network.interfaces.len() {
                                1 => "1 interface".to_string(),
                                n => format!("{n} interfaces"),
                            },
                            format_rate(snap.network.rx_bps + snap.network.tx_bps),
                            theme.net_rx,
                            theme,
                        ))
                        .child(dual_area_chart(
                            &hist.net_rx_kbs,
                            &hist.net_tx_kbs,
                            net_ceil,
                            theme.net_rx,
                            theme.net_tx,
                            Some(theme.border_subtle),
                            px(98.),
                        ))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.text_secondary)
                                .child(format!(
                                    "↓ {} · ↑ {}",
                                    format_rate(snap.network.rx_bps),
                                    format_rate(snap.network.tx_bps)
                                )),
                        ),
                ),
        )
        // Row 3: Hardware summary strip
        .child(
            div()
                .border_t_1()
                .border_color(theme.border)
                .pt_4()
                .px_2()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_between()
                        .gap_4()
                        .child(stat_kv("Chip", &snap.cpu.topology.brand, theme))
                        .child(stat_kv(
                            "Cores",
                            if snap.cpu.topology.performance_cores > 0
                                && snap.cpu.topology.efficiency_cores > 0
                            {
                                format!(
                                    "{} ({}P + {}E)",
                                    snap.cpu.topology.logical_cores,
                                    snap.cpu.topology.performance_cores,
                                    snap.cpu.topology.efficiency_cores
                                )
                            } else {
                                format!("{} logical", snap.cpu.topology.logical_cores)
                            },
                            theme,
                        ))
                        .child(stat_kv("Model", &snap.cpu.topology.model_id, theme))
                        .child(stat_kv("Thermal", snap.power.thermal.label(), theme))
                        .child(stat_kv(
                            "Uptime",
                            format_duration_uptime(snap.cpu.uptime),
                            theme,
                        ))
                        .child(stat_kv(
                            PLATFORM_META.open_resource_label,
                            snap.cpu.open_files_system.to_string(),
                            theme,
                        )),
                ),
        )
}

fn render_cpu_detail(view: &ActivityManagerView, theme: Theme) -> impl IntoElement {
    let cpu = &view.snapshot.cpu;
    let hybrid = cpu.topology.performance_cores > 0 && cpu.topology.efficiency_cores > 0;
    let hist = &view.history;

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            card(theme)
                .child(card_header(
                    "CPU Utilization",
                    if hybrid {
                        format!(
                            "{} · {} logical cores ({}P + {}E)",
                            cpu.topology.brand,
                            cpu.topology.logical_cores,
                            cpu.topology.performance_cores,
                            cpu.topology.efficiency_cores
                        )
                    } else {
                        format!(
                            "{} · {} logical cores",
                            cpu.topology.brand, cpu.topology.logical_cores
                        )
                    },
                    format_cpu_pct(cpu.total_pct),
                    theme.cpu_user,
                    theme,
                ))
                .child(dual_area_chart(
                    &hist.cpu_total,
                    &hist.cpu_system,
                    100.0,
                    theme.cpu_user,
                    theme.cpu_system,
                    Some(theme.border_subtle),
                    px(150.0),
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_6()
                        .pt_1()
                        .child(stat_kv("User", format!("{:.1}%", cpu.user_pct), theme))
                        .child(stat_kv("System", format!("{:.1}%", cpu.system_pct), theme))
                        .child(stat_kv("Idle", format!("{:.1}%", cpu.idle_pct), theme))
                        .when_some(cpu.p_core_avg_pct, |el, v| {
                            el.child(stat_kv("P-Cores Avg", format!("{v:.1}%"), theme))
                        })
                        .when_some(cpu.e_core_avg_pct, |el, v| {
                            el.child(stat_kv("E-Cores Avg", format!("{v:.1}%"), theme))
                        })
                        .when(!cfg!(windows), |el| {
                            el.child(stat_kv(
                                "Load Avg",
                                format!(
                                    "{:.2}, {:.2}, {:.2}",
                                    cpu.load_avg[0], cpu.load_avg[1], cpu.load_avg[2]
                                ),
                                theme,
                            ))
                        })
                        .child(stat_kv("Tasks", cpu.kernel_tasks.to_string(), theme))
                        .child(stat_kv("Threads", cpu.kernel_threads.to_string(), theme)),
                ),
        )
        // Per-Core Utilization Matrix
        .child(
            card(theme)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(if cpu.topology.is_apple_silicon {
                                    "Per-Core Utilization (Apple Silicon Topology)"
                                } else if hybrid {
                                    "Per-Core Utilization (Hybrid P/E Topology)"
                                } else {
                                    "Per-Core Utilization"
                                }),
                        )
                        .when(hybrid, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_3()
                                    .text_size(px(12.))
                                    .child(legend_dot("Performance (P)", theme.p_core, theme))
                                    .child(legend_dot("Efficiency (E)", theme.e_core, theme)),
                            )
                        }),
                )
                .child(div().flex().flex_row().flex_wrap().gap_2().children(
                    cpu.per_core.iter().map(|c| {
                        let color = match c.kind {
                            CoreKind::Performance => theme.p_core,
                            CoreKind::Efficiency => theme.e_core,
                            CoreKind::Standard => theme.cpu_user,
                        };
                        div()
                            .w(px(142.0))
                            .p_2p5()
                            .rounded_md()
                            .bg(theme.surface_bg)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .flex_col()
                            .gap_1p5()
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
                                            .gap_1()
                                            .child(
                                                div()
                                                    .px_1()
                                                    .rounded_sm()
                                                    .bg(Theme::with_alpha(color, 0.2))
                                                    .text_size(px(9.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(color)
                                                    .child(c.kind.short_label()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(theme.text_secondary)
                                                    .child(format!("Core {}", c.index)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child(format!("{:.0}%", c.total_pct)),
                                    ),
                            )
                            .child(progress_bar(
                                c.total_pct / 100.0,
                                color,
                                theme.badge_bg,
                                px(5.0),
                            ))
                    }),
                )),
        )
}

fn render_memory_detail(view: &ActivityManagerView, theme: Theme) -> impl IntoElement {
    let m = &view.snapshot.memory;
    let tot = m.total_bytes.max(1) as f32;
    let p_col = pressure_color(m.pressure, theme);

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            card(theme)
                .child(card_header(
                    "Physical Memory",
                    format!(
                        "Kernel Pressure: {} · Swap Paging: {:.0} pages/s",
                        m.pressure.label(),
                        m.swap_pages_per_sec
                    ),
                    format!(
                        "{} / {} ({:.1}%)",
                        format_bytes(m.used_bytes),
                        format_bytes(m.total_bytes),
                        m.used_pct
                    ),
                    p_col,
                    theme,
                ))
                .child(area_chart(
                    &view.history.memory_pct,
                    100.0,
                    theme.mem_app,
                    Some(theme.border_subtle),
                    px(140.0),
                    1.75,
                ))
                .child(stacked_bar(
                    &[
                        (m.app_bytes as f32 / tot, theme.mem_app),
                        (m.wired_bytes as f32 / tot, theme.mem_wired),
                        (m.compressed_bytes as f32 / tot, theme.mem_compressed),
                        (m.cached_bytes as f32 / tot, theme.mem_cached),
                    ],
                    theme.badge_bg,
                    px(12.0),
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_5()
                        .pt_1()
                        .child(legend_dot(
                            format!("App Memory: {}", format_bytes(m.app_bytes)),
                            theme.mem_app,
                            theme,
                        ))
                        .child(legend_dot(
                            format!(
                                "{}: {}",
                                PLATFORM_META.kernel_memory_label,
                                format_bytes(m.wired_bytes)
                            ),
                            theme.mem_wired,
                            theme,
                        ))
                        .when(!cfg!(windows), |el| {
                            el.child(legend_dot(
                                format!("Compressed: {}", format_bytes(m.compressed_bytes)),
                                theme.mem_compressed,
                                theme,
                            ))
                        })
                        .child(legend_dot(
                            format!("Cached Files: {}", format_bytes(m.cached_bytes)),
                            theme.mem_cached,
                            theme,
                        )),
                ),
        )
        .child(
            card(theme).child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_6()
                    .child(stat_kv("Available", format_bytes(m.available_bytes), theme))
                    .when(!cfg!(windows), |el| {
                        el.child(stat_kv("Free Pages", format_bytes(m.free_bytes), theme))
                    })
                    .child(stat_kv(
                        if cfg!(windows) {
                            "Page file (est.)"
                        } else {
                            "Swap Used"
                        },
                        format!(
                            "{} / {}",
                            format_bytes(m.swap_used_bytes),
                            format_bytes(m.swap_total_bytes)
                        ),
                        theme,
                    ))
                    .when(cfg!(target_os = "macos"), |el| {
                        el.child(stat_kv(
                            "Swap Encryption",
                            if m.swap_encrypted {
                                "Encrypted"
                            } else {
                                "Standard"
                            },
                            theme,
                        ))
                    })
                    .when(!cfg!(windows), |el| {
                        el.child(stat_kv(
                            "Page-ins/s",
                            format!("{:.1}", m.pageins_per_sec),
                            theme,
                        ))
                        .child(stat_kv(
                            "Active Swap Rate",
                            format!("{:.1} pages/s", m.swap_pages_per_sec),
                            theme,
                        ))
                    }),
            ),
        )
}

fn gpu_unavailable(theme: Theme) -> gpui::Div {
    div()
        .flex_1()
        .min_h(px(144.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .text_color(theme.text_muted)
        .text_size(px(13.))
        .child(icon(Icon::Gpu, 26., theme.text_muted))
        .child("GPU metrics unavailable")
}

fn render_gpu_detail(view: &ActivityManagerView, theme: Theme) -> impl IntoElement {
    let gpu = &view.snapshot.gpu;
    if gpu.devices.is_empty() {
        return card(theme).child(gpu_unavailable(theme));
    }

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            card(theme)
                .child(card_header(
                    "GPU Utilization",
                    &gpu.primary_name,
                    format!("{:.0}%", gpu.primary_util_pct),
                    theme.gpu,
                    theme,
                ))
                .child(area_chart(
                    &view.history.gpu_pct,
                    100.0,
                    theme.gpu,
                    Some(theme.border_subtle),
                    px(140.0),
                    1.75,
                )),
        )
        .children(gpu.devices.iter().map(|d| {
            card(theme)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(d.name.clone()),
                        )
                        .child(div().text_size(px(12.)).text_color(theme.text_muted).child(
                            match d.core_count {
                                Some(c) => format!(
                                    "{c} GPU cores · {}",
                                    if d.is_unified_memory {
                                        "Unified Memory"
                                    } else {
                                        "Discrete VRAM"
                                    }
                                ),
                                None => {
                                    if d.is_unified_memory {
                                        "Unified Memory".into()
                                    } else {
                                        "Discrete GPU".into()
                                    }
                                }
                            },
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(engine_meter(
                            "Device Engine",
                            d.device_util_pct,
                            theme.gpu,
                            theme,
                        ))
                        .when_some(d.renderer_util_pct, |el, v| {
                            el.child(engine_meter("Renderer Engine", v, theme.accent, theme))
                        })
                        .when_some(d.tiler_util_pct, |el, v| {
                            el.child(engine_meter("Tiler Engine", v, theme.mem_cached, theme))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_6()
                        .pt_1()
                        .child(stat_kv(
                            "In-Use GPU Memory",
                            format_bytes(d.memory_in_use_bytes),
                            theme,
                        ))
                        .child(stat_kv(
                            "Allocated System Memory",
                            format_bytes(d.memory_allocated_bytes),
                            theme,
                        )),
                )
        }))
}

fn render_disk_detail(view: &ActivityManagerView, theme: Theme) -> impl IntoElement {
    let disk = &view.snapshot.disk;
    let ceil = auto_scale_max(
        &view.history.disk_read_mbs,
        &view.history.disk_write_mbs,
        5.0,
    );

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            card(theme)
                .child(card_header(
                    "Disk Throughput",
                    format!(
                        "Active {:.0}% · {:.0} R IOPS · {:.0} W IOPS",
                        disk.active_pct, disk.read_iops, disk.write_iops
                    ),
                    format!(
                        "R {} · W {}",
                        format_rate(disk.read_bps),
                        format_rate(disk.write_bps)
                    ),
                    theme.disk_read,
                    theme,
                ))
                .child(dual_area_chart(
                    &view.history.disk_read_mbs,
                    &view.history.disk_write_mbs,
                    ceil,
                    theme.disk_read,
                    theme.disk_write,
                    Some(theme.border_subtle),
                    px(140.0),
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_4()
                        .child(legend_dot(
                            format!("Read ({})", format_rate(disk.read_bps)),
                            theme.disk_read,
                            theme,
                        ))
                        .child(legend_dot(
                            format!("Write ({})", format_rate(disk.write_bps)),
                            theme.disk_write,
                            theme,
                        )),
                ),
        )
        .child(
            card(theme)
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child("Mounted Volumes"),
                )
                .children(disk.volumes.iter().map(|v| {
                    let bar_col = if v.used_pct >= 90.0 {
                        theme.danger
                    } else if v.used_pct >= 80.0 {
                        theme.warning
                    } else {
                        theme.accent
                    };
                    div()
                        .p_2p5()
                        .rounded_md()
                        .bg(theme.surface_bg)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child(format!(
                                            "{} ({})",
                                            v.name,
                                            v.fs_type.to_uppercase()
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(theme.text_secondary)
                                        .child(format!(
                                            "{} free of {} ({:.1}% used)",
                                            format_storage_bytes(v.available_bytes),
                                            format_storage_bytes(v.total_bytes),
                                            v.used_pct
                                        )),
                                ),
                        )
                        .child(progress_bar(
                            v.used_pct / 100.0,
                            bar_col,
                            theme.badge_bg,
                            px(6.0),
                        ))
                })),
        )
}

fn render_network_detail(
    view: &ActivityManagerView,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let net = &view.snapshot.network;
    let ceil = auto_scale_max(&view.history.net_rx_kbs, &view.history.net_tx_kbs, 64.0);
    let top_groups = top_network_groups(&view.snapshot.processes, 10);

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            card(theme)
                .child(card_header(
                    "Network Throughput",
                    format!(
                        "Session ↓ {} · ↑ {}",
                        format_bytes(net.total_rx_bytes),
                        format_bytes(net.total_tx_bytes)
                    ),
                    format!(
                        "↓ {} · ↑ {}",
                        format_rate(net.rx_bps),
                        format_rate(net.tx_bps)
                    ),
                    theme.net_rx,
                    theme,
                ))
                .child(dual_area_chart(
                    &view.history.net_rx_kbs,
                    &view.history.net_tx_kbs,
                    ceil,
                    theme.net_rx,
                    theme.net_tx,
                    Some(theme.border_subtle),
                    px(140.0),
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_4()
                        .child(legend_dot("Download (Rx)", theme.net_rx, theme))
                        .child(legend_dot("Upload (Tx)", theme.net_tx, theme)),
                ),
        )
        // Top Network Consumers by App / Group
        .child(
            card(theme)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child("Top Network Consumers (Apps & Groups)"),
                        )
                        .child(
                            div()
                                .id("net-open-grouped")
                                .text_size(px(12.))
                                .text_color(theme.accent)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.nav = NavSection::Processes;
                                    this.view_mode = ProcessViewMode::Grouped;
                                    this.sort_col = SortColumn::Network;
                                    this.sort_dir = SortDirection::Descending;
                                    this.rebuild_rows();
                                    cx.notify();
                                }))
                                .child("Open in Grouped Processes →"),
                        ),
                )
                .child(if top_groups.is_empty() {
                    div()
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .child(PLATFORM_META.net_loading_label)
                        .into_any_element()
                } else {
                    let peak_bytes = top_groups
                        .iter()
                        .map(|g| g.total_bytes())
                        .max()
                        .unwrap_or(1)
                        .max(1) as f64;
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .children(top_groups.into_iter().enumerate().map(|(idx, g)| {
                            let lead_pid = g.lead_pid;
                            let bar_frac =
                                (g.total_bytes() as f64 / peak_bytes).clamp(0.02, 1.0) as f32;
                            div()
                                .id(SharedString::from(format!("net-top-grp-{idx}-{lead_pid}")))
                                .px_2p5()
                                .py_2()
                                .rounded_md()
                                .bg(theme.surface_bg)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .hover(|s| s.bg(theme.surface_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.nav = NavSection::Processes;
                                    this.view_mode = ProcessViewMode::Grouped;
                                    this.sort_col = SortColumn::Network;
                                    this.sort_dir = SortDirection::Descending;
                                    this.rebuild_rows();
                                    this.select_pid(lead_pid, cx);
                                    this.inspector_open = true;
                                    this.refresh_inspector(cx);
                                    cx.notify();
                                }))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap_3()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_2()
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(theme.text_primary)
                                                        .truncate()
                                                        .child(g.name.clone()),
                                                )
                                                .when(g.process_count > 1, |el| {
                                                    el.child(
                                                        div()
                                                            .px_1p5()
                                                            .py(px(1.0))
                                                            .rounded_sm()
                                                            .bg(theme.accent_soft)
                                                            .text_size(px(10.0))
                                                            .text_color(theme.accent)
                                                            .child(format!(
                                                                "{} procs",
                                                                g.process_count
                                                            )),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap_3()
                                                .flex_shrink_0()
                                                .text_size(px(12.))
                                                .child(
                                                    div().text_color(theme.net_rx).child(format!(
                                                        "↓ {}",
                                                        format_rate(g.rx_bps)
                                                    )),
                                                )
                                                .child(
                                                    div().text_color(theme.net_tx).child(format!(
                                                        "↑ {}",
                                                        format_rate(g.tx_bps)
                                                    )),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(theme.text_secondary)
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child(format!(
                                                            "Total {}",
                                                            format_bytes(g.total_bytes())
                                                        )),
                                                ),
                                        ),
                                )
                                .child(progress_bar(
                                    bar_frac,
                                    theme.net_rx,
                                    theme.badge_bg,
                                    px(3.5),
                                ))
                        }))
                        .into_any_element()
                }),
        )
        .child(
            card(theme)
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child("Active Interfaces"),
                )
                .children(net.interfaces.iter().take(12).map(|iface| {
                    div()
                        .px_2p5()
                        .py_1p5()
                        .rounded_md()
                        .bg(theme.surface_bg)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(div().size(px(6.5)).rounded_full().bg(
                                    if iface.is_physical {
                                        theme.success
                                    } else {
                                        theme.text_muted
                                    },
                                ))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child(iface.name.clone()),
                                )
                                .child(
                                    div().text_size(px(12.)).text_color(theme.text_muted).child(
                                        if iface.is_physical {
                                            format!(
                                                "Physical · {}",
                                                format_link_speed(iface.link_speed_bps)
                                            )
                                        } else {
                                            "Virtual / Tunnel".into()
                                        },
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_4()
                                .text_size(px(12.))
                                .child(
                                    div()
                                        .text_color(theme.net_rx)
                                        .child(format!("↓ {}", format_rate(iface.rx_bps))),
                                )
                                .child(
                                    div()
                                        .text_color(theme.net_tx)
                                        .child(format!("↑ {}", format_rate(iface.tx_bps))),
                                )
                                .child(div().text_color(theme.text_muted).child(format!(
                                    "Total {}/{}",
                                    format_bytes(iface.total_rx_bytes),
                                    format_bytes(iface.total_tx_bytes)
                                ))),
                        )
                })),
        )
}

fn render_power_detail(view: &ActivityManagerView, theme: Theme) -> impl IntoElement {
    let power = &view.snapshot.power;
    let bat = &power.battery;
    let thermal_col = match power.thermal {
        ThermalState::Nominal => theme.success,
        ThermalState::Fair => theme.accent,
        ThermalState::Serious => theme.warning,
        ThermalState::Critical => theme.danger,
    };

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            card(theme).child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("Thermal Pressure State"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.text_muted)
                                    .child(PLATFORM_META.power_source_label),
                            ),
                    )
                    .child(
                        div()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .bg(Theme::with_alpha(thermal_col, 0.18))
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(thermal_col)
                            .child(power.thermal.label()),
                    ),
            ),
        )
        .child(if bat.present {
            card(theme)
                .child(card_header(
                    PLATFORM_META.battery_source_label,
                    if bat.is_charging {
                        "Charging on AC Power"
                    } else if bat.external_connected {
                        "Connected to AC Power"
                    } else {
                        "Running on Battery"
                    },
                    format!("{}%", bat.charge_pct),
                    if bat.is_charging {
                        theme.success
                    } else {
                        theme.accent
                    },
                    theme,
                ))
                .child(progress_bar(
                    bat.charge_pct as f32 / 100.0,
                    if bat.charge_pct <= 15 && !bat.is_charging {
                        theme.danger
                    } else {
                        theme.success
                    },
                    theme.badge_bg,
                    px(10.0),
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_6()
                        .pt_2()
                        .when_some(bat.health_pct, |el, h| {
                            el.child(stat_kv("Battery Health", format!("{h:.1}%"), theme))
                        })
                        .when_some(bat.cycle_count, |el, c| {
                            let val = match bat.design_cycle_count {
                                Some(max) => format!("{c} / {max}"),
                                None => c.to_string(),
                            };
                            el.child(stat_kv("Cycle Count", val, theme))
                        })
                        .when_some(bat.power_watts, |el, w| {
                            el.child(stat_kv(
                                if w >= 0.0 {
                                    "Charge Power"
                                } else {
                                    "Discharge Draw"
                                },
                                format!("{:.1} W", w.abs()),
                                theme,
                            ))
                        })
                        .when_some(bat.voltage_v, |el, v| {
                            el.child(stat_kv("Voltage", format!("{v:.2} V"), theme))
                        })
                        .when_some(bat.temperature_c, |el, t| {
                            el.child(stat_kv("Battery Temp", format!("{t:.1} °C"), theme))
                        })
                        .when_some(bat.time_remaining_mins, |el, mins| {
                            el.child(stat_kv(
                                if bat.is_charging {
                                    "Time to Full"
                                } else {
                                    "Time Remaining"
                                },
                                format!("{}h {:02}m", mins / 60, mins % 60),
                                theme,
                            ))
                        }),
                )
        } else {
            card(theme).child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child("No internal battery detected."),
            )
        })
}

fn card(theme: Theme) -> gpui::Div {
    div()
        .p_5()
        .rounded_lg()
        .bg(theme.panel_bg)
        .border_1()
        .border_color(theme.border)
        .flex()
        .flex_col()
        .gap_2p5()
}

fn card_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    value: impl Into<SharedString>,
    accent: gpui::Hsla,
    theme: Theme,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.text_muted)
                        .child(subtitle.into()),
                ),
        )
        .child(
            div()
                .text_size(px(21.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(accent)
                .child(value.into()),
        )
}

fn stat_kv(label: &'static str, value: impl Into<SharedString>, theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .text_size(px(12.))
                .text_color(theme.text_muted)
                .child(label),
        )
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_primary)
                .child(value.into()),
        )
}

fn legend_dot(label: impl Into<SharedString>, color: gpui::Hsla, theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .child(div().size(px(7.0)).rounded_full().bg(color))
        .child(
            div()
                .text_size(px(12.))
                .text_color(theme.text_secondary)
                .child(label.into()),
        )
}

fn engine_meter(
    label: &'static str,
    pct: f32,
    color: gpui::Hsla,
    theme: Theme,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .text_size(px(12.))
                .child(div().text_color(theme.text_secondary).child(label))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(format!("{pct:.1}%")),
                ),
        )
        .child(progress_bar(pct / 100.0, color, theme.badge_bg, px(6.0)))
}

fn pressure_color(p: MemoryPressure, theme: Theme) -> gpui::Hsla {
    match p {
        MemoryPressure::Normal => theme.success,
        MemoryPressure::Warning => theme.warning,
        MemoryPressure::Critical => theme.danger,
    }
}

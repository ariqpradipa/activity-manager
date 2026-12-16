//! The overview strip links each resource directly to its detailed history.
use super::{
    app_view::ActivityManagerView,
    charts::{area_chart, auto_scale_max, dual_area_chart},
    icons::{Icon, icon},
    state::{NavSection, PerfTab},
    theme::Theme,
};
use crate::model::format::{format_bytes, format_cpu_pct, format_rate};
use gpui::{Context, FontWeight, div, prelude::*, px};

impl PerfTab {
    pub(super) fn glyph(self) -> Icon {
        match self {
            Self::Overview => Icon::Overview,
            Self::Cpu => Icon::Cpu,
            Self::Memory => Icon::Memory,
            Self::Gpu => Icon::Gpu,
            Self::Disk => Icon::Disk,
            Self::Network => Icon::Network,
            Self::Power => Icon::Power,
        }
    }
}

pub fn render_telemetry(
    view: &ActivityManagerView,
    compact: bool,
    narrow: bool,
    t: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let s = &view.snapshot;
    let h = &view.history;
    let height = px(if compact { 24. } else { 45. });
    let metrics = [
        (
            PerfTab::Cpu,
            t.cpu_user,
            format_cpu_pct(s.cpu.total_pct),
            if cfg!(windows) {
                format!(
                    "{} cores   ·   {} threads",
                    s.cpu.topology.logical_cores, s.cpu.kernel_threads
                )
            } else {
                format!(
                    "{} cores   ·   {:.2} load",
                    s.cpu.topology.logical_cores, s.cpu.load_avg[0]
                )
            },
            dual_area_chart(
                &h.cpu_total,
                &h.cpu_system,
                auto_scale_max(&h.cpu_total, &h.cpu_system, 30.),
                t.cpu_user,
                t.cpu_system,
                None,
                height,
            )
            .into_any_element(),
        ),
        (
            PerfTab::Memory,
            t.mem_app,
            format!("{:.0}%", s.memory.used_pct),
            format!(
                "{} of {}",
                format_bytes(s.memory.used_bytes),
                format_bytes(s.memory.total_bytes)
            ),
            area_chart(&h.memory_pct, 100., t.mem_app, None, height, 1.8).into_any_element(),
        ),
        if s.gpu.devices.is_empty() {
            (
                PerfTab::Gpu,
                t.text_muted,
                "—".to_owned(),
                "No GPU data".to_owned(),
                div()
                    .h(height)
                    .flex()
                    .items_center()
                    .child(div().w_full().h(px(1.)).bg(t.border))
                    .into_any_element(),
            )
        } else {
            (
                PerfTab::Gpu,
                t.gpu,
                format!("{:.0}%", s.gpu.primary_util_pct),
                format!("{} in use", format_bytes(s.gpu.primary_memory_in_use_bytes)),
                area_chart(
                    &h.gpu_pct,
                    auto_scale_max(&h.gpu_pct, &h.gpu_pct, 25.),
                    t.gpu,
                    None,
                    height,
                    1.8,
                )
                .into_any_element(),
            )
        },
        (
            PerfTab::Disk,
            t.disk_read,
            format_rate(s.disk.read_bps + s.disk.write_bps),
            format!(
                "R {}   W {}",
                format_rate(s.disk.read_bps),
                format_rate(s.disk.write_bps)
            ),
            dual_area_chart(
                &h.disk_read_mbs,
                &h.disk_write_mbs,
                auto_scale_max(&h.disk_read_mbs, &h.disk_write_mbs, 0.25),
                t.disk_read,
                t.disk_write,
                None,
                height,
            )
            .into_any_element(),
        ),
        (
            PerfTab::Network,
            t.net_rx,
            format_rate(s.network.rx_bps + s.network.tx_bps),
            format!(
                "↓ {}   ↑ {}",
                format_rate(s.network.rx_bps),
                format_rate(s.network.tx_bps)
            ),
            dual_area_chart(
                &h.net_rx_kbs,
                &h.net_tx_kbs,
                auto_scale_max(&h.net_rx_kbs, &h.net_tx_kbs, 32.),
                t.net_rx,
                t.net_tx,
                None,
                height,
            )
            .into_any_element(),
        ),
    ];
    div()
        .flex()
        .flex_shrink_0()
        .bg(t.window_bg)
        .border_b_1()
        .border_color(t.border)
        .children(
            metrics
                .into_iter()
                .enumerate()
                .map(|(i, (tab, color, value, detail, chart))| {
                    div()
                        .id(tab.label())
                        .flex_1()
                        .min_w_0()
                        .py(if compact { px(8.) } else { px(16.) })
                        .cursor_pointer()
                        .hover(|s| s.bg(t.row_hover))
                        .active(|s| s.bg(t.surface_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.nav = NavSection::Performance;
                            this.perf_tab = tab;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .px(if narrow { px(12.) } else { px(20.) })
                                .gap_1p5()
                                .when(i > 0, |el| el.border_l_1().border_color(t.border))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.text_secondary)
                                                .child(icon(tab.glyph(), 17., color))
                                                .child(if tab == PerfTab::Disk {
                                                    "Disk I/O"
                                                } else {
                                                    tab.label()
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(if narrow {
                                                    14.5
                                                } else if compact {
                                                    16.
                                                } else {
                                                    19.
                                                }))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(color)
                                                .child(value),
                                        ),
                                )
                                .child(chart)
                                .when(!compact, |el| {
                                    el.child(
                                        div()
                                            .text_size(px(if narrow { 10.5 } else { 11.5 }))
                                            .text_color(t.text_muted)
                                            .truncate()
                                            .child(detail),
                                    )
                                }),
                        )
                }),
        )
}

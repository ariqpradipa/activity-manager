//! Listening Ports & Active TCP Connections view (direct kernel libproc socket scan).

use gpui::{Context, FontWeight, SharedString, div, prelude::*, px};

use crate::system::PLATFORM_META;

use super::app_view::ActivityManagerView;
use super::icons::{Icon, icon};
use super::state::{NavSection, PortsSubTab};
use super::theme::Theme;

pub fn render_ports_view(
    view: &ActivityManagerView,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let ports = &view.ports;
    let query = view.ports_filter.trim().to_ascii_lowercase();

    let source = match view.ports_tab {
        PortsSubTab::Listening => ports.listening.as_slice(),
        PortsSubTab::Connections => ports.connections.as_slice(),
    };
    let entries: Vec<_> = source
        .iter()
        .filter(|e| {
            if query.is_empty() {
                return true;
            }
            e.process_name.to_ascii_lowercase().contains(&query)
                || e.local_port.to_string().contains(&query)
                || e.remote_port.to_string().contains(&query)
                || e.local_addr.to_ascii_lowercase().contains(&query)
                || e.remote_addr.to_ascii_lowercase().contains(&query)
                || e.pid.to_string().contains(&query)
                || e.protocol.to_ascii_lowercase().contains(&query)
        })
        .collect();

    div()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(theme.panel_bg)
        // Top toolbar
        .child(
            div()
                .px_5()
                .py_4()
                .border_b_1()
                .border_color(theme.border)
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
                        .child(
                            div()
                                .mr_3()
                                .text_size(px(22.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Ports & Sockets"),
                        )
                        .child(sub_tab_btn(
                            "ports-tab-listen",
                            format!("Listening  {}", ports.listening.len()),
                            view.ports_tab == PortsSubTab::Listening,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.ports_tab = PortsSubTab::Listening;
                                cx.notify();
                            }),
                        ))
                        .child(sub_tab_btn(
                            "ports-tab-conn",
                            format!("Established  {}", ports.connections.len()),
                            view.ports_tab == PortsSubTab::Connections,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.ports_tab = PortsSubTab::Connections;
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(296.0)).child(view.ports_search_input.clone()))
                        .child(
                            div()
                                .id("ports-refresh-btn")
                                .flex()
                                .items_center()
                                .gap_2()
                                .h(px(34.))
                                .px_2p5()
                                .py_1()
                                .rounded_md()
                                .bg(theme.surface_bg)
                                .border_1()
                                .border_color(theme.border)
                                .hover(|s| s.bg(theme.surface_hover))
                                .text_size(px(12.5))
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_ports_scan(cx);
                                    cx.notify();
                                }))
                                .child(icon(Icon::Refresh, 16., theme.text_secondary))
                                .child("Rescan"),
                        ),
                ),
        )
        // Transparent OS security scope note
        .child(
            div()
                .px_5()
                .py_1p5()
                .bg(theme.window_bg)
                .border_b_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_row()
                .justify_between()
                .text_size(px(11.5))
                .text_color(theme.text_muted)
                .child(format!(
                    "Kernel socket scan   ·   {} processes inspected",
                    ports.inspected_pids
                ))
                .when(ports.restricted_pids > 0, |el| {
                    el.child(format!(
                        "{} {}",
                        ports.restricted_pids, PLATFORM_META.security_boundary_summary
                    ))
                }),
        )
        // Column headers
        .child(
            div()
                .h(px(34.0))
                .px_5()
                .flex()
                .flex_row()
                .items_center()
                .bg(theme.surface_bg)
                .border_b_1()
                .border_color(theme.border)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .child(div().w(px(72.0)).child("Protocol"))
                .child(div().w(px(86.0)).child("Port"))
                .child(div().w(px(170.0)).child("Local Address"))
                .when(view.ports_tab == PortsSubTab::Connections, |el| {
                    el.child(div().w(px(190.0)).child("Remote Endpoint"))
                })
                .child(div().flex_1().child("Process"))
                .child(div().w(px(70.0)).flex().justify_end().child("PID"))
                .child(div().w(px(90.0)).flex().justify_end().child("State")),
        )
        // Scrollable rows
        .child(
            div()
                .id("ports-rows-scroll")
                .flex_1()
                .overflow_y_scroll()
                .child(if entries.is_empty() {
                    div()
                        .w_full()
                        .py_12()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.5))
                        .text_color(theme.text_muted)
                        .child("No matching sockets found.")
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .flex_col()
                        .children(entries.into_iter().enumerate().take(500).map(|(idx, e)| {
                            let pid = e.pid;
                            let proto_color = if e.protocol == "TCP" {
                                theme.accent
                            } else {
                                theme.gpu
                            };
                            let remote_str = if e.remote_port > 0 {
                                format!("{}:{}", e.remote_addr, e.remote_port)
                            } else {
                                "—".into()
                            };
                            div()
                                .id(SharedString::from(format!(
                                    "port-row-{idx}-{pid}-{}",
                                    e.local_port
                                )))
                                .h(px(38.0))
                                .px_5()
                                .flex()
                                .flex_row()
                                .items_center()
                                .bg(if idx % 2 == 1 {
                                    theme.row_alt
                                } else {
                                    gpui::transparent_black()
                                })
                                .border_b_1()
                                .border_color(theme.border_subtle)
                                .hover(|s| s.bg(theme.row_hover))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.nav = NavSection::Processes;
                                    this.select_pid(pid, cx);
                                    this.inspector_open = true;
                                    this.refresh_inspector(cx);
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .w(px(72.0))
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .px_1p5()
                                                .py(px(1.0))
                                                .rounded_sm()
                                                .bg(Theme::with_alpha(proto_color, 0.16))
                                                .text_size(px(10.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(proto_color)
                                                .child(e.protocol),
                                        ),
                                )
                                .child(
                                    div()
                                        .w(px(86.0))
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(format!(":{}", e.local_port)),
                                )
                                .child(
                                    div()
                                        .w(px(170.0))
                                        .text_size(px(12.5))
                                        .text_color(theme.text_secondary)
                                        .truncate()
                                        .child(format!("{} ({})", e.local_addr, e.family)),
                                )
                                .when(view.ports_tab == PortsSubTab::Connections, |el| {
                                    el.child(
                                        div()
                                            .w(px(190.0))
                                            .text_size(px(12.5))
                                            .text_color(theme.text_secondary)
                                            .truncate()
                                            .child(remote_str),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .truncate()
                                        .child(e.process_name.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(70.0))
                                        .flex()
                                        .justify_end()
                                        .text_size(px(12.5))
                                        .text_color(theme.text_muted)
                                        .child(pid.to_string()),
                                )
                                .child(
                                    div()
                                        .w(px(90.0))
                                        .flex()
                                        .justify_end()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if e.is_listening {
                                            theme.success
                                        } else {
                                            theme.text_secondary
                                        })
                                        .child(e.state),
                                )
                        }))
                        .into_any_element()
                }),
        )
}

fn sub_tab_btn(
    id: &'static str,
    label: String,
    active: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .whitespace_nowrap()
        .px_3()
        .py_1()
        .rounded_md()
        .text_size(px(13.0))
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
        .on_click(on_click)
        .child(label)
}

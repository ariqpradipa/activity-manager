//! Adaptive cross-platform unified titlebar with native macOS traffic lights inset,
//! Windows 11 Snap Layout `WindowControlArea` buttons, and Linux Wayland/X11 CSD/SSD controls.

use gpui::{
    App, Context, Decorations, FontWeight, MouseButton, Window, WindowButton, WindowControlArea,
    div, prelude::*, px,
};

use crate::model::format::{format_bytes, format_cpu_pct, format_rate};

use super::app_view::{ActivityManagerView, CycleTheme};
use super::state::{NavSection, PerfTab};
use super::theme::Theme;

pub fn render_titlebar(
    view: &ActivityManagerView,
    window: &Window,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let snap = &view.snapshot;
    let chip_summary = format!(
        "{} · {}C · {}",
        snap.cpu.topology.brand,
        snap.cpu.topology.logical_cores,
        format_bytes(snap.memory.total_bytes)
    );

    let is_macos = cfg!(target_os = "macos");
    let is_windows = cfg!(target_os = "windows");
    let is_linux_csd = cfg!(target_os = "linux")
        && matches!(window.window_decorations(), Decorations::Client { .. });
    let win_controls = window.window_controls();
    let is_maximized = window.is_maximized();

    let (left_buttons, right_buttons): (Vec<WindowButton>, Vec<WindowButton>) = if is_windows {
        (
            Vec::new(),
            vec![
                WindowButton::Minimize,
                WindowButton::Maximize,
                WindowButton::Close,
            ],
        )
    } else if is_linux_csd {
        if let Some(layout) = cx.button_layout() {
            let filter_btn = |b: &WindowButton| match b {
                WindowButton::Minimize => win_controls.minimize,
                WindowButton::Maximize => win_controls.maximize,
                WindowButton::Close => true,
            };
            let left = layout
                .left
                .into_iter()
                .flatten()
                .filter(filter_btn)
                .collect();
            let right = layout
                .right
                .into_iter()
                .flatten()
                .filter(filter_btn)
                .collect();
            (left, right)
        } else {
            let mut right = Vec::new();
            if win_controls.minimize {
                right.push(WindowButton::Minimize);
            }
            if win_controls.maximize {
                right.push(WindowButton::Maximize);
            }
            right.push(WindowButton::Close);
            (Vec::new(), right)
        }
    } else {
        (Vec::new(), Vec::new())
    };

    let left_padding = if is_macos { px(80.0) } else { px(12.0) };

    div()
        .id("unified-titlebar")
        .h(px(44.0))
        .w_full()
        .flex_shrink_0()
        .bg(theme.titlebar_bg)
        .border_b_1()
        .border_color(theme.border)
        .pl(left_padding)
        .pr(if right_buttons.is_empty() {
            px(12.0)
        } else {
            px(6.0)
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, move |ev, window, _cx| {
            if ev.click_count >= 2 {
                window.zoom_window();
            } else if is_linux_csd {
                window.start_window_move();
            }
        })
        .on_mouse_down(MouseButton::Right, move |ev, window, _cx| {
            if is_linux_csd && win_controls.window_menu {
                window.show_window_menu(ev.position);
            }
        })
        // Left: optional Linux left-aligned CSD buttons + App brand + hardware summary
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2p5()
                .when(!left_buttons.is_empty(), |el| {
                    el.child(render_window_controls(
                        &left_buttons,
                        is_maximized,
                        is_windows,
                        theme,
                    ))
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child("Activity Manager"),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .child(chip_summary),
                        ),
                ),
        )
        // Center: Quick-glance live hardware pills
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(title_metric_pill(
                    "tb-cpu",
                    "CPU",
                    format_cpu_pct(snap.cpu.total_pct),
                    theme.cpu_user,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.nav = NavSection::Performance;
                        this.perf_tab = PerfTab::Cpu;
                        cx.notify();
                    }),
                ))
                .child(title_metric_pill(
                    "tb-mem",
                    "RAM",
                    format!("{:.0}%", snap.memory.used_pct),
                    theme.mem_app,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.nav = NavSection::Performance;
                        this.perf_tab = PerfTab::Memory;
                        cx.notify();
                    }),
                ))
                .child(title_metric_pill(
                    "tb-gpu",
                    "GPU",
                    format!("{:.0}%", snap.gpu.primary_util_pct),
                    theme.gpu,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.nav = NavSection::Performance;
                        this.perf_tab = PerfTab::Gpu;
                        cx.notify();
                    }),
                ))
                .child(title_metric_pill(
                    "tb-net",
                    "NET",
                    format_rate(snap.network.rx_bps + snap.network.tx_bps),
                    theme.net_rx,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.nav = NavSection::Performance;
                        this.perf_tab = PerfTab::Network;
                        cx.notify();
                    }),
                )),
        )
        // Right: Cadence, Pause, Theme, Inspector + Windows/Linux CSD controls
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(toolbar_btn(
                    "tb-cadence",
                    view.cadence.label(),
                    false,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.cycle_cadence(cx);
                    }),
                ))
                .child(toolbar_btn(
                    "tb-pause",
                    if view.paused { "Paused" } else { "Live" },
                    view.paused,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.set_paused(!this.paused, cx);
                    }),
                ))
                .child(toolbar_btn(
                    "tb-theme",
                    view.theme_pref.label(),
                    false,
                    theme,
                    cx.listener(|this, _, window, cx| {
                        this.on_cycle_theme(&CycleTheme, window, cx);
                    }),
                ))
                .child(toolbar_btn(
                    "tb-inspector",
                    "Inspector",
                    view.inspector_open,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_inspector_panel(cx);
                    }),
                ))
                .when(!right_buttons.is_empty(), |el| {
                    el.child(div().pl_1p5().child(render_window_controls(
                        &right_buttons,
                        is_maximized,
                        is_windows,
                        theme,
                    )))
                }),
        )
}

fn title_metric_pill(
    id: &'static str,
    label: &'static str,
    value: String,
    dot: gpui::Hsla,
    theme: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2()
        .py(px(3.0))
        .rounded_md()
        .bg(theme.surface_bg)
        .border_1()
        .border_color(theme.border_subtle)
        .hover(|s| s.bg(theme.surface_hover))
        .cursor_pointer()
        .on_click(on_click)
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .child(div().size(px(6.0)).rounded_full().bg(dot))
        .child(
            div()
                .text_size(px(10.5))
                .text_color(theme.text_muted)
                .child(label),
        )
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(value),
        )
}

fn toolbar_btn(
    id: &'static str,
    label: &'static str,
    active: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2p5()
        .py(px(3.5))
        .rounded_md()
        .bg(if active {
            theme.accent_soft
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
        .text_size(px(11.0))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            theme.accent
        } else {
            theme.text_secondary
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(label)
}

fn render_window_controls(
    buttons: &[WindowButton],
    is_maximized: bool,
    is_windows: bool,
    theme: Theme,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_0p5()
        .children(buttons.iter().copied().map(|btn| {
            let (glyph, area, is_close) = match btn {
                WindowButton::Minimize => ("─", WindowControlArea::Min, false),
                WindowButton::Maximize => (
                    if is_maximized { "❐" } else { "□" },
                    WindowControlArea::Max,
                    false,
                ),
                WindowButton::Close => ("×", WindowControlArea::Close, true),
            };
            div()
                .id(btn.id())
                .w(px(30.0))
                .h(px(26.0))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(theme.text_secondary)
                .cursor_pointer()
                .window_control_area(area)
                .hover(move |s| {
                    if is_close {
                        s.bg(theme.danger).text_color(theme.text_on_accent)
                    } else {
                        s.bg(theme.surface_hover).text_color(theme.text_primary)
                    }
                })
                .on_click(move |_, window, _| {
                    if !is_windows {
                        match btn {
                            WindowButton::Minimize => window.minimize_window(),
                            WindowButton::Maximize => window.zoom_window(),
                            WindowButton::Close => window.remove_window(),
                        }
                    }
                })
                .child(glyph)
        }))
}

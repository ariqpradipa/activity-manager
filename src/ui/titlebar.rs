//! Adaptive cross-platform unified titlebar with native macOS traffic lights inset,
//! Windows 11 Snap Layout `WindowControlArea` buttons, and Linux Wayland/X11 CSD/SSD controls.

use gpui::{
    App, Context, Decorations, FontWeight, MouseButton, Window, WindowButton, WindowControlArea,
    div, prelude::*, px,
};

use super::app_view::{ActivityManagerView, CycleTheme};
use super::icons::{Icon, icon};
use super::state::NavSection;
use super::theme::Theme;
use super::theme::ThemePreference;

pub fn render_titlebar(
    view: &ActivityManagerView,
    window: &Window,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let is_macos = cfg!(target_os = "macos");
    let is_windows = cfg!(target_os = "windows");
    let is_linux_csd = cfg!(target_os = "linux")
        && matches!(window.window_decorations(), Decorations::Client { .. });
    let compact = window.viewport_size().width
        < px(if is_windows || is_linux_csd {
            1190.
        } else {
            1100.
        });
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

    let left_padding = if is_macos { px(94.0) } else { px(12.0) };

    div()
        .id("unified-titlebar")
        .h(px(54.0))
        .w_full()
        .flex_shrink_0()
        .bg(theme.titlebar_bg)
        .border_b_1()
        .border_color(theme.border)
        .pl(left_padding)
        .whitespace_nowrap()
        .pr(if is_windows {
            px(0.)
        } else if right_buttons.is_empty() {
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
            if !is_windows && ev.click_count >= 2 {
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
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .when(!left_buttons.is_empty(), |el| {
                    el.child(render_window_controls(
                        &left_buttons,
                        is_maximized,
                        is_windows,
                        theme,
                    ))
                })
                .child(icon(Icon::Mark, 27., theme.accent))
                .when(!compact, |el| {
                    el.child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Activity Manager"),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .h_full()
                .items_center()
                .gap(if compact { px(4.) } else { px(12.) })
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .children(
                    [
                        (NavSection::Processes, Icon::Processes, "Processes"),
                        (NavSection::Performance, Icon::Pulse, "Performance"),
                        (NavSection::Ports, Icon::Ports, "Ports & Sockets"),
                    ]
                    .into_iter()
                    .map(|(section, glyph, title)| {
                        let active = view.nav == section;
                        let fg = if active {
                            theme.accent
                        } else {
                            theme.text_secondary
                        };
                        div()
                            .id(title)
                            .flex()
                            .h_full()
                            .px_2()
                            .items_center()
                            .gap_2()
                            .border_b_2()
                            .border_color(if active {
                                fg
                            } else {
                                gpui::transparent_black()
                            })
                            .cursor_pointer()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .hover(|s| s.bg(theme.row_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.nav = section;
                                if section == NavSection::Ports {
                                    this.trigger_ports_scan(cx);
                                }
                                cx.notify();
                            }))
                            .child(icon(glyph, 17., fg))
                            .child(title)
                            .when(
                                !compact
                                    && section == NavSection::Ports
                                    && !view.ports.listening.is_empty(),
                                |el| {
                                    el.child(
                                        div()
                                            .text_color(theme.text_muted)
                                            .text_size(px(11.))
                                            .child(view.ports.listening.len().to_string()),
                                    )
                                },
                            )
                    }),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(tool(
                    "tb-pause",
                    if view.paused { Icon::Play } else { Icon::Pause },
                    if view.paused { "Paused" } else { "Live" },
                    if view.paused {
                        theme.warning
                    } else {
                        theme.accent
                    },
                    theme,
                    cx.listener(|this, _, _, cx| this.set_paused(!this.paused, cx)),
                ))
                .child(tool(
                    "tb-cadence",
                    Icon::Clock,
                    view.cadence.label(),
                    theme.text_secondary,
                    theme,
                    cx.listener(|this, _, _, cx| this.cycle_cadence(cx)),
                ))
                .child(div().w(px(1.)).h(px(18.)).mx_1().bg(theme.border))
                .child(tool(
                    "tb-theme",
                    match view.theme_pref {
                        ThemePreference::System => Icon::Auto,
                        ThemePreference::Light => Icon::Sun,
                        ThemePreference::Dark => Icon::Moon,
                    },
                    if compact { "" } else { view.theme_pref.label() },
                    theme.text_secondary,
                    theme,
                    cx.listener(|this, _, window, cx| this.on_cycle_theme(&CycleTheme, window, cx)),
                ))
                .child(tool(
                    "tb-inspector",
                    Icon::Panel,
                    if compact { "" } else { "Inspector" },
                    if view.inspector_open && view.nav == NavSection::Processes {
                        theme.accent
                    } else {
                        theme.text_secondary
                    },
                    theme,
                    cx.listener(|this, _, _, cx| {
                        if this.nav != NavSection::Processes {
                            this.nav = NavSection::Processes;
                            this.inspector_open = false;
                        }
                        this.toggle_inspector_panel(cx);
                    }),
                ))
                .when(!right_buttons.is_empty(), |el| {
                    el.child(render_window_controls(
                        &right_buttons,
                        is_maximized,
                        is_windows,
                        theme,
                    ))
                }),
        )
}

fn tool(
    id: &'static str,
    glyph: Icon,
    label: &'static str,
    fg: gpui::Hsla,
    theme: Theme,
    action: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .tooltip(super::chrome::hint(
            match glyph {
                Icon::Pause => "Pause live updates",
                Icon::Play => "Resume live updates",
                Icon::Clock => "Change refresh interval",
                Icon::Panel => "Toggle process inspector",
                _ => "Cycle appearance",
            },
            theme,
        ))
        .px_2()
        .h(px(30.))
        .rounded_md()
        .flex()
        .items_center()
        .gap_1p5()
        .when(id == "tb-pause", |el| el.bg(Theme::with_alpha(fg, 0.11)))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor_pointer()
        .hover(|s| s.bg(theme.surface_hover))
        .active(|s| s.bg(theme.surface_active))
        .on_click(action)
        .child(icon(glyph, 16., fg))
        .when(!label.is_empty(), |el| el.child(label))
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
        .flex_shrink_0()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(!is_windows, |el| el.gap_1p5().mx_1())
        .children(buttons.iter().copied().map(|btn| {
            let (glyph, area, is_close) = match btn {
                WindowButton::Minimize => (Icon::Minimize, WindowControlArea::Min, false),
                WindowButton::Maximize => (
                    if is_maximized {
                        Icon::Restore
                    } else {
                        Icon::Maximize
                    },
                    WindowControlArea::Max,
                    false,
                ),
                WindowButton::Close => (Icon::Close, WindowControlArea::Close, true),
            };
            div()
                .id(btn.id())
                .group(btn.id())
                .when(is_windows, |el| el.w(px(46.)).h(px(53.)))
                .when(!is_windows, |el| {
                    el.size(px(29.))
                        .rounded_full()
                        .when(is_close, |el| el.bg(theme.surface_bg))
                })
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
                .child(
                    icon(
                        glyph,
                        if is_windows { 18. } else { 16. },
                        theme.text_secondary,
                    )
                    .group_hover(btn.id(), |s| {
                        s.text_color(if is_close {
                            theme.text_on_accent
                        } else {
                            theme.text_primary
                        })
                    }),
                )
        }))
}

/// The compositor owns resizing on server-decorated Linux windows. With client
/// decorations, hand edge drags to the compositor and leave tiled edges alone.
pub(super) fn resize_edges(window: &Window) -> Vec<gpui::Div> {
    use gpui::{CursorStyle as Cursor, ResizeEdge as Edge};
    let Decorations::Client { tiling } = window.window_decorations() else {
        return Vec::new();
    };
    if window.is_maximized() || window.is_fullscreen() {
        return Vec::new();
    }
    let size = window.viewport_size();
    let (w, h) = (size.width, size.height);
    let (zero, edge, corner) = (px(0.), px(4.), px(9.));
    let mut handles = Vec::with_capacity(8);
    let mut add = |direction, cursor, x, y, width, height| {
        handles.push(
            div()
                .absolute()
                .left(x)
                .top(y)
                .w(width)
                .h(height)
                .occlude()
                .cursor(cursor)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(direction);
                }),
        );
    };
    if !tiling.left {
        add(Edge::Left, Cursor::ResizeLeftRight, zero, zero, edge, h);
    }
    if !tiling.right {
        add(
            Edge::Right,
            Cursor::ResizeLeftRight,
            w - edge,
            zero,
            edge,
            h,
        );
    }
    if !tiling.top {
        add(Edge::Top, Cursor::ResizeUpDown, zero, zero, w, edge);
        if !tiling.left {
            add(
                Edge::TopLeft,
                Cursor::ResizeUpLeftDownRight,
                zero,
                zero,
                corner,
                corner,
            );
        }
        if !tiling.right {
            add(
                Edge::TopRight,
                Cursor::ResizeUpRightDownLeft,
                w - corner,
                zero,
                corner,
                corner,
            );
        }
    }
    if !tiling.bottom {
        add(Edge::Bottom, Cursor::ResizeUpDown, zero, h - edge, w, edge);
        if !tiling.left {
            add(
                Edge::BottomLeft,
                Cursor::ResizeUpRightDownLeft,
                zero,
                h - corner,
                corner,
                corner,
            );
        }
        if !tiling.right {
            add(
                Edge::BottomRight,
                Cursor::ResizeUpLeftDownRight,
                w - corner,
                h - corner,
                corner,
                corner,
            );
        }
    }
    handles
}

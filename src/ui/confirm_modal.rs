//! Confirmation sheet for destructive process actions.

use gpui::{Context, FontWeight, MouseButton, div, prelude::*, px};

use crate::system::PLATFORM_META;
use crate::system::control::{ProcessSignal, SafetyTier};

use super::app_view::ActivityManagerView;
use super::icons::{Icon, icon};
use super::state::PendingSignalConfirm;
use super::theme::Theme;

pub fn render_confirm_modal(
    pending: &PendingSignalConfirm,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let is_force = pending.signal == ProcessSignal::ForceQuit;
    let is_critical = matches!(
        pending.safety,
        SafetyTier::CriticalSystem | SafetyTier::SelfProcess
    );
    let pid = pending.pid;
    let name = pending.name.clone();
    let signal = pending.signal;

    let heading = match signal {
        ProcessSignal::ForceQuit if cfg!(windows) => format!("Force terminate “{}”?", pending.name),
        ProcessSignal::Terminate if cfg!(windows) => format!("End task “{}”?", pending.name),
        ProcessSignal::ForceQuit => format!("Force Quit \"{}\"?", pending.name),
        ProcessSignal::Terminate => format!("Quit \"{}\"?", pending.name),
        _ => format!("Signal \"{}\"?", pending.name),
    };

    let os_name = PLATFORM_META.os_name;
    let body = match (pending.safety, is_force) {
        (SafetyTier::SelfProcess, _) => {
            "This is Activity Manager itself. Confirming will immediately close this application."
                .to_string()
        }
        (SafetyTier::CriticalSystem, true) => format!(
            "WARNING: {} (PID {}, owner: {}) is a critical {os_name} system process. Force-quitting it may crash your desktop session, lose work, or trigger an automatic restart.",
            pending.name, pending.pid, pending.user
        ),
        (SafetyTier::CriticalSystem, false) => format!(
            "CAUTION: {} (PID {}, owner: {}) is a {os_name} system process. Terminating it may disrupt system services or require elevated privileges.",
            pending.name, pending.pid, pending.user
        ),
        (_, true) => format!(
            "This immediately terminates {} (PID {}) without saving unsaved documents or running cleanup handlers.",
            pending.name, pending.pid
        ),
        (_, false) if cfg!(windows) => format!(
            "Windows will ask {} (PID {}) to close. If it has no visible window, the process will end immediately. Unsaved work may be lost.",
            pending.name, pending.pid
        ),
        (_, false) => format!(
            "This asks {} (PID {}) to save state and exit gracefully.",
            pending.name, pending.pid
        ),
    };

    div()
        .id("confirm-modal-scrim")
        .absolute()
        .inset_0()
        .bg(theme.overlay_scrim)
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.pending_confirm = None;
                cx.notify();
            }),
        )
        .child(
            div()
                .id("confirm-modal-card")
                .w(px(430.0))
                .p_6()
                .rounded_xl()
                .bg(theme.panel_bg)
                .border_1()
                .border_color(if is_critical || is_force {
                    Theme::with_alpha(theme.danger, 0.5)
                } else {
                    theme.border_strong
                })
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_3()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(icon(
                            Icon::Alert,
                            22.,
                            if is_critical || is_force {
                                theme.danger
                            } else {
                                theme.warning
                            },
                        ))
                        .child(
                            div()
                                .text_size(px(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(heading),
                        ),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .line_height(px(20.0))
                        .text_color(theme.text_secondary)
                        .child(body),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .pt_2()
                        .child(
                            div()
                                .id("confirm-cancel")
                                .px_3p5()
                                .py_1p5()
                                .rounded_md()
                                .bg(theme.surface_bg)
                                .border_1()
                                .border_color(theme.border)
                                .hover(|s| s.bg(theme.surface_hover))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pending_confirm = None;
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        )
                        .child(
                            div()
                                .id("confirm-execute")
                                .px_3p5()
                                .py_1p5()
                                .rounded_md()
                                .bg(if is_force || is_critical {
                                    theme.danger
                                } else {
                                    theme.accent
                                })
                                .hover(|s| s.opacity(0.9))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_on_accent)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.pending_confirm = None;
                                    this.execute_signal_now(pid, &name, signal, cx);
                                }))
                                .child(signal.label()),
                        ),
                ),
        )
}

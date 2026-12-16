//! Root window chrome components: System Health Verdict banner, bottom status/shortcut footer,
//! and floating toast notifications.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use crate::model::query::ParsedQuery;
use crate::model::view_model::ProcessCategoryFilter;
use crate::system::PLATFORM_META;
use crate::system::verdict::{Severity, VerdictTarget};

use super::app_view::ActivityManagerView;
use super::icons::{Icon, icon};
use super::state::{NavSection, PerfTab, ToastNotice};
use super::theme::Theme;
use crate::model::format::{format_bytes, format_duration_uptime};

pub fn render_verdict_banner(
    view: &ActivityManagerView,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> Option<AnyElement> {
    let verdict = &view.snapshot.verdict;
    if view.verdict_dismissed || verdict.findings.is_empty() {
        return None;
    }
    let first = &verdict.findings[0];
    let (fg, bg) = match verdict.overall {
        Severity::Critical => (theme.danger, theme.danger_soft),
        Severity::Warning => (theme.warning, theme.warning_soft),
        Severity::Advisory => (theme.gpu, Theme::with_alpha(theme.gpu, 0.08)),
        Severity::Healthy => return None,
    };
    let target = first.target;
    let focus_pid = first.focus_pid;

    Some(
        div()
            .px_4()
            .py_1()
            .flex_shrink_0()
            .bg(bg)
            .border_b_1()
            .border_color(Theme::with_alpha(fg, 0.35))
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
                    .child(icon(Icon::Pulse, 16., fg))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .truncate()
                            .child(verdict.headline.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        div()
                            .id("verdict-jump")
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .hover(|s| s.bg(Theme::with_alpha(fg, 0.14)))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                match target {
                                    VerdictTarget::Processes => {
                                        this.nav = NavSection::Processes;
                                        if let Some(pid) = focus_pid {
                                            this.select_pid(pid, cx);
                                            this.inspector_open = true;
                                            this.refresh_inspector(cx);
                                        }
                                    }
                                    VerdictTarget::Cpu => {
                                        this.nav = NavSection::Performance;
                                        this.perf_tab = PerfTab::Cpu;
                                    }
                                    VerdictTarget::Memory => {
                                        this.nav = NavSection::Performance;
                                        this.perf_tab = PerfTab::Memory;
                                    }
                                    VerdictTarget::Disk => {
                                        this.nav = NavSection::Performance;
                                        this.perf_tab = PerfTab::Disk;
                                    }
                                    VerdictTarget::Thermal => {
                                        this.nav = NavSection::Performance;
                                        this.perf_tab = PerfTab::Power;
                                    }
                                }
                                cx.notify();
                            }))
                            .child("Inspect"),
                    )
                    .child(
                        div()
                            .id("verdict-dismiss")
                            .px_1()
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .hover(|s| s.text_color(theme.text_primary))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.verdict_dismissed = true;
                                cx.notify();
                            }))
                            .child(icon(Icon::Close, 15., theme.text_secondary)),
                    ),
            )
            .into_any_element(),
    )
}

pub fn render_footer(
    view: &ActivityManagerView,
    wide: bool,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let has_filters = view.nav == NavSection::Processes
        && (!view.query.is_empty() || view.category != ProcessCategoryFilter::All);

    let show_shortcuts = wide && !has_filters && view.nav == NavSection::Processes;
    let snap = &view.snapshot;
    let battery = &snap.power.battery;
    let (status, color) = match snap.verdict.overall {
        Severity::Healthy => ("Healthy", theme.success),
        Severity::Advisory => ("Advisory", theme.gpu),
        Severity::Warning => ("Attention needed", theme.warning),
        Severity::Critical => ("Critical pressure", theme.danger),
    };
    div()
        .h(px(33.))
        .w_full()
        .flex_shrink_0()
        .px_5()
        .bg(theme.titlebar_bg)
        .border_t_1()
        .border_color(theme.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .text_size(px(11.))
        .text_color(theme.text_muted)
        .whitespace_nowrap()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .overflow_hidden()
                .child(icon(Icon::Shield, 15., color))
                .child(div().text_color(color).child(status))
                .child(div().w(px(1.)).h(px(13.)).mx_1().bg(theme.border))
                .child(
                    div()
                        .max_w(px(190.))
                        .truncate()
                        .child(snap.cpu.topology.brand.clone()),
                )
                .child(format!(
                    "·  {}  ·  Up {}  ·  {:.1} ms",
                    format_bytes(snap.memory.total_bytes),
                    format_duration_uptime(snap.cpu.uptime),
                    snap.sweep_duration.as_secs_f64() * 1000.
                ))
                .when(battery.present, |el| {
                    el.child(
                        div()
                            .id("power")
                            .px_1()
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .hover(|s| s.text_color(theme.text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.nav = NavSection::Performance;
                                this.perf_tab = PerfTab::Power;
                                cx.notify();
                            }))
                            .child(icon(Icon::Power, 17., theme.text_secondary))
                            .child(format!(
                                "{}% {}",
                                battery.charge_pct,
                                if battery.is_charging {
                                    "Charging"
                                } else if battery.external_connected {
                                    "AC"
                                } else {
                                    "Battery"
                                }
                            )),
                    )
                })
                .when(has_filters, |el| {
                    el.child(
                        div()
                            .id("footer-reset-filters")
                            .px_1p5()
                            .py(px(1.0))
                            .rounded_sm()
                            .bg(theme.accent_soft)
                            .text_color(theme.accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.category = ProcessCategoryFilter::All;
                                this.query = ParsedQuery::default();
                                this.search_input.update(cx, |s, cx| s.clear(window, cx));
                                this.rebuild_rows();
                                cx.notify();
                            }))
                            .child("Reset filters"),
                    )
                }),
        )
        .child(
            div()
                .id("footer-info")
                .flex_shrink_0()
                .tooltip(hint(
                    if show_shortcuts {
                        format!(
                            "{} tasks   ·   {} {}",
                            snap.cpu.kernel_tasks,
                            snap.cpu.open_files_system,
                            PLATFORM_META.open_resource_label.to_lowercase()
                        )
                    } else {
                        PLATFORM_META.footer_shortcuts_hint.to_owned()
                    },
                    theme,
                ))
                .child(if show_shortcuts {
                    PLATFORM_META.footer_shortcuts_hint.to_owned()
                } else {
                    format!(
                        "{} processes   ·   {} tasks   ·   {} threads   ·   {} {}",
                        snap.processes.len(),
                        snap.cpu.kernel_tasks,
                        snap.cpu.kernel_threads,
                        snap.cpu.open_files_system,
                        PLATFORM_META.open_resource_label.to_lowercase()
                    )
                }),
        )
}

pub fn render_toast(toast: &ToastNotice, theme: Theme) -> impl IntoElement {
    let border_c = if toast.is_error {
        theme.danger
    } else {
        theme.success
    };
    div()
        .absolute()
        .bottom_4()
        .right_4()
        .max_w(px(420.0))
        .px_3p5()
        .py_2()
        .rounded_lg()
        .bg(theme.panel_bg)
        .border_1()
        .border_color(border_c)
        .shadow_md()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            div()
                .size(px(7.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(border_c),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_primary)
                .child(toast.message.clone()),
        )
}

struct Hint {
    text: gpui::SharedString,
    theme: Theme,
}

impl Render for Hint {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2p5()
            .py_1p5()
            .max_w(px(460.))
            .rounded_md()
            .bg(self.theme.surface_bg)
            .border_1()
            .border_color(self.theme.border_strong)
            .shadow_md()
            .text_size(px(12.))
            .text_color(self.theme.text_primary)
            .child(self.text.clone())
    }
}

pub(super) fn hint(
    text: impl Into<gpui::SharedString>,
    theme: Theme,
) -> impl Fn(&mut gpui::Window, &mut gpui::App) -> gpui::AnyView {
    let text = text.into();
    move |_, cx| {
        cx.new(|_| Hint {
            text: text.clone(),
            theme,
        })
        .into()
    }
}

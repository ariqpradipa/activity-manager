//! Root window chrome components: System Health Verdict banner, bottom status/shortcut footer,
//! and floating toast notifications.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use crate::model::query::ParsedQuery;
use crate::model::view_model::ProcessCategoryFilter;
use crate::system::PLATFORM_META;
use crate::system::verdict::{Severity, VerdictTarget};

use super::app_view::ActivityManagerView;
use super::state::{NavSection, PerfTab, ToastNotice};
use super::theme::Theme;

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
        Severity::Advisory => (theme.accent, theme.accent_soft),
        Severity::Healthy => return None,
    };
    let target = first.target;
    let focus_pid = first.focus_pid;

    Some(
        div()
            .px_4()
            .py_1p5()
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
                    .child(div().size(px(7.0)).rounded_full().flex_shrink_0().bg(fg))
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
                            .bg(Theme::with_alpha(fg, 0.2))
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
                            .child("×"),
                    ),
            )
            .into_any_element(),
    )
}

pub fn render_footer(
    view: &ActivityManagerView,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let has_filters = !view.query.is_empty() || view.category != ProcessCategoryFilter::All;

    div()
        .h(px(26.0))
        .w_full()
        .flex_shrink_0()
        .px_3()
        .bg(theme.titlebar_bg)
        .border_t_1()
        .border_color(theme.border)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .text_size(px(10.5))
        .text_color(theme.text_muted)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .child(format!(
                    "{} processes · {} tasks · {} threads · {} open handles",
                    view.snapshot.processes.len(),
                    view.snapshot.cpu.kernel_tasks,
                    view.snapshot.cpu.kernel_threads,
                    view.snapshot.cpu.open_files_system
                ))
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
        .child(div().child(PLATFORM_META.footer_shortcuts_hint))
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

//! High-performance 120fps virtualized Process Table built with GPUI `uniform_list`.
//!
//! Features:
//! - Drag-resizable column widths with double-click auto-fit and synced horizontal scrolling
//! - Flat, Grouped (App + Helpers), and Tree (Parent-Child) display modes
//! - Per-process AND per-group live Network throughput + cumulative transfer column
//! - Category tabs (All, Mine, Apps, Background, System, Rosetta)
//! - Inline CPU, Memory, and Network micro heat bars + Rosetta, paused, and protected indicators

use std::ops::Range;

use gpui::{
    Context, CursorStyle, FontWeight, ListHorizontalSizingBehavior, MouseButton, MouseDownEvent,
    SharedString, div, prelude::*, px, uniform_list,
};

use crate::model::format::{format_bytes, format_cpu_pct, format_rate};
use crate::model::view_model::{
    ProcessCategoryFilter, ProcessViewMode, SortColumn, SortDirection, TableRowItem, count_statuses,
};
use crate::system::PLATFORM_META;
use crate::system::process::{ProcessArch, ProcessStatus};

use super::app_view::ActivityManagerView;
use super::charts::progress_bar;
use super::icons::{Icon, icon, process_icon};
use super::state::{ColumnWidths, ResizableColumn};
use super::theme::Theme;

pub fn render_processes_workspace(
    view: &ActivityManagerView,
    available: f32,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let visible_rows = view.rows.len();
    let total_mem = view.snapshot.memory.total_bytes.max(1);
    let logical_cores = view.snapshot.cpu.topology.logical_cores.max(1) as f32;
    let widths = view.col_widths.for_viewport(available);
    let total_w = widths.total_width();

    div()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(theme.panel_bg)
        .child(process_toolbar(view, available, theme, cx))
        // Horizontally scrollable table region (header + virtualized body move in lockstep!)
        .child(
            div()
                .id("process-table-hscroll")
                .flex_1()
                .w_full()
                .overflow_x_scroll()
                .bg(theme.panel_bg)
                .child(
                    div()
                        .h_full()
                        .min_w_full()
                        .w(px(total_w))
                        .flex()
                        .flex_col()
                        .child(render_table_header(view, widths, theme, cx))
                        .child(
                            div()
                                .flex_1()
                                .w_full()
                                .overflow_hidden()
                                .child(if visible_rows == 0 {
                                    div()
                                        .size_full()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_secondary)
                                                .child("No matching processes"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(theme.text_muted)
                                                .child("Try clearing filters or searching by name, PID, user:root, cpu>5, mem>100m, net>10k"),
                                        )
                                        .into_any_element()
                                } else {
                                    uniform_list(
                                        "process-list",
                                        visible_rows,
                                        cx.processor(move |this, range: Range<usize>, _window, cx| {
                                            let mut elems = Vec::with_capacity(range.len());
                                            for idx in range {
                                                if let Some(row) = this.rows.get(idx) {
                                                    elems.push(render_row(
                                                        idx,
                                                        row,
                                                        &this.snapshot.processes,
                                                        this.selected_pid,
                                                        widths,
                                                        total_mem,
                                                        logical_cores,
                                                        theme,
                                                        cx,
                                                    ));
                                                }
                                            }
                                            elems
                                        }),
                                    )
                                    .size_full()
                                    .with_horizontal_sizing_behavior(
                                        ListHorizontalSizingBehavior::Unconstrained,
                                    )
                                    .track_scroll(&view.table_scroll_handle)
                                    .into_any_element()
                                }),
                        ),
                ),
        )
}

fn process_toolbar(
    view: &ActivityManagerView,
    available: f32,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let total_procs = view.snapshot.processes.len();
    let visible_rows = view.rows.len();
    let (app_cnt, run_cnt, restricted_cnt, rosetta_cnt) = count_statuses(&view.snapshot.processes);
    let compact = available < 875.;
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .px_5()
        .pt_4()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .whitespace_nowrap()
                .child(
                    div()
                        .text_size(px(if compact { 19. } else { 22. }))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Processes"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(theme.badge_bg)
                        .text_color(theme.text_secondary)
                        .child(if visible_rows == total_procs {
                            total_procs.to_string()
                        } else {
                            format!("{visible_rows} / {total_procs}")
                        }),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .min_w_0()
                        .w(px(
                            (available - if compact { 360. } else { 510. }).clamp(180., 360.)
                        ))
                        .child(view.search_input.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .p(px(3.))
                        .rounded_lg()
                        .bg(theme.input_bg)
                        .border_1()
                        .border_color(theme.border)
                        .children(
                            [
                                (ProcessViewMode::Flat, Icon::List),
                                (ProcessViewMode::Grouped, Icon::Group),
                                (ProcessViewMode::Tree, Icon::Tree),
                            ]
                            .into_iter()
                            .map(|(mode, glyph)| {
                                let active = view.view_mode == mode;
                                let tint = if active {
                                    theme.text_primary
                                } else {
                                    theme.text_muted
                                };
                                div()
                                    .id(mode.label())
                                    .tooltip(super::chrome::hint(mode.label(), theme))
                                    .px_2p5()
                                    .h(px(26.))
                                    .flex()
                                    .gap_1p5()
                                    .items_center()
                                    .rounded_md()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tint)
                                    .when(active, |el| {
                                        el.bg(if theme.is_dark {
                                            theme.surface_active
                                        } else {
                                            theme.panel_bg
                                        })
                                        .shadow_sm()
                                    })
                                    .hover(|s| if active { s } else { s.bg(theme.row_hover) })
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_view_mode(mode, cx)
                                    }))
                                    .child(icon(glyph, 15., tint))
                                    .when(!compact, |el| el.child(mode.label()))
                            }),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_5()
                        .whitespace_nowrap()
                        .children(
                            ProcessCategoryFilter::ALL_OPTIONS
                                .into_iter()
                                .filter(|cat| {
                                    *cat != ProcessCategoryFilter::Rosetta
                                        || PLATFORM_META.supports_rosetta
                                        || rosetta_cnt > 0
                                })
                                .map(|cat| {
                                    let active = view.category == cat;
                                    let suffix = match cat {
                                        ProcessCategoryFilter::Apps => Some(app_cnt),
                                        ProcessCategoryFilter::Rosetta if rosetta_cnt > 0 => {
                                            Some(rosetta_cnt)
                                        }
                                        _ => None,
                                    };
                                    div()
                                        .id(cat.label())
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .h(px(39.))
                                        .border_b_2()
                                        .border_color(if active {
                                            theme.accent
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .text_color(if active {
                                            theme.accent
                                        } else {
                                            theme.text_secondary
                                        })
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .hover(|s| s.text_color(theme.text_primary))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.category = cat;
                                            this.rebuild_rows();
                                            cx.notify();
                                        }))
                                        .child(if cat == ProcessCategoryFilter::All {
                                            "All processes"
                                        } else {
                                            cat.label()
                                        })
                                        .when_some(suffix, |el, n| {
                                            el.child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(theme.text_muted)
                                                    .child(n.to_string()),
                                            )
                                        })
                                }),
                        ),
                )
                .when(!compact, |el| {
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(11.5))
                            .text_color(theme.text_muted)
                            .child(icon(Icon::Pulse, 14., theme.text_muted))
                            .child(format!("{run_cnt} active"))
                            .child(div().mx_1().child("·"))
                            .child(format!("{} threads", view.snapshot.cpu.kernel_threads))
                            .when(available > 1140., |el| {
                                el.child(div().mx_1().child("·")).child(format!(
                                    "{} {}",
                                    view.snapshot.cpu.open_files_system,
                                    PLATFORM_META.open_resource_label.to_lowercase()
                                ))
                            })
                            .when(restricted_cnt > 0, |el| {
                                el.child(div().ml_2().child(icon(
                                    Icon::Lock,
                                    13.,
                                    theme.text_muted,
                                )))
                                .child(format!("{restricted_cnt} protected"))
                            }),
                    )
                }),
        )
}

fn render_table_header(
    view: &ActivityManagerView,
    w: ColumnWidths,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let col = view.sort_col;
    let dir = view.sort_dir;
    let dragging_col = view.column_resize.map(|d| d.col);

    div()
        .h(px(34.0))
        .w_full()
        .px_3()
        .flex()
        .flex_row()
        .items_center()
        .bg(theme.surface_bg)
        .flex_shrink_0()
        .border_b_1()
        .border_color(theme.border)
        .child(header_cell(
            "hdr-name",
            "Process Name",
            SortColumn::Name,
            ResizableColumn::Name,
            col,
            dir,
            false,
            w.name,
            dragging_col == Some(ResizableColumn::Name),
            theme,
            cx,
        ))
        .child(header_cell(
            "hdr-pid",
            "PID",
            SortColumn::Pid,
            ResizableColumn::Pid,
            col,
            dir,
            true,
            w.pid,
            dragging_col == Some(ResizableColumn::Pid),
            theme,
            cx,
        ))
        .child(header_cell(
            "hdr-cpu",
            "CPU",
            SortColumn::Cpu,
            ResizableColumn::Cpu,
            col,
            dir,
            true,
            w.cpu,
            dragging_col == Some(ResizableColumn::Cpu),
            theme,
            cx,
        ))
        .child(header_cell(
            "hdr-mem",
            "Memory",
            SortColumn::Memory,
            ResizableColumn::Memory,
            col,
            dir,
            true,
            w.memory,
            dragging_col == Some(ResizableColumn::Memory),
            theme,
            cx,
        ))
        .child(header_cell(
            "hdr-disk",
            "Disk I/O",
            SortColumn::DiskIo,
            ResizableColumn::Disk,
            col,
            dir,
            true,
            w.disk,
            dragging_col == Some(ResizableColumn::Disk),
            theme,
            cx,
        ))
        .child(header_cell(
            "hdr-net",
            "Network",
            SortColumn::Network,
            ResizableColumn::Network,
            col,
            dir,
            true,
            w.network,
            dragging_col == Some(ResizableColumn::Network),
            theme,
            cx,
        ))
        .child(header_cell(
            "hdr-threads",
            "Threads",
            SortColumn::Threads,
            ResizableColumn::Threads,
            col,
            dir,
            true,
            w.threads,
            dragging_col == Some(ResizableColumn::Threads),
            theme,
            cx,
        ))
        .child(header_cell(
            "hdr-arch",
            "Arch",
            SortColumn::Arch,
            ResizableColumn::Arch,
            col,
            dir,
            false,
            w.arch,
            dragging_col == Some(ResizableColumn::Arch),
            theme,
            cx,
        ))
        .child(header_cell(
            "hdr-user",
            "User",
            SortColumn::User,
            ResizableColumn::User,
            col,
            dir,
            false,
            w.user,
            dragging_col == Some(ResizableColumn::User),
            theme,
            cx,
        ))
}

#[allow(clippy::too_many_arguments)]
fn header_cell(
    id: &'static str,
    title: &'static str,
    sort_target: SortColumn,
    resize_col: ResizableColumn,
    active_col: SortColumn,
    active_dir: SortDirection,
    align_right: bool,
    width: f32,
    is_dragging: bool,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> impl IntoElement {
    let is_active = active_col == sort_target;
    let mut label_box = div()
        .id(id)
        .flex_1()
        .h_full()
        .pl_1p5()
        .pr(px(3.))
        .flex()
        .flex_row()
        .items_center()
        .overflow_hidden()
        .cursor_pointer()
        .text_size(px(12.0))
        .font_weight(if is_active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if is_active {
            theme.accent
        } else {
            theme.text_muted
        })
        .hover(|s| s.text_color(theme.text_primary))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_sort(sort_target);
            cx.notify();
        }));

    if align_right {
        label_box = label_box.justify_end();
    }

    // Dedicated right-edge column drag handle (8px hit target, crisp 1px visual divider)
    let handle_id = SharedString::from(format!("{id}-resize"));
    let resize_handle = div()
        .id(handle_id)
        .w(px(7.0))
        .h_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::ResizeColumn)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if ev.click_count >= 2 {
                    this.auto_fit_column(resize_col);
                } else {
                    this.begin_column_resize(resize_col, ev.position.x);
                }
                cx.notify();
            }),
        )
        .child(
            div()
                .w(px(if is_dragging { 2.0 } else { 1.0 }))
                .h(px(14.0))
                .rounded_full()
                .bg(if is_dragging {
                    theme.accent
                } else {
                    theme.border_strong
                }),
        );

    div()
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .child(
            label_box
                .whitespace_nowrap()
                .gap_1()
                .child(title)
                .when(is_active, |el| {
                    el.child(icon(
                        if active_dir == SortDirection::Ascending {
                            Icon::Up
                        } else {
                            Icon::Down
                        },
                        13.,
                        theme.accent,
                    ))
                }),
        )
        .child(resize_handle)
}

#[allow(clippy::too_many_arguments)]
fn render_row(
    idx: usize,
    item: &TableRowItem,
    processes: &[crate::system::process::ProcessInfo],
    selected_pid: Option<u32>,
    w: ColumnWidths,
    total_mem: u64,
    logical_cores: f32,
    theme: Theme,
    cx: &mut Context<ActivityManagerView>,
) -> gpui::AnyElement {
    let total_w = w.total_width();

    match item {
        TableRowItem::Process {
            proc_idx,
            depth,
            has_children,
            expanded,
            ..
        } => {
            let Some(process) = processes.get(*proc_idx) else {
                return div().h(px(39.0)).into_any_element();
            };
            let pid = process.pid;
            let is_selected = selected_pid == Some(pid);
            let indent = px((*depth as f32) * 16.0);

            let cpu_text = process
                .cpu_pct
                .map(format_cpu_pct)
                .unwrap_or_else(|| "—".into());
            let cpu_frac = process
                .cpu_pct
                .map(|c| (c / (logical_cores * 100.0).min(200.0)).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            let cpu_hot = process.cpu_pct.is_some_and(|c| c >= 50.0);

            let mem_text = process
                .memory_footprint
                .map(format_bytes)
                .unwrap_or_else(|| "—".into());
            let mem_frac = process
                .memory_footprint
                .map(|m| (m as f64 / (total_mem as f64 * 0.25)).clamp(0.0, 1.0) as f32)
                .unwrap_or(0.0);

            let disk_text = process
                .disk_total_bps()
                .map(|b| {
                    if b < 1.0 {
                        "0 B/s".into()
                    } else {
                        format_rate(b)
                    }
                })
                .unwrap_or_else(|| "—".into());

            let net_bps = process.net_total_bps();
            let net_tot = process.net_total_bytes();
            let (net_text, net_active, net_has_total, net_frac) = format_net_cell(net_bps, net_tot);

            let threads_text = process
                .threads
                .map(|t| t.to_string())
                .unwrap_or_else(|| "—".into());

            let name = process.name.clone();
            let is_rosetta = process.arch == ProcessArch::Rosetta;
            let is_paused = process.status == ProcessStatus::Stopped;
            let is_restricted = process.is_restricted;
            let has_kids = *has_children;
            let is_expanded = *expanded;

            // Reserve room for the disclosure, status tags and icon before adding
            // glossary text. Keep hover details off ordinary numeric cells.
            let available = w.name
                - f32::from(indent)
                - 42.
                - if has_kids { 20. } else { 0. }
                - if is_restricted { 66. } else { 0. }
                - if is_rosetta { 54. } else { 0. }
                - if is_paused { 50. } else { 0. };
            let name_width = name.chars().count() as f32 * 7.;
            let description = process
                .glossary
                .map(|g| g.label)
                .filter(|label| *label != name);
            let glossary_hint = description.filter(|_| available > name_width + 70.);
            let clipped = name_width > available
                || description.is_some_and(|label| {
                    glossary_hint.is_none()
                        || name_width + 14. + label.chars().count() as f32 * 6. > available
                });

            div()
                .id(SharedString::from(format!("proc-row-{idx}-{pid}")))
                .h(px(39.0))
                .min_w_full()
                .w(px(total_w))
                .px_3()
                .flex()
                .flex_row()
                .items_center()
                .bg(if is_selected {
                    theme.row_selected
                } else if idx % 2 == 1 {
                    theme.row_alt
                } else {
                    gpui::transparent_black()
                })
                .border_b_1()
                .border_color(if is_selected {
                    theme.row_selected_border
                } else {
                    theme.border_subtle
                })
                .hover(|s| {
                    if is_selected {
                        s
                    } else {
                        s.bg(theme.row_hover)
                    }
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    this.select_pid(pid, cx);
                    if event.click_count() >= 2 {
                        this.inspector_open = true;
                        this.refresh_inspector(cx);
                    }
                    cx.notify();
                }))
                // Process Name
                .child(
                    div()
                        .id(("process-identity", pid as usize))
                        .when(clipped, |el| {
                            let text = match description {
                                Some(label) => format!("{name}  ·  {label}"),
                                None => name.clone(),
                            };
                            el.tooltip(super::chrome::hint(text, theme))
                        })
                        .w(px(w.name))
                        .flex_shrink_0()
                        .px_1p5()
                        .pl(indent + px(6.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .overflow_hidden()
                        .when(has_kids, |el| {
                            el.child(
                                div()
                                    .id(SharedString::from(format!("tree-tog-{pid}")))
                                    .w(px(14.0))
                                    .flex_shrink_0()
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .hover(|s| s.text_color(theme.text_primary))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.toggle_tree_node(pid);
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        if is_expanded { Icon::Down } else { Icon::Right },
                                        14.,
                                        theme.text_secondary,
                                    )),
                            )
                        })
                        .child(process_icon(process, 24., theme))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(if is_selected || process.has_window {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if is_restricted {
                                    theme.text_secondary
                                } else {
                                    theme.text_primary
                                })
                                .truncate()
                                .child(name),
                        )
                        .when_some(glossary_hint, |el, hint| {
                            el.child(
                                div()
                                    .flex_1()
                                    .text_size(px(11.5))
                                    .text_color(theme.text_muted)
                                    .truncate()
                                    .child(format!("· {hint}")),
                            )
                        })
                        .when(is_rosetta, |el| {
                            el.child(pill_badge("Rosetta", theme.warning, theme.warning_soft))
                        })
                        .when(is_paused, |el| {
                            el.child(pill_badge("Paused", theme.warning, theme.warning_soft))
                        })
                        .when(is_restricted, |el| {
                            if w.name - f32::from(indent) < 288. {
                                el.child(icon(Icon::Lock, 14., theme.text_muted))
                            } else {
                                el.child(pill_badge(
                                    "Protected",
                                    theme.text_secondary,
                                    theme.badge_bg,
                                ))
                            }
                        }),
                )
                // PID
                .child(
                    div()
                        .w(px(w.pid))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .justify_end()
                        .text_size(px(12.5))
                        .text_color(theme.text_muted)
                        .child(pid.to_string()),
                )
                // CPU %
                .child(
                    div()
                        .w(px(w.cpu))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .flex_col()
                        .items_end()
                        .relative()
                        .h_full()
                        .justify_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(if cpu_hot {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if cpu_hot {
                                    theme.danger
                                } else if process.cpu_pct.is_some_and(|c| c >= 10.0) {
                                    theme.cpu_user
                                } else if is_restricted {
                                    theme.text_muted
                                } else {
                                    theme.text_primary
                                })
                                .child(cpu_text),
                        )
                        .when(cpu_frac > 0.025, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .bottom(px(5.))
                                    .right(px(10.))
                                    .w(px((w.cpu - 24.0).clamp(24.0, 64.0)))
                                    .child(progress_bar(
                                        cpu_frac,
                                        if cpu_hot {
                                            theme.danger
                                        } else {
                                            theme.cpu_user
                                        },
                                        theme.badge_bg,
                                        px(2.),
                                    )),
                            )
                        }),
                )
                // Memory Footprint
                .child(
                    div()
                        .w(px(w.memory))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .flex_col()
                        .items_end()
                        .relative()
                        .h_full()
                        .justify_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(if is_restricted {
                                    theme.text_muted
                                } else {
                                    theme.text_primary
                                })
                                .child(mem_text),
                        )
                        .when(mem_frac > 0.035, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .bottom(px(5.))
                                    .right(px(10.))
                                    .w(px((w.memory - 24.0).clamp(28.0, 72.0)))
                                    .child(progress_bar(
                                        mem_frac,
                                        theme.mem_app,
                                        theme.badge_bg,
                                        px(2.),
                                    )),
                            )
                        }),
                )
                // Disk I/O
                .child(
                    div()
                        .w(px(w.disk))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .justify_end()
                        .text_size(px(12.0))
                        .text_color(if process.disk_total_bps().is_some_and(|b| b > 1024.0) {
                            theme.disk_read
                        } else {
                            theme.text_muted
                        })
                        .child(disk_text),
                )
                // Network (live throughput or cumulative transfer)
                .child(
                    div()
                        .w(px(w.network))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .flex_col()
                        .items_end()
                        .relative()
                        .h_full()
                        .justify_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(if net_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if net_active {
                                    theme.net_rx
                                } else if net_has_total {
                                    theme.text_secondary
                                } else {
                                    theme.text_muted
                                })
                                .truncate()
                                .child(net_text),
                        )
                        .when(net_frac > 0.035, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .bottom(px(5.))
                                    .right(px(10.))
                                    .w(px((w.network - 24.0).clamp(32.0, 84.0)))
                                    .child(progress_bar(
                                        net_frac,
                                        theme.net_rx,
                                        theme.badge_bg,
                                        px(2.),
                                    )),
                            )
                        }),
                )
                // Threads
                .child(
                    div()
                        .w(px(w.threads))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .justify_end()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child(threads_text),
                )
                // Architecture
                .child(
                    div()
                        .w(px(w.arch))
                        .flex_shrink_0()
                        .px_1p5()
                        .text_size(px(12.0))
                        .text_color(if is_rosetta {
                            theme.warning
                        } else {
                            theme.text_muted
                        })
                        .truncate()
                        .child(process.arch.label()),
                )
                // User
                .child(
                    div()
                        .w(px(w.user))
                        .flex_shrink_0()
                        .px_1p5()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .truncate()
                        .child(SharedString::from(&process.user)),
                )
                .into_any_element()
        }
        TableRowItem::Group {
            key,
            member_count,
            lead_pid,
            user,
            arch,

            cpu_pct,
            memory_footprint,
            disk_total_bps,
            net_rx_bps,
            net_tx_bps,
            net_total_bytes,
            threads,
            expanded,
            ..
        } => {
            let group_key = key.clone();
            let toggle_key = key.clone();
            let lead = *lead_pid;
            let is_selected = selected_pid == Some(lead);
            let is_expanded = *expanded;
            let count = *member_count;
            let cpu_hot = *cpu_pct >= 50.0;
            let mem_frac =
                (*memory_footprint as f64 / (total_mem as f64 * 0.25)).clamp(0.0, 1.0) as f32;

            let grp_net_bps = *net_rx_bps + *net_tx_bps;
            let (net_text, net_active, net_has_total, net_frac) =
                format_net_cell(Some(grp_net_bps), Some(*net_total_bytes));

            div()
                .id(SharedString::from(format!("grp-row-{idx}-{lead}")))
                .h(px(39.0))
                .min_w_full()
                .w(px(total_w))
                .px_3()
                .flex()
                .flex_row()
                .items_center()
                .bg(if is_selected {
                    theme.row_selected
                } else if idx % 2 == 1 {
                    theme.row_alt
                } else {
                    gpui::transparent_black()
                })
                .border_b_1()
                .border_color(if is_selected {
                    theme.row_selected_border
                } else {
                    theme.border_subtle
                })
                .hover(|s| {
                    if is_selected {
                        s
                    } else {
                        s.bg(theme.row_hover)
                    }
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_group(&group_key);
                    this.select_pid(lead, cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(w.name))
                        .flex_shrink_0()
                        .px_1p5()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .overflow_hidden()
                        .child(
                            div()
                                .id(SharedString::from(format!("grp-tog-{idx}")))
                                .w(px(14.0))
                                .flex_shrink_0()
                                .text_size(px(10.0))
                                .text_color(theme.text_muted)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_group(&toggle_key);
                                    cx.notify();
                                }))
                                .child(icon(
                                    if is_expanded { Icon::Down } else { Icon::Right },
                                    14.,
                                    theme.text_secondary,
                                )),
                        )
                        .child(
                            if let Some(proc) = processes.iter().find(|p| p.pid == lead) {
                                process_icon(proc, 24., theme)
                            } else {
                                icon(Icon::Group, 20., theme.accent).into_any_element()
                            },
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .truncate()
                                .child(key.clone()),
                        )
                        .child(pill_badge(
                            format!("{count} processes"),
                            theme.accent,
                            theme.accent_soft,
                        )),
                )
                .child(
                    div()
                        .w(px(w.pid))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .justify_end()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child(lead.to_string()),
                )
                .child(
                    div()
                        .w(px(w.cpu))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .justify_end()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if cpu_hot {
                            theme.danger
                        } else if *cpu_pct >= 10.0 {
                            theme.cpu_user
                        } else {
                            theme.text_primary
                        })
                        .child(format_cpu_pct(*cpu_pct)),
                )
                .child(
                    div()
                        .w(px(w.memory))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .flex_col()
                        .items_end()
                        .relative()
                        .h_full()
                        .justify_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(format_bytes(*memory_footprint)),
                        )
                        .when(mem_frac > 0.035, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .bottom(px(5.))
                                    .right(px(10.))
                                    .w(px((w.memory - 24.0).clamp(28.0, 72.0)))
                                    .child(progress_bar(
                                        mem_frac,
                                        theme.mem_app,
                                        theme.badge_bg,
                                        px(2.),
                                    )),
                            )
                        }),
                )
                .child(
                    div()
                        .w(px(w.disk))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .justify_end()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child(format_rate(*disk_total_bps)),
                )
                // Aggregated Group Network
                .child(
                    div()
                        .w(px(w.network))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .flex_col()
                        .items_end()
                        .relative()
                        .h_full()
                        .justify_center()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(if net_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if net_active {
                                    theme.net_rx
                                } else if net_has_total {
                                    theme.text_secondary
                                } else {
                                    theme.text_muted
                                })
                                .truncate()
                                .child(net_text),
                        )
                        .when(net_frac > 0.035, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .bottom(px(5.))
                                    .right(px(10.))
                                    .w(px((w.network - 24.0).clamp(32.0, 84.0)))
                                    .child(progress_bar(
                                        net_frac,
                                        theme.net_rx,
                                        theme.badge_bg,
                                        px(2.),
                                    )),
                            )
                        }),
                )
                .child(
                    div()
                        .w(px(w.threads))
                        .flex_shrink_0()
                        .px_1p5()
                        .pr_2p5()
                        .flex()
                        .justify_end()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child(threads.to_string()),
                )
                .child(
                    div()
                        .w(px(w.arch))
                        .flex_shrink_0()
                        .px_1p5()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .truncate()
                        .child(arch.label()),
                )
                .child(
                    div()
                        .w(px(w.user))
                        .flex_shrink_0()
                        .px_1p5()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .truncate()
                        .child(user.clone()),
                )
                .into_any_element()
        }
    }
}

/// Formats the Network cell cleanly:
/// - Active live throughput (`>= 64 B/s`): shows live rate (e.g. `1.4 MB/s`) with a log-scaled heat bar.
/// - Idle right now but transferred data earlier: shows cumulative total (e.g. `42.1 MB total`) so heavy consumers stand out!
/// - Zero traffic: `0 B/s`; nettop warming up: `…`.
fn format_net_cell(bps: Option<f64>, total: Option<u64>) -> (String, bool, bool, f32) {
    match (bps, total) {
        (Some(rate), _) if rate >= 64.0 => {
            // Log-like visual scale from 1 KB/s to 20 MB/s so both light and heavy traffic register cleanly
            let frac = ((rate / 1024.0).ln_1p() / (20_480.0f64).ln_1p()).clamp(0.05, 1.0) as f32;
            (format_rate(rate), true, true, frac)
        }
        (Some(_), Some(tot)) if tot >= 1024 => {
            (format!("{} tot", format_bytes(tot)), false, true, 0.0)
        }
        (Some(_), _) => ("0 B/s".into(), false, false, 0.0),
        (None, _) => ("…".into(), false, false, 0.0),
    }
}

fn pill_badge(text: impl Into<SharedString>, fg: gpui::Hsla, bg: gpui::Hsla) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px_1p5()
        .py(px(1.0))
        .rounded_sm()
        .bg(bg)
        .text_size(px(9.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(text.into())
}

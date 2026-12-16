//! High-DPI Metal vector charts & sparklines rendered directly with GPUI `canvas` + `PathBuilder`.

use std::collections::VecDeque;

use gpui::{
    Bounds, Hsla, PathBuilder, Pixels, Point, Window, canvas, div, fill, linear_color_stop,
    linear_gradient, point, prelude::*, px, size,
};

use super::theme::Theme;

/// Renders a crisp GPU-accelerated single-series area + line chart (used for Memory, GPU,
/// overview sparklines, and per-process live history).
pub fn area_chart(
    data: &VecDeque<f32>,
    max_val: f32,
    line_color: Hsla,
    grid_color: Option<Hsla>,
    height: Pixels,
    stroke_width: f32,
) -> impl IntoElement {
    let values: Vec<f32> = data.iter().copied().collect();
    let max_v = max_val.max(0.001);

    div().w_full().h(height).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if bounds.size.width <= px(2.0) || bounds.size.height <= px(2.0) {
                    return;
                }
                if let Some(gc) = grid_color {
                    paint_grid(bounds, gc, window);
                }
                paint_series(
                    &values,
                    max_v,
                    bounds,
                    line_color,
                    stroke_width,
                    true,
                    window,
                );
            },
        )
        .size_full(),
    )
}

/// Renders a GPU-accelerated dual-series area + line chart (used for CPU Total/System,
/// Disk Read/Write, Network Down/Up).
pub fn dual_area_chart(
    primary: &VecDeque<f32>,
    secondary: &VecDeque<f32>,
    max_val: f32,
    primary_color: Hsla,
    secondary_color: Hsla,
    grid_color: Option<Hsla>,
    height: Pixels,
) -> impl IntoElement {
    let p_vals: Vec<f32> = primary.iter().copied().collect();
    let s_vals: Vec<f32> = secondary.iter().copied().collect();
    let max_v = max_val.max(0.001);

    div().w_full().h(height).child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if bounds.size.width <= px(2.0) || bounds.size.height <= px(2.0) {
                    return;
                }
                if let Some(gc) = grid_color {
                    paint_grid(bounds, gc, window);
                }
                paint_series(&p_vals, max_v, bounds, primary_color, 1.75, true, window);
                paint_series(&s_vals, max_v, bounds, secondary_color, 1.5, true, window);
            },
        )
        .size_full(),
    )
}

/// Computes an adaptive ceiling for auto-scaled throughput charts (Disk MB/s, Network KB/s).
pub fn auto_scale_max(series_a: &VecDeque<f32>, series_b: &VecDeque<f32>, floor: f32) -> f32 {
    let peak = series_a
        .iter()
        .chain(series_b.iter())
        .copied()
        .fold(0.0f32, f32::max);
    (peak * 1.2).max(floor)
}

fn paint_grid(bounds: Bounds<Pixels>, grid_color: Hsla, window: &mut Window) {
    let w = bounds.size.width;
    let h = bounds.size.height;
    for step in [0.25f32, 0.50, 0.75] {
        let y = bounds.origin.y + h * step;
        window.paint_quad(fill(
            Bounds::new(point(bounds.origin.x, y), size(w, px(1.0))),
            grid_color,
        ));
    }
}

fn paint_series(
    values: &[f32],
    max_val: f32,
    bounds: Bounds<Pixels>,
    color: Hsla,
    stroke_width: f32,
    fill_area: bool,
    window: &mut Window,
) {
    let Some(&latest) = values.last() else {
        return;
    };

    let pad_y = 3.0f32;
    let usable_h = (f32::from(bounds.size.height) - pad_y * 2.0).max(1.0);
    let width = f32::from(bounds.size.width);
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let bottom_y = oy + f32::from(bounds.size.height);

    let count = values.len();
    // Mark the current sample, including the first frame before history accumulates.
    let end = point(
        px(ox + width),
        px(oy + pad_y + usable_h * (1. - (latest / max_val).clamp(0., 1.))),
    );
    let marker = |window: &mut Window| {
        let radius = px(if stroke_width >= 1.7 { 2.6 } else { 2. });
        window.paint_quad(
            fill(
                Bounds::new(end - point(radius, radius), size(radius * 2., radius * 2.)),
                color,
            )
            .corner_radii(radius),
        );
    };
    if count == 1 {
        marker(window);
        return;
    }
    let dx = width / (count - 1) as f32;

    let mut pts: Vec<Point<Pixels>> = Vec::with_capacity(count);
    for (i, &val) in values.iter().enumerate() {
        let frac = (val / max_val).clamp(0.0, 1.0);
        let x = ox + i as f32 * dx;
        let y = oy + pad_y + usable_h * (1.0 - frac);
        pts.push(point(px(x), px(y)));
    }

    // Soft translucent vertical gradient under curve
    if fill_area {
        let mut area = PathBuilder::fill();
        area.move_to(point(px(ox), px(bottom_y)));
        for &pt in &pts {
            area.line_to(pt);
        }
        area.line_to(point(px(ox + width), px(bottom_y)));
        area.close();
        if let Ok(path) = area.build() {
            let gradient = linear_gradient(
                180.0,
                linear_color_stop(Theme::with_alpha(color, 0.28), 0.0),
                linear_color_stop(Theme::with_alpha(color, 0.01), 1.0),
            );
            window.paint_path(path, gradient);
        }
    }

    // Crisp anti-aliased stroke line
    let mut stroke = PathBuilder::stroke(px(stroke_width));
    stroke.move_to(pts[0]);
    for &pt in &pts[1..] {
        stroke.line_to(pt);
    }
    if let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
    marker(window);
}

/// Renders a horizontal segmented stacked bar (used for Memory composition: App / Wired / Compressed / Cached).
pub fn stacked_bar(segments: &[(f32, Hsla)], track_bg: Hsla, height: Pixels) -> impl IntoElement {
    let segs: Vec<(f32, Hsla)> = segments
        .iter()
        .copied()
        .filter(|(frac, _)| *frac > 0.001)
        .collect();

    div()
        .w_full()
        .h(height)
        .rounded_full()
        .overflow_hidden()
        .bg(track_bg)
        .flex()
        .flex_row()
        .children(segs.into_iter().map(|(frac, color)| {
            div()
                .h_full()
                .w(gpui::relative(frac.clamp(0.0, 1.0)))
                .bg(color)
        }))
}

/// Compact inline progress bar for table cells & metric cards.
pub fn progress_bar(
    frac: f32,
    fill_color: Hsla,
    track_bg: Hsla,
    height: Pixels,
) -> impl IntoElement {
    div()
        .w_full()
        .h(height)
        .rounded_full()
        .overflow_hidden()
        .bg(track_bg)
        .child(
            div()
                .h_full()
                .w(gpui::relative(frac.clamp(0.0, 1.0)))
                .rounded_full()
                .bg(fill_color),
        )
}

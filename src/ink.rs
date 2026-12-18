//! Ink stroke sampling, pressure shaping, and variable-width outline geometry.

use std::fmt::Write;

use crate::types::{FlowPoint, MIN_STROKE_PRESSURE, clamp_stroke_pressure};

/// One raw pointer sample captured while drawing an ink stroke.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeSample {
    pub point: FlowPoint,
    pub pressure: Option<f32>,
    pub time_ms: f64,
}

/// Options controlling how raw ink samples become weighted stroke points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeOptions {
    pub base_width: f32,
    pub taper: bool,
    pub smoothing: bool,
}

impl Default for StrokeOptions {
    fn default() -> Self {
        Self {
            base_width: 2.5,
            taper: true,
            smoothing: true,
        }
    }
}

/// Turn raw pointer samples into renderable stroke points and pressure values.
///
/// Stylus pressure is preserved with light exponential smoothing, while
/// mouse/trackpad input derives calligraphic pressure from pointer speed.
/// Optional path smoothing and start/end taper run afterwards.
pub fn process_stroke_samples(
    samples: &[StrokeSample],
    opts: StrokeOptions,
) -> (Vec<FlowPoint>, Vec<f32>) {
    let filtered: Vec<StrokeSample> = samples
        .iter()
        .copied()
        .filter(|sample| sample.point.x.is_finite() && sample.point.y.is_finite())
        .collect();

    if filtered.len() < 2 {
        let points: Vec<FlowPoint> = filtered.iter().map(|sample| sample.point).collect();
        let pressures = vec![0.5; points.len()];
        return (points, pressures);
    }

    let len = filtered.len();
    let mut points: Vec<FlowPoint> = filtered.iter().map(|sample| sample.point).collect();
    let mut pressures = Vec::with_capacity(len);
    let mut prev_pressure = 0.5_f32;
    let mut prev_point: Option<FlowPoint> = None;
    let mut prev_time: Option<f64> = None;

    for (index, sample) in filtered.iter().enumerate() {
        let pressure = if let Some(raw) = sample.pressure {
            let target = clamp_stroke_pressure(raw);
            if index == 0 {
                target
            } else {
                prev_pressure + 0.48 * (target - prev_pressure)
            }
        } else if index == 0 {
            0.58
        } else {
            let dt_ms = prev_time
                .map(|time| sample.time_ms - time)
                .filter(|dt| dt.is_finite())
                .map_or(4.0, |dt| dt.max(4.0));
            let dist = prev_point.map_or(0.0, |point| {
                (sample.point.x - point.x).hypot(sample.point.y - point.y)
            });
            let velocity = dist / dt_ms as f32;
            let target = (0.90 - (velocity / 2.2).clamp(0.0, 1.0) * 0.62).clamp(0.24, 0.92);
            prev_pressure + 0.30 * (target - prev_pressure)
        };
        let pressure = clamp_stroke_pressure(pressure);
        pressures.push(pressure);
        prev_pressure = pressure;
        prev_point = Some(sample.point);
        prev_time = Some(sample.time_ms);
    }

    if opts.smoothing && len >= 3 {
        for _ in 0..2 {
            let prev = points.clone();
            for (index, point) in points.iter_mut().enumerate().take(len - 1).skip(1) {
                *point = FlowPoint::new(
                    0.22 * prev[index - 1].x + 0.56 * prev[index].x + 0.22 * prev[index + 1].x,
                    0.22 * prev[index - 1].y + 0.56 * prev[index].y + 0.22 * prev[index + 1].y,
                );
            }
        }
        let prev_pressures = pressures.clone();
        for (index, pressure) in pressures.iter_mut().enumerate().take(len - 1).skip(1) {
            *pressure = clamp_stroke_pressure(
                0.20 * prev_pressures[index - 1]
                    + 0.60 * prev_pressures[index]
                    + 0.20 * prev_pressures[index + 1],
            );
        }
    }

    if opts.taper && len >= 2 {
        let mut cumulative = Vec::with_capacity(len);
        cumulative.push(0.0_f32);
        for pair in points.windows(2) {
            let dx = pair[1].x - pair[0].x;
            let dy = pair[1].y - pair[0].y;
            let previous = cumulative.last().copied().unwrap_or(0.0);
            cumulative.push(previous + dx.hypot(dy));
        }
        let total_len = cumulative[len - 1];
        if total_len.is_finite() && total_len >= 4.0 {
            let taper_len = (total_len * 0.16).clamp(6.0, 28.0);
            let smoothstep = |t: f32| t * t * (3.0 - 2.0 * t);
            for (&distance, pressure) in cumulative.iter().zip(pressures.iter_mut()) {
                let t_start = (distance / taper_len).clamp(0.0, 1.0);
                let t_end = ((total_len - distance) / taper_len).clamp(0.0, 1.0);
                let factor =
                    (0.18 + 0.82 * smoothstep(t_start)).min(0.18 + 0.82 * smoothstep(t_end));
                *pressure = clamp_stroke_pressure(*pressure * factor);
            }
        }
    }

    for point in &mut points {
        if !point.x.is_finite() {
            point.x = 0.0;
        }
        if !point.y.is_finite() {
            point.y = 0.0;
        }
    }
    for pressure in &mut pressures {
        *pressure = clamp_stroke_pressure(*pressure);
    }
    debug_assert_eq!(points.len(), pressures.len());
    (points, pressures)
}

/// Pen radius in pixels for a base stroke width and normalized pressure.
pub fn stroke_radius(base_width: f32, pressure: f32) -> f32 {
    let w = base_width.max(0.5);
    let p = clamp_stroke_pressure(pressure);
    ((w * (0.28 + 1.12 * p)).max(0.55)) * 0.5
}

fn push_quad_chain(d: &mut String, points: &[FlowPoint]) {
    let Some(last_index) = points.len().checked_sub(1) else {
        return;
    };
    if last_index == 0 {
        return;
    }
    for (index, point) in points.iter().enumerate().take(last_index).skip(1) {
        let next = points[index + 1];
        let mid_x = point.x * 0.5 + next.x * 0.5;
        let mid_y = point.y * 0.5 + next.y * 0.5;
        let _ = write!(
            d,
            " Q {:.2} {:.2} {:.2} {:.2}",
            point.x, point.y, mid_x, mid_y
        );
    }
    let last = points[last_index];
    let _ = write!(
        d,
        " Q {:.2} {:.2} {:.2} {:.2}",
        last.x, last.y, last.x, last.y
    );
}

fn is_finite_point(point: FlowPoint) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

/// Build a closed, variable-width SVG outline path for an ink stroke.
///
/// Returns `None` for degenerate inputs such as fewer than two points,
/// mismatched pressures, or an invalid base width. Tiny or collapsed strokes
/// become a circular dot.
pub fn variable_width_outline_svg_path(
    points: &[FlowPoint],
    pressures: &[f32],
    base_width: f32,
) -> Option<String> {
    if points.len() < 2
        || pressures.len() != points.len()
        || !base_width.is_finite()
        || base_width <= 0.0
    {
        return None;
    }

    let cleaned: Vec<(FlowPoint, f32)> = points
        .iter()
        .zip(pressures.iter())
        .filter(|(point, _)| is_finite_point(**point))
        .map(|(point, pressure)| (*point, clamp_stroke_pressure(*pressure)))
        .collect();
    let first_point = cleaned.first()?.0;

    let mut unique: Vec<(FlowPoint, f32)> = Vec::with_capacity(cleaned.len());
    for (point, pressure) in cleaned {
        if let Some(last) = unique.last_mut() {
            let dist = (point.x - last.0.x).hypot(point.y - last.0.y);
            if dist < 0.05 {
                last.0 = point;
                last.1 = last.1.max(pressure);
                continue;
            }
        }
        unique.push((point, pressure));
    }

    if unique.len() < 2 {
        let max_pressure = unique
            .iter()
            .map(|(_, pressure)| *pressure)
            .fold(MIN_STROKE_PRESSURE, f32::max);
        let radius = stroke_radius(base_width, max_pressure);
        if !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        let center = if is_finite_point(points[0]) {
            points[0]
        } else {
            first_point
        };
        let left_x = center.x - radius;
        let right_x = center.x + radius;
        let path = format!(
            "M {:.2} {:.2} A {:.2} {:.2} 0 1 0 {:.2} {:.2} A {:.2} {:.2} 0 1 0 {:.2} {:.2} Z",
            left_x, center.y, radius, radius, right_x, center.y, radius, radius, left_x, center.y,
        );
        return Some(path);
    }

    let count = unique.len();
    let mut positions = Vec::with_capacity(count);
    let mut radii = Vec::with_capacity(count);
    for &(point, pressure) in &unique {
        positions.push(point);
        radii.push(stroke_radius(base_width, pressure));
    }
    if radii
        .iter()
        .any(|radius| !radius.is_finite() || *radius <= 0.0)
    {
        return None;
    }

    let mut segments = Vec::with_capacity(count - 1);
    for pair in positions.windows(2) {
        let dx = pair[1].x - pair[0].x;
        let dy = pair[1].y - pair[0].y;
        let length = dx.hypot(dy);
        if !length.is_finite() || length <= f32::EPSILON {
            return None;
        }
        segments.push((dx / length, dy / length));
    }

    let tangents: Vec<(f32, f32)> = (0..count)
        .map(|index| {
            if index == 0 {
                segments[0]
            } else if index == count - 1 {
                segments[count - 2]
            } else {
                let (ax, ay) = segments[index - 1];
                let (bx, by) = segments[index];
                let sx = ax + bx;
                let sy = ay + by;
                let sum_len = sx.hypot(sy);
                if sum_len.is_finite() && sum_len > 1e-3 {
                    (sx / sum_len, sy / sum_len)
                } else {
                    (bx, by)
                }
            }
        })
        .collect();

    let mut left = Vec::with_capacity(count);
    let mut right = Vec::with_capacity(count);
    for ((point, radius), (tx, ty)) in positions.iter().zip(radii.iter()).zip(tangents.iter()) {
        let nx = -*ty;
        let ny = *tx;
        left.push(FlowPoint::new(point.x + nx * radius, point.y + ny * radius));
        right.push(FlowPoint::new(point.x - nx * radius, point.y - ny * radius));
    }

    let end_point = positions[count - 1];
    let (end_tx, end_ty) = tangents[count - 1];
    let end_radius = radii[count - 1];
    let end_tip = FlowPoint::new(
        end_point.x + end_tx * end_radius,
        end_point.y + end_ty * end_radius,
    );
    let end_left_corner = FlowPoint::new(
        left[count - 1].x + end_tx * end_radius,
        left[count - 1].y + end_ty * end_radius,
    );
    let end_right_corner = FlowPoint::new(
        right[count - 1].x + end_tx * end_radius,
        right[count - 1].y + end_ty * end_radius,
    );

    let start_point = positions[0];
    let (start_tx, start_ty) = tangents[0];
    let start_radius = radii[0];
    let start_tip = FlowPoint::new(
        start_point.x - start_tx * start_radius,
        start_point.y - start_ty * start_radius,
    );
    let start_right_corner = FlowPoint::new(
        right[0].x - start_tx * start_radius,
        right[0].y - start_ty * start_radius,
    );
    let start_left_corner = FlowPoint::new(
        left[0].x - start_tx * start_radius,
        left[0].y - start_ty * start_radius,
    );

    let cap_points = [
        end_tip,
        end_left_corner,
        end_right_corner,
        start_tip,
        start_right_corner,
        start_left_corner,
    ];
    if !left
        .iter()
        .chain(right.iter())
        .all(|point| is_finite_point(*point))
        || !cap_points.iter().all(|point| is_finite_point(*point))
    {
        return None;
    }

    let mut d = String::new();
    let _ = write!(d, "M {:.2} {:.2}", left[0].x, left[0].y);
    push_quad_chain(&mut d, &left);
    let _ = write!(
        d,
        " Q {:.2} {:.2} {:.2} {:.2} Q {:.2} {:.2} {:.2} {:.2}",
        end_left_corner.x,
        end_left_corner.y,
        end_tip.x,
        end_tip.y,
        end_right_corner.x,
        end_right_corner.y,
        right[count - 1].x,
        right[count - 1].y,
    );
    let right_reversed: Vec<FlowPoint> = right.iter().rev().copied().collect();
    push_quad_chain(&mut d, &right_reversed);
    let _ = write!(
        d,
        " Q {:.2} {:.2} {:.2} {:.2} Q {:.2} {:.2} {:.2} {:.2} Z",
        start_right_corner.x,
        start_right_corner.y,
        start_tip.x,
        start_tip.y,
        start_left_corner.x,
        start_left_corner.y,
        left[0].x,
        left[0].y,
    );
    Some(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::MAX_STROKE_PRESSURE;

    fn mouse_stroke(step_px: f32, dt_ms: f64, count: usize) -> Vec<StrokeSample> {
        (0..count)
            .map(|index| StrokeSample {
                point: FlowPoint::new(index as f32 * step_px, 0.0),
                pressure: None,
                time_ms: index as f64 * dt_ms,
            })
            .collect()
    }

    fn approx(a: f32, b: f32, eps: f32) {
        assert!(
            (a - b).abs() <= eps,
            "expected {a} to be within {eps} of {b}"
        );
    }

    fn assert_valid_svg_path(path: &str) {
        assert!(path.starts_with('M'), "path must start with M: {path}");
        assert!(path.ends_with('Z'), "path must end with Z: {path}");
        assert!(!path.contains("NaN"), "path contains NaN: {path}");
        assert!(!path.contains("nan"), "path contains nan: {path}");
        assert!(!path.contains("inf"), "path contains inf: {path}");
        for token in path.split_whitespace() {
            if token
                .chars()
                .all(|ch| ch.is_ascii_digit() || matches!(ch, '.' | '-'))
            {
                let value: f32 = token.parse().expect("numeric token parses");
                assert!(value.is_finite(), "token must be finite: {token}");
            }
        }
    }

    #[test]
    fn fast_stroke_produces_lower_pressure_than_slow_stroke() {
        let opts = StrokeOptions {
            base_width: 2.5,
            taper: false,
            smoothing: false,
        };
        let slow = mouse_stroke(8.0, 16.0, 12);
        let fast = mouse_stroke(64.0, 16.0, 12);
        let (_, slow_pressures) = process_stroke_samples(&slow, opts);
        let (_, fast_pressures) = process_stroke_samples(&fast, opts);
        assert_eq!(slow_pressures.len(), slow.len());
        assert_eq!(fast_pressures.len(), fast.len());
        let tail = 6..12;
        let slow_avg: f32 = tail.clone().map(|i| slow_pressures[i]).sum::<f32>() / 6.0;
        let fast_avg: f32 = tail.map(|i| fast_pressures[i]).sum::<f32>() / 6.0;
        assert!(
            fast_avg < slow_avg - 0.1,
            "fast {fast_avg} should be clearly lighter than slow {slow_avg}"
        );
        for pressure in slow_pressures.iter().chain(fast_pressures.iter()) {
            assert!((MIN_STROKE_PRESSURE..=MAX_STROKE_PRESSURE).contains(pressure));
        }
    }

    #[test]
    fn stylus_pressure_dynamic_range_is_preserved() {
        let opts = StrokeOptions {
            base_width: 3.0,
            taper: false,
            smoothing: false,
        };
        let points = [
            FlowPoint::new(0.0, 0.0),
            FlowPoint::new(12.0, 2.0),
            FlowPoint::new(24.0, 0.0),
        ];
        let stylus: Vec<StrokeSample> = [0.15_f32, 0.9, 0.2]
            .into_iter()
            .zip(points)
            .enumerate()
            .map(|(index, (pressure, point))| StrokeSample {
                point,
                pressure: Some(pressure),
                time_ms: index as f64 * 16.0,
            })
            .collect();
        let (_, pressures) = process_stroke_samples(&stylus, opts);
        assert_eq!(pressures.len(), 3);
        assert!(pressures[0] < 0.2);
        assert!(pressures[1] > 0.4);
        assert!(pressures[1] < 0.9);
        assert!(pressures[2] < pressures[1]);
        assert!(pressures[2] > pressures[0] - 0.2);
        assert!(pressures[1] > pressures[0] + 0.2);
        assert!(pressures[1] > pressures[2] + 0.1);

        // The same geometry without stylus pressure follows velocity, not this peak.
        let velocity: Vec<StrokeSample> = stylus
            .iter()
            .map(|sample| StrokeSample {
                pressure: None,
                ..*sample
            })
            .collect();
        let (_, velocity_pressures) = process_stroke_samples(&velocity, opts);
        assert!(
            (pressures[1] - velocity_pressures[1]).abs() > 0.05,
            "stylus curve should differ from velocity-only curve"
        );
    }

    #[test]
    fn taper_lowers_endpoint_pressure_only_when_enabled() {
        let points: Vec<FlowPoint> = (0..=10)
            .map(|index| FlowPoint::new(index as f32 * 10.0, 0.0))
            .collect();
        let samples: Vec<StrokeSample> = points
            .iter()
            .enumerate()
            .map(|(index, point)| StrokeSample {
                point: *point,
                pressure: Some(0.8),
                time_ms: index as f64 * 16.0,
            })
            .collect();

        let (_, tapered) = process_stroke_samples(
            &samples,
            StrokeOptions {
                base_width: 2.5,
                taper: true,
                smoothing: false,
            },
        );
        let midpoint = tapered[5];
        assert!(tapered[0] < midpoint * 0.5);
        assert!(tapered[10] < midpoint * 0.5);
        approx(midpoint, 0.8, 0.02);

        let (_, untapered) = process_stroke_samples(
            &samples,
            StrokeOptions {
                base_width: 2.5,
                taper: false,
                smoothing: false,
            },
        );
        for pressure in &untapered {
            approx(*pressure, 0.8, 1e-4);
        }
    }

    #[test]
    fn smoothing_moves_jittery_interior_points_while_pinning_endpoints() {
        let points = [
            FlowPoint::new(0.0, 0.0),
            FlowPoint::new(10.0, 8.0),
            FlowPoint::new(20.0, -8.0),
            FlowPoint::new(30.0, 8.0),
            FlowPoint::new(40.0, -8.0),
            FlowPoint::new(50.0, 0.0),
        ];
        let samples: Vec<StrokeSample> = points
            .iter()
            .enumerate()
            .map(|(index, point)| StrokeSample {
                point: *point,
                pressure: Some(0.7),
                time_ms: index as f64 * 16.0,
            })
            .collect();

        let (smoothed, _) = process_stroke_samples(
            &samples,
            StrokeOptions {
                base_width: 2.5,
                taper: false,
                smoothing: true,
            },
        );
        assert_eq!(smoothed.len(), points.len());
        assert_eq!(smoothed[0], points[0]);
        assert_eq!(smoothed[smoothed.len() - 1], points[points.len() - 1]);
        let interior_jitter_before: f32 = points[1..points.len() - 1]
            .iter()
            .map(|point| point.y.abs())
            .sum();
        let interior_jitter_after: f32 = smoothed[1..smoothed.len() - 1]
            .iter()
            .map(|point| point.y.abs())
            .sum();
        assert!(
            interior_jitter_after < interior_jitter_before * 0.8,
            "smoothed jitter {interior_jitter_after} should shrink from {interior_jitter_before}"
        );

        let (unsmoothed, _) = process_stroke_samples(
            &samples,
            StrokeOptions {
                base_width: 2.5,
                taper: false,
                smoothing: false,
            },
        );
        assert_eq!(unsmoothed, points.to_vec());
    }

    #[test]
    fn outline_svg_path_handles_regular_curved_hairpin_and_dot_strokes() {
        // Two-point stroke.
        let two = variable_width_outline_svg_path(
            &[FlowPoint::new(0.0, 0.0), FlowPoint::new(40.0, 0.0)],
            &[0.5, 0.5],
            3.0,
        )
        .expect("two-point path");
        assert_valid_svg_path(&two);

        // Curved multi-point stroke.
        let curve_points: Vec<FlowPoint> = (0..=12)
            .map(|index| {
                let t = index as f32 / 12.0;
                FlowPoint::new(t * 120.0, (t * std::f32::consts::TAU).sin() * 24.0)
            })
            .collect();
        let curve_pressures: Vec<f32> = (0..=12)
            .map(|index| 0.25 + 0.6 * (index as f32 / 12.0))
            .collect();
        let curved = variable_width_outline_svg_path(&curve_points, &curve_pressures, 4.0)
            .expect("curved path");
        assert_valid_svg_path(&curved);
        assert!(curved.matches('Q').count() > 10);

        // Hairpin 180-degree reversal.
        let hairpin = variable_width_outline_svg_path(
            &[
                FlowPoint::new(0.0, 0.0),
                FlowPoint::new(20.0, 0.0),
                FlowPoint::new(40.0, 0.0),
                FlowPoint::new(20.0, 0.0),
                FlowPoint::new(0.0, 0.0),
            ],
            &[0.4, 0.7, 0.9, 0.7, 0.4],
            3.0,
        )
        .expect("hairpin path");
        assert_valid_svg_path(&hairpin);
        assert!(hairpin.matches('A').count() == 0);

        // Dot stroke made of collapsed points uses two circular arcs.
        let dot = variable_width_outline_svg_path(
            &[FlowPoint::new(15.0, 15.0), FlowPoint::new(15.01, 15.01)],
            &[0.3, 0.8],
            5.0,
        )
        .expect("dot path");
        assert_valid_svg_path(&dot);
        assert_eq!(dot.matches('A').count(), 2);
        assert!(dot.ends_with(" Z"));

        // Mismatched pressure count and invalid base width are rejected.
        assert!(
            variable_width_outline_svg_path(
                &[FlowPoint::new(0.0, 0.0), FlowPoint::new(10.0, 0.0)],
                &[0.5],
                2.0,
            )
            .is_none()
        );
        assert!(
            variable_width_outline_svg_path(
                &[FlowPoint::new(0.0, 0.0), FlowPoint::new(10.0, 0.0)],
                &[0.5, 0.5],
                0.0,
            )
            .is_none()
        );
        assert!(
            variable_width_outline_svg_path(&[FlowPoint::new(0.0, 0.0)], &[0.5], 2.0,).is_none()
        );
    }

    #[test]
    fn process_stroke_samples_sanitizes_non_finite_inputs() {
        let samples = [
            StrokeSample {
                point: FlowPoint::new(f32::NAN, 0.0),
                pressure: Some(0.5),
                time_ms: 0.0,
            },
            StrokeSample {
                point: FlowPoint::new(1.0, 1.0),
                pressure: Some(f32::NAN),
                time_ms: 16.0,
            },
        ];
        let (points, pressures) = process_stroke_samples(
            &samples,
            StrokeOptions {
                base_width: 2.5,
                taper: false,
                smoothing: false,
            },
        );
        assert_eq!(points.len(), 1);
        assert_eq!(pressures, vec![0.5]);
        assert_eq!(stroke_radius(2.5, f32::NAN), stroke_radius(2.5, 0.5));
    }
}

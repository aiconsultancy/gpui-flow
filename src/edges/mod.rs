pub mod bezier;
pub mod smooth_step;
pub mod straight;

use gpui::{Background, PathBuilder, Point, SharedString, Window, px};

use crate::store::FlowState;
use crate::types::*;
use crate::types::Viewport;

use self::bezier::get_bezier_path;
use self::smooth_step::get_smooth_step_path;
use self::straight::get_straight_path;

const ARROW_SIZE: f32 = 6.0;
const DASH_LEN: f32 = 7.0;
const GAP_LEN: f32 = 5.0;

/// Compute the intersection point of a ray from `from_node`'s center toward
/// `to_node`'s center with `from_node`'s bounding box perimeter, plus the
/// corresponding `HandlePosition` side.
fn floating_perimeter_point(
    from_node: &FlowNode,
    to_node: &FlowNode,
    viewport: &Viewport,
) -> ((f32, f32), HandlePosition) {
    let (fx, fy) = viewport.flow_to_screen(from_node.position);
    let fw = from_node.measured_width.map(|p| p.as_f32()).unwrap_or(114.0);
    let fh = from_node.measured_height.map(|p| p.as_f32()).unwrap_or(54.0);
    let fcx = fx + fw * 0.5;
    let fcy = fy + fh * 0.5;

    let (tx, ty) = viewport.flow_to_screen(to_node.position);
    let tw = to_node.measured_width.map(|p| p.as_f32()).unwrap_or(114.0);
    let th = to_node.measured_height.map(|p| p.as_f32()).unwrap_or(54.0);
    let tcx = tx + tw * 0.5;
    let tcy = ty + th * 0.5;

    let dx = tcx - fcx;
    let dy = tcy - fcy;
    let hw = (fw * 0.5).max(1.0);
    let hh = (fh * 0.5).max(1.0);

    if dx.abs() < 0.001 && dy.abs() < 0.001 {
        return ((fcx + hw, fcy), HandlePosition::Right);
    }

    let scale_x = if dx.abs() > 0.001 { hw / dx.abs() } else { f32::INFINITY };
    let scale_y = if dy.abs() > 0.001 { hh / dy.abs() } else { f32::INFINITY };
    let t = scale_x.min(scale_y);
    let ix = fcx + dx * t;
    let iy = fcy + dy * t;

    let side = if scale_x < scale_y {
        if dx >= 0.0 {
            HandlePosition::Right
        } else {
            HandlePosition::Left
        }
    } else if dy >= 0.0 {
        HandlePosition::Bottom
    } else {
        HandlePosition::Top
    };

    ((ix, iy), side)
}

/// Compute canvas-local source and target handle centers and positions for an edge.
/// For `edge.floating`, dynamically computes perimeter intersections and closest sides.
pub fn edge_endpoints(
    state: &FlowState,
    edge: &FlowEdge,
) -> Option<((f32, f32), HandlePosition, (f32, f32), HandlePosition)> {
    let source_node = state.get_node(&edge.source)?;
    let target_node = state.get_node(&edge.target)?;
    if edge.floating {
        let (src, src_pos) = floating_perimeter_point(source_node, target_node, &state.viewport);
        let (dst, dst_pos) = floating_perimeter_point(target_node, source_node, &state.viewport);
        return Some((src, src_pos, dst, dst_pos));
    }
    let source_pos = find_handle_position(source_node, &edge.source_handle, HandleType::Source);
    let target_pos = find_handle_position(target_node, &edge.target_handle, HandleType::Target);
    let src = state
        .find_handle_center(&edge.source, &edge.source_handle, source_pos)
        .unwrap_or_else(|| handle_center_from_node(source_node, source_pos, &state.viewport));
    let dst = state
        .find_handle_center(&edge.target, &edge.target_handle, target_pos)
        .unwrap_or_else(|| handle_center_from_node(target_node, target_pos, &state.viewport));
    Some((src, source_pos, dst, target_pos))
}

/// Paint all edges for the flow graph, offset by the canvas origin in window coordinates.
/// `anim_phase` is the marching-ants dash offset in pixels for `edge.animated` edges.
pub fn paint_edges(
    state: &FlowState,
    origin: (f32, f32),
    anim_phase: f32,
    window: &mut Window,
) {
    let (ox, oy) = origin;
    // Viewport culling bounds (in window coordinates)
    let win_size = window.viewport_size();
    let win_w = win_size.width.as_f32();
    let win_h = win_size.height.as_f32();
    let margin = 100.0;
    let default_edge_color: u32 = 0xb1b1b7;
    let selected_edge_color: u32 = 0x3b82f6;

    let reconnecting_id = state
        .connecting
        .as_ref()
        .and_then(|draft| draft.reconnecting_edge.as_ref());

    let any_edge_selected = state.edges.iter().any(|e| !e.hidden && e.selected);
    let any_node_selected = state
        .nodes
        .iter()
        .any(|n| !n.hidden && n.z_index >= 0 && n.selected);
    let highlight_mode = state.highlight_connected_edges && any_node_selected && !any_edge_selected;

    for edge in &state.edges {
        if edge.hidden {
            continue;
        }
        if reconnecting_id.is_some_and(|id| *id == edge.id) {
            continue;
        }

        let Some(((sx, sy), source_handle_pos, (tx, ty), target_handle_pos)) =
            edge_endpoints(state, edge)
        else {
            continue;
        };
        let (sx, sy) = (sx + ox, sy + oy);
        let (tx, ty) = (tx + ox, ty + oy);

        // Cull edges where both endpoints are off-screen
        let both_off_x =
            (sx < -margin && tx < -margin) || (sx > win_w + margin && tx > win_w + margin);
        let both_off_y =
            (sy < -margin && ty < -margin) || (sy > win_h + margin && ty > win_h + margin);
        if both_off_x || both_off_y {
            continue;
        }

        let is_connected_to_selected = highlight_mode
            && (state.get_node(&edge.source).is_some_and(|n| n.selected)
                || state.get_node(&edge.target).is_some_and(|n| n.selected));
        let is_dimmed = highlight_mode && !is_connected_to_selected && !edge.selected;

        let color_rgb = if edge.selected {
            selected_edge_color
        } else {
            edge.color.unwrap_or(default_edge_color)
        };
        let color: Background = if edge.temporary {
            gpui::rgba((color_rgb << 8) | 0x78).into()
        } else if is_dimmed {
            gpui::rgba((color_rgb << 8) | 0x4d).into()
        } else {
            gpui::rgb(color_rgb).into()
        };
        let stroke = edge.stroke_width.unwrap_or(2.0)
            + if edge.selected {
                1.0
            } else if is_connected_to_selected {
                0.8
            } else {
                0.0
            };
        let is_dashed = edge.animated || edge.dashed || edge.temporary;
        let phase = if edge.animated { anim_phase } else { 0.0 };

        let is_kbd_focused = matches!(
            state.focused_element.as_ref(),
            Some(FocusedElement::Edge(id)) if *id == edge.id
        );
        // Optional focus / selection halo behind focused, selected, or connected-path edges
        let halo_color: Option<Background> = if is_kbd_focused {
            Some(gpui::rgba(0xf59e0b66).into())
        } else if edge.selected {
            Some(gpui::rgba((color_rgb << 8) | 0x38).into())
        } else if is_connected_to_selected {
            Some(gpui::rgba((color_rgb << 8) | 0x2c).into())
        } else {
            None
        };

        if !edge.waypoints.is_empty() {
            let mut pts = Vec::with_capacity(edge.waypoints.len() + 2);
            pts.push((sx, sy));
            for wp in &edge.waypoints {
                let (wx, wy) = state.viewport.flow_to_screen(*wp);
                pts.push((wx + ox, wy + oy));
            }
            pts.push((tx, ty));

            if let Some(halo) = halo_color {
                let mut hb = PathBuilder::stroke(px(stroke + 6.0));
                hb.move_to(Point::new(px(pts[0].0), px(pts[0].1)));
                for &(px_i, py_i) in &pts[1..] {
                    hb.line_to(Point::new(px(px_i), px(py_i)));
                }
                if let Ok(path) = hb.build() {
                    window.paint_path(path, halo);
                }
            }

            if is_dashed {
                paint_dashed_polyline(&pts, stroke, phase, &color, window);
            } else {
                let mut builder = PathBuilder::stroke(px(stroke));
                builder.move_to(Point::new(px(pts[0].0), px(pts[0].1)));
                for &(px_i, py_i) in &pts[1..] {
                    builder.line_to(Point::new(px(px_i), px(py_i)));
                }
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color.clone());
                }
            }

            if edge.particle {
                paint_edge_particle(&pts, anim_phase, color_rgb, window);
            }
            if pts.len() >= 2 {
                paint_marker(
                    window,
                    edge.marker_start,
                    pts[0].0,
                    pts[0].1,
                    pts[1].0,
                    pts[1].1,
                    stroke,
                    color.clone(),
                );
                paint_marker(
                    window,
                    edge.marker_end,
                    pts[pts.len() - 1].0,
                    pts[pts.len() - 1].1,
                    pts[pts.len() - 2].0,
                    pts[pts.len() - 2].1,
                    stroke,
                    color,
                );
            }
            continue;
        }

        match edge.edge_type {
            EdgeType::Bezier { .. } | EdgeType::SimpleBezier => {
                let bezier = if matches!(edge.edge_type, EdgeType::SimpleBezier) {
                    simple_bezier_path(sx, sy, source_handle_pos, tx, ty, target_handle_pos)
                } else {
                    let curvature = match edge.edge_type {
                        EdgeType::Bezier { curvature } => curvature,
                        _ => 0.25,
                    };
                    get_bezier_path(
                        sx,
                        sy,
                        source_handle_pos,
                        tx,
                        ty,
                        target_handle_pos,
                        curvature,
                    )
                };

                if let Some(halo) = halo_color {
                    let mut halo_builder = PathBuilder::stroke(px(stroke + 6.0));
                    halo_builder.move_to(Point::new(px(bezier.source.0), px(bezier.source.1)));
                    halo_builder.cubic_bezier_to(
                        Point::new(px(bezier.target.0), px(bezier.target.1)),
                        Point::new(px(bezier.source_control.0), px(bezier.source_control.1)),
                        Point::new(px(bezier.target_control.0), px(bezier.target_control.1)),
                    );
                    if let Ok(path) = halo_builder.build() {
                        window.paint_path(path, halo);
                    }
                }

                if is_dashed {
                    let polyline = sample_cubic_bezier(
                        bezier.source,
                        bezier.source_control,
                        bezier.target_control,
                        bezier.target,
                        36,
                    );
                    paint_dashed_polyline(&polyline, stroke, phase, &color, window);
                } else {
                    let mut builder = PathBuilder::stroke(px(stroke));
                    builder.move_to(Point::new(px(bezier.source.0), px(bezier.source.1)));
                    builder.cubic_bezier_to(
                        Point::new(px(bezier.target.0), px(bezier.target.1)),
                        Point::new(px(bezier.source_control.0), px(bezier.source_control.1)),
                        Point::new(px(bezier.target_control.0), px(bezier.target_control.1)),
                    );
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, color.clone());
                    }
                }

                if edge.particle {
                    let polyline = sample_cubic_bezier(
                        bezier.source,
                        bezier.source_control,
                        bezier.target_control,
                        bezier.target,
                        36,
                    );
                    paint_edge_particle(&polyline, anim_phase, color_rgb, window);
                }

                paint_marker(
                    window,
                    edge.marker_start,
                    bezier.source.0,
                    bezier.source.1,
                    bezier.source_control.0,
                    bezier.source_control.1,
                    stroke,
                    color.clone(),
                );
                paint_marker(
                    window,
                    edge.marker_end,
                    bezier.target.0,
                    bezier.target.1,
                    bezier.target_control.0,
                    bezier.target_control.1,
                    stroke,
                    color,
                );
            }
            EdgeType::Straight => {
                let straight = get_straight_path(sx, sy, tx, ty);

                if let Some(halo) = halo_color {
                    let mut halo_builder = PathBuilder::stroke(px(stroke + 6.0));
                    halo_builder.move_to(Point::new(px(straight.source.0), px(straight.source.1)));
                    halo_builder.line_to(Point::new(px(straight.target.0), px(straight.target.1)));
                    if let Ok(path) = halo_builder.build() {
                        window.paint_path(path, halo);
                    }
                }

                if is_dashed {
                    let polyline = [straight.source, straight.target];
                    paint_dashed_polyline(&polyline, stroke, phase, &color, window);
                } else {
                    let mut builder = PathBuilder::stroke(px(stroke));
                    builder.move_to(Point::new(px(straight.source.0), px(straight.source.1)));
                    builder.line_to(Point::new(px(straight.target.0), px(straight.target.1)));
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, color.clone());
                    }
                }

                if edge.particle {
                    let polyline = [straight.source, straight.target];
                    paint_edge_particle(&polyline, anim_phase, color_rgb, window);
                }

                paint_marker(
                    window,
                    edge.marker_start,
                    straight.source.0,
                    straight.source.1,
                    straight.target.0,
                    straight.target.1,
                    stroke,
                    color.clone(),
                );
                paint_marker(
                    window,
                    edge.marker_end,
                    straight.target.0,
                    straight.target.1,
                    straight.source.0,
                    straight.source.1,
                    stroke,
                    color,
                );
            }
            EdgeType::SmoothStep { offset, .. } | EdgeType::Step { offset } => {
                let border_radius = match edge.edge_type {
                    EdgeType::SmoothStep { border_radius, .. } => border_radius,
                    _ => 0.0,
                };
                let step = get_smooth_step_path(
                    sx,
                    sy,
                    source_handle_pos,
                    tx,
                    ty,
                    target_handle_pos,
                    offset,
                );

                if step.points.len() < 2 {
                    continue;
                }

                let rounded = round_polyline(&step.points, border_radius);
                let n = rounded.len();
                let last = rounded[n - 1];
                let prev = rounded[n - 2];

                if let Some(halo) = halo_color {
                    paint_solid_polyline(&rounded, stroke + 6.0, &halo, window);
                }

                if is_dashed {
                    paint_dashed_polyline(&rounded, stroke, phase, &color, window);
                } else {
                    paint_solid_polyline(&rounded, stroke, &color, window);
                }

                if edge.particle {
                    paint_edge_particle(&rounded, anim_phase, color_rgb, window);
                }

                let first = rounded[0];
                let second = rounded[1];
                paint_marker(
                    window,
                    edge.marker_start,
                    first.0,
                    first.1,
                    second.0,
                    second.1,
                    stroke,
                    color.clone(),
                );
                paint_marker(
                    window,
                    edge.marker_end,
                    last.0,
                    last.1,
                    prev.0,
                    prev.1,
                    stroke,
                    color,
                );
            }
        }
    }

    // Paint live dashed emerald preview edge for Proximity Auto-Connect
    if let Some((ref src_id, ref dst_id)) = state.proximity_preview {
        let preview = FlowEdge::new("__proximity-preview", src_id.clone(), dst_id.clone())
            .floating(true)
            .animated(true);
        if let Some(((sx, sy), src_pos, (tx, ty), dst_pos)) = edge_endpoints(state, &preview) {
            let (sx, sy) = (sx + ox, sy + oy);
            let (tx, ty) = (tx + ox, ty + oy);
            let bezier = get_bezier_path(sx, sy, src_pos, tx, ty, dst_pos, 0.25);
            let samples = sample_cubic_bezier(
                bezier.source,
                bezier.source_control,
                bezier.target_control,
                bezier.target,
                28,
            );
            let color: Background = gpui::rgb(0x10b981).into();
            paint_dashed_polyline(&samples, 2.5, anim_phase, &color, window);
            paint_marker(
                window,
                MarkerType::ArrowClosed,
                bezier.target.0,
                bezier.target.1,
                bezier.target_control.0,
                bezier.target_control.1,
                2.5,
                color,
            );
        }
    }
}

fn paint_edge_particle(
    polyline: &[(f32, f32)],
    anim_phase: f32,
    color_rgb: u32,
    window: &mut Window,
) {
    if polyline.len() < 2 {
        return;
    }
    let mut total_len = 0.0f32;
    for seg in polyline.windows(2) {
        total_len += (seg[1].0 - seg[0].0).hypot(seg[1].1 - seg[0].1);
    }
    if total_len <= 1.0 {
        return;
    }

    // Smoothly travel from 0.0 -> 1.0 along the edge polyline
    let t = ((anim_phase / 120.0) % 1.0 + 1.0) % 1.0;
    let target_dist = t * total_len;
    let mut acc = 0.0f32;
    let mut pos = polyline[0];
    for seg in polyline.windows(2) {
        let seg_len = (seg[1].0 - seg[0].0).hypot(seg[1].1 - seg[0].1);
        if acc + seg_len >= target_dist && seg_len > 0.001 {
            let local_t = (target_dist - acc) / seg_len;
            pos = (
                seg[0].0 + (seg[1].0 - seg[0].0) * local_t,
                seg[0].1 + (seg[1].1 - seg[0].1) * local_t,
            );
            break;
        }
        acc += seg_len;
    }

    // Outer translucent glow halo
    let halo_r = 7.5;
    window.paint_quad(gpui::PaintQuad {
        bounds: gpui::Bounds::new(
            Point::new(px(pos.0 - halo_r), px(pos.1 - halo_r)),
            gpui::Size::new(px(halo_r * 2.0), px(halo_r * 2.0)),
        ),
        corner_radii: gpui::Corners::all(px(halo_r)),
        background: gpui::rgba((color_rgb << 8) | 0x4c).into(),
        border_widths: gpui::Edges::default(),
        border_color: gpui::transparent_black(),
        border_style: gpui::BorderStyle::default(),
    });

    // Bright inner particle core
    let core_r = 3.8;
    window.paint_quad(gpui::PaintQuad {
        bounds: gpui::Bounds::new(
            Point::new(px(pos.0 - core_r), px(pos.1 - core_r)),
            gpui::Size::new(px(core_r * 2.0), px(core_r * 2.0)),
        ),
        corner_radii: gpui::Corners::all(px(core_r)),
        background: gpui::rgb(0xffffff).into(),
        border_widths: gpui::Edges::all(px(1.5)),
        border_color: gpui::rgb(color_rgb).into(),
        border_style: gpui::BorderStyle::default(),
    });
}

fn sample_cubic_bezier(
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    p3: (f32, f32),
    steps: usize,
) -> Vec<(f32, f32)> {
    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let mt = 1.0 - t;
        let x = mt * mt * mt * p0.0
            + 3.0 * mt * mt * t * p1.0
            + 3.0 * mt * t * t * p2.0
            + t * t * t * p3.0;
        let y = mt * mt * mt * p0.1
            + 3.0 * mt * mt * t * p1.1
            + 3.0 * mt * t * t * p2.1
            + t * t * t * p3.1;
        pts.push((x, y));
    }
    pts
}

/// Round sharp corners in a step polyline using quadratic arcs of radius `border_radius`.
fn round_polyline(points: &[(f32, f32)], border_radius: f32) -> Vec<(f32, f32)> {
    if points.len() < 3 || border_radius <= 0.5 {
        return points.to_vec();
    }
    let mut out = Vec::with_capacity(points.len() * 4);
    out.push(points[0]);
    for i in 1..points.len() - 1 {
        let prev = points[i - 1];
        let curr = points[i];
        let next = points[i + 1];

        let v1 = (prev.0 - curr.0, prev.1 - curr.1);
        let v2 = (next.0 - curr.0, next.1 - curr.1);
        let l1 = (v1.0 * v1.0 + v1.1 * v1.1).sqrt();
        let l2 = (v2.0 * v2.0 + v2.1 * v2.1).sqrt();
        if l1 < 1.0 || l2 < 1.0 {
            out.push(curr);
            continue;
        }

        let r = border_radius.min(l1 * 0.45).min(l2 * 0.45);
        let start = (curr.0 + v1.0 / l1 * r, curr.1 + v1.1 / l1 * r);
        let end = (curr.0 + v2.0 / l2 * r, curr.1 + v2.1 / l2 * r);

        out.push(start);
        for step in 1..=3 {
            let t = step as f32 / 4.0;
            let mt = 1.0 - t;
            let qx = mt * mt * start.0 + 2.0 * mt * t * curr.0 + t * t * end.0;
            let qy = mt * mt * start.1 + 2.0 * mt * t * curr.1 + t * t * end.1;
            out.push((qx, qy));
        }
        out.push(end);
    }
    out.push(points[points.len() - 1]);
    out
}

fn paint_solid_polyline(
    points: &[(f32, f32)],
    stroke: f32,
    color: &Background,
    window: &mut Window,
) {
    if points.len() < 2 {
        return;
    }
    let mut builder = PathBuilder::stroke(px(stroke));
    builder.move_to(Point::new(px(points[0].0), px(points[0].1)));
    for &(x, y) in &points[1..] {
        builder.line_to(Point::new(px(x), px(y)));
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color.clone());
    }
}

/// Paint a dashed polyline with optional marching-ants `phase` flowing from start toward end.
fn paint_dashed_polyline(
    points: &[(f32, f32)],
    stroke: f32,
    phase: f32,
    color: &Background,
    window: &mut Window,
) {
    if points.len() < 2 {
        return;
    }
    let period = DASH_LEN + GAP_LEN;
    let mut cycle_pos = (period - (phase % period)) % period;
    let mut in_dash = cycle_pos < DASH_LEN;
    let mut remaining = if in_dash {
        DASH_LEN - cycle_pos
    } else {
        period - cycle_pos
    };
    let _ = &mut cycle_pos;

    let mut current_run: Vec<(f32, f32)> = Vec::new();
    if in_dash {
        current_run.push(points[0]);
    }

    for seg in points.windows(2) {
        let mut p0 = seg[0];
        let p1 = seg[1];
        let dx = p1.0 - p0.0;
        let dy = p1.1 - p0.1;
        let mut seg_len = (dx * dx + dy * dy).sqrt();
        if seg_len < 0.001 {
            continue;
        }
        let ux = dx / seg_len;
        let uy = dy / seg_len;

        while seg_len >= remaining {
            let next_pt = (p0.0 + ux * remaining, p0.1 + uy * remaining);
            if in_dash {
                current_run.push(next_pt);
                paint_solid_polyline(&current_run, stroke, color, window);
                current_run.clear();
            } else {
                current_run.push(next_pt);
            }
            p0 = next_pt;
            seg_len -= remaining;
            in_dash = !in_dash;
            remaining = if in_dash { DASH_LEN } else { GAP_LEN };
        }

        if seg_len > 0.001 {
            if in_dash {
                current_run.push(p1);
            }
            remaining -= seg_len;
        }
    }

    if in_dash && current_run.len() >= 2 {
        paint_solid_polyline(&current_run, stroke, color, window);
    }
}

/// Paint an edge endpoint marker pointing from `(from_x, from_y)` toward `(tip_x, tip_y)`.
#[allow(clippy::too_many_arguments)]
fn paint_marker(
    window: &mut Window,
    marker: MarkerType,
    tip_x: f32,
    tip_y: f32,
    from_x: f32,
    from_y: f32,
    stroke: f32,
    color: Background,
) {
    match marker {
        MarkerType::None => return,
        MarkerType::ArrowClosed | MarkerType::ArrowOpen | MarkerType::Diamond => {}
    }
    let dx = tip_x - from_x;
    let dy = tip_y - from_y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.001 {
        return;
    }

    let ux = dx / len;
    let uy = dy / len;
    let perp_x = -uy;
    let perp_y = ux;
    let size = ARROW_SIZE + stroke * 1.1;
    let half_w = size * 0.55;

    match marker {
        MarkerType::None => {}
        MarkerType::ArrowClosed => {
            let base_x = tip_x - ux * size;
            let base_y = tip_y - uy * size;
            let p1 = (base_x + perp_x * half_w, base_y + perp_y * half_w);
            let p2 = (base_x - perp_x * half_w, base_y - perp_y * half_w);

            let mut builder = PathBuilder::fill();
            builder.move_to(Point::new(gpui::px(tip_x), gpui::px(tip_y)));
            builder.line_to(Point::new(gpui::px(p1.0), gpui::px(p1.1)));
            builder.line_to(Point::new(gpui::px(p2.0), gpui::px(p2.1)));
            builder.line_to(Point::new(gpui::px(tip_x), gpui::px(tip_y)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
        MarkerType::ArrowOpen => {
            let base_x = tip_x - ux * size;
            let base_y = tip_y - uy * size;
            let p1 = (base_x + perp_x * half_w, base_y + perp_y * half_w);
            let p2 = (base_x - perp_x * half_w, base_y - perp_y * half_w);

            let mut builder = PathBuilder::stroke(gpui::px(stroke.max(1.75)));
            builder.move_to(Point::new(gpui::px(p1.0), gpui::px(p1.1)));
            builder.line_to(Point::new(gpui::px(tip_x), gpui::px(tip_y)));
            builder.line_to(Point::new(gpui::px(p2.0), gpui::px(p2.1)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
        MarkerType::Diamond => {
            let mid_x = tip_x - ux * (size * 0.6);
            let mid_y = tip_y - uy * (size * 0.6);
            let back_x = tip_x - ux * (size * 1.2);
            let back_y = tip_y - uy * (size * 1.2);
            let left = (
                mid_x + perp_x * (half_w * 0.85),
                mid_y + perp_y * (half_w * 0.85),
            );
            let right = (
                mid_x - perp_x * (half_w * 0.85),
                mid_y - perp_y * (half_w * 0.85),
            );

            let mut builder = PathBuilder::fill();
            builder.move_to(Point::new(gpui::px(tip_x), gpui::px(tip_y)));
            builder.line_to(Point::new(gpui::px(left.0), gpui::px(left.1)));
            builder.line_to(Point::new(gpui::px(back_x), gpui::px(back_y)));
            builder.line_to(Point::new(gpui::px(right.0), gpui::px(right.1)));
            builder.line_to(Point::new(gpui::px(tip_x), gpui::px(tip_y)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
    }
}

/// Compute the label position (midpoint) for an edge.
pub fn compute_edge_label_position(state: &FlowState, edge: &FlowEdge) -> Option<(f32, f32)> {
    let ((sx, sy), source_handle_pos, (tx, ty), target_handle_pos) = edge_endpoints(state, edge)?;

    if !edge.waypoints.is_empty() {
        let mid_wp = edge.waypoints[edge.waypoints.len() / 2];
        return Some(state.viewport.flow_to_screen(mid_wp));
    }

    match edge.edge_type {
        EdgeType::Bezier { curvature } => {
            let bezier = get_bezier_path(sx, sy, source_handle_pos, tx, ty, target_handle_pos, curvature);
            Some((bezier.label_x, bezier.label_y))
        }
        EdgeType::SimpleBezier => {
            let bezier = simple_bezier_path(sx, sy, source_handle_pos, tx, ty, target_handle_pos);
            Some((bezier.label_x, bezier.label_y))
        }
        EdgeType::Straight | EdgeType::SmoothStep { .. } | EdgeType::Step { .. } => {
            let straight = get_straight_path(sx, sy, tx, ty);
            Some((straight.label_x, straight.label_y))
        }
    }
}

/// Hit test all edges — return the ID of the first edge within `threshold` pixels of (mx, my).
pub fn hit_test_edges(state: &FlowState, mx: f32, my: f32, threshold: f32) -> Option<EdgeId> {
    let reconnecting_id = state
        .connecting
        .as_ref()
        .and_then(|draft| draft.reconnecting_edge.as_ref());

    for edge in &state.edges {
        if edge.hidden {
            continue;
        }
        if reconnecting_id.is_some_and(|id| *id == edge.id) {
            continue;
        }

        let Some(((sx, sy), source_handle_pos, (tx, ty), target_handle_pos)) =
            edge_endpoints(state, edge)
        else {
            continue;
        };

        let dist = if !edge.waypoints.is_empty() {
            let mut pts = Vec::with_capacity(edge.waypoints.len() + 2);
            pts.push((sx, sy));
            for wp in &edge.waypoints {
                pts.push(state.viewport.flow_to_screen(*wp));
            }
            pts.push((tx, ty));
            pts.windows(2)
                .map(|w| point_to_segment_distance(mx, my, w[0].0, w[0].1, w[1].0, w[1].1))
                .fold(f32::MAX, f32::min)
        } else {
            match edge.edge_type {
                EdgeType::Bezier { curvature } => {
                    let bezier = get_bezier_path(sx, sy, source_handle_pos, tx, ty, target_handle_pos, curvature);
                    point_to_cubic_bezier_distance(
                        mx, my,
                        bezier.source.0, bezier.source.1,
                        bezier.source_control.0, bezier.source_control.1,
                        bezier.target_control.0, bezier.target_control.1,
                        bezier.target.0, bezier.target.1,
                        20,
                    )
                }
                EdgeType::SimpleBezier => {
                    let bezier = simple_bezier_path(sx, sy, source_handle_pos, tx, ty, target_handle_pos);
                    point_to_cubic_bezier_distance(
                        mx, my,
                        bezier.source.0, bezier.source.1,
                        bezier.source_control.0, bezier.source_control.1,
                        bezier.target_control.0, bezier.target_control.1,
                        bezier.target.0, bezier.target.1,
                        20,
                    )
                }
                EdgeType::Straight | EdgeType::SmoothStep { .. } | EdgeType::Step { .. } => {
                    point_to_segment_distance(mx, my, sx, sy, tx, ty)
                }
            }
        };

        if dist <= threshold {
            return Some(edge.id.clone());
        }
    }
    None
}

/// Distance from point to line segment.
fn point_to_segment_distance(px: f32, py: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 0.001 {
        return ((px - x1).powi(2) + (py - y1).powi(2)).sqrt();
    }
    let t = ((px - x1) * dx + (py - y1) * dy) / len_sq;
    let t = t.clamp(0.0, 1.0);
    let proj_x = x1 + t * dx;
    let proj_y = y1 + t * dy;
    ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt()
}

/// Compute React Flow's `SimpleBezier` control points using axis midpoints.
fn simple_bezier_path(
    sx: f32,
    sy: f32,
    source_pos: HandlePosition,
    tx: f32,
    ty: f32,
    target_pos: HandlePosition,
) -> bezier::BezierPath {
    let mid_x = (sx + tx) * 0.5;
    let mid_y = (sy + ty) * 0.5;
    let sc = match source_pos {
        HandlePosition::Left | HandlePosition::Right => (mid_x, sy),
        HandlePosition::Top | HandlePosition::Bottom => (sx, mid_y),
    };
    let tc = match target_pos {
        HandlePosition::Left | HandlePosition::Right => (mid_x, ty),
        HandlePosition::Top | HandlePosition::Bottom => (tx, mid_y),
    };
    bezier::BezierPath {
        source: (sx, sy),
        source_control: sc,
        target_control: tc,
        target: (tx, ty),
        label_x: mid_x,
        label_y: mid_y,
    }
}

/// Approximate distance from point to cubic bezier by sampling.
fn point_to_cubic_bezier_distance(
    px: f32, py: f32,
    x0: f32, y0: f32,
    cx0: f32, cy0: f32,
    cx1: f32, cy1: f32,
    x1: f32, y1: f32,
    samples: usize,
) -> f32 {
    let mut min_dist = f32::MAX;
    for i in 0..=samples {
        let t = i as f32 / samples as f32;
        let u = 1.0 - t;
        let bx = u * u * u * x0 + 3.0 * u * u * t * cx0 + 3.0 * u * t * t * cx1 + t * t * t * x1;
        let by = u * u * u * y0 + 3.0 * u * u * t * cy0 + 3.0 * u * t * t * cy1 + t * t * t * y1;
        let dist = ((px - bx).powi(2) + (py - by).powi(2)).sqrt();
        if dist < min_dist {
            min_dist = dist;
        }
    }
    min_dist
}

/// Find the handle position for a given node and handle type.
fn find_handle_position(
    node: &FlowNode,
    handle_id: &Option<SharedString>,
    handle_type: HandleType,
) -> HandlePosition {
    // Try exact match first
    if let Some(id) = handle_id {
        if let Some(def) = node.handles.iter().find(|h| h.id.as_ref() == Some(id)) {
            return def.position;
        }
    }

    // Fall back to first handle of the right type
    node.handles
        .iter()
        .find(|h| h.handle_type == handle_type)
        .map(|h| h.position)
        .unwrap_or(match handle_type {
            HandleType::Source => HandlePosition::Right,
            HandleType::Target => HandlePosition::Left,
        })
}

/// Compute handle center directly from a node reference (no HashMap lookup).
fn handle_center_from_node(node: &FlowNode, handle_pos: HandlePosition, viewport: &Viewport) -> (f32, f32) {
    let (sx, sy) = viewport.flow_to_screen(node.position);
    let w = node.measured_width.map(|p| p.as_f32()).unwrap_or(114.0);
    let h = node.measured_height.map(|p| p.as_f32()).unwrap_or(54.0);
    match handle_pos {
        HandlePosition::Top => (sx + w / 2.0, sy),
        HandlePosition::Bottom => (sx + w / 2.0, sy + h),
        HandlePosition::Left => (sx, sy + h / 2.0),
        HandlePosition::Right => (sx + w, sy + h / 2.0),
    }
}

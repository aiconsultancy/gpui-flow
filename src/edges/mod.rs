pub mod bezier;
pub mod smooth_step;
pub mod straight;

use gpui::{Background, PathBuilder, Point, SharedString, Window, px};

use crate::store::FlowState;
use crate::types::Viewport;
use crate::types::*;

use self::bezier::get_bezier_path;
use self::smooth_step::get_smooth_step_path;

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
    let (fw, fh) = from_node.dimensions();
    let (fw, fh) = (fw * viewport.zoom, fh * viewport.zoom);
    let fcx = fx + fw * 0.5;
    let fcy = fy + fh * 0.5;

    let (tx, ty) = viewport.flow_to_screen(to_node.position);
    let (tw, th) = to_node.dimensions();
    let (tw, th) = (tw * viewport.zoom, th * viewport.zoom);
    let tcx = tx + tw * 0.5;
    let tcy = ty + th * 0.5;

    let dx = tcx - fcx;
    let dy = tcy - fcy;
    let hw = (fw * 0.5).max(1.0);
    let hh = (fh * 0.5).max(1.0);

    if dx.abs() < 0.001 && dy.abs() < 0.001 {
        return ((fcx + hw, fcy), HandlePosition::Right);
    }

    let scale_x = if dx.abs() > 0.001 {
        hw / dx.abs()
    } else {
        f32::INFINITY
    };
    let scale_y = if dy.abs() > 0.001 {
        hh / dy.abs()
    } else {
        f32::INFINITY
    };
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
    if source_node.hidden || target_node.hidden {
        return None;
    }
    if edge.floating {
        let (src, src_pos) = floating_perimeter_point(source_node, target_node, &state.viewport);
        let (dst, dst_pos) = floating_perimeter_point(target_node, source_node, &state.viewport);
        return Some((src, src_pos, dst, dst_pos));
    }
    let (source_handle, source_pos) =
        resolve_handle(source_node, &edge.source_handle, HandleType::Source);
    let (target_handle, target_pos) =
        resolve_handle(target_node, &edge.target_handle, HandleType::Target);
    let src = state.find_handle_center(&edge.source, source_handle, source_pos)?;
    let dst = state.find_handle_center(&edge.target, target_handle, target_pos)?;
    Some((src, source_pos, dst, target_pos))
}

type RoutePoint = (f32, f32);
type Endpoints = (RoutePoint, HandlePosition, RoutePoint, HandlePosition);

pub(crate) enum EdgeRoute {
    Cubic(bezier::BezierPath),
    Polyline(Vec<RoutePoint>),
}

pub(crate) struct RouteBounds {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl EdgeRoute {
    fn map_points(mut self, project: impl Fn(RoutePoint) -> RoutePoint) -> Self {
        match &mut self {
            Self::Cubic(path) => {
                path.source = project(path.source);
                path.target = project(path.target);
                path.source_control = project(path.source_control);
                path.target_control = project(path.target_control);
                (path.label_x, path.label_y) = project((path.label_x, path.label_y));
            }
            Self::Polyline(points) => {
                for point in points {
                    *point = project(*point);
                }
            }
        }
        self
    }

    pub(crate) fn label_position(&self) -> RoutePoint {
        match self {
            Self::Cubic(path) => (path.label_x, path.label_y),
            Self::Polyline(points) => {
                let lengths = points.windows(2).map(|segment| {
                    let [(ax, ay), (bx, by)] = [segment[0], segment[1]];
                    (bx - ax).hypot(by - ay)
                });
                let mut remaining = lengths.clone().sum::<f32>() * 0.5;
                for (segment, length) in points.windows(2).zip(lengths) {
                    if length > 0.0 && remaining <= length {
                        let [(ax, ay), (bx, by)] = [segment[0], segment[1]];
                        let t = remaining / length;
                        return (ax + (bx - ax) * t, ay + (by - ay) * t);
                    }
                    remaining -= length;
                }
                points[0]
            }
        }
    }

    pub(crate) fn bounds(&self) -> RouteBounds {
        let control_points;
        let points = match self {
            Self::Cubic(path) => {
                control_points = [
                    path.source,
                    path.source_control,
                    path.target_control,
                    path.target,
                ];
                &control_points[..]
            }
            Self::Polyline(points) => points,
        };
        let (x, y) = points[0];
        let mut bounds = RouteBounds {
            min_x: x,
            min_y: y,
            max_x: x,
            max_y: y,
        };
        for &(x, y) in &points[1..] {
            bounds.min_x = bounds.min_x.min(x);
            bounds.min_y = bounds.min_y.min(y);
            bounds.max_x = bounds.max_x.max(x);
            bounds.max_y = bounds.max_y.max(y);
        }
        bounds
    }

    pub(crate) fn samples(&self) -> std::borrow::Cow<'_, [RoutePoint]> {
        match self {
            Self::Cubic(path) => sample_cubic_bezier(
                path.source,
                path.source_control,
                path.target_control,
                path.target,
                36,
            )
            .into(),
            Self::Polyline(points) => points.as_slice().into(),
        }
    }

    pub(crate) fn marker_anchors(&self) -> [(RoutePoint, RoutePoint); 2] {
        match self {
            Self::Cubic(path) => [
                (path.source, path.source_control),
                (path.target, path.target_control),
            ],
            Self::Polyline(points) => {
                let start = points[0];
                let end = points[points.len() - 1];
                let next = points.iter().copied().find(|&p| p != start).unwrap_or(end);
                let previous = points
                    .iter()
                    .rev()
                    .copied()
                    .find(|&p| p != end)
                    .unwrap_or(start);
                [(start, next), (end, previous)]
            }
        }
    }

    fn paint(&self, stroke: f32, color: &Background, window: &mut Window) {
        match self {
            Self::Cubic(path) => {
                let mut builder = PathBuilder::stroke(px(stroke));
                builder.move_to(Point::new(px(path.source.0), px(path.source.1)));
                builder.cubic_bezier_to(
                    Point::new(px(path.target.0), px(path.target.1)),
                    Point::new(px(path.source_control.0), px(path.source_control.1)),
                    Point::new(px(path.target_control.0), px(path.target_control.1)),
                );
                if let Ok(path) = builder.build() {
                    window.paint_path(path, *color);
                }
            }
            Self::Polyline(points) => paint_solid_polyline(points, stroke, color, window),
        }
    }
}

pub(crate) fn edge_route(
    edge: &FlowEdge,
    ((sx, sy), source_side, (tx, ty), target_side): Endpoints,
    project: impl Fn(FlowPoint) -> RoutePoint,
) -> EdgeRoute {
    if !edge.waypoints.is_empty() {
        let mut points = Vec::with_capacity(edge.waypoints.len() + 2);
        points.push((sx, sy));
        points.extend(edge.waypoints.iter().copied().map(project));
        points.push((tx, ty));
        return EdgeRoute::Polyline(points);
    }
    let step = |offset, radius| {
        let path = get_smooth_step_path(sx, sy, source_side, tx, ty, target_side, offset);
        EdgeRoute::Polyline(round_polyline(&path.points, radius))
    };
    match edge.edge_type {
        EdgeType::Bezier { curvature } => EdgeRoute::Cubic(get_bezier_path(
            sx,
            sy,
            source_side,
            tx,
            ty,
            target_side,
            curvature,
        )),
        EdgeType::SimpleBezier => {
            EdgeRoute::Cubic(simple_bezier_path(sx, sy, source_side, tx, ty, target_side))
        }
        EdgeType::Straight => EdgeRoute::Polyline(vec![(sx, sy), (tx, ty)]),
        EdgeType::Step { offset } => step(offset, 0.0),
        EdgeType::SmoothStep {
            offset,
            border_radius,
        } => step(offset, border_radius),
    }
}

pub(crate) fn world_route(state: &FlowState, edge: &FlowEdge) -> Option<EdgeRoute> {
    let (start, source_side, end, target_side) = edge_endpoints(state, edge)?;
    let to_world = |(x, y)| {
        let FlowPoint { x, y } = state.viewport.screen_to_flow(x, y);
        (x, y)
    };
    if edge.waypoints.is_empty()
        && edge.edge_type != EdgeType::Straight
        && let Some(route) = outside_route(
            state,
            edge,
            (to_world(start), source_side, to_world(end), target_side),
        )
    {
        return Some(route);
    }
    Some(edge_route(
        edge,
        (to_world(start), source_side, to_world(end), target_side),
        |point| (point.x, point.y),
    ))
}

fn outside_route(
    state: &FlowState,
    edge: &FlowEdge,
    (start, source_side, end, target_side): Endpoints,
) -> Option<EdgeRoute> {
    let source = state.get_node(&edge.source)?;
    let target = state.get_node(&edge.target)?;
    let (sw, sh) = source.dimensions();
    let (tw, th) = target.dimensions();
    let gap = 24.0;
    // When the cards are on separate rows the open strip between them is
    // shorter than a loop around both, and keeps the top action area clear.
    let row_lane = || {
        let lower_top = source.position.y.max(target.position.y);
        let upper_bottom = (source.position.y + sh).min(target.position.y + th);
        if lower_top - upper_bottom >= gap {
            (lower_top + upper_bottom) * 0.5
        } else {
            source.position.y.min(target.position.y) - gap
        }
    };
    let points = match (source_side, target_side) {
        (HandlePosition::Right, HandlePosition::Left) if end.0 <= start.0 => {
            let right = (source.position.x + sw).max(start.0) + gap;
            let left = target.position.x.min(end.0) - gap;
            let lane = row_lane();
            vec![
                start,
                (right, start.1),
                (right, lane),
                (left, lane),
                (left, end.1),
                end,
            ]
        }
        (HandlePosition::Left, HandlePosition::Right) if end.0 >= start.0 => {
            let left = source.position.x.min(start.0) - gap;
            let right = (target.position.x + tw).max(end.0) + gap;
            let lane = row_lane();
            vec![
                start,
                (left, start.1),
                (left, lane),
                (right, lane),
                (right, end.1),
                end,
            ]
        }
        (HandlePosition::Bottom, HandlePosition::Top) if end.1 <= start.1 => {
            let bottom = (source.position.y + sh).max(start.1) + gap;
            let top = target.position.y.min(end.1) - gap;
            let lane = source.position.x.min(target.position.x) - gap;
            vec![
                start,
                (start.0, bottom),
                (lane, bottom),
                (lane, top),
                (end.0, top),
                end,
            ]
        }
        (HandlePosition::Top, HandlePosition::Bottom) if end.1 >= start.1 => {
            let top = source.position.y.min(start.1) - gap;
            let bottom = (target.position.y + th).max(end.1) + gap;
            let lane = source.position.x.min(target.position.x) - gap;
            vec![
                start,
                (start.0, top),
                (lane, top),
                (lane, bottom),
                (end.0, bottom),
                end,
            ]
        }
        // Forward-facing and mixed-axis routes keep their requested curve.
        _ => return None,
    };
    Some(EdgeRoute::Polyline(points))
}

fn route_for_edge(state: &FlowState, edge: &FlowEdge) -> Option<EdgeRoute> {
    Some(
        world_route(state, edge)?
            .map_points(|(x, y)| state.viewport.flow_to_screen(FlowPoint::new(x, y))),
    )
}

/// Paint all edges for the flow graph, offset by the canvas origin in window coordinates.
/// `anim_phase` is the marching-ants dash offset in pixels for `edge.animated` edges.
pub fn paint_edges(state: &FlowState, origin: (f32, f32), anim_phase: f32, window: &mut Window) {
    paint_paths(state, origin, anim_phase, None, window);
}

pub(crate) fn paint_paths(
    state: &FlowState,
    origin: (f32, f32),
    anim_phase: f32,
    trace: Option<&crate::spotlight::Path>,
    window: &mut Window,
) -> bool {
    let (ox, oy) = origin;
    // Viewport culling bounds (in window coordinates)
    let win_size = window.viewport_size();
    let win_w = win_size.width.as_f32();
    let win_h = win_size.height.as_f32();
    let (width, height) = state.canvas_size().unwrap_or((win_w, win_h));
    let mut moving = false;
    let margin = 100.0;
    let default_edge_color: u32 = 0xb1b1b7;
    let selected_edge_color: u32 = 0x3b82f6;
    let mouse = window.mouse_position();
    let hovered = hit_test_edges(state, mouse.x.as_f32() - ox, mouse.y.as_f32() - oy, 9.0);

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

        let Some(route) = route_for_edge(state, edge) else {
            continue;
        };
        let route = route.map_points(|(x, y)| (x + ox, y + oy));
        let bounds = route.bounds();
        if bounds.max_x < -margin
            || bounds.min_x > win_w + margin
            || bounds.max_y < -margin
            || bounds.min_y > win_h + margin
        {
            continue;
        }

        let traced = trace.is_some_and(|path| path.edges.contains(&edge.id));
        let is_connected_to_selected = traced
            || highlight_mode
                && trace.is_none()
                && (state.get_node(&edge.source).is_some_and(|n| n.selected)
                    || state.get_node(&edge.target).is_some_and(|n| n.selected));
        let is_dimmed =
            (trace.is_some() || highlight_mode) && !is_connected_to_selected && !edge.selected;
        moving |= (edge.animated || edge.particle)
            && bounds.max_x >= ox
            && bounds.min_x <= ox + width
            && bounds.max_y >= oy
            && bounds.min_y <= oy + height;

        let is_hovered = hovered.as_ref() == Some(&edge.id);
        let color_rgb = if edge.selected || is_hovered {
            selected_edge_color
        } else {
            edge.color.unwrap_or(default_edge_color)
        };
        let color: Background = if edge.temporary {
            gpui::rgba((color_rgb << 8) | 0x78).into()
        } else if is_dimmed {
            let alpha = trace.map_or(0x4d, |p| (255. - 178. * p.strength) as u32);
            gpui::rgba((color_rgb << 8) | alpha).into()
        } else {
            gpui::rgb(color_rgb).into()
        };
        let stroke = edge.stroke_width.unwrap_or(2.0)
            + if edge.selected || is_hovered {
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
        } else if edge.selected || is_hovered {
            Some(gpui::rgba((color_rgb << 8) | 0x38).into())
        } else if is_connected_to_selected {
            Some(gpui::rgba((color_rgb << 8) | 0x2c).into())
        } else {
            None
        };

        if let Some(halo) = halo_color {
            route.paint(stroke + 6.0, &halo, window);
        }
        let samples = (is_dashed || edge.particle).then(|| route.samples());
        if is_dashed {
            if let Some(points) = &samples {
                paint_dashed_polyline(points, stroke, phase, &color, window);
            }
        } else {
            route.paint(stroke, &color, window);
        }
        if edge.particle
            && !is_dimmed
            && let Some(points) = &samples
        {
            paint_edge_particle(points, anim_phase, color_rgb, window);
        }
        let [(start, next), (end, previous)] = route.marker_anchors();
        for (marker, (x, y), (inner_x, inner_y)) in [
            (edge.marker_start, start, next),
            (edge.marker_end, end, previous),
        ] {
            paint_marker(window, marker, x, y, inner_x, inner_y, stroke, color);
        }
    }

    // Paint live dashed emerald preview edge for Proximity Auto-Connect
    if let Some((ref src_id, ref dst_id)) = state.proximity_preview {
        let preview =
            FlowEdge::new("__proximity-preview", src_id.clone(), dst_id.clone()).animated(true);
        if let Some(route) = route_for_edge(state, &preview) {
            let route = route.map_points(|(x, y)| (x + ox, y + oy));
            let samples = route.samples();
            let color: Background = gpui::rgb(0x10b981).into();
            paint_dashed_polyline(&samples, 2.5, anim_phase, &color, window);
            let [_, ((x, y), (inner_x, inner_y))] = route.marker_anchors();
            paint_marker(
                window,
                MarkerType::ArrowClosed,
                x,
                y,
                inner_x,
                inner_y,
                2.5,
                color,
            );
        }
    }
    moving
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
        window.paint_path(path, *color);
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
    let size = window.viewport_size();
    let margin = f64::from(stroke.ceil().max(12.0));
    let clip = [
        (-margin, f64::from(size.width.as_f32()) + margin),
        (-margin, f64::from(size.height.as_f32()) + margin),
    ];
    let length = f64::from(DASH_LEN);
    let period = length + f64::from(GAP_LEN);
    let mut phase = -f64::from(phase);
    for pair in points.windows(2) {
        let start = (f64::from(pair[0].0), f64::from(pair[0].1));
        let end = (f64::from(pair[1].0), f64::from(pair[1].1));
        let delta = (end.0 - start.0, end.1 - start.1);
        let distance = delta.0.hypot(delta.1);
        if !distance.is_finite() || distance < 0.001 {
            continue;
        }
        if let Some((first, last)) = clip_segment(start, delta, clip) {
            let at = |t: f64| {
                (
                    (start.0 + delta.0 * t).clamp(clip[0].0, clip[0].1) as f32,
                    (start.1 + delta.1 * t).clamp(clip[1].0, clip[1].1) as f32,
                )
            };
            let start = at(first);
            let end = at(last);
            let (dx, dy) = (f64::from(end.0 - start.0), f64::from(end.1 - start.1));
            let visible_distance = dx.hypot(dy);
            let point = |offset: f64| {
                let t = offset / visible_distance;
                (start.0 + (dx * t) as f32, start.1 + (dy * t) as f32)
            };
            let mut offset = -(phase + (first * distance).rem_euclid(period)).rem_euclid(period);
            // Walk the clipped length, never the potentially much longer full edge.
            while visible_distance.is_finite() && offset < visible_distance {
                let dash_start = offset.max(0.0);
                let dash_end = (offset + length).min(visible_distance);
                if dash_start < dash_end {
                    paint_solid_polyline(
                        &[point(dash_start), point(dash_end)],
                        stroke,
                        color,
                        window,
                    );
                }
                offset += period;
            }
        }
        phase = (phase + distance.rem_euclid(period)).rem_euclid(period);
    }
}

fn clip_segment(
    start: (f64, f64),
    delta: (f64, f64),
    [(min_x, max_x), (min_y, max_y)]: [(f64, f64); 2],
) -> Option<(f64, f64)> {
    let mut first: f64 = 0.0;
    let mut last: f64 = 1.0;
    for (origin, direction, min, max) in [
        (start.0, delta.0, min_x, max_x),
        (start.1, delta.1, min_y, max_y),
    ] {
        if direction == 0.0 {
            if origin < min || origin > max {
                return None;
            }
            continue;
        }
        let a = (min - origin) / direction;
        let b = (max - origin) / direction;
        first = first.max(a.min(b));
        last = last.min(a.max(b));
        if first >= last {
            return None;
        }
    }
    Some((first, last))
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
    Some(route_for_edge(state, edge)?.label_position())
}

/// Find an unobstructed, centered label rectangle along the actual route.
pub(crate) fn label_rect(
    state: &FlowState,
    edge: &FlowEdge,
    size: (f32, f32),
    obstacles: &[crate::overlay::Rect],
) -> Option<crate::overlay::Rect> {
    let route = route_for_edge(state, edge)?;
    let endpoints = route.marker_anchors();
    let clear = |point| {
        let rect = crate::overlay::Rect::centered(point, size);
        let away_from_markers = endpoints
            .iter()
            .all(|(tip, _)| !rect.intersects(crate::overlay::Rect::centered(*tip, (28.0, 28.0))));
        if away_from_markers
            && state
                .canvas_size()
                .is_none_or(|viewport| rect.within(viewport))
            && obstacles.iter().all(|obstacle| !rect.intersects(*obstacle))
        {
            Some(rect)
        } else {
            None
        }
    };
    clear(route.label_position()).or_else(|| {
        let samples = route.samples();
        let mut candidates: Vec<_> = samples
            .windows(2)
            .map(|segment| {
                (
                    [segment[0], segment[1]],
                    (segment[1].0 - segment[0].0).hypot(segment[1].1 - segment[0].1),
                )
            })
            .collect();
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
        candidates.into_iter().find_map(|([start, end], _)| {
            [0.5, 0.25, 0.75, 0.125, 0.875, 0.375, 0.625]
                .into_iter()
                .find_map(|t| {
                    clear((
                        start.0 + (end.0 - start.0) * t,
                        start.1 + (end.1 - start.1) * t,
                    ))
                })
        })
    })
}

/// Pick the nearest screen-space route, breaking ties in favor of the last painted edge.
pub fn hit_test_edges(state: &FlowState, mx: f32, my: f32, threshold: f32) -> Option<EdgeId> {
    let reconnecting_id = state
        .connecting
        .as_ref()
        .and_then(|draft| draft.reconnecting_edge.as_ref());

    let mut best = threshold;
    let mut picked = None;
    for edge in &state.edges {
        if edge.hidden {
            continue;
        }
        if reconnecting_id.is_some_and(|id| *id == edge.id) {
            continue;
        }

        let Some(route) = route_for_edge(state, edge) else {
            continue;
        };
        let bounds = route.bounds();
        if mx < bounds.min_x - threshold
            || mx > bounds.max_x + threshold
            || my < bounds.min_y - threshold
            || my > bounds.max_y + threshold
        {
            continue;
        }
        let distance = route
            .samples()
            .windows(2)
            .map(|segment| {
                point_to_segment_distance(
                    mx,
                    my,
                    segment[0].0,
                    segment[0].1,
                    segment[1].0,
                    segment[1].1,
                )
            })
            .fold(f32::INFINITY, f32::min);
        if distance <= best {
            best = distance;
            picked = Some(edge.id.clone());
        }
    }
    picked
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

/// Find the handle position for a given node and handle type.
fn resolve_handle<'a>(
    node: &'a FlowNode,
    handle_id: &'a Option<SharedString>,
    handle_type: HandleType,
) -> (&'a Option<SharedString>, HandlePosition) {
    if handle_id.is_some() {
        let mut named = node.handles.iter().filter(|handle| handle.id == *handle_id);
        if let Some(handle) = named
            .clone()
            .find(|handle| handle.handle_type == handle_type)
            .or_else(|| named.next())
        {
            return (&handle.id, handle.position);
        }
    }
    if let Some(handle) = node.handles.iter().find(|h| h.handle_type == handle_type) {
        return (&handle.id, handle.position);
    }
    (
        handle_id,
        match handle_type {
            HandleType::Source => HandlePosition::Right,
            HandleType::Target => HandlePosition::Left,
        },
    )
}

#[cfg(test)]
mod tests;

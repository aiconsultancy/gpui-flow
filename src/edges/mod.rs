pub mod bezier;
pub mod bridges;
mod obstacle;
mod sketch;
pub mod smooth_step;
pub mod straight;
pub mod trunks;

pub use self::bridges::BRIDGE_RADIUS;
pub use self::sketch::{
    sketch_stroke_widths, sketch_stroke_widths_scaled, sketch_strokes, sketch_strokes_scaled,
};
pub use self::trunks::{SharedTrunk, TRUNK_LANE_GAP, detect_trunks, trunk_for_edge};

use gpui::{Background, PathBuilder, Point, SharedString, Window, px};

use crate::store::FlowState;
use crate::types::Viewport;
use crate::types::*;

use self::bezier::get_bezier_path;
use self::smooth_step::get_smooth_step_path;

const ARROW_SIZE: f32 = 6.0;
const DASH_LEN: f32 = 7.0;
const GAP_LEN: f32 = 5.0;

fn node_screen_center(node: &FlowNode, viewport: &Viewport) -> ((f32, f32), (f32, f32)) {
    let (x, y) = viewport.flow_to_screen(node.position);
    let (w, h) = node.dimensions();
    let (w, h) = (w * viewport.zoom, h * viewport.zoom);
    ((x + w * 0.5, y + h * 0.5), (w * 0.5, h * 0.5))
}

/// Compute the intersection point of a ray from `from_node`'s center toward
/// `to_node`'s center with `from_node`'s outline, plus the
/// corresponding `HandlePosition` side.
fn floating_perimeter_point_toward(
    from_node: &FlowNode,
    viewport: &Viewport,
    (tx, ty): (f32, f32),
) -> ((f32, f32), HandlePosition) {
    let ((fcx, fcy), (hw, hh)) = node_screen_center(from_node, viewport);
    let (dx, dy) = (tx - fcx, ty - fcy);
    let (hw, hh) = (hw.max(1.0), hh.max(1.0));

    if dx.abs() < 0.001 && dy.abs() < 0.001 {
        return ((fcx + hw, fcy), HandlePosition::Right);
    }

    // In a unit box the outline is reached when the corresponding norm
    // equals one. Custom renderers can name a primitive via node_type.
    let (x, y) = (dx.abs() / hw, dy / hh);
    let extent = match (from_node.shape, from_node.node_type.as_deref()) {
        (Some(NodeShape::Diamond), _) | (None, Some("diamond")) => x + y.abs(),
        (Some(NodeShape::Ellipse), _) | (None, Some("ellipse")) => x.hypot(y),
        // Upright triangle: base y = 1, sloping sides 2|x| - y = 1.
        (None, Some("triangle")) => y.max(2. * x - y),
        _ => x.max(y.abs()),
    };
    let t = extent.recip();
    let ix = fcx + dx * t;
    let iy = fcy + dy * t;

    let side = if x > y.abs() {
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
/// Named handles stay pinned to their exact port even on floating edges; unnamed
/// floating ends attach to the nearest perimeter point aiming at the opposite end.
pub fn edge_endpoints(
    state: &FlowState,
    edge: &FlowEdge,
) -> Option<((f32, f32), HandlePosition, (f32, f32), HandlePosition)> {
    let src_id = state.resolved_endpoint_id(&edge.source)?;
    let tgt_id = state.resolved_endpoint_id(&edge.target)?;
    if src_id == tgt_id {
        return None;
    }
    let source_node = state.get_node(&src_id)?;
    let target_node = state.get_node(&tgt_id)?;
    let src_proxied = src_id != edge.source;
    let tgt_proxied = tgt_id != edge.target;
    let source_named = !src_proxied && edge.source_handle.is_some();
    let target_named = !tgt_proxied && edge.target_handle.is_some();
    let source_floats = src_proxied || (edge.floating && !source_named);
    let target_floats = tgt_proxied || (edge.floating && !target_named);
    let resolve_pinned = |node: &FlowNode,
                          node_id: &NodeId,
                          handle_id: &Option<SharedString>,
                          handle_type: HandleType| {
        let (handle, position) = resolve_handle(node, handle_id, handle_type);
        state
            .find_handle_center(node_id, handle, position)
            .map(|point| (point, position))
    };
    let source_pin = if source_floats {
        None
    } else {
        Some(resolve_pinned(
            source_node,
            &src_id,
            &edge.source_handle,
            HandleType::Source,
        )?)
    };
    let target_pin = if target_floats {
        None
    } else {
        Some(resolve_pinned(
            target_node,
            &tgt_id,
            &edge.target_handle,
            HandleType::Target,
        )?)
    };
    let source_named_point = if source_named {
        Some(source_pin?.0)
    } else {
        None
    };
    let target_named_point = if target_named {
        Some(target_pin?.0)
    } else {
        None
    };
    let (src, source_pos) = match source_pin {
        Some((point, position)) => (point, position),
        None => {
            let toward = target_named_point
                .unwrap_or_else(|| node_screen_center(target_node, &state.viewport).0);
            floating_perimeter_point_toward(source_node, &state.viewport, toward)
        }
    };
    let (dst, target_pos) = match target_pin {
        Some((point, position)) => (point, position),
        None => {
            let toward = source_named_point
                .unwrap_or_else(|| node_screen_center(source_node, &state.viewport).0);
            floating_perimeter_point_toward(target_node, &state.viewport, toward)
        }
    };
    Some((src, source_pos, dst, target_pos))
}

type RoutePoint = (f32, f32);
type Endpoints = (RoutePoint, HandlePosition, RoutePoint, HandlePosition);

#[derive(Debug, Clone)]
pub(crate) enum EdgeRoute {
    Cubic(bezier::BezierPath),
    Polyline(Vec<RoutePoint>),
    Sketch {
        strokes: [Vec<RoutePoint>; 2],
        label: RoutePoint,
        markers: [(RoutePoint, RoutePoint); 2],
        second_ratio: f32,
    },
}

pub struct RouteBounds {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

/// A connector label resolved to a world-space position with collision avoidance.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedEdgeLabel {
    pub edge_id: EdgeId,
    pub target: EdgeLabelTarget,
    pub text: SharedString,
    pub center: FlowPoint,
    pub size: (f32, f32),
    pub pinned: bool,
    pub t: f32,
}

/// An endpoint cardinality tag resolved to a world-space position.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedCardinality {
    pub edge_id: EdgeId,
    pub is_source: bool,
    pub text: SharedString,
    pub center: (f32, f32),
    pub size: (f32, f32),
}

pub(crate) fn point_along_polyline(points: &[(f32, f32)], frac: f32) -> Option<(f32, f32)> {
    let total: f32 = points
        .windows(2)
        .map(|s| (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1))
        .sum();
    if total <= 0.0 {
        return None;
    }
    let mut remaining = total * frac;
    for s in points.windows(2) {
        let len = (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1);
        if len > 0.0 && remaining <= len {
            let t = remaining / len;
            return Some((
                s[0].0 + (s[1].0 - s[0].0) * t,
                s[0].1 + (s[1].1 - s[0].1) * t,
            ));
        }
        remaining -= len;
    }
    points.last().copied()
}

fn point_and_normal_along_polyline(
    points: &[RoutePoint],
    frac: f32,
) -> Option<(RoutePoint, (f32, f32))> {
    let total: f32 = points
        .windows(2)
        .map(|s| (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1))
        .sum();
    if total <= 0.0 {
        return None;
    }
    let mut remaining = total * frac.clamp(0.0, 1.0);
    let mut last_normal = None;
    for s in points.windows(2) {
        let dx = s[1].0 - s[0].0;
        let dy = s[1].1 - s[0].1;
        let len = dx.hypot(dy);
        if len <= 0.0 {
            continue;
        }
        let normal = (-dy / len, dx / len);
        last_normal = Some(normal);
        if remaining <= len {
            let t = (remaining / len).clamp(0.0, 1.0);
            return Some(((s[0].0 + dx * t, s[0].1 + dy * t), normal));
        }
        remaining -= len;
    }
    let last = *points.last()?;
    Some((last, last_normal.unwrap_or((0.0, 1.0))))
}

impl EdgeRoute {
    #[allow(dead_code)]
    fn into_sketch(self) -> Self {
        self.into_sketch_scaled(1.0, 0.62)
    }

    fn into_sketch_scaled(self, amplitude_scale: f32, second_ratio: f32) -> Self {
        let label = self.label_position();
        let markers = self.marker_anchors();
        let strokes = sketch_strokes_scaled(&self.samples(), amplitude_scale);
        Self::Sketch {
            strokes,
            label,
            markers,
            second_ratio,
        }
    }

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
            Self::Sketch {
                strokes,
                label,
                markers,
                ..
            } => {
                for stroke in strokes {
                    for point in stroke {
                        *point = project(*point);
                    }
                }
                *label = project(*label);
                for (tip, anchor) in markers {
                    *tip = project(*tip);
                    *anchor = project(*anchor);
                }
            }
        }
        self
    }

    pub(crate) fn label_position(&self) -> RoutePoint {
        match self {
            Self::Cubic(path) => (path.label_x, path.label_y),
            Self::Polyline(points) => point_along_polyline(points, 0.5).unwrap_or(points[0]),
            Self::Sketch { label, .. } => *label,
        }
    }

    pub(crate) fn bounds(&self) -> RouteBounds {
        match self {
            Self::Cubic(path) => points_bounds(&[
                path.source,
                path.source_control,
                path.target_control,
                path.target,
            ]),
            Self::Polyline(points) => points_bounds(points),
            Self::Sketch { strokes, label, .. } => {
                let first = strokes[0]
                    .first()
                    .or_else(|| strokes[1].first())
                    .unwrap_or(label);
                let mut bounds = RouteBounds {
                    min_x: first.0,
                    min_y: first.1,
                    max_x: first.0,
                    max_y: first.1,
                };
                for stroke in strokes {
                    for &(x, y) in stroke {
                        bounds.min_x = bounds.min_x.min(x);
                        bounds.min_y = bounds.min_y.min(y);
                        bounds.max_x = bounds.max_x.max(x);
                        bounds.max_y = bounds.max_y.max(y);
                    }
                }
                bounds
            }
        }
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
            Self::Sketch { strokes, .. } => strokes[0].as_slice().into(),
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
            Self::Sketch { markers, .. } => *markers,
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
            Self::Sketch {
                strokes,
                second_ratio,
                ..
            } => {
                let [primary, secondary] = sketch_stroke_widths_scaled(stroke, *second_ratio);
                paint_solid_polyline(&strokes[0], primary, color, window);
                paint_solid_polyline(&strokes[1], secondary, color, window);
            }
        }
    }

    fn paint_halo(&self, stroke: f32, color: &Background, window: &mut Window) {
        match self {
            Self::Cubic(_) | Self::Polyline(_) => self.paint(stroke, color, window),
            Self::Sketch { strokes, .. } => {
                paint_solid_polyline(&strokes[0], stroke, color, window);
            }
        }
    }

    fn paint_dashed(&self, stroke: f32, phase: f32, color: &Background, window: &mut Window) {
        match self {
            Self::Cubic(_) | Self::Polyline(_) => {
                let samples = self.samples();
                paint_dashed_polyline(&samples, stroke, phase, color, window);
            }
            Self::Sketch {
                strokes,
                second_ratio,
                ..
            } => {
                let [primary, secondary] = sketch_stroke_widths_scaled(stroke, *second_ratio);
                paint_dashed_polyline(&strokes[0], primary, phase, color, window);
                paint_dashed_polyline(&strokes[1], secondary, phase, color, window);
            }
        }
    }

    fn distance_to_point(&self, mx: f32, my: f32) -> f32 {
        let polyline_distance = |points: &[RoutePoint]| {
            points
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
                .fold(f32::INFINITY, f32::min)
        };
        match self {
            Self::Cubic(_) | Self::Polyline(_) => polyline_distance(&self.samples()),
            Self::Sketch { strokes, .. } => {
                polyline_distance(&strokes[0]).min(polyline_distance(&strokes[1]))
            }
        }
    }
}

fn points_bounds(points: &[RoutePoint]) -> RouteBounds {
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
    let route = raw_world_route_ignoring(state, edge, None)?;
    let eff = state.style.effective(edge.sketch);
    Some(
        if let Some((amplitude_scale, second_ratio)) = eff.edge_sketch_roughness() {
            route.into_sketch_scaled(amplitude_scale, second_ratio)
        } else {
            route
        },
    )
}

pub(crate) fn raw_world_route_ignoring(
    state: &FlowState,
    edge: &FlowEdge,
    ignore_obstacle: Option<&NodeId>,
) -> Option<EdgeRoute> {
    world_route_ignoring(state, edge, ignore_obstacle)
}

fn world_route_ignoring(
    state: &FlowState,
    edge: &FlowEdge,
    ignore_obstacle: Option<&NodeId>,
) -> Option<EdgeRoute> {
    let (start, source_side, end, target_side) = edge_endpoints(state, edge)?;
    let to_world = |(x, y)| {
        let FlowPoint { x, y } = state.viewport.screen_to_flow(x, y);
        (x, y)
    };
    let endpoints = (to_world(start), source_side, to_world(end), target_side);
    route_between_endpoints(state, edge, endpoints, ignore_obstacle, None)
}

pub(crate) fn route_between_endpoints(
    state: &FlowState,
    edge: &FlowEdge,
    endpoints: Endpoints,
    ignore_obstacle: Option<&NodeId>,
    bezier_shift: Option<(f32, f32)>,
) -> Option<EdgeRoute> {
    let orthogonal = match edge.edge_type {
        EdgeType::SmoothStep {
            border_radius,
            offset,
        } => Some((offset, border_radius)),
        EdgeType::Step { offset } => Some((offset, 0.0)),
        EdgeType::Bezier { .. } | EdgeType::SimpleBezier | EdgeType::Straight => None,
    };
    let route = if !edge.waypoints.is_empty() {
        edge_route(edge, endpoints, |point| (point.x, point.y))
    } else if let Some((offset, radius)) = orthogonal {
        let outside_points = outside_route(state, edge, endpoints).map(|route| match route {
            EdgeRoute::Polyline(points) => points,
            EdgeRoute::Cubic(_) | EdgeRoute::Sketch { .. } => {
                unreachable!("outside routes are polylines")
            }
        });
        let from_outside = outside_points.is_some();
        let default_points = match outside_points {
            Some(points) => points,
            None => {
                let ((sx, sy), source_side, (tx, ty), target_side) = endpoints;
                get_smooth_step_path(sx, sy, source_side, tx, ty, target_side, offset).points
            }
        };
        let detour = obstacle::route_around_obstacles(
            state,
            edge,
            endpoints,
            &default_points,
            offset,
            ignore_obstacle,
        );
        match detour {
            Some(detour) => EdgeRoute::Polyline(round_polyline(&detour, radius)),
            // Unobstructed back-facing routes keep their exact existing shape.
            None if from_outside => EdgeRoute::Polyline(default_points),
            None => EdgeRoute::Polyline(round_polyline(&default_points, radius)),
        }
    } else if edge.edge_type != EdgeType::Straight
        && let Some(route) = outside_route(state, edge, endpoints)
    {
        route
    } else {
        edge_route(edge, endpoints, |point| (point.x, point.y))
    };
    Some(match (route, bezier_shift) {
        (EdgeRoute::Cubic(mut path), Some((shift_x, shift_y))) => {
            path.source_control.0 += shift_x;
            path.source_control.1 += shift_y;
            path.target_control.0 += shift_x;
            path.target_control.1 += shift_y;
            path.label_x = path.source.0 * 0.125
                + path.source_control.0 * 0.375
                + path.target_control.0 * 0.375
                + path.target.0 * 0.125;
            path.label_y = path.source.1 * 0.125
                + path.source_control.1 * 0.375
                + path.target_control.1 * 0.375
                + path.target.1 * 0.125;
            EdgeRoute::Cubic(path)
        }
        (route, _) => route,
    })
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedEdge {
    pub edge_id: EdgeId,
    pub member_ids: Vec<EdgeId>,
    pub trunk_id: Option<String>,
    pub is_collapsed_trunk: bool,
    pub route: EdgeRoute,
    pub stroke_width: f32,
    pub stroke_scale: f32,
    pub dashed: bool,
    pub marker_start: MarkerType,
    pub marker_end: MarkerType,
    pub bridge_count: usize,
    pub crossing_points: Vec<RoutePoint>,
    pub color: Option<u32>,
    pub selected: bool,
    pub animated: bool,
    pub particle: bool,
    pub temporary: bool,
    pub sketch: bool,
    pub(crate) source_node: Option<NodeId>,
    pub(crate) target_node: Option<NodeId>,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedScene {
    pub edges: Vec<ResolvedEdge>,
    pub trunks: Vec<SharedTrunk>,
    pub crossing_points: Vec<RoutePoint>,
}

fn combine_markers(candidates: &[MarkerType]) -> MarkerType {
    if candidates.contains(&MarkerType::ArrowClosed) {
        return MarkerType::ArrowClosed;
    }
    candidates
        .iter()
        .copied()
        .find(|marker| *marker != MarkerType::None)
        .unwrap_or(MarkerType::None)
}

pub(crate) fn resolve_edges(state: &FlowState, ignore_obstacle: Option<&NodeId>) -> ResolvedScene {
    let trunks = trunks::detect_trunks(state);
    let mut membership: std::collections::HashMap<EdgeId, (usize, usize)> =
        std::collections::HashMap::new();
    for (trunk_index, trunk) in trunks.iter().enumerate() {
        for (slot, edge_id) in trunk.edge_ids.iter().enumerate() {
            membership.insert(edge_id.clone(), (trunk_index, slot));
        }
    }
    let mut resolved: Vec<ResolvedEdge> = Vec::new();
    for edge in &state.edges {
        if edge.hidden {
            continue;
        }
        let source_node = state.resolved_endpoint_id(&edge.source);
        let target_node = state.resolved_endpoint_id(&edge.target);
        if let Some(&(trunk_index, slot)) = membership.get(&edge.id) {
            let trunk = &trunks[trunk_index];
            if trunk.expanded {
                let route = trunks::geometry_for_edge(state, edge)
                    .and_then(|geometry| {
                        let offset = trunks::lane_offset(slot, trunk.edge_ids.len());
                        trunks::lane_route(state, edge, &geometry, offset, ignore_obstacle)
                    })
                    .or_else(|| raw_world_route_ignoring(state, edge, ignore_obstacle));
                let Some(route) = route else {
                    continue;
                };
                let eff = state.style.effective(edge.sketch);
                resolved.push(ResolvedEdge {
                    edge_id: edge.id.clone(),
                    member_ids: vec![edge.id.clone()],
                    trunk_id: Some(trunk.id.clone()),
                    is_collapsed_trunk: false,
                    route,
                    stroke_width: edge.stroke_width.unwrap_or(2.0),
                    stroke_scale: eff.edge_stroke_scale(),
                    dashed: edge.dashed || edge.animated,
                    marker_start: edge.marker_start,
                    marker_end: edge.marker_end,
                    bridge_count: 0,
                    crossing_points: Vec::new(),
                    color: edge.color,
                    selected: edge.selected,
                    animated: edge.animated,
                    particle: edge.particle,
                    temporary: edge.temporary,
                    sketch: eff.edge_sketch_roughness().is_some(),
                    source_node,
                    target_node,
                });
            } else if slot == 0 {
                let lead_id = &trunk.edge_ids[0];
                let Some(lead_edge) = state.edges.iter().find(|edge| edge.id == *lead_id) else {
                    continue;
                };
                let Some(route) = raw_world_route_ignoring(state, lead_edge, ignore_obstacle)
                else {
                    continue;
                };
                let members: Vec<&FlowEdge> = trunk
                    .edge_ids
                    .iter()
                    .filter_map(|id| state.edges.iter().find(|edge| edge.id == *id))
                    .collect();
                let max_stroke = members
                    .iter()
                    .map(|edge| edge.stroke_width.unwrap_or(2.0))
                    .fold(0.0_f32, f32::max);
                let stroke_width = (max_stroke + 1.2).min(4.0);
                let dashed = members.iter().all(|edge| edge.dashed || edge.animated);
                let lead_source = state.resolved_endpoint_id(&lead_edge.source);
                let lead_target = state.resolved_endpoint_id(&lead_edge.target);
                let mut end_candidates = Vec::with_capacity(members.len());
                let mut start_candidates = Vec::with_capacity(members.len());
                for member in &members {
                    let member_source = state.resolved_endpoint_id(&member.source);
                    let member_target = state.resolved_endpoint_id(&member.target);
                    if member_source == lead_source && member_target == lead_target {
                        end_candidates.push(member.marker_end);
                        start_candidates.push(member.marker_start);
                    } else {
                        end_candidates.push(member.marker_start);
                        start_candidates.push(member.marker_end);
                    }
                }
                let marker_end = combine_markers(&end_candidates);
                let marker_start = combine_markers(&start_candidates);
                let color = lead_edge
                    .color
                    .or_else(|| members.iter().find_map(|edge| edge.color));
                let eff = state.style.effective(lead_edge.sketch);
                resolved.push(ResolvedEdge {
                    edge_id: lead_edge.id.clone(),
                    member_ids: trunk.edge_ids.clone(),
                    trunk_id: Some(trunk.id.clone()),
                    is_collapsed_trunk: true,
                    route,
                    stroke_width,
                    stroke_scale: eff.edge_stroke_scale(),
                    dashed,
                    marker_start,
                    marker_end,
                    bridge_count: 0,
                    crossing_points: Vec::new(),
                    color,
                    selected: members.iter().any(|edge| edge.selected),
                    animated: members.iter().any(|edge| edge.animated),
                    particle: members.iter().any(|edge| edge.particle),
                    temporary: false,
                    sketch: eff.edge_sketch_roughness().is_some(),
                    source_node: lead_source,
                    target_node: lead_target,
                });
            }
        } else {
            let Some(route) = raw_world_route_ignoring(state, edge, ignore_obstacle) else {
                continue;
            };
            let eff = state.style.effective(edge.sketch);
            resolved.push(ResolvedEdge {
                edge_id: edge.id.clone(),
                member_ids: vec![edge.id.clone()],
                trunk_id: None,
                is_collapsed_trunk: false,
                route,
                stroke_width: edge.stroke_width.unwrap_or(2.0),
                stroke_scale: eff.edge_stroke_scale(),
                dashed: edge.dashed || edge.animated,
                marker_start: edge.marker_start,
                marker_end: edge.marker_end,
                bridge_count: 0,
                crossing_points: Vec::new(),
                color: edge.color,
                selected: edge.selected,
                animated: edge.animated,
                particle: edge.particle,
                temporary: edge.temporary,
                sketch: eff.edge_sketch_roughness().is_some(),
                source_node,
                target_node,
            });
        }
    }
    bridges::inject_bridges(state, &mut resolved);
    let mut crossing_points = Vec::new();
    for edge in &mut resolved {
        crossing_points.extend(edge.crossing_points.iter().copied());
        let legacy_sketch = state
            .edges
            .iter()
            .find(|candidate| candidate.id == edge.edge_id)
            .is_some_and(|candidate| candidate.sketch);
        let eff = state.style.effective(legacy_sketch);
        if let Some((amplitude_scale, second_ratio)) = eff.edge_sketch_roughness() {
            let route = std::mem::replace(&mut edge.route, EdgeRoute::Polyline(Vec::new()));
            edge.route = route.into_sketch_scaled(amplitude_scale, second_ratio);
        }
        edge.sketch = eff.edge_sketch_roughness().is_some();
    }
    ResolvedScene {
        edges: resolved,
        trunks,
        crossing_points,
    }
}

fn resolved_route_for_edge(state: &FlowState, edge: &FlowEdge) -> Option<EdgeRoute> {
    let scene = resolve_edges(state, None);
    if let Some(resolved) = scene
        .edges
        .iter()
        .find(|resolved| resolved.edge_id == edge.id && !resolved.is_collapsed_trunk)
    {
        return Some(resolved.route.clone());
    }
    if let Some(resolved) = scene
        .edges
        .iter()
        .find(|resolved| resolved.is_collapsed_trunk && resolved.member_ids.contains(&edge.id))
    {
        return Some(resolved.route.clone());
    }
    world_route(state, edge)
}

/// Resolve a connector label position along the world-space route.
pub fn edge_label_anchor(
    state: &FlowState,
    edge: &FlowEdge,
    t: f32,
    offset_x: f32,
    offset_y: f32,
) -> Option<FlowPoint> {
    let route = resolved_route_for_edge(state, edge)?;
    if (t - 0.5).abs() < 1e-4 && offset_x == 0.0 && offset_y == 0.0 {
        let (x, y) = route.label_position();
        return Some(FlowPoint::new(x, y));
    }
    let samples = route.samples();
    let (x, y) = point_along_polyline(samples.as_ref(), t.clamp(0.02, 0.98))?;
    Some(FlowPoint::new(x + offset_x, y + offset_y))
}

/// Project a world-space point onto an edge route as a persisted label placement.
pub fn project_point_to_edge(
    state: &FlowState,
    edge: &FlowEdge,
    point: FlowPoint,
) -> Option<EdgeLabelPlacement> {
    let route = resolved_route_for_edge(state, edge)?;
    let samples = route.samples();
    if samples.len() < 2 {
        return None;
    }
    let total: f32 = samples
        .windows(2)
        .map(|s| (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1))
        .sum();
    if total <= 0.0 {
        return None;
    }
    let mut best_dist = f32::INFINITY;
    let mut best = (samples[0].0, samples[0].1, 0.0_f32);
    let mut accumulated = 0.0;
    for s in samples.windows(2) {
        let dx = s[1].0 - s[0].0;
        let dy = s[1].1 - s[0].1;
        let len = dx.hypot(dy);
        if len > 0.001 {
            let len_sq = dx * dx + dy * dy;
            let u = (((point.x - s[0].0) * dx + (point.y - s[0].1) * dy) / len_sq).clamp(0.0, 1.0);
            let cx = s[0].0 + dx * u;
            let cy = s[0].1 + dy * u;
            let dist = (point.x - cx).hypot(point.y - cy);
            if dist < best_dist {
                best_dist = dist;
                best = (cx, cy, (accumulated + len * u) / total);
            }
        }
        accumulated += len;
    }
    let t = best.2.clamp(0.05, 0.95);
    let mut dx = point.x - best.0;
    let mut dy = point.y - best.1;
    if dx.hypot(dy) <= 10.0 {
        return Some(EdgeLabelPlacement {
            t,
            offset_x: 0.0,
            offset_y: 0.0,
        });
    }
    let distance = dx.hypot(dy);
    if distance > 120.0 {
        dx *= 120.0 / distance;
        dy *= 120.0 / distance;
    }
    let offset_x = dx.clamp(-120.0, 120.0);
    let offset_y = dy.clamp(-120.0, 120.0);
    Some(EdgeLabelPlacement {
        t,
        offset_x,
        offset_y,
    })
}

#[derive(Clone, Copy)]
struct LabelBox {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl LabelBox {
    fn centered(center: FlowPoint, (w, h): (f32, f32)) -> Self {
        Self {
            x: center.x - w * 0.5,
            y: center.y - h * 0.5,
            w,
            h,
        }
    }

    fn inflate(self, pad: f32) -> Self {
        Self {
            x: self.x - pad,
            y: self.y - pad,
            w: self.w + pad * 2.0,
            h: self.h + pad * 2.0,
        }
    }

    fn intersects(self, other: Self) -> bool {
        self.x < other.x + other.w
            && self.x + self.w > other.x
            && self.y < other.y + other.h
            && self.y + self.h > other.y
    }

    fn overlap_area(self, other: Self) -> f32 {
        let overlap_w = (self.x + self.w).min(other.x + other.w) - self.x.max(other.x);
        let overlap_h = (self.y + self.h).min(other.y + other.h) - self.y.max(other.y);
        if overlap_w > 0.0 && overlap_h > 0.0 {
            overlap_w * overlap_h
        } else {
            0.0
        }
    }
}

fn route_label_anchor(
    route: &EdgeRoute,
    t: f32,
    offset_x: f32,
    offset_y: f32,
) -> Option<FlowPoint> {
    if (t - 0.5).abs() < 1e-4 && offset_x == 0.0 && offset_y == 0.0 {
        let (x, y) = route.label_position();
        return Some(FlowPoint::new(x, y));
    }
    let samples = route.samples();
    let (x, y) = point_along_polyline(samples.as_ref(), t.clamp(0.02, 0.98))?;
    Some(FlowPoint::new(x + offset_x, y + offset_y))
}

/// Resolve endpoint cardinality tags near arrow tips, avoiding cards and sibling tags.
pub fn layout_edge_cardinalities(state: &FlowState) -> Vec<PlacedCardinality> {
    let scene = resolve_edges(state, None);
    let mut node_obstacles: Vec<LabelBox> = state
        .nodes
        .iter()
        .filter(|n| !n.hidden && (n.z_index >= 0 || n.collapsed))
        .map(|n| {
            let (w, h) = n.dimensions();
            LabelBox {
                x: n.position.x,
                y: n.position.y,
                w,
                h,
            }
            .inflate(4.0)
        })
        .collect();
    // Reserve space for visible named-port pill tags so cardinality badges never overlap port labels.
    for node in state
        .nodes
        .iter()
        .filter(|n| !n.hidden && !n.collapsed && n.z_index >= 0)
    {
        for (idx, handle) in node.handles.iter().enumerate() {
            let Some(port_id) = handle.id.as_deref() else {
                continue;
            };
            let Some(pos) = crate::node_handle_world_position(node, idx) else {
                continue;
            };
            let tag_w = (port_id.chars().count() as f32 * 6.2 + 12.0).max(22.0);
            let tag_h = 18.0;
            let center = match handle.position {
                HandlePosition::Left => FlowPoint::new(pos.x - 10.0 - tag_w * 0.5, pos.y),
                HandlePosition::Right => FlowPoint::new(pos.x + 10.0 + tag_w * 0.5, pos.y),
                HandlePosition::Top => FlowPoint::new(pos.x, pos.y - 10.0 - tag_h * 0.5),
                HandlePosition::Bottom => FlowPoint::new(pos.x, pos.y + 10.0 + tag_h * 0.5),
            };
            node_obstacles.push(LabelBox::centered(center, (tag_w, tag_h)).inflate(2.0));
        }
    }
    let mut placed_rects: Vec<LabelBox> = Vec::new();
    let mut placed: Vec<PlacedCardinality> = Vec::new();
    for resolved in &scene.edges {
        if resolved.temporary || resolved.is_collapsed_trunk {
            continue;
        }
        let Some(edge) = state.edges.iter().find(|edge| edge.id == resolved.edge_id) else {
            continue;
        };
        if edge.hidden {
            continue;
        }
        let anchors = resolved.route.marker_anchors();
        for (is_source, value, has_named_port, anchor_index) in [
            (
                true,
                edge.source_cardinality.as_ref(),
                edge.source_handle.is_some(),
                0usize,
            ),
            (
                false,
                edge.target_cardinality.as_ref(),
                edge.target_handle.is_some(),
                1usize,
            ),
        ] {
            let Some(text) = value else {
                continue;
            };
            if text.trim().is_empty() {
                continue;
            }
            let (tip, inner) = anchors[anchor_index];
            let dx = inner.0 - tip.0;
            let dy = inner.1 - tip.1;
            let len = dx.hypot(dy);
            let (tx, ty) = if len > 1e-4 {
                (dx / len, dy / len)
            } else {
                (1.0, 0.0)
            };
            let mut nx = -ty;
            let mut ny = tx;
            if !(ny < 0.0 || (ny.abs() < 0.01 && nx > 0.0)) {
                nx = -nx;
                ny = -ny;
            }
            let width = (text.chars().count() as f32 * 6.8 + 10.0).max(18.0);
            let height = 16.0;
            let perp_dist = if has_named_port { 21.0 } else { 14.0 };
            let mut chosen = None;
            for (along, perp_sign) in [
                (24.0, 1.0),
                (24.0, -1.0),
                (36.0, 1.0),
                (36.0, -1.0),
                (18.0, 1.0),
                (18.0, -1.0),
            ] {
                let cx = tip.0 + tx * along + nx * perp_sign * perp_dist;
                let cy = tip.1 + ty * along + ny * perp_sign * perp_dist;
                let rect = LabelBox::centered(FlowPoint::new(cx, cy), (width, height));
                if !node_obstacles.iter().any(|b| rect.intersects(*b))
                    && !placed_rects.iter().any(|b| rect.intersects(*b))
                {
                    chosen = Some((FlowPoint::new(cx, cy), rect));
                    break;
                }
            }
            let (center, rect) = chosen.unwrap_or_else(|| {
                let cx = tip.0 + tx * 24.0 + nx * perp_dist;
                let cy = tip.1 + ty * 24.0 + ny * perp_dist;
                let center = FlowPoint::new(cx, cy);
                (center, LabelBox::centered(center, (width, height)))
            });
            placed_rects.push(rect);
            placed.push(PlacedCardinality {
                edge_id: edge.id.clone(),
                is_source,
                text: text.clone(),
                center: (center.x, center.y),
                size: (width, height),
            });
        }
    }
    placed
}

/// Resolve every connector label in world space, avoiding nodes, markers, and other labels.
pub fn layout_edge_labels(state: &FlowState) -> Vec<PlacedEdgeLabel> {
    let scene = resolve_edges(state, None);
    let mut node_obstacles: Vec<LabelBox> = state
        .nodes
        .iter()
        .filter(|n| !n.hidden && (n.z_index >= 0 || n.collapsed))
        .map(|n| {
            let (w, h) = n.dimensions();
            LabelBox {
                x: n.position.x,
                y: n.position.y,
                w,
                h,
            }
            .inflate(6.0)
        })
        .collect();
    let cardinality_obstacles: Vec<LabelBox> = layout_edge_cardinalities(state)
        .into_iter()
        .map(|placed| {
            LabelBox::centered(
                FlowPoint::new(placed.center.0, placed.center.1),
                placed.size,
            )
            .inflate(2.0)
        })
        .collect();
    node_obstacles.extend(
        scene
            .trunks
            .iter()
            .map(|trunk| LabelBox::centered(trunk.badge_center, (74.0, 24.0))),
    );
    node_obstacles.extend(
        scene
            .crossing_points
            .iter()
            .map(|&(x, y)| LabelBox::centered(FlowPoint::new(x, y), (20.0, 20.0))),
    );
    let mut placed_rects: Vec<LabelBox> = Vec::new();
    let mut placed: Vec<PlacedEdgeLabel> = Vec::new();
    for resolved in &scene.edges {
        if resolved.temporary || resolved.is_collapsed_trunk {
            continue;
        }
        let Some(edge) = state.edges.iter().find(|edge| edge.id == resolved.edge_id) else {
            continue;
        };
        let route = &resolved.route;
        let samples = route.samples();
        let [start_marker, end_marker] = route.marker_anchors();
        let marker_boxes = [
            LabelBox::centered(
                FlowPoint::new(start_marker.0.0, start_marker.0.1),
                (24.0, 24.0),
            ),
            LabelBox::centered(FlowPoint::new(end_marker.0.0, end_marker.0.1), (24.0, 24.0)),
        ];
        let mut labels: Vec<(EdgeLabelTarget, SharedString, EdgeLabelPlacement, bool)> = Vec::new();
        if let Some(text) = &edge.label
            && !text.trim().is_empty()
        {
            labels.push((
                EdgeLabelTarget::Primary,
                text.clone(),
                edge.label_placement.unwrap_or_default(),
                edge.label_placement.is_some(),
            ));
        }
        for extra in &edge.extra_labels {
            if extra.text.trim().is_empty() {
                continue;
            }
            let pinned = extra.offset_x.abs() > 0.5 || extra.offset_y.abs() > 0.5;
            labels.push((
                EdgeLabelTarget::Extra(extra.id.clone()),
                extra.text.clone(),
                EdgeLabelPlacement {
                    t: extra.t,
                    offset_x: extra.offset_x,
                    offset_y: extra.offset_y,
                },
                pinned,
            ));
        }
        for (target, text, placement, pinned) in labels {
            let w = (text.replace('\n', " ").chars().count() as f32 * 7.2 + 18.0).max(28.0);
            let h = 22.0;
            let Some(desired) =
                route_label_anchor(route, placement.t, placement.offset_x, placement.offset_y)
            else {
                continue;
            };
            let overlaps_any = |center: FlowPoint| -> bool {
                let rect = LabelBox::centered(center, (w, h));
                marker_boxes.iter().any(|b| rect.intersects(*b))
                    || node_obstacles.iter().any(|b| rect.intersects(*b))
                    || cardinality_obstacles.iter().any(|b| rect.intersects(*b))
                    || placed_rects.iter().any(|b| rect.intersects(*b))
            };
            let overlap_area = |center: FlowPoint| -> f32 {
                let rect = LabelBox::centered(center, (w, h));
                let label_overlap: f32 = placed_rects.iter().map(|b| rect.overlap_area(*b)).sum();
                let marker_overlap: f32 = marker_boxes.iter().map(|b| rect.overlap_area(*b)).sum();
                let node_overlap: f32 = node_obstacles.iter().map(|b| rect.overlap_area(*b)).sum();
                let cardinality_overlap: f32 = cardinality_obstacles
                    .iter()
                    .map(|b| rect.overlap_area(*b))
                    .sum();
                label_overlap * 4.0
                    + marker_overlap * 3.0
                    + node_overlap
                    + cardinality_overlap * 4.0
            };
            let normal_at = |t: f32| {
                point_and_normal_along_polyline(samples.as_ref(), t.clamp(0.02, 0.98))
                    .map(|(_, normal)| normal)
                    .unwrap_or((0.0, 1.0))
            };
            let chosen = if pinned {
                let rect = LabelBox::centered(desired, (w, h));
                if !placed_rects.iter().any(|placed| rect.intersects(*placed))
                    && !cardinality_obstacles.iter().any(|b| rect.intersects(*b))
                {
                    desired
                } else {
                    let normal = normal_at(placement.t);
                    let step = h + 6.0;
                    let mut best_center = desired;
                    let mut best_area = overlap_area(desired);
                    for distance in [step, -step, step * 2.0, -step * 2.0] {
                        let candidate = FlowPoint::new(
                            desired.x + normal.0 * distance,
                            desired.y + normal.1 * distance,
                        );
                        let area = overlap_area(candidate);
                        if area < best_area {
                            best_area = area;
                            best_center = candidate;
                        }
                    }
                    best_center
                }
            } else if !overlaps_any(desired) {
                desired
            } else {
                let normal = normal_at(placement.t);
                let mut candidates: Vec<FlowPoint> = Vec::new();
                for distance in [22.0, -22.0, 42.0, -42.0] {
                    candidates.push(FlowPoint::new(
                        desired.x + normal.0 * distance,
                        desired.y + normal.1 * distance,
                    ));
                }
                for tc in [
                    placement.t + 0.12,
                    placement.t - 0.12,
                    placement.t + 0.24,
                    placement.t - 0.24,
                    0.5,
                    0.25,
                    0.75,
                    0.16,
                    0.84,
                ] {
                    let tc = tc.clamp(0.12, 0.88);
                    let Some((point, candidate_normal)) =
                        point_and_normal_along_polyline(samples.as_ref(), tc)
                    else {
                        continue;
                    };
                    let base =
                        FlowPoint::new(point.0 + placement.offset_x, point.1 + placement.offset_y);
                    for distance in [0.0, 22.0, -22.0] {
                        candidates.push(FlowPoint::new(
                            base.x + candidate_normal.0 * distance,
                            base.y + candidate_normal.1 * distance,
                        ));
                    }
                }
                if let Some(clear) = candidates.iter().copied().find(|c| !overlaps_any(*c)) {
                    clear
                } else {
                    let mut best_center = desired;
                    let mut best_area = f32::INFINITY;
                    for candidate in candidates {
                        let area = overlap_area(candidate);
                        if area < best_area {
                            best_area = area;
                            best_center = candidate;
                        }
                    }
                    if best_area.is_finite() {
                        best_center
                    } else {
                        desired
                    }
                }
            };
            placed_rects.push(LabelBox::centered(chosen, (w, h)).inflate(4.0));
            placed.push(PlacedEdgeLabel {
                edge_id: edge.id.clone(),
                target,
                text,
                center: chosen,
                size: (w, h),
                pinned,
                t: placement.t,
            });
        }
    }
    placed
}

/// Compute the world-space bounding box of a visible edge route.
pub fn edge_world_bounds(state: &FlowState, edge: &FlowEdge) -> Option<RouteBounds> {
    if edge.hidden || edge.temporary {
        return None;
    }
    resolved_route_for_edge(state, edge).map(|route| route.bounds())
}

/// Resolve the screen-space endpoints of an edge, using its expanded trunk lane when active.
pub fn resolved_edge_endpoints(
    state: &FlowState,
    edge: &FlowEdge,
) -> Option<((f32, f32), HandlePosition, (f32, f32), HandlePosition)> {
    if let Some(trunk) = trunk_for_edge(state, &edge.id)
        && trunk.expanded
    {
        let geometry = trunks::geometry_for_edge(state, edge)?;
        let slot = trunk.edge_ids.iter().position(|id| *id == edge.id)?;
        let offset = trunks::lane_offset(slot, trunk.edge_ids.len());
        let (source_world, source_side, target_world, target_side) =
            trunks::lane_endpoints_world(state, edge, geometry.perp, offset)?;
        let source_screen = state
            .viewport
            .flow_to_screen(FlowPoint::new(source_world.0, source_world.1));
        let target_screen = state
            .viewport
            .flow_to_screen(FlowPoint::new(target_world.0, target_world.1));
        return Some((source_screen, source_side, target_screen, target_side));
    }
    edge_endpoints(state, edge)
}

fn outside_route(
    state: &FlowState,
    edge: &FlowEdge,
    (start, source_side, end, target_side): Endpoints,
) -> Option<EdgeRoute> {
    let source = state
        .resolved_endpoint_id(&edge.source)
        .and_then(|id| state.get_node(&id))?;
    let target = state
        .resolved_endpoint_id(&edge.target)
        .and_then(|id| state.get_node(&id))?;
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
    let h_route = |a: f32, b: f32| {
        let lane = row_lane();
        vec![start, (a, start.1), (a, lane), (b, lane), (b, end.1), end]
    };
    let v_route = |a: f32, b: f32| {
        let lane = source.position.x.min(target.position.x) - gap;
        vec![start, (start.0, a), (lane, a), (lane, b), (end.0, b), end]
    };
    let points = match (source_side, target_side) {
        (HandlePosition::Right, HandlePosition::Left) if end.0 <= start.0 => h_route(
            (source.position.x + sw).max(start.0) + gap,
            target.position.x.min(end.0) - gap,
        ),
        (HandlePosition::Left, HandlePosition::Right) if end.0 >= start.0 => h_route(
            source.position.x.min(start.0) - gap,
            (target.position.x + tw).max(end.0) + gap,
        ),
        (HandlePosition::Bottom, HandlePosition::Top) if end.1 <= start.1 => v_route(
            (source.position.y + sh).max(start.1) + gap,
            target.position.y.min(end.1) - gap,
        ),
        (HandlePosition::Top, HandlePosition::Bottom) if end.1 >= start.1 => v_route(
            source.position.y.min(start.1) - gap,
            (target.position.y + th).max(end.1) + gap,
        ),
        // Forward-facing and mixed-axis routes keep their requested curve.
        _ => return None,
    };
    Some(EdgeRoute::Polyline(points))
}

fn route_for_edge(state: &FlowState, edge: &FlowEdge) -> Option<EdgeRoute> {
    route_for_edge_ignoring(state, edge, None)
}

fn route_for_edge_ignoring(
    state: &FlowState,
    edge: &FlowEdge,
    ignore_obstacle: Option<&NodeId>,
) -> Option<EdgeRoute> {
    let route = world_route_ignoring(state, edge, ignore_obstacle)?;
    let eff = state.style.effective(edge.sketch);
    let route = if let Some((amplitude_scale, second_ratio)) = eff.edge_sketch_roughness() {
        route.into_sketch_scaled(amplitude_scale, second_ratio)
    } else {
        route
    };
    Some(route.map_points(|(x, y)| state.viewport.flow_to_screen(FlowPoint::new(x, y))))
}

/// Paint all edges for the flow graph, offset by the canvas origin in window coordinates.
/// `anim_phase` is the marching-ants dash offset in pixels for `edge.animated` edges.
pub fn paint_edges(state: &FlowState, origin: (f32, f32), anim_phase: f32, window: &mut Window) {
    let default_edge_ink = state
        .style
        .resolve_canvas(state.paper, 0xf8f8f8, 0xf8f8f8)
        .edge_ink;
    paint_paths(
        state,
        origin,
        anim_phase,
        false,
        None,
        0xf8f8f8,
        default_edge_ink,
        window,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_paths(
    state: &FlowState,
    origin: (f32, f32),
    anim_phase: f32,
    reduced: bool,
    trace: Option<&crate::spotlight::Path>,
    background: u32,
    default_edge_ink: Option<u32>,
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
    let default_edge_color = if let Some(ink) = default_edge_ink {
        ink
    } else if crate::contrast_ratio(0xb1b1b7, background) >= 3.0 {
        0xb1b1b7
    } else if crate::contrast_ratio(0x526176, background) >= 3.0 {
        0x526176
    } else {
        crate::readable_ink(background)
    };
    let selected_edge_color: u32 = 0x3b82f6;
    let scene = resolve_edges(state, None);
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
    let search = &state.search_highlight;
    let search_active = search.is_active();
    let isolated = if search_active {
        None
    } else {
        state.isolated_layer_set()
    };
    let presentation = &state.presentation;
    let presentation_active = !search_active && presentation.active;
    let presentation_animating = presentation_active
        && !reduced
        && !presentation.paused
        && !presentation.journey_edges.is_empty();
    let active_journey_hop = presentation_animating
        .then(|| presentation.active_journey_hop(std::time::Instant::now()))
        .flatten();

    for resolved in &scene.edges {
        if reconnecting_id.is_some_and(|id| resolved.member_ids.contains(id)) {
            continue;
        }

        let route = resolved.route.clone().map_points(|(x, y)| {
            let (sx, sy) = state.viewport.flow_to_screen(FlowPoint::new(x, y));
            (sx + ox, sy + oy)
        });
        let bounds = route.bounds();
        if bounds.max_x < -margin
            || bounds.min_x > win_w + margin
            || bounds.max_y < -margin
            || bounds.min_y > win_h + margin
        {
            continue;
        }

        let traced = trace.is_some_and(|path| {
            resolved
                .member_ids
                .iter()
                .any(|edge_id| path.edges.contains(edge_id))
        });
        let endpoints_selected = |node_id: Option<&NodeId>| {
            node_id
                .and_then(|id| state.get_node(id))
                .is_some_and(|node| node.selected)
        };
        let is_connected_to_selected = traced
            || highlight_mode
                && trace.is_none()
                && (endpoints_selected(resolved.source_node.as_ref())
                    || endpoints_selected(resolved.target_node.as_ref()));
        let base_dimmed =
            (trace.is_some() || highlight_mode) && !is_connected_to_selected && !resolved.selected;
        let is_search_active = search_active
            && resolved
                .member_ids
                .iter()
                .any(|id| search.is_active_edge(id));
        let is_search_match =
            search_active && resolved.member_ids.iter().any(|id| search.matches_edge(id));
        let is_search_dimmed = search_active && !is_search_match;
        let (isolation_dimmed, isolation_soft) = if let Some(ref isolated) = isolated {
            let source_isolated = resolved
                .source_node
                .as_ref()
                .is_some_and(|id| isolated.contains(id));
            let target_isolated = resolved
                .target_node
                .as_ref()
                .is_some_and(|id| isolated.contains(id));
            match (source_isolated, target_isolated) {
                (false, false) => (true, false),
                (true, false) | (false, true) => (false, true),
                (true, true) => (false, false),
            }
        } else {
            (false, false)
        };
        let is_dimmed = base_dimmed || is_search_dimmed || isolation_dimmed;
        let journey_step = presentation_active
            .then(|| {
                resolved
                    .member_ids
                    .iter()
                    .filter_map(|id| presentation.journey_step(id.as_str()))
                    .min()
            })
            .flatten();
        let is_journey = journey_step.is_some();
        let presentation_revealed = !presentation_active
            || !presentation.dim_unrevealed
            || is_journey
            || resolved
                .member_ids
                .iter()
                .any(|id| presentation.revealed_edges.contains(id));
        let presentation_dimmed = presentation_active && !presentation_revealed;
        moving |=
            (resolved.animated || resolved.particle || (is_journey && presentation_animating))
                && bounds.max_x >= ox
                && bounds.min_x <= ox + width
                && bounds.max_y >= oy
                && bounds.min_y <= oy + height;

        let is_hovered = hovered
            .as_ref()
            .is_some_and(|id| resolved.member_ids.contains(id));
        let base_color_rgb = resolved.color.unwrap_or(default_edge_color);
        let mut color_rgb = if resolved.selected || is_hovered {
            selected_edge_color
        } else {
            base_color_rgb
        };
        let base_stroke = resolved.stroke_width * resolved.stroke_scale;
        let mut stroke = base_stroke
            + if resolved.selected || is_hovered {
                1.0
            } else if is_connected_to_selected {
                0.8
            } else {
                0.0
            };
        if is_journey {
            color_rgb = 0x0d9488;
            stroke = base_stroke + 1.6;
        }
        let (version_status, version_focused) = if state.version_diff.active {
            let focused = resolved
                .member_ids
                .iter()
                .any(|id| state.version_diff.focused_edge.as_ref() == Some(id));
            if focused {
                (None, true)
            } else {
                (
                    resolved
                        .member_ids
                        .iter()
                        .find_map(|id| state.version_diff.status_for_edge(id)),
                    false,
                )
            }
        } else {
            (None, false)
        };
        let version_paint: Option<u32> = if version_focused {
            Some(0x06b6d4)
        } else {
            match version_status {
                Some(DiffStatus::Deleted) => Some(0x10b981),
                Some(DiffStatus::Modified) => Some(0xf59e0b),
                _ => None,
            }
        };
        if let Some(paint) = version_paint {
            color_rgb = paint;
            stroke = base_stroke + if version_focused { 2.5 } else { 1.5 };
        }
        let color: Background = if version_paint.is_some() {
            gpui::rgb(color_rgb).into()
        } else if search_active {
            if is_search_active {
                color_rgb = 0x2563eb;
                stroke = base_stroke + 1.5;
                gpui::rgb(color_rgb).into()
            } else if is_search_match {
                color_rgb = 0xd97706;
                stroke = base_stroke + 1.0;
                gpui::rgb(color_rgb).into()
            } else {
                color_rgb = base_color_rgb;
                gpui::rgba((base_color_rgb << 8) | 0x38).into()
            }
        } else if resolved.temporary {
            gpui::rgba((color_rgb << 8) | 0x78).into()
        } else if isolation_dimmed {
            gpui::rgba((color_rgb << 8) | 0x2e).into()
        } else if isolation_soft {
            gpui::rgba((color_rgb << 8) | 0x99).into()
        } else if presentation_dimmed {
            gpui::rgba((base_color_rgb << 8) | 0x22).into()
        } else if is_dimmed {
            let alpha = trace.map_or(0x4d, |p| (255. - 178. * p.strength) as u32);
            gpui::rgba((color_rgb << 8) | alpha).into()
        } else {
            gpui::rgb(color_rgb).into()
        };
        let is_dashed = resolved.dashed || resolved.animated || resolved.temporary || is_journey;
        let phase = if is_journey {
            if presentation_animating {
                anim_phase
            } else {
                0.0
            }
        } else if resolved.animated {
            anim_phase
        } else {
            0.0
        };

        let is_kbd_focused = matches!(
            state.focused_element.as_ref(),
            Some(FocusedElement::Edge(id)) if resolved.member_ids.contains(id)
        );
        // Optional focus / selection halo behind focused, selected, or connected-path edges
        let (halo_color, halo_width): (Option<Background>, f32) = if version_focused {
            (Some(gpui::rgba(0x06b6d488).into()), stroke + 10.0)
        } else if version_status == Some(DiffStatus::Deleted) {
            (Some(gpui::rgba(0x10b98166).into()), stroke + 8.0)
        } else if version_status == Some(DiffStatus::Modified) {
            (Some(gpui::rgba(0xf59e0b66).into()), stroke + 8.0)
        } else if is_journey {
            (Some(gpui::rgba(0x0d948842).into()), stroke + 8.0)
        } else if search_active {
            if is_search_active {
                (Some(gpui::rgba(0x2563eb4d).into()), stroke + 8.0)
            } else if is_search_match {
                (Some(gpui::rgba(0xf59e0b40).into()), stroke + 6.0)
            } else {
                (None, stroke + 6.0)
            }
        } else if isolation_dimmed {
            (None, stroke + 6.0)
        } else if is_kbd_focused {
            (Some(gpui::rgba(0xf59e0b66).into()), stroke + 6.0)
        } else if resolved.selected || is_hovered {
            (
                Some(gpui::rgba((color_rgb << 8) | 0x38).into()),
                stroke + 6.0,
            )
        } else if is_connected_to_selected {
            (
                Some(gpui::rgba((color_rgb << 8) | 0x2c).into()),
                stroke + 6.0,
            )
        } else {
            (None, stroke + 6.0)
        };

        if let Some(halo) = halo_color {
            route.paint_halo(halo_width, &halo, window);
        }
        if is_dashed {
            route.paint_dashed(stroke, phase, &color, window);
        } else {
            route.paint(stroke, &color, window);
        }
        if let Some((active_hop, hop_t)) = active_journey_hop
            && journey_step == Some(active_hop)
        {
            let samples = route.samples();
            if let Some(position) = point_along_polyline(&samples, hop_t) {
                paint_journey_pulse(position, window);
            }
        }
        if resolved.particle && !is_dimmed && !presentation_dimmed {
            let samples = route.samples();
            paint_edge_particle(&samples, anim_phase, color_rgb, window);
        }
        let [(start, next), (end, previous)] = route.marker_anchors();
        for (marker, (x, y), (inner_x, inner_y)) in [
            (resolved.marker_start, start, next),
            (resolved.marker_end, end, previous),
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
    if presentation_animating {
        moving = true;
    }
    moving
}

fn paint_journey_pulse(position: (f32, f32), window: &mut Window) {
    let paint_circle = |r: f32, color: gpui::Rgba, w: &mut Window| {
        w.paint_quad(gpui::PaintQuad {
            bounds: gpui::Bounds::new(
                Point::new(px(position.0 - r), px(position.1 - r)),
                gpui::Size::new(px(r * 2.0), px(r * 2.0)),
            ),
            corner_radii: gpui::Corners::all(px(r)),
            background: color.into(),
            border_widths: gpui::Edges::all(px(0.0)),
            border_color: gpui::transparent_black(),
            border_style: gpui::BorderStyle::default(),
        });
    };
    paint_circle(10.0, gpui::rgba(0x0d948855), window);
    paint_circle(6.0, gpui::rgba(0x14b8a6ff), window);
    paint_circle(3.2, gpui::rgba(0xffffffff), window);
}

fn paint_edge_particle(
    polyline: &[(f32, f32)],
    anim_phase: f32,
    color_rgb: u32,
    window: &mut Window,
) {
    let t = ((anim_phase / 120.0) % 1.0 + 1.0) % 1.0;
    let Some(pos) = point_along_polyline(polyline, t) else {
        return;
    };

    let paint_circle =
        |r: f32, bg: Background, border_w: f32, border: gpui::Hsla, w: &mut Window| {
            w.paint_quad(gpui::PaintQuad {
                bounds: gpui::Bounds::new(
                    Point::new(px(pos.0 - r), px(pos.1 - r)),
                    gpui::Size::new(px(r * 2.0), px(r * 2.0)),
                ),
                corner_radii: gpui::Corners::all(px(r)),
                background: bg,
                border_widths: gpui::Edges::all(px(border_w)),
                border_color: border,
                border_style: gpui::BorderStyle::default(),
            });
        };
    paint_circle(
        7.5,
        gpui::rgba((color_rgb << 8) | 0x4c).into(),
        0.0,
        gpui::transparent_black(),
        window,
    );
    paint_circle(
        3.8,
        gpui::rgb(0xffffff).into(),
        1.5,
        gpui::rgb(color_rgb).into(),
        window,
    );
}

pub(crate) fn sample_cubic_bezier(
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
pub(crate) fn paint_dashed_polyline(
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

    let paint_poly = |mut builder: PathBuilder, pts: &[(f32, f32)], w: &mut Window| {
        builder.move_to(Point::new(px(pts[0].0), px(pts[0].1)));
        for &(x, y) in &pts[1..] {
            builder.line_to(Point::new(px(x), px(y)));
        }
        if let Ok(path) = builder.build() {
            w.paint_path(path, color);
        }
    };

    match marker {
        MarkerType::None => {}
        MarkerType::ArrowClosed | MarkerType::ArrowOpen => {
            let (bx, by) = (tip_x - ux * size, tip_y - uy * size);
            let p1 = (bx + perp_x * half_w, by + perp_y * half_w);
            let p2 = (bx - perp_x * half_w, by - perp_y * half_w);
            if marker == MarkerType::ArrowClosed {
                paint_poly(
                    PathBuilder::fill(),
                    &[(tip_x, tip_y), p1, p2, (tip_x, tip_y)],
                    window,
                );
            } else {
                paint_poly(
                    PathBuilder::stroke(px(stroke.max(1.75))),
                    &[p1, (tip_x, tip_y), p2],
                    window,
                );
            }
        }
        MarkerType::Diamond => {
            let (mx, my) = (tip_x - ux * (size * 0.6), tip_y - uy * (size * 0.6));
            let back = (tip_x - ux * (size * 1.2), tip_y - uy * (size * 1.2));
            let w = half_w * 0.85;
            let left = (mx + perp_x * w, my + perp_y * w);
            let right = (mx - perp_x * w, my - perp_y * w);
            paint_poly(
                PathBuilder::fill(),
                &[(tip_x, tip_y), left, back, right, (tip_x, tip_y)],
                window,
            );
        }
    }
}

/// Compute the label position (midpoint) for an edge.
pub fn compute_edge_label_position(state: &FlowState, edge: &FlowEdge) -> Option<(f32, f32)> {
    let route = resolved_route_for_edge(state, edge)?;
    let (x, y) = route.label_position();
    Some(state.viewport.flow_to_screen(FlowPoint::new(x, y)))
}

/// Find an unobstructed, centered label rectangle along the actual route.
#[allow(dead_code)]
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
    hit_test_edges_ignoring(state, mx, my, threshold, None)
}

/// Pick the nearest screen-space route while temporarily ignoring one node as
/// an obstacle (used while dragging a card over an existing connector).
pub fn hit_test_edges_ignoring(
    state: &FlowState,
    mx: f32,
    my: f32,
    threshold: f32,
    ignore_obstacle: Option<&NodeId>,
) -> Option<EdgeId> {
    let reconnecting_id = state
        .connecting
        .as_ref()
        .and_then(|draft| draft.reconnecting_edge.as_ref());

    let mut best = threshold;
    let mut picked = None;
    let scene = resolve_edges(state, ignore_obstacle);
    for resolved in &scene.edges {
        if reconnecting_id.is_some_and(|id| resolved.member_ids.contains(id)) {
            continue;
        }
        let route = resolved
            .route
            .clone()
            .map_points(|(x, y)| state.viewport.flow_to_screen(FlowPoint::new(x, y)));
        let bounds = route.bounds();
        if mx < bounds.min_x - threshold
            || mx > bounds.max_x + threshold
            || my < bounds.min_y - threshold
            || my > bounds.max_y + threshold
        {
            continue;
        }
        let distance = route.distance_to_point(mx, my);
        if distance <= best {
            best = distance;
            picked = Some(resolved.edge_id.clone());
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

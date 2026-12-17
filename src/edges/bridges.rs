use crate::store::FlowState;
use crate::types::*;

use super::{EdgeRoute, ResolvedEdge, RoutePoint};

pub const BRIDGE_RADIUS: f32 = 6.5;
pub(crate) const MIN_ENDPOINT_CLEARANCE: f32 = 16.0;
pub(crate) const MIN_VERTEX_CLEARANCE: f32 = 8.0;
pub(crate) const MIN_CROSSING_SIN: f32 = 0.31;
pub(crate) const MIN_BRIDGE_SPACING: f32 = 16.0;
pub(crate) const ARC_STEPS: usize = 8;
const SHARED_NODE_CLEARANCE: f32 = 24.0;
const MIN_BRIDGE_SEGMENT_LEN: f32 = 2.0 * BRIDGE_RADIUS + 4.0;

#[derive(Clone, Copy)]
struct Candidate {
    segment: usize,
    distance: f32,
    point: RoutePoint,
}

fn route_polyline(route: &EdgeRoute) -> Option<Vec<RoutePoint>> {
    match route {
        EdgeRoute::Cubic(_) => Some(route.samples().into_owned()),
        EdgeRoute::Polyline(points) if points.len() >= 2 => Some(points.clone()),
        EdgeRoute::Polyline(_) | EdgeRoute::Sketch { .. } => None,
    }
}

fn cumulative_lengths(points: &[RoutePoint]) -> (Vec<f32>, f32) {
    let mut cumulative = Vec::with_capacity(points.len());
    let mut total = 0.0;
    cumulative.push(0.0);
    for segment in points.windows(2) {
        total += (segment[1].0 - segment[0].0).hypot(segment[1].1 - segment[0].1);
        cumulative.push(total);
    }
    (cumulative, total)
}

fn segment_intersection(
    a0: RoutePoint,
    a1: RoutePoint,
    b0: RoutePoint,
    b1: RoutePoint,
) -> Option<(RoutePoint, f32, f32)> {
    let rx = a1.0 - a0.0;
    let ry = a1.1 - a0.1;
    let sx = b1.0 - b0.0;
    let sy = b1.1 - b0.1;
    let len_r = rx.hypot(ry);
    let len_s = sx.hypot(sy);
    if len_r < 1e-4 || len_s < 1e-4 {
        return None;
    }
    let denom = rx * sy - ry * sx;
    let sin_angle = denom.abs() / (len_r * len_s);
    if sin_angle < MIN_CROSSING_SIN {
        return None;
    }
    let qpx = b0.0 - a0.0;
    let qpy = b0.1 - a0.1;
    let t = (qpx * sy - qpy * sx) / denom;
    let u = (qpx * ry - qpy * rx) / denom;
    if !(1e-6 < t && t < 1.0 - 1e-6 && 1e-6 < u && u < 1.0 - 1e-6) {
        return None;
    }
    let point = (a0.0 + rx * t, a0.1 + ry * t);
    Some((point, t, u))
}

fn node_distance(node: &FlowNode, point: RoutePoint) -> f32 {
    let (width, height) = node.dimensions();
    let nearest_x = point.0.clamp(node.position.x, node.position.x + width);
    let nearest_y = point.1.clamp(node.position.y, node.position.y + height);
    (point.0 - nearest_x).hypot(point.1 - nearest_y)
}

fn rejects_near_shared_node(
    state: &FlowState,
    first: &ResolvedEdge,
    second: &ResolvedEdge,
    point: RoutePoint,
) -> bool {
    for first_node in [&first.source_node, &first.target_node]
        .into_iter()
        .flatten()
    {
        for second_node in [&second.source_node, &second.target_node]
            .into_iter()
            .flatten()
        {
            if first_node != second_node {
                continue;
            }
            if state
                .get_node(first_node)
                .is_some_and(|node| node_distance(node, point) < SHARED_NODE_CLEARANCE)
            {
                return true;
            }
        }
    }
    false
}

fn is_horizontal_segment(start: RoutePoint, end: RoutePoint) -> bool {
    let dx = (end.0 - start.0).abs();
    let dy = (end.1 - start.1).abs();
    dy <= dx * 0.25
}

fn is_vertical_segment(start: RoutePoint, end: RoutePoint) -> bool {
    let dx = (end.0 - start.0).abs();
    let dy = (end.1 - start.1).abs();
    dx <= dy * 0.25
}

fn arch_normal(tx: f32, ty: f32) -> RoutePoint {
    let n1 = (-ty, tx);
    let n2 = (ty, -tx);
    if tx.abs() >= ty.abs() {
        if n1.1 < 0.0 {
            n1
        } else if n2.1 < 0.0 {
            n2
        } else {
            n1
        }
    } else if n1.0 > 0.0 {
        n1
    } else if n2.0 > 0.0 {
        n2
    } else {
        n1
    }
}

fn push_distinct(points: &mut Vec<RoutePoint>, point: RoutePoint) {
    if points
        .last()
        .is_none_or(|last| (last.0 - point.0).hypot(last.1 - point.1) > 1e-4)
    {
        points.push(point);
    }
}

pub(crate) fn inject_bridges(state: &FlowState, edges: &mut [ResolvedEdge]) {
    let polylines: Vec<Option<Vec<RoutePoint>>> = edges
        .iter()
        .map(|edge| route_polyline(&edge.route))
        .collect();
    let lengths: Vec<(Vec<f32>, f32)> = polylines
        .iter()
        .map(|polyline| {
            polyline
                .as_deref()
                .map(cumulative_lengths)
                .unwrap_or_else(|| (Vec::new(), 0.0))
        })
        .collect();
    let mut candidates: Vec<Vec<Candidate>> = vec![Vec::new(); edges.len()];
    for i in 0..edges.len() {
        let Some(poly_i) = polylines[i].as_deref() else {
            continue;
        };
        for j in i + 1..edges.len() {
            let Some(poly_j) = polylines[j].as_deref() else {
                continue;
            };
            if let (Some(first_trunk), Some(second_trunk)) =
                (&edges[i].trunk_id, &edges[j].trunk_id)
                && first_trunk == second_trunk
            {
                continue;
            }
            for (segment_i, pair_i) in poly_i.windows(2).enumerate() {
                for (segment_j, pair_j) in poly_j.windows(2).enumerate() {
                    let Some((point, t, u)) =
                        segment_intersection(pair_i[0], pair_i[1], pair_j[0], pair_j[1])
                    else {
                        continue;
                    };
                    let seg_len_i = (pair_i[1].0 - pair_i[0].0).hypot(pair_i[1].1 - pair_i[0].1);
                    let seg_len_j = (pair_j[1].0 - pair_j[0].0).hypot(pair_j[1].1 - pair_j[0].1);
                    let arc_i = lengths[i].0[segment_i] + t * seg_len_i;
                    let arc_j = lengths[j].0[segment_j] + u * seg_len_j;
                    if arc_i < MIN_ENDPOINT_CLEARANCE
                        || lengths[i].1 - arc_i < MIN_ENDPOINT_CLEARANCE
                        || arc_j < MIN_ENDPOINT_CLEARANCE
                        || lengths[j].1 - arc_j < MIN_ENDPOINT_CLEARANCE
                    {
                        continue;
                    }
                    if rejects_near_shared_node(state, &edges[i], &edges[j], point) {
                        continue;
                    }
                    let winner_i = is_horizontal_segment(pair_i[0], pair_i[1])
                        && is_vertical_segment(pair_j[0], pair_j[1]);
                    if winner_i {
                        candidates[i].push(Candidate {
                            segment: segment_i,
                            distance: t * seg_len_i,
                            point,
                        });
                    } else {
                        candidates[j].push(Candidate {
                            segment: segment_j,
                            distance: u * seg_len_j,
                            point,
                        });
                    }
                }
            }
        }
    }

    for (index, edge) in edges.iter_mut().enumerate() {
        if candidates[index].is_empty() {
            continue;
        }
        let Some(polyline) = polylines[index].as_deref() else {
            continue;
        };
        let segment_count = polyline.len().saturating_sub(1);
        let mut per_segment: Vec<Vec<Candidate>> = vec![Vec::new(); segment_count];
        for candidate in &candidates[index] {
            if candidate.segment < segment_count {
                per_segment[candidate.segment].push(*candidate);
            }
        }
        let mut accepted: Vec<Vec<(f32, RoutePoint)>> = vec![Vec::new(); segment_count];
        let mut crossing_points = Vec::new();
        for (segment_index, list) in per_segment.iter_mut().enumerate() {
            let start = polyline[segment_index];
            let end = polyline[segment_index + 1];
            let segment_len = (end.0 - start.0).hypot(end.1 - start.1);
            if segment_len < MIN_BRIDGE_SEGMENT_LEN {
                continue;
            }
            list.sort_by(|a, b| a.distance.total_cmp(&b.distance));
            let mut previous: Option<f32> = None;
            for candidate in list.iter() {
                let distance = candidate.distance;
                if distance < MIN_VERTEX_CLEARANCE || distance > segment_len - MIN_VERTEX_CLEARANCE
                {
                    continue;
                }
                if previous.is_some_and(|last| distance - last < MIN_BRIDGE_SPACING) {
                    continue;
                }
                previous = Some(distance);
                accepted[segment_index].push((distance, candidate.point));
                crossing_points.push(candidate.point);
            }
        }
        if crossing_points.is_empty() {
            continue;
        }
        let mut points = Vec::with_capacity(polyline.len() + crossing_points.len() * ARC_STEPS);
        points.push(polyline[0]);
        for segment_index in 0..segment_count {
            let start = polyline[segment_index];
            let end = polyline[segment_index + 1];
            let dx = end.0 - start.0;
            let dy = end.1 - start.1;
            let len = dx.hypot(dy);
            if len > 1e-4 {
                let tx = dx / len;
                let ty = dy / len;
                let normal = arch_normal(tx, ty);
                for &(_, crossing) in &accepted[segment_index] {
                    let cross_x = crossing.0;
                    let cross_y = crossing.1;
                    push_distinct(
                        &mut points,
                        (cross_x - tx * BRIDGE_RADIUS, cross_y - ty * BRIDGE_RADIUS),
                    );
                    for step in 1..ARC_STEPS {
                        let angle = std::f32::consts::PI * step as f32 / ARC_STEPS as f32;
                        let along = -angle.cos() * BRIDGE_RADIUS;
                        let lift = angle.sin() * BRIDGE_RADIUS;
                        points.push((
                            cross_x + tx * along + normal.0 * lift,
                            cross_y + ty * along + normal.1 * lift,
                        ));
                    }
                    points.push((cross_x + tx * BRIDGE_RADIUS, cross_y + ty * BRIDGE_RADIUS));
                }
            }
            push_distinct(&mut points, end);
        }
        edge.route = EdgeRoute::Polyline(points);
        edge.bridge_count = crossing_points.len();
        edge.crossing_points = crossing_points;
    }
}

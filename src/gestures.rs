//! Pointer-gesture recognition over sampled flow-space strokes.

use serde::{Deserialize, Serialize};

use crate::edges::world_route;
use crate::store::FlowState;
use crate::types::{AlignAction, EdgeId, FlowNode, FlowPoint, NodeId};

/// A recognized pointer gesture and its resolved targets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum GestureMatch {
    ScratchDelete {
        node_ids: Vec<NodeId>,
        edge_ids: Vec<EdgeId>,
    },
    LassoSelect {
        node_ids: Vec<NodeId>,
    },
    AlignLine {
        node_ids: Vec<NodeId>,
        action: AlignAction,
        guide_start: FlowPoint,
        guide_end: FlowPoint,
        target_coord: f32,
    },
}

/// Recognize an optional drawing gesture from a sampled flow-space stroke.
/// Barely-recognized gestures on the background never match.
pub fn recognize_gesture(
    state: &FlowState,
    samples: &[FlowPoint],
    zoom: f32,
) -> Option<GestureMatch> {
    if samples.len() < 6
        || !zoom.is_finite()
        || samples.iter().any(|p| !p.x.is_finite() || !p.y.is_finite())
    {
        return None;
    }
    let z = zoom.max(0.25);
    recognize_scratch_delete(state, samples, z)
        .or_else(|| recognize_align_line(state, samples, z))
        .or_else(|| recognize_lasso_select(state, samples, z))
}

fn is_gesture_node(node: &FlowNode) -> bool {
    !node.hidden && !node.user_hidden && (node.z_index >= 0 || node.collapsed)
}

fn dist(a: FlowPoint, b: FlowPoint) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn path_length(samples: &[FlowPoint]) -> f32 {
    samples.windows(2).map(|w| dist(w[0], w[1])).sum()
}

struct Bounds {
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

impl Bounds {
    fn of(samples: &[FlowPoint]) -> Option<Self> {
        let first = *samples.first()?;
        let mut bounds = Self {
            min_x: first.x,
            min_y: first.y,
            max_x: first.x,
            max_y: first.y,
        };
        for point in &samples[1..] {
            bounds.min_x = bounds.min_x.min(point.x);
            bounds.min_y = bounds.min_y.min(point.y);
            bounds.max_x = bounds.max_x.max(point.x);
            bounds.max_y = bounds.max_y.max(point.y);
        }
        Some(bounds)
    }

    fn contains(&self, point: FlowPoint, inflate: f32) -> bool {
        point.x >= self.min_x - inflate
            && point.x <= self.max_x + inflate
            && point.y >= self.min_y - inflate
            && point.y <= self.max_y + inflate
    }
}

fn point_segment_distance(p: FlowPoint, a: FlowPoint, b: FlowPoint) -> f32 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= f32::EPSILON {
        return dist(p, a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    let closest = FlowPoint::new(a.x + dx * t, a.y + dy * t);
    dist(p, closest)
}

fn cross(a: FlowPoint, b: FlowPoint, c: FlowPoint) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn segments_intersect(a: FlowPoint, b: FlowPoint, c: FlowPoint, d: FlowPoint) -> bool {
    let d1 = cross(c, d, a);
    let d2 = cross(c, d, b);
    let d3 = cross(a, b, c);
    let d4 = cross(a, b, d);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn segment_intersects_rect(
    a: FlowPoint,
    b: FlowPoint,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> bool {
    if a.x >= min_x && a.x <= max_x && a.y >= min_y && a.y <= max_y {
        return true;
    }
    if b.x >= min_x && b.x <= max_x && b.y >= min_y && b.y <= max_y {
        return true;
    }
    let corners = [
        FlowPoint::new(min_x, min_y),
        FlowPoint::new(max_x, min_y),
        FlowPoint::new(max_x, max_y),
        FlowPoint::new(min_x, max_y),
    ];
    (0..4).any(|i| segments_intersect(a, b, corners[i], corners[(i + 1) % 4]))
}

fn point_in_polygon(p: FlowPoint, polygon: &[FlowPoint]) -> bool {
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = polygon[i];
        let b = polygon[j];
        let crosses =
            (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x;
        if crosses {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn node_center(node: &FlowNode) -> FlowPoint {
    let (w, h) = node.dimensions();
    FlowPoint::new(node.position.x + w * 0.5, node.position.y + h * 0.5)
}

fn node_bounds(node: &FlowNode) -> Bounds {
    let (w, h) = node.dimensions();
    Bounds {
        min_x: node.position.x,
        min_y: node.position.y,
        max_x: node.position.x + w,
        max_y: node.position.y + h,
    }
}

fn edge_polyline(state: &FlowState, edge: &crate::types::FlowEdge) -> Vec<(f32, f32)> {
    if let Some(route) = world_route(state, edge) {
        let samples = route.samples();
        if samples.len() >= 2 {
            return samples.into_owned();
        }
    }
    let mut points = Vec::new();
    if let Some(node) = state.get_node(&edge.source) {
        let center = node_center(node);
        points.push((center.x, center.y));
    }
    points.extend(edge.waypoints.iter().map(|p| (p.x, p.y)));
    if let Some(node) = state.get_node(&edge.target) {
        let center = node_center(node);
        points.push((center.x, center.y));
    }
    points
}

fn polyline_distance(p: FlowPoint, points: &[(f32, f32)]) -> f32 {
    points
        .windows(2)
        .map(|segment| {
            point_segment_distance(
                p,
                FlowPoint::new(segment[0].0, segment[0].1),
                FlowPoint::new(segment[1].0, segment[1].1),
            )
        })
        .fold(f32::INFINITY, f32::min)
}

fn recognize_scratch_delete(
    state: &FlowState,
    samples: &[FlowPoint],
    z: f32,
) -> Option<GestureMatch> {
    let step = 6.0 / z;
    let mut dirs: Vec<(f32, f32)> = Vec::new();
    let mut anchor = samples[0];
    let mut accumulator = 0.0;
    for pair in samples.windows(2) {
        accumulator += dist(pair[0], pair[1]);
        let point = pair[1];
        if accumulator >= step {
            let dx = point.x - anchor.x;
            let dy = point.y - anchor.y;
            let len = dx.hypot(dy);
            if len > f32::EPSILON {
                dirs.push((dx / len, dy / len));
            }
            anchor = point;
            accumulator = 0.0;
        }
    }
    let reversals = dirs
        .windows(2)
        .filter(|pair| pair[0].0 * pair[1].0 + pair[0].1 * pair[1].1 < -0.35)
        .count();
    let total_len = path_length(samples);
    let bounds = Bounds::of(samples)?;
    let diagonal = (bounds.max_x - bounds.min_x).hypot(bounds.max_y - bounds.min_y);
    if reversals < 3 || total_len < 60.0 / z || diagonal < 14.0 / z || total_len < diagonal * 2.1 {
        return None;
    }

    let node_inflate = 6.0 / z;
    let mut node_ids: Vec<NodeId> = Vec::new();
    for node in &state.nodes {
        if !is_gesture_node(node) || node.locked || !node.deletable {
            continue;
        }
        let nb = node_bounds(node);
        let node_hits = samples
            .iter()
            .filter(|&&p| nb.contains(p, node_inflate))
            .count()
            >= 2;
        let segment_hits = samples
            .windows(2)
            .filter(|pair| {
                segment_intersects_rect(
                    pair[0],
                    pair[1],
                    nb.min_x - node_inflate,
                    nb.min_y - node_inflate,
                    nb.max_x + node_inflate,
                    nb.max_y + node_inflate,
                )
            })
            .count()
            >= 2;
        if node_hits || segment_hits {
            node_ids.push(node.id.clone());
        }
    }

    let edge_distance = 12.0 / z;
    let mut edge_ids: Vec<EdgeId> = Vec::new();
    for edge in &state.edges {
        if edge.hidden || !edge.deletable {
            continue;
        }
        if node_ids.contains(&edge.source) || node_ids.contains(&edge.target) {
            continue;
        }
        let polyline = edge_polyline(state, edge);
        if polyline.len() < 2 {
            continue;
        }
        let near_samples = samples
            .iter()
            .filter(|&&p| polyline_distance(p, &polyline) <= edge_distance)
            .count();
        if near_samples >= 2 {
            edge_ids.push(edge.id.clone());
        }
    }

    if node_ids.is_empty() && edge_ids.is_empty() {
        None
    } else {
        Some(GestureMatch::ScratchDelete { node_ids, edge_ids })
    }
}

fn recognize_align_line(state: &FlowState, samples: &[FlowPoint], z: f32) -> Option<GestureMatch> {
    let first = samples[0];
    let last = *samples.last()?;
    let chord = dist(first, last);
    let total_len = path_length(samples);
    if chord < 80.0 / z || total_len / chord > 1.22 {
        return None;
    }
    let max_deviation = (18.0 / z).max(chord * 0.12);
    if samples
        .iter()
        .any(|&p| point_segment_distance(p, first, last) > max_deviation)
    {
        return None;
    }
    let dx = (last.x - first.x).abs();
    let dy = (last.y - first.y).abs();
    let horizontal = dy <= dx * 0.325;
    let vertical = dx <= dy * 0.325;
    if !horizontal && !vertical {
        return None;
    }

    let mut targets: Vec<&FlowNode> = Vec::new();
    for node in &state.nodes {
        if !is_gesture_node(node)
            || node.locked
            || !node.draggable
            || !node.stroke_points.is_empty()
        {
            continue;
        }
        let nb = node_bounds(node);
        if segment_intersects_rect(
            first,
            last,
            nb.min_x - 10.0,
            nb.min_y - 10.0,
            nb.max_x + 10.0,
            nb.max_y + 10.0,
        ) {
            targets.push(node);
        }
    }
    if targets.len() < 2 {
        return None;
    }
    let node_ids: Vec<NodeId> = targets.iter().map(|node| node.id.clone()).collect();
    let min_x = targets
        .iter()
        .map(|node| node.position.x)
        .fold(f32::INFINITY, f32::min);
    let max_right = targets
        .iter()
        .map(|node| node.position.x + node.dimensions().0)
        .fold(f32::NEG_INFINITY, f32::max);
    let min_y = targets
        .iter()
        .map(|node| node.position.y)
        .fold(f32::INFINITY, f32::min);
    let max_bottom = targets
        .iter()
        .map(|node| node.position.y + node.dimensions().1)
        .fold(f32::NEG_INFINITY, f32::max);

    if horizontal {
        let target_coord = (min_y + max_bottom) * 0.5;
        Some(GestureMatch::AlignLine {
            node_ids,
            action: AlignAction::MiddleY,
            guide_start: FlowPoint::new(min_x - 20.0, target_coord),
            guide_end: FlowPoint::new(max_right + 20.0, target_coord),
            target_coord,
        })
    } else {
        let target_coord = (min_x + max_right) * 0.5;
        Some(GestureMatch::AlignLine {
            node_ids,
            action: AlignAction::CenterX,
            guide_start: FlowPoint::new(target_coord, min_y - 20.0),
            guide_end: FlowPoint::new(target_coord, max_bottom + 20.0),
            target_coord,
        })
    }
}

fn recognize_lasso_select(
    state: &FlowState,
    samples: &[FlowPoint],
    z: f32,
) -> Option<GestureMatch> {
    let bounds = Bounds::of(samples)?;
    let width = bounds.max_x - bounds.min_x;
    let height = bounds.max_y - bounds.min_y;
    let diagonal = width.hypot(height);
    let total_len = path_length(samples);
    let close_dist = dist(samples[0], *samples.last()?);
    if width < 28.0 / z
        || height < 28.0 / z
        || total_len < 120.0 / z
        || close_dist > (52.0 / z).max(diagonal * 0.35)
    {
        return None;
    }
    let mut area = 0.0;
    for i in 0..samples.len() {
        let a = samples[i];
        let b = samples[(i + 1) % samples.len()];
        area += a.x * b.y - b.x * a.y;
    }
    if area.abs() * 0.5 < width * height * 0.16 {
        return None;
    }
    let node_ids: Vec<NodeId> = state
        .nodes
        .iter()
        .filter(|node| is_gesture_node(node) && node.selectable)
        .filter(|node| point_in_polygon(node_center(node), samples))
        .map(|node| node.id.clone())
        .collect();
    if node_ids.is_empty() {
        None
    } else {
        Some(GestureMatch::LassoSelect { node_ids })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::FlowState;
    use crate::types::{AlignAction, EdgeId, FlowEdge, FlowNode, FlowPoint, NodeId};

    fn zigzag(min_x: f32, max_x: f32, ys: &[f32]) -> Vec<FlowPoint> {
        let mut points = Vec::new();
        let steps = 24;
        for (i, &y) in ys.iter().enumerate() {
            let (from, to) = if i % 2 == 0 {
                (min_x, max_x)
            } else {
                (max_x, min_x)
            };
            for s in 0..=steps {
                if i > 0 && s == 0 {
                    continue;
                }
                let t = s as f32 / steps as f32;
                points.push(FlowPoint::new(from + (to - from) * t, y));
            }
        }
        points
    }

    fn line_samples(start: FlowPoint, end: FlowPoint, count: usize) -> Vec<FlowPoint> {
        (0..=count)
            .map(|i| {
                let t = i as f32 / count as f32;
                FlowPoint::new(
                    start.x + (end.x - start.x) * t,
                    start.y + (end.y - start.y) * t,
                )
            })
            .collect()
    }

    fn loop_samples(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Vec<FlowPoint> {
        let corners = [
            FlowPoint::new(min_x, min_y),
            FlowPoint::new(max_x, min_y),
            FlowPoint::new(max_x, max_y),
            FlowPoint::new(min_x, max_y),
            FlowPoint::new(min_x, min_y),
        ];
        let steps = 20;
        let mut points = Vec::new();
        for i in 0..4 {
            let a = corners[i];
            let b = corners[i + 1];
            for s in 0..steps {
                let t = s as f32 / steps as f32;
                points.push(FlowPoint::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
            }
        }
        points
    }

    fn two_nodes() -> Vec<FlowNode> {
        vec![
            FlowNode::new("a", 0.0, 0.0).size(100.0, 50.0),
            FlowNode::new("b", 200.0, 20.0).size(100.0, 50.0),
        ]
    }

    #[test]
    fn scratch_delete_matches_nodes_and_ignores_locked_and_backdrops() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("target", 0.0, 0.0).size(100.0, 50.0),
                FlowNode::new("locked", 150.0, 0.0)
                    .size(100.0, 50.0)
                    .locked(true),
                FlowNode::new("backdrop", -50.0, -50.0)
                    .size(400.0, 200.0)
                    .z_index(-1),
            ],
            vec![],
        );
        let stroke = zigzag(
            -10.0,
            270.0,
            &[10.0, 14.0, 18.0, 22.0, 26.0, 30.0, 34.0, 38.0, 42.0, 46.0],
        );
        let matched = recognize_gesture(&state, &stroke, 1.0).unwrap();
        assert_eq!(
            matched,
            GestureMatch::ScratchDelete {
                node_ids: vec![NodeId::from("target")],
                edge_ids: vec![],
            }
        );

        // Only a locked node and an expanded backdrop under the scribble: no match.
        state.nodes.retain(|node| node.id != "target");
        assert!(recognize_gesture(&state, &stroke, 1.0).is_none());
    }

    #[test]
    fn scratch_delete_matches_edges_and_rejects_empty_or_single_turn_strokes() {
        let state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(80.0, 40.0),
                FlowNode::new("b", 200.0, 0.0).size(80.0, 40.0),
            ],
            vec![FlowEdge::new("e", "a", "b").edge_type(crate::types::EdgeType::Straight)],
        );
        let stroke = zigzag(100.0, 180.0, &[10.0, 14.0, 18.0, 22.0, 26.0, 30.0]);
        assert_eq!(
            recognize_gesture(&state, &stroke, 1.0),
            Some(GestureMatch::ScratchDelete {
                node_ids: vec![],
                edge_ids: vec![EdgeId::from("e")],
            })
        );

        // Scribble on empty canvas does not match.
        let blank = FlowState::new(vec![], vec![]);
        assert!(recognize_gesture(&blank, &stroke, 1.0).is_none());

        // Single-turn V over a node is not a scratch delete.
        let v = line_samples(FlowPoint::new(0.0, 0.0), FlowPoint::new(80.0, 80.0), 6)
            .into_iter()
            .chain(
                line_samples(FlowPoint::new(80.0, 80.0), FlowPoint::new(160.0, 0.0), 6)
                    .into_iter()
                    .skip(1),
            )
            .collect::<Vec<_>>();
        let node_state = FlowState::new(
            vec![FlowNode::new("n", 0.0, 0.0).size(160.0, 100.0)],
            vec![],
        );
        assert!(recognize_gesture(&node_state, &v, 1.0).is_none());
    }

    #[test]
    fn align_line_matches_horizontal_and_vertical_across_two_shapes() {
        let state = FlowState::new(two_nodes(), vec![]);
        let horizontal = line_samples(FlowPoint::new(-20.0, 30.0), FlowPoint::new(330.0, 30.0), 12);
        let matched = recognize_gesture(&state, &horizontal, 1.0).unwrap();
        assert_eq!(
            matched,
            GestureMatch::AlignLine {
                node_ids: vec![NodeId::from("a"), NodeId::from("b")],
                action: AlignAction::MiddleY,
                guide_start: FlowPoint::new(-20.0, 35.0),
                guide_end: FlowPoint::new(320.0, 35.0),
                target_coord: 35.0,
            }
        );

        let vertical_state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(60.0, 50.0),
                FlowNode::new("b", 40.0, 100.0).size(60.0, 50.0),
            ],
            vec![],
        );
        let vertical = line_samples(FlowPoint::new(65.0, -20.0), FlowPoint::new(65.0, 180.0), 12);
        let matched = recognize_gesture(&vertical_state, &vertical, 1.0).unwrap();
        assert_eq!(
            matched,
            GestureMatch::AlignLine {
                node_ids: vec![NodeId::from("a"), NodeId::from("b")],
                action: AlignAction::CenterX,
                guide_start: FlowPoint::new(50.0, -20.0),
                guide_end: FlowPoint::new(50.0, 170.0),
                target_coord: 50.0,
            }
        );

        // Zero or one crossed shape does not align.
        let blank = FlowState::new(vec![], vec![]);
        assert!(recognize_gesture(&blank, &horizontal, 1.0).is_none());
        let single = FlowState::new(
            vec![FlowNode::new("only", 0.0, 0.0).size(100.0, 50.0)],
            vec![],
        );
        assert!(recognize_gesture(&single, &horizontal, 1.0).is_none());

        // Diagonal 45 degree line is not an alignment gesture.
        let diagonal = line_samples(
            FlowPoint::new(-10.0, -10.0),
            FlowPoint::new(320.0, 320.0),
            16,
        );
        assert!(recognize_gesture(&state, &diagonal, 1.0).is_none());
    }

    #[test]
    fn lasso_matches_encircled_nodes_and_excludes_backdrops_and_blank_loops() {
        let state = FlowState::new(
            vec![
                FlowNode::new("a", 20.0, 20.0).size(60.0, 40.0),
                FlowNode::new("b", 120.0, 30.0).size(60.0, 40.0),
                FlowNode::new("outside", 250.0, 20.0).size(60.0, 40.0),
                FlowNode::new("backdrop", -20.0, -20.0)
                    .size(400.0, 200.0)
                    .z_index(-1),
            ],
            vec![],
        );
        let lasso = loop_samples(0.0, 0.0, 200.0, 140.0);
        assert_eq!(
            recognize_gesture(&state, &lasso, 1.0),
            Some(GestureMatch::LassoSelect {
                node_ids: vec![NodeId::from("a"), NodeId::from("b")],
            })
        );

        // Empty loop on blank space does not trigger.
        let blank = FlowState::new(vec![], vec![]);
        assert!(recognize_gesture(&blank, &lasso, 1.0).is_none());
        let outside_only = FlowState::new(
            vec![FlowNode::new("outside", 250.0, 20.0).size(60.0, 40.0)],
            vec![],
        );
        assert!(recognize_gesture(&outside_only, &lasso, 1.0).is_none());
    }

    #[test]
    fn apply_scratch_delete_is_one_undo_step_and_restores_verbatim() {
        let nodes = vec![
            FlowNode::new("a", 0.0, 0.0).size(80.0, 40.0),
            FlowNode::new("b", 200.0, 0.0).size(80.0, 40.0),
            FlowNode::new("c", 400.0, 0.0).size(80.0, 40.0),
        ];
        let edges = vec![FlowEdge::new("e1", "a", "b"), FlowEdge::new("e2", "b", "c")];
        let mut state = FlowState::new(nodes.clone(), edges.clone());
        let gesture = GestureMatch::ScratchDelete {
            node_ids: vec![NodeId::from("a")],
            edge_ids: vec![EdgeId::from("e2")],
        };
        assert!(state.apply_gesture(&gesture));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(
            state
                .nodes
                .iter()
                .map(|node| node.id.to_string())
                .collect::<Vec<_>>(),
            vec!["b", "c"]
        );
        assert!(state.edges.is_empty());

        assert!(state.undo());
        assert_eq!(state.nodes, nodes);
        assert_eq!(state.edges, edges);
        assert_eq!(state.undo_depth(), 0);
    }

    #[test]
    fn apply_align_line_is_one_undo_step_and_skips_aligned_shapes() {
        let nodes = two_nodes();
        let mut state = FlowState::new(nodes.clone(), vec![]);
        let gesture = GestureMatch::AlignLine {
            node_ids: vec![NodeId::from("a"), NodeId::from("b")],
            action: AlignAction::MiddleY,
            guide_start: FlowPoint::new(-20.0, 35.0),
            guide_end: FlowPoint::new(320.0, 35.0),
            target_coord: 35.0,
        };
        assert!(state.apply_gesture(&gesture));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.nodes[0].position.y, 10.0);
        assert_eq!(state.nodes[1].position.y, 10.0);
        assert!(!state.nodes[0].selected && !state.nodes[1].selected);

        assert!(state.undo());
        assert_eq!(state.nodes, nodes);
        assert_eq!(state.undo_depth(), 0);

        // Already aligned shapes are a no-op and push no history.
        let mut aligned = FlowState::new(nodes, vec![]);
        aligned.nodes[0].position.y = 10.0;
        aligned.nodes[1].position.y = 10.0;
        let before = aligned.nodes.clone();
        assert!(!aligned.apply_gesture(&gesture));
        assert_eq!(aligned.undo_depth(), 0);
        assert_eq!(aligned.nodes, before);
    }

    #[test]
    fn apply_lasso_select_is_one_undo_step_and_skips_identical_selection() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 200.0, 0.0),
                FlowNode::new("c", 400.0, 0.0),
            ],
            vec![FlowEdge::new("e", "a", "c")],
        );
        state.nodes[2].selected = true;
        state.edges[0].selected = true;
        let prior_nodes: Vec<(NodeId, bool)> = state
            .nodes
            .iter()
            .map(|node| (node.id.clone(), node.selected))
            .collect();
        let prior_edges: Vec<(EdgeId, bool)> = state
            .edges
            .iter()
            .map(|edge| (edge.id.clone(), edge.selected))
            .collect();

        let gesture = GestureMatch::LassoSelect {
            node_ids: vec![NodeId::from("a"), NodeId::from("b")],
        };
        assert!(state.apply_gesture(&gesture));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.nodes[0].selected);
        assert!(state.nodes[1].selected);
        assert!(!state.nodes[2].selected);
        assert!(!state.edges[0].selected);

        // Repeating the same lasso is a no-op without history.
        assert!(!state.apply_gesture(&gesture));
        assert_eq!(state.undo_depth(), 1);

        assert!(state.undo());
        let restored_nodes: Vec<(NodeId, bool)> = state
            .nodes
            .iter()
            .map(|node| (node.id.clone(), node.selected))
            .collect();
        let restored_edges: Vec<(EdgeId, bool)> = state
            .edges
            .iter()
            .map(|edge| (edge.id.clone(), edge.selected))
            .collect();
        assert_eq!(restored_nodes, prior_nodes);
        assert_eq!(restored_edges, prior_edges);
        assert_eq!(state.undo_depth(), 0);
    }
}

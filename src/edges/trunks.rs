use std::collections::BTreeMap;

use crate::store::FlowState;
use crate::types::*;

use super::{EdgeRoute, Endpoints, RoutePoint, edge_endpoints, round_polyline};

pub const TRUNK_LANE_GAP: f32 = 28.0;
const SHOULDER_CLEARANCE: f32 = 18.0;

#[derive(Debug, Clone, PartialEq)]
pub struct SharedTrunk {
    pub id: String,
    pub edge_ids: Vec<EdgeId>,
    pub expanded: bool,
    pub badge_center: FlowPoint,
    pub bidirectional: bool,
}

#[derive(Clone)]
struct TrunkMember {
    edge_id: EdgeId,
    forward: bool,
}

#[derive(Clone)]
pub(crate) struct TrunkGeometry {
    pub side_a: HandlePosition,
    pub side_b: HandlePosition,
    pub perp: RoutePoint,
    pub a_pt: RoutePoint,
    pub b_pt: RoutePoint,
}

fn side_slug(side: HandlePosition) -> &'static str {
    match side {
        HandlePosition::Top => "top",
        HandlePosition::Right => "right",
        HandlePosition::Bottom => "bottom",
        HandlePosition::Left => "left",
    }
}

fn side_is_horizontal(side: HandlePosition) -> bool {
    matches!(side, HandlePosition::Left | HandlePosition::Right)
}

fn side_normal(side: HandlePosition) -> RoutePoint {
    match side {
        HandlePosition::Left => (-1.0, 0.0),
        HandlePosition::Right => (1.0, 0.0),
        HandlePosition::Top => (0.0, -1.0),
        HandlePosition::Bottom => (0.0, 1.0),
    }
}

fn eligible_edge(
    state: &FlowState,
    edge: &FlowEdge,
) -> Option<(NodeId, HandlePosition, NodeId, HandlePosition)> {
    if edge.hidden || edge.temporary {
        return None;
    }
    if state
        .connecting
        .as_ref()
        .and_then(|draft| draft.reconnecting_edge.as_ref())
        == Some(&edge.id)
    {
        return None;
    }
    if !edge.waypoints.is_empty()
        || edge.source_handle.is_some()
        || edge.target_handle.is_some()
        || edge.source_cardinality.is_some()
        || edge.target_cardinality.is_some()
    {
        return None;
    }
    let source = state.resolved_endpoint_id(&edge.source)?;
    let target = state.resolved_endpoint_id(&edge.target)?;
    if source == target {
        return None;
    }
    let (_, source_side, _, target_side) = edge_endpoints(state, edge)?;
    Some((source, source_side, target, target_side))
}

fn canonical_endpoints(
    source: NodeId,
    source_side: HandlePosition,
    target: NodeId,
    target_side: HandlePosition,
) -> (NodeId, HandlePosition, NodeId, HandlePosition) {
    if source < target {
        (source, source_side, target, target_side)
    } else {
        (target, target_side, source, source_side)
    }
}

fn canonical_perp(
    state: &FlowState,
    a: &NodeId,
    side_a: HandlePosition,
    b: &NodeId,
    side_b: HandlePosition,
    a_pt: RoutePoint,
    b_pt: RoutePoint,
) -> RoutePoint {
    let horizontal_a = side_is_horizontal(side_a);
    let horizontal_b = side_is_horizontal(side_b);
    if horizontal_a && horizontal_b {
        return (0.0, 1.0);
    }
    if !horizontal_a && !horizontal_b {
        return (1.0, 0.0);
    }
    let center = |id: &NodeId| {
        state.get_node(id).map(|node| {
            let (w, h) = node.dimensions();
            (node.position.x + w * 0.5, node.position.y + h * 0.5)
        })
    };
    let (a_center, b_center) = match (center(a), center(b)) {
        (Some(a_center), Some(b_center)) => (a_center, b_center),
        _ => (a_pt, b_pt),
    };
    let dx = b_center.0 - a_center.0;
    let dy = b_center.1 - a_center.1;
    let len = dx.hypot(dy);
    if len <= 1e-4 {
        return (1.0, 0.0);
    }
    let mut nx = -dy / len;
    let mut ny = dx / len;
    if !(ny > 0.0 || (ny.abs() < 1e-4 && nx > 0.0)) {
        nx = -nx;
        ny = -ny;
    }
    (nx, ny)
}

pub(crate) fn geometry_for_edge(state: &FlowState, edge: &FlowEdge) -> Option<TrunkGeometry> {
    let source = state.resolved_endpoint_id(&edge.source)?;
    let target = state.resolved_endpoint_id(&edge.target)?;
    if source == target {
        return None;
    }
    let (source_screen, source_side, target_screen, target_side) = edge_endpoints(state, edge)?;
    let to_world = |(x, y): (f32, f32)| {
        let point = state.viewport.screen_to_flow(x, y);
        (point.x, point.y)
    };
    let source_pt = to_world(source_screen);
    let target_pt = to_world(target_screen);
    let (a, side_a, b, side_b, a_pt, b_pt) = if source < target {
        (
            source,
            source_side,
            target,
            target_side,
            source_pt,
            target_pt,
        )
    } else {
        (
            target,
            target_side,
            source,
            source_side,
            target_pt,
            source_pt,
        )
    };
    let perp = canonical_perp(state, &a, side_a, &b, side_b, a_pt, b_pt);
    Some(TrunkGeometry {
        side_a,
        side_b,
        perp,
        a_pt,
        b_pt,
    })
}

pub(crate) fn lane_offset(slot: usize, count: usize) -> f32 {
    (slot as f32 - (count as f32 - 1.0) * 0.5) * TRUNK_LANE_GAP
}

fn face_margin(node: &FlowNode, side: HandlePosition) -> f32 {
    let (width, height) = node.dimensions();
    let half_extent = if side_is_horizontal(side) {
        height * 0.5
    } else {
        width * 0.5
    };
    (half_extent - 12.0).max(0.0)
}

fn clamped_shift(node: &FlowNode, side: HandlePosition, offset: f32) -> f32 {
    let margin = face_margin(node, side);
    offset.clamp(-margin, margin)
}

pub(crate) fn lane_endpoints_world(
    state: &FlowState,
    edge: &FlowEdge,
    perp: RoutePoint,
    offset: f32,
) -> Option<Endpoints> {
    let (source_screen, source_side, target_screen, target_side) = edge_endpoints(state, edge)?;
    let to_world = |(x, y): (f32, f32)| {
        let point = state.viewport.screen_to_flow(x, y);
        (point.x, point.y)
    };
    let source_pt = to_world(source_screen);
    let target_pt = to_world(target_screen);
    let source_id = state.resolved_endpoint_id(&edge.source)?;
    let target_id = state.resolved_endpoint_id(&edge.target)?;
    let source_node = state.get_node(&source_id)?;
    let target_node = state.get_node(&target_id)?;
    let source_shift = clamped_shift(source_node, source_side, offset);
    let target_shift = clamped_shift(target_node, target_side, offset);
    Some((
        (
            source_pt.0 + perp.0 * source_shift,
            source_pt.1 + perp.1 * source_shift,
        ),
        source_side,
        (
            target_pt.0 + perp.0 * target_shift,
            target_pt.1 + perp.1 * target_shift,
        ),
        target_side,
    ))
}

pub(crate) fn lane_route(
    state: &FlowState,
    edge: &FlowEdge,
    geometry: &TrunkGeometry,
    offset: f32,
    ignore_obstacle: Option<&NodeId>,
) -> Option<EdgeRoute> {
    let (source_screen, source_side, target_screen, target_side) = edge_endpoints(state, edge)?;
    let to_world = |(x, y): (f32, f32)| {
        let point = state.viewport.screen_to_flow(x, y);
        (point.x, point.y)
    };
    let source_pt = to_world(source_screen);
    let target_pt = to_world(target_screen);
    let source_id = state.resolved_endpoint_id(&edge.source)?;
    let target_id = state.resolved_endpoint_id(&edge.target)?;
    let source_node = state.get_node(&source_id)?;
    let target_node = state.get_node(&target_id)?;
    let source_shift = clamped_shift(source_node, source_side, offset);
    let target_shift = clamped_shift(target_node, target_side, offset);
    let perp = geometry.perp;
    let shifted_source = (
        source_pt.0 + perp.0 * source_shift,
        source_pt.1 + perp.1 * source_shift,
    );
    let shifted_target = (
        target_pt.0 + perp.0 * target_shift,
        target_pt.1 + perp.1 * target_shift,
    );
    if (offset - source_shift).abs() <= 0.5 && (offset - target_shift).abs() <= 0.5 {
        let endpoints = (shifted_source, source_side, shifted_target, target_side);
        let bezier_shift = (perp.0 * offset * 0.35, perp.1 * offset * 0.35);
        return super::route_between_endpoints(
            state,
            edge,
            endpoints,
            ignore_obstacle,
            Some(bezier_shift),
        );
    }
    let source_out = side_normal(source_side);
    let target_out = side_normal(target_side);
    let source_shoulder = (
        shifted_source.0 + source_out.0 * SHOULDER_CLEARANCE,
        shifted_source.1 + source_out.1 * SHOULDER_CLEARANCE,
    );
    let source_corridor = (
        source_pt.0 + perp.0 * offset + source_out.0 * SHOULDER_CLEARANCE,
        source_pt.1 + perp.1 * offset + source_out.1 * SHOULDER_CLEARANCE,
    );
    let target_corridor = (
        target_pt.0 + perp.0 * offset + target_out.0 * SHOULDER_CLEARANCE,
        target_pt.1 + perp.1 * offset + target_out.1 * SHOULDER_CLEARANCE,
    );
    let target_shoulder = (
        shifted_target.0 + target_out.0 * SHOULDER_CLEARANCE,
        shifted_target.1 + target_out.1 * SHOULDER_CLEARANCE,
    );
    let points = vec![
        shifted_source,
        source_shoulder,
        source_corridor,
        target_corridor,
        target_shoulder,
        shifted_target,
    ];
    Some(EdgeRoute::Polyline(round_polyline(&points, 6.0)))
}

fn collapsed_badge_center(state: &FlowState, edge_ids: &[EdgeId]) -> FlowPoint {
    let lead = edge_ids
        .first()
        .and_then(|id| state.edges.iter().find(|edge| edge.id == *id));
    lead.and_then(|edge| super::raw_world_route_ignoring(state, edge, None))
        .map(|route| {
            let (x, y) = route.label_position();
            FlowPoint::new(x, y)
        })
        .unwrap_or_default()
}

fn expanded_badge_center(state: &FlowState, edge_ids: &[EdgeId]) -> FlowPoint {
    let Some(lead) = edge_ids
        .first()
        .and_then(|id| state.edges.iter().find(|edge| edge.id == *id))
    else {
        return FlowPoint::default();
    };
    let Some(geometry) = geometry_for_edge(state, lead) else {
        return FlowPoint::default();
    };
    let count = edge_ids.len();
    let max_offset = (count as f32 - 1.0) * 0.5 * TRUNK_LANE_GAP;
    let mid = (
        (geometry.a_pt.0 + geometry.b_pt.0) * 0.5,
        (geometry.a_pt.1 + geometry.b_pt.1) * 0.5,
    );
    let horizontal = side_is_horizontal(geometry.side_a) && side_is_horizontal(geometry.side_b);
    let vertical = !side_is_horizontal(geometry.side_a) && !side_is_horizontal(geometry.side_b);
    if horizontal {
        FlowPoint::new(mid.0, mid.1 - max_offset - 26.0)
    } else if vertical {
        FlowPoint::new(mid.0 - max_offset - 44.0, mid.1)
    } else {
        FlowPoint::new(
            mid.0 - geometry.perp.0 * (max_offset + 26.0),
            mid.1 - geometry.perp.1 * (max_offset + 26.0),
        )
    }
}

pub fn detect_trunks(state: &FlowState) -> Vec<SharedTrunk> {
    let mut groups: BTreeMap<String, Vec<TrunkMember>> = BTreeMap::new();
    for edge in &state.edges {
        let Some((source, source_side, target, target_side)) = eligible_edge(state, edge) else {
            continue;
        };
        let forward = source < target;
        let (a, side_a, b, side_b) = canonical_endpoints(source, source_side, target, target_side);
        let id = format!(
            "trunk::{a}::{b}::{}::{}",
            side_slug(side_a),
            side_slug(side_b)
        );
        groups.entry(id).or_default().push(TrunkMember {
            edge_id: edge.id.clone(),
            forward,
        });
    }
    let mut trunks = Vec::new();
    for (id, members) in groups {
        if members.len() < 2 {
            continue;
        }
        let expanded = state.is_trunk_expanded(&id);
        let bidirectional = members.iter().any(|member| member.forward)
            && members.iter().any(|member| !member.forward);
        let edge_ids: Vec<EdgeId> = members
            .iter()
            .map(|member| member.edge_id.clone())
            .collect();
        let badge_center = if expanded {
            expanded_badge_center(state, &edge_ids)
        } else {
            collapsed_badge_center(state, &edge_ids)
        };
        trunks.push(SharedTrunk {
            id,
            edge_ids,
            expanded,
            badge_center,
            bidirectional,
        });
    }
    trunks
}

pub fn trunk_for_edge(state: &FlowState, edge_id: &EdgeId) -> Option<SharedTrunk> {
    detect_trunks(state)
        .into_iter()
        .find(|trunk| trunk.edge_ids.iter().any(|id| id == edge_id))
}

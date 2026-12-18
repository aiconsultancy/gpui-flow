//! Force-directed layout, layout presets, and AABB collision resolution for `FlowState`.
//!
//! Inspired by React Flow's d3-force and Node Collisions examples.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::f32::consts::PI;

use serde::{Deserialize, Serialize};

use crate::store::FlowState;
use crate::types::{
    COLLAPSED_BOUNDARY_HEIGHT, COLLAPSED_BOUNDARY_WIDTH, ConstraintKind, FlowNode, FlowPoint,
    NodeId,
};

/// Built-in deterministic graph layout presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LayoutPreset {
    Hierarchical,
    Horizontal,
    Radial,
    Grid,
    Swimlane,
    Dependency,
    Organic,
}

impl LayoutPreset {
    /// Every supported layout preset in canonical display order.
    pub const ALL: [LayoutPreset; 7] = [
        Self::Hierarchical,
        Self::Horizontal,
        Self::Radial,
        Self::Grid,
        Self::Swimlane,
        Self::Dependency,
        Self::Organic,
    ];

    /// Stable lowercase identifier used by serialization and UI controls.
    pub fn id(self) -> &'static str {
        match self {
            Self::Hierarchical => "hierarchical",
            Self::Horizontal => "horizontal",
            Self::Radial => "radial",
            Self::Grid => "grid",
            Self::Swimlane => "swimlane",
            Self::Dependency => "dependency",
            Self::Organic => "organic",
        }
    }

    /// Human-readable preset name.
    pub fn label(self) -> &'static str {
        match self {
            Self::Hierarchical => "Hierarchical",
            Self::Horizontal => "Horizontal",
            Self::Radial => "Radial",
            Self::Grid => "Grid",
            Self::Swimlane => "Swimlane",
            Self::Dependency => "Dependency",
            Self::Organic => "Organic",
        }
    }

    /// Short one-line description shown in layout pickers.
    pub fn summary(self) -> &'static str {
        match self {
            Self::Hierarchical => "Top-to-bottom flow ranks",
            Self::Horizontal => "Left-to-right pipeline stages",
            Self::Radial => "Hub-centered concentric rings",
            Self::Grid => "Balanced rows and columns",
            Self::Swimlane => "Grouped horizontal lanes",
            Self::Dependency => "Critical-path dependency tiers",
            Self::Organic => "Force-settled natural cluster",
        }
    }

    /// Resolve a preset from its case-insensitive identifier.
    pub fn from_id(id: &str) -> Option<Self> {
        match id.to_ascii_lowercase().as_str() {
            "hierarchical" => Some(Self::Hierarchical),
            "horizontal" => Some(Self::Horizontal),
            "radial" => Some(Self::Radial),
            "grid" => Some(Self::Grid),
            "swimlane" => Some(Self::Swimlane),
            "dependency" => Some(Self::Dependency),
            "organic" => Some(Self::Organic),
            // Unknown external identifiers are rejected rather than guessed.
            _ => None,
        }
    }
}

/// Result of planning a layout preset without mutating the document.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutPlan {
    pub preset: LayoutPreset,
    /// Target world positions for moved unlocked visible nodes (including moved Boundaries).
    pub positions: HashMap<NodeId, FlowPoint>,
    /// Target explicit `(width, height)` for resized expanded `Boundary` containers.
    pub sizes: HashMap<NodeId, (f32, f32)>,
    /// Number of movable items whose position changed by > 0.5 units.
    pub moved_count: usize,
    /// Number of visible locked, non-draggable, or explicitly pinned nodes kept in place.
    pub pinned_count: usize,
    /// Number of active valid layout constraints enforced during this layout.
    pub constraints_applied: usize,
}

/// Configuration for one step of the force-directed layout solver.
#[derive(Debug, Clone, Copy)]
pub struct ForceLayoutConfig {
    /// Pairwise Coulomb repulsion strength.
    pub repulsion: f32,
    /// Ideal rest length of connected edges in flow pixels.
    pub spring_length: f32,
    /// Hooke spring stiffness along edges.
    pub spring_strength: f32,
    /// Gentle pull toward the graph's center point.
    pub center_gravity: f32,
    /// Target center in flow coordinates.
    pub center: (f32, f32),
    /// Maximum displacement per node per step (keeps simulation stable).
    pub max_step: f32,
    /// Minimum padding between node bounding boxes during collision resolution.
    pub collision_padding: f32,
}

impl Default for ForceLayoutConfig {
    fn default() -> Self {
        Self {
            repulsion: 55_000.0,
            spring_length: 230.0,
            spring_strength: 0.045,
            center_gravity: 0.015,
            center: (480.0, 300.0),
            max_step: 22.0,
            collision_padding: 20.0,
        }
    }
}

const DEFAULT_ITEM_WIDTH: f32 = 180.0;
const DEFAULT_ITEM_HEIGHT: f32 = 80.0;
#[cfg(test)]
const BOUNDARY_PAD_LEFT: f32 = crate::types::DEFAULT_FRAME_PADDING as f32;
#[cfg(test)]
const BOUNDARY_PAD_RIGHT: f32 = crate::types::DEFAULT_FRAME_PADDING as f32;
#[cfg(test)]
const BOUNDARY_PAD_TOP: f32 = crate::types::DEFAULT_FRAME_PADDING as f32 + 32.0;
#[cfg(test)]
const BOUNDARY_PAD_BOTTOM: f32 = crate::types::DEFAULT_FRAME_PADDING as f32;
const MIN_BOUNDARY_WIDTH: f32 = 260.0;
const MIN_BOUNDARY_HEIGHT: f32 = 140.0;
const RANK_GAP: f32 = 84.0;
const SIBLING_GAP: f32 = 48.0;
const HORIZONTAL_COL_GAP: f32 = 96.0;
const HORIZONTAL_ROW_GAP: f32 = 44.0;
const RADIAL_RING_STEP: f32 = 215.0;
const RADIAL_ITEM_GAP: f32 = 34.0;
const GRID_GAP_X: f32 = 56.0;
const GRID_GAP_Y: f32 = 56.0;
const SWIMLANE_GAP_X: f32 = 56.0;
const SWIMLANE_LANE_GAP_Y: f32 = 76.0;
const DEPENDENCY_COL_GAP: f32 = 104.0;
const DEPENDENCY_ROW_GAP: f32 = 48.0;
const ORGANIC_IDEAL_LENGTH: f32 = 240.0;
const ORGANIC_GOLDEN_ANGLE: f32 = 2.3999632;
const ORGANIC_ITERATIONS: usize = 90;
const ORGANIC_OVERLAP_PADDING: f32 = 28.0;
const ORGANIC_OVERLAP_PASSES: usize = 24;
const ROOT_CLEARANCE_PADDING: f32 = 24.0;
const ROOT_CLEARANCE_PASSES: usize = 16;
const BOUNDARY_CHILD_CLEARANCE_PADDING: f32 = 24.0;
const BOUNDARY_CHILD_CLEARANCE_PASSES: usize = 16;
const CONSTRAINT_GAP: f32 = 48.0;
const CONSTRAINT_ROUNDS: usize = 16;

#[derive(Debug, Clone)]
struct LayoutItem {
    id: NodeId,
    orig_pos: FlowPoint,
    size: (f32, f32),
    kind_group: u8,
    node_type: Option<String>,
    pinned: bool,
    is_expanded_boundary: bool,
}

impl LayoutItem {
    fn center(&self, pos: FlowPoint) -> (f32, f32) {
        (pos.x + self.size.0 * 0.5, pos.y + self.size.1 * 0.5)
    }
}

struct BoundaryLayout {
    size: (f32, f32),
    offsets: Vec<(usize, FlowPoint)>,
}

struct Condensation {
    comp_of: Vec<usize>,
    rank: Vec<usize>,
    comp_adj: Vec<Vec<usize>>,
    comp_in: Vec<usize>,
    topo: Vec<usize>,
}

impl FlowState {
    /// Advance the force-directed layout by one step and resolve AABB overlaps.
    /// Nodes currently being dragged are pinned in place so surrounding nodes
    /// react organically around the dragged node.
    ///
    /// Returns the maximum node displacement in flow pixels.
    pub fn apply_force_step(&mut self, config: &ForceLayoutConfig) -> f32 {
        let n = self.nodes.len();
        if n < 2 {
            return 0.0;
        }

        let mut fx = vec![0.0f32; n];
        let mut fy = vec![0.0f32; n];

        // Pairwise repulsion
        for i in 0..n {
            if self.nodes[i].hidden {
                continue;
            }
            for j in (i + 1)..n {
                if self.nodes[j].hidden {
                    continue;
                }
                let dx = self.nodes[j].position.x - self.nodes[i].position.x;
                let dy = self.nodes[j].position.y - self.nodes[i].position.y;
                let dist_sq = (dx * dx + dy * dy).max(400.0);
                let dist = dist_sq.sqrt();
                let force = config.repulsion / dist_sq;
                let ux = dx / dist;
                let uy = dy / dist;

                fx[i] -= ux * force;
                fy[i] -= uy * force;
                fx[j] += ux * force;
                fy[j] += uy * force;
            }
        }

        // Spring attraction along edges
        for edge in &self.edges {
            if edge.hidden {
                continue;
            }
            let Some(si) = self.node_index(&edge.source) else {
                continue;
            };
            let Some(ti) = self.node_index(&edge.target) else {
                continue;
            };
            if self.nodes[si].hidden || self.nodes[ti].hidden {
                continue;
            }
            let dx = self.nodes[ti].position.x - self.nodes[si].position.x;
            let dy = self.nodes[ti].position.y - self.nodes[si].position.y;
            let dist = (dx * dx + dy * dy).sqrt().max(1.0);
            let displacement = dist - config.spring_length;
            let force = displacement * config.spring_strength;
            let ux = dx / dist;
            let uy = dy / dist;

            fx[si] += ux * force;
            fy[si] += uy * force;
            fx[ti] -= ux * force;
            fy[ti] -= uy * force;
        }

        // Gentle center gravity + clamped integration
        let mut max_disp = 0.0f32;
        for i in 0..n {
            if self.nodes[i].hidden
                || self.nodes[i].dragging
                || !self.nodes[i].draggable
                || self.nodes[i].pinned
            {
                continue;
            }
            fx[i] += (config.center.0 - self.nodes[i].position.x) * config.center_gravity;
            fy[i] += (config.center.1 - self.nodes[i].position.y) * config.center_gravity;

            let mag = (fx[i] * fx[i] + fy[i] * fy[i]).sqrt();
            let scale = if mag > config.max_step {
                config.max_step / mag
            } else {
                1.0
            };
            let dx = fx[i] * scale;
            let dy = fy[i] * scale;
            self.nodes[i].position =
                FlowPoint::new(self.nodes[i].position.x + dx, self.nodes[i].position.y + dy);
            let disp = (dx * dx + dy * dy).sqrt();
            if disp > max_disp {
                max_disp = disp;
            }
        }

        if self.resolve_collisions(config.collision_padding) {
            max_disp = max_disp.max(1.0);
        }

        max_disp
    }

    /// Separate any overlapping node bounding boxes by pushing them apart along
    /// the minimum penetration axis. Returns true if any nodes moved.
    pub fn resolve_collisions(&mut self, padding: f32) -> bool {
        let n = self.nodes.len();
        let mut moved = false;

        let box_of = |node: &crate::types::FlowNode| {
            (
                node.measured_width.map_or(150.0, |p| p.as_f32()) + padding,
                node.measured_height.map_or(56.0, |p| p.as_f32()) + padding,
            )
        };

        for i in 0..n {
            if self.nodes[i].hidden || self.nodes[i].z_index < 0 {
                continue;
            }
            for j in (i + 1)..n {
                if self.nodes[j].hidden || self.nodes[j].z_index < 0 {
                    continue;
                }
                let (wi, hi) = box_of(&self.nodes[i]);
                let (wj, hj) = box_of(&self.nodes[j]);

                let cxi = self.nodes[i].position.x + wi * 0.5;
                let cyi = self.nodes[i].position.y + hi * 0.5;
                let cxj = self.nodes[j].position.x + wj * 0.5;
                let cyj = self.nodes[j].position.y + hj * 0.5;

                let dx = cxj - cxi;
                let dy = cyj - cyi;
                let overlap_x = (wi + wj) * 0.5 - dx.abs();
                let overlap_y = (hi + hj) * 0.5 - dy.abs();

                if overlap_x > 0.0 && overlap_y > 0.0 {
                    let i_pinned =
                        self.nodes[i].dragging || !self.nodes[i].draggable || self.nodes[i].pinned;
                    let j_pinned =
                        self.nodes[j].dragging || !self.nodes[j].draggable || self.nodes[j].pinned;
                    if i_pinned && j_pinned {
                        continue;
                    }
                    let (push_x, push_y) = if overlap_x < overlap_y {
                        let sign = if dx >= 0.0 { 1.0 } else { -1.0 };
                        (sign * overlap_x * 0.55, 0.0)
                    } else {
                        let sign = if dy >= 0.0 { 1.0 } else { -1.0 };
                        (0.0, sign * overlap_y * 0.55)
                    };

                    if !i_pinned {
                        self.nodes[i].position.x -= push_x;
                        self.nodes[i].position.y -= push_y;
                    }
                    if !j_pinned {
                        self.nodes[j].position.x += push_x;
                        self.nodes[j].position.y += push_y;
                    }
                    moved = true;
                }
            }
        }

        moved
    }

    /// Compute a deterministic, read-only layout plan for the visible graph.
    pub fn compute_layout(&self, preset: LayoutPreset) -> LayoutPlan {
        let visible_indices: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| !node.hidden && !node.user_hidden && node.stroke_points.is_empty())
            .map(|(index, _)| index)
            .collect();
        let part_count = visible_indices.len();
        if part_count == 0 {
            return LayoutPlan {
                preset,
                positions: HashMap::new(),
                sizes: HashMap::new(),
                moved_count: 0,
                pinned_count: 0,
                constraints_applied: 0,
            };
        }

        let mut part_by_id: HashMap<NodeId, usize> = HashMap::with_capacity(part_count);
        for (part, &node_index) in visible_indices.iter().enumerate() {
            part_by_id.insert(self.nodes[node_index].id.clone(), part);
        }

        let mut parent_part = vec![None; part_count];
        let mut pinned = vec![false; part_count];
        let mut is_boundary_container = vec![false; part_count];
        let mut expanded_boundary = vec![false; part_count];
        let mut anchor = FlowPoint::new(f32::INFINITY, f32::INFINITY);
        let mut pinned_count = 0usize;

        for (part, &node_index) in visible_indices.iter().enumerate() {
            let node = &self.nodes[node_index];
            parent_part[part] = node
                .parent_id
                .as_ref()
                .and_then(|parent_id| part_by_id.get(parent_id).copied());
            pinned[part] = node.locked || !node.draggable || node.pinned;
            if pinned[part] {
                pinned_count += 1;
            }
            let boundary = self.is_boundary_container(node.id.as_str());
            is_boundary_container[part] = boundary;
            expanded_boundary[part] = boundary && !node.collapsed;
            anchor.x = anchor.x.min(node.position.x);
            anchor.y = anchor.y.min(node.position.y);
        }

        let mut resolved_edges: Vec<(usize, usize)> = Vec::new();
        let mut seen_edges: HashSet<(usize, usize)> = HashSet::new();
        for edge in &self.edges {
            if edge.hidden || edge.temporary {
                continue;
            }
            let Some(source) = self.resolved_endpoint_id(&edge.source) else {
                continue;
            };
            let Some(target) = self.resolved_endpoint_id(&edge.target) else {
                continue;
            };
            if source == target {
                continue;
            }
            let Some(&source_part) = part_by_id.get(&source) else {
                continue;
            };
            let Some(&target_part) = part_by_id.get(&target) else {
                continue;
            };
            if source_part != target_part && seen_edges.insert((source_part, target_part)) {
                resolved_edges.push((source_part, target_part));
            }
        }

        let mut boundary_constraints: HashMap<usize, Vec<ConstraintSpec>> = HashMap::new();
        let mut root_part_constraints: Vec<ConstraintSpec> = Vec::new();
        let mut seen_constraints: HashSet<(usize, usize, ConstraintKind, Option<(u32, u32)>)> =
            HashSet::new();
        let mut constraints_applied = 0usize;
        for constraint in &self.layout_constraints {
            if !constraint.is_valid() {
                continue;
            }
            let (Some(subject_id), Some(anchor_id)) = (
                self.resolved_endpoint_id(constraint.subject.as_str()),
                self.resolved_endpoint_id(constraint.anchor.as_str()),
            ) else {
                continue;
            };
            let (Some(&subject_part), Some(&anchor_part)) =
                (part_by_id.get(&subject_id), part_by_id.get(&anchor_id))
            else {
                continue;
            };
            if subject_part == anchor_part {
                continue;
            }
            let offset_key = constraint.offset.map(|p| (p.x.to_bits(), p.y.to_bits()));
            if !seen_constraints.insert((subject_part, anchor_part, constraint.kind, offset_key)) {
                continue;
            }
            let spec = ConstraintSpec {
                subject: subject_part,
                anchor: anchor_part,
                kind: constraint.kind,
                offset: constraint.offset,
            };
            let subject_parent = expanded_parent_of(subject_part, &parent_part, &expanded_boundary);
            let anchor_parent = expanded_parent_of(anchor_part, &parent_part, &expanded_boundary);
            if let (Some(subject_parent), Some(anchor_parent)) = (subject_parent, anchor_parent)
                && subject_parent == anchor_parent
            {
                boundary_constraints
                    .entry(subject_parent)
                    .or_default()
                    .push(spec);
                constraints_applied += 1;
            } else if root_ancestor(subject_part, &parent_part, &expanded_boundary)
                != root_ancestor(anchor_part, &parent_part, &expanded_boundary)
            {
                root_part_constraints.push(spec);
                constraints_applied += 1;
            }
        }
        let mut plan = LayoutPlan {
            preset,
            positions: HashMap::new(),
            sizes: HashMap::new(),
            moved_count: 0,
            pinned_count,
            constraints_applied,
        };

        let mut boundary_layouts: Vec<Option<BoundaryLayout>> =
            (0..part_count).map(|_| None).collect();
        let mut boundary_parts: Vec<usize> = (0..part_count)
            .filter(|&part| expanded_boundary[part])
            .collect();
        boundary_parts.sort_by(|&a, &b| {
            let depth_a = boundary_depth(a, &parent_part, &expanded_boundary);
            let depth_b = boundary_depth(b, &parent_part, &expanded_boundary);
            depth_b.cmp(&depth_a).then_with(|| a.cmp(&b))
        });

        for &boundary_part in &boundary_parts {
            let boundary_node_index = visible_indices[boundary_part];
            let boundary_node = &self.nodes[boundary_node_index];
            let frame_style = boundary_node.frame_style;
            let pad_left = f32::from(frame_style.padding);
            let pad_right = pad_left;
            let pad_top = frame_style.top_inset();
            let pad_bottom = pad_left;
            let children_parts: Vec<usize> = (0..part_count)
                .filter(|&part| parent_part[part] == Some(boundary_part))
                .collect();
            let boundary_pinned = pinned[boundary_part];

            if children_parts.is_empty() {
                boundary_layouts[boundary_part] = Some(BoundaryLayout {
                    size: boundary_node.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT),
                    offsets: Vec::new(),
                });
                continue;
            }

            let unlocked_children: Vec<usize> = children_parts
                .iter()
                .copied()
                .filter(|&part| !pinned[part])
                .collect();

            let child_size = |child_part: usize| -> (f32, f32) {
                let child_node = &self.nodes[visible_indices[child_part]];
                if let Some(layout) = boundary_layouts[child_part].as_ref() {
                    return layout.size;
                }
                layout_size_for_node(child_node, is_boundary_container[child_part], None)
            };

            let mut child_offsets: Vec<(usize, FlowPoint)> =
                Vec::with_capacity(children_parts.len());
            let mut unlocked_positions: HashMap<usize, FlowPoint> = HashMap::new();

            if !unlocked_children.is_empty() {
                let mut items: Vec<LayoutItem> = Vec::with_capacity(unlocked_children.len());
                let mut unlocked_item_index: HashMap<usize, usize> =
                    HashMap::with_capacity(unlocked_children.len());
                for (item_index, &child_part) in unlocked_children.iter().enumerate() {
                    let child_node = &self.nodes[visible_indices[child_part]];
                    items.push(make_layout_item(
                        child_node,
                        child_size(child_part),
                        false,
                        expanded_boundary[child_part],
                    ));
                    unlocked_item_index.insert(child_part, item_index);
                }
                let edges = boundary_child_edges(
                    &resolved_edges,
                    boundary_part,
                    &parent_part,
                    &unlocked_item_index,
                );
                let mut positions = if preset == LayoutPreset::Swimlane {
                    layout_internal_row(&items, &edges, FlowPoint::default())
                } else {
                    layout_preset_items(preset, &items, &edges, FlowPoint::default())
                };
                normalize_min_zero(&mut positions);

                if boundary_pinned {
                    let (frame_w, frame_h) =
                        boundary_node.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT);
                    let available_w = (frame_w - pad_left - pad_right).max(0.0);
                    let available_h = (frame_h - pad_top - pad_bottom).max(0.0);
                    let m_layout_w = positions
                        .iter()
                        .zip(items.iter())
                        .map(|(pos, item)| pos.x + item.size.0)
                        .fold(0.0f32, f32::max);
                    let m_layout_h = positions
                        .iter()
                        .zip(items.iter())
                        .map(|(pos, item)| pos.y + item.size.1)
                        .fold(0.0f32, f32::max);
                    let scale_x = if m_layout_w > available_w && m_layout_w > 0.0 {
                        available_w / m_layout_w
                    } else {
                        1.0
                    };
                    let scale_y = if m_layout_h > available_h && m_layout_h > 0.0 {
                        available_h / m_layout_h
                    } else {
                        1.0
                    };
                    for ((pos, item), &child_part) in positions
                        .iter()
                        .zip(items.iter())
                        .zip(unlocked_children.iter())
                    {
                        let max_x = (available_w - item.size.0).max(0.0);
                        let max_y = (available_h - item.size.1).max(0.0);
                        let x = (pos.x * scale_x).clamp(0.0, max_x);
                        let y = (pos.y * scale_y).clamp(0.0, max_y);
                        unlocked_positions
                            .insert(child_part, FlowPoint::new(pad_left + x, pad_top + y));
                    }
                } else {
                    for ((pos, _item), &child_part) in positions
                        .iter()
                        .zip(items.iter())
                        .zip(unlocked_children.iter())
                    {
                        unlocked_positions.insert(
                            child_part,
                            FlowPoint::new(pos.x + pad_left, pos.y + pad_top),
                        );
                    }
                }
            }

            for &child_part in &children_parts {
                let offset = match unlocked_positions.get(&child_part) {
                    Some(offset) => *offset,
                    None => {
                        let child_node = &self.nodes[visible_indices[child_part]];
                        FlowPoint::new(
                            child_node.position.x - boundary_node.position.x,
                            child_node.position.y - boundary_node.position.y,
                        )
                    }
                };
                child_offsets.push((child_part, offset));
            }

            let mut resolved_items: Vec<LayoutItem> = Vec::with_capacity(children_parts.len());
            let mut offsets: Vec<FlowPoint> = Vec::with_capacity(children_parts.len());
            for &child_part in &children_parts {
                let child_node = &self.nodes[visible_indices[child_part]];
                resolved_items.push(make_layout_item(
                    child_node,
                    child_size(child_part),
                    pinned[child_part],
                    expanded_boundary[child_part],
                ));
                let offset = child_offsets
                    .iter()
                    .find(|(part, _)| *part == child_part)
                    .map(|(_, offset)| *offset)
                    .unwrap_or_default();
                offsets.push(offset);
            }
            resolve_overlaps(
                &resolved_items,
                &mut offsets,
                BOUNDARY_CHILD_CLEARANCE_PADDING,
                BOUNDARY_CHILD_CLEARANCE_PASSES,
            );

            if let Some(specs) = boundary_constraints.get(&boundary_part) {
                let child_index: HashMap<usize, usize> = children_parts
                    .iter()
                    .enumerate()
                    .map(|(index, &part)| (part, index))
                    .collect();
                let local_specs: Vec<ConstraintSpec> = specs
                    .iter()
                    .filter_map(|spec| {
                        Some(ConstraintSpec {
                            subject: *child_index.get(&spec.subject)?,
                            anchor: *child_index.get(&spec.anchor)?,
                            ..*spec
                        })
                    })
                    .collect();
                enforce_constraints_with_overlaps(
                    &resolved_items,
                    &mut offsets,
                    &local_specs,
                    BOUNDARY_CHILD_CLEARANCE_PADDING,
                    BOUNDARY_CHILD_CLEARANCE_PASSES,
                );
            }

            if boundary_pinned {
                let (frame_w, frame_h) =
                    boundary_node.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT);
                let available_w = (frame_w - pad_left - pad_right).max(0.0);
                let available_h = (frame_h - pad_top - pad_bottom).max(0.0);
                for ((offset, item), &child_part) in offsets
                    .iter_mut()
                    .zip(resolved_items.iter())
                    .zip(children_parts.iter())
                {
                    if pinned[child_part] {
                        continue;
                    }
                    let max_x = (available_w - item.size.0).max(0.0);
                    let max_y = (available_h - item.size.1).max(0.0);
                    offset.x = (offset.x.clamp(pad_left, pad_left + max_x)).max(pad_left);
                    offset.y = (offset.y.clamp(pad_top, pad_top + max_y)).max(pad_top);
                }
                let stored: Vec<(usize, FlowPoint)> =
                    children_parts.iter().copied().zip(offsets).collect();
                boundary_layouts[boundary_part] = Some(BoundaryLayout {
                    size: (frame_w, frame_h),
                    offsets: stored,
                });
                continue;
            }

            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for (offset, item) in offsets.iter().zip(resolved_items.iter()) {
                min_x = min_x.min(offset.x);
                min_y = min_y.min(offset.y);
                max_x = max_x.max(offset.x + item.size.0);
                max_y = max_y.max(offset.y + item.size.1);
            }
            let shift_x = pad_left - min_x;
            let shift_y = pad_top - min_y;
            for offset in &mut offsets {
                offset.x += shift_x;
                offset.y += shift_y;
            }
            let width = (max_x - min_x + pad_left + pad_right).max(MIN_BOUNDARY_WIDTH);
            let height = (max_y - min_y + pad_top + pad_bottom).max(MIN_BOUNDARY_HEIGHT);
            let current = boundary_node.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT);
            if (width - current.0).abs() > 0.5 || (height - current.1).abs() > 0.5 {
                plan.sizes.insert(boundary_node.id.clone(), (width, height));
            }
            let stored: Vec<(usize, FlowPoint)> =
                children_parts.iter().copied().zip(offsets).collect();
            boundary_layouts[boundary_part] = Some(BoundaryLayout {
                size: (width, height),
                offsets: stored,
            });
        }

        let mut root_index_by_part: Vec<Option<usize>> = vec![None; part_count];
        let mut root_parts: Vec<usize> = Vec::new();
        for (part, root_slot) in root_index_by_part.iter_mut().enumerate() {
            if expanded_parent_of(part, &parent_part, &expanded_boundary).is_none() {
                *root_slot = Some(root_parts.len());
                root_parts.push(part);
            }
        }

        let mut root_edges: Vec<(usize, usize)> = Vec::new();
        let mut seen_root_edges: HashSet<(usize, usize)> = HashSet::new();
        for &(source_part, target_part) in &resolved_edges {
            let source_root = root_ancestor(source_part, &parent_part, &expanded_boundary);
            let target_root = root_ancestor(target_part, &parent_part, &expanded_boundary);
            let (Some(source_idx), Some(target_idx)) = (
                root_index_by_part.get(source_root).copied().flatten(),
                root_index_by_part.get(target_root).copied().flatten(),
            ) else {
                continue;
            };
            if source_idx != target_idx && seen_root_edges.insert((source_idx, target_idx)) {
                root_edges.push((source_idx, target_idx));
            }
        }

        let mut root_items: Vec<LayoutItem> = Vec::with_capacity(root_parts.len());
        for &part in &root_parts {
            let node = &self.nodes[visible_indices[part]];
            let size = if let Some(layout) = boundary_layouts[part].as_ref() {
                layout.size
            } else {
                layout_size_for_node(node, is_boundary_container[part], None)
            };
            root_items.push(make_layout_item(
                node,
                size,
                pinned[part],
                expanded_boundary[part],
            ));
        }

        let mut root_positions = layout_preset_items(preset, &root_items, &root_edges, anchor);
        resolve_overlaps(
            &root_items,
            &mut root_positions,
            ROOT_CLEARANCE_PADDING,
            ROOT_CLEARANCE_PASSES,
        );
        if !root_part_constraints.is_empty() {
            let root_specs: Vec<ConstraintSpec> = root_part_constraints
                .iter()
                .filter_map(|spec| {
                    let subject_root =
                        root_ancestor(spec.subject, &parent_part, &expanded_boundary);
                    let anchor_root = root_ancestor(spec.anchor, &parent_part, &expanded_boundary);
                    let subject = root_index_by_part.get(subject_root).copied().flatten()?;
                    let anchor = root_index_by_part.get(anchor_root).copied().flatten()?;
                    (subject != anchor).then_some(ConstraintSpec {
                        subject,
                        anchor,
                        ..*spec
                    })
                })
                .collect();
            enforce_constraints_with_overlaps(
                &root_items,
                &mut root_positions,
                &root_specs,
                ROOT_CLEARANCE_PADDING,
                ROOT_CLEARANCE_PASSES,
            );
        }

        for (root_idx, &part) in root_parts.iter().enumerate() {
            let node = &self.nodes[visible_indices[part]];
            let final_pos = if pinned[part] {
                node.position
            } else {
                let pos = root_positions[root_idx];
                plan.positions.insert(node.id.clone(), pos);
                pos
            };
            if expanded_boundary[part] {
                propagate_boundary_positions(
                    part,
                    final_pos,
                    &boundary_layouts,
                    &visible_indices,
                    &self.nodes,
                    &pinned,
                    &mut plan.positions,
                );
            }
        }

        for (part, &node_index) in visible_indices.iter().enumerate() {
            if pinned[part] {
                continue;
            }
            let node = &self.nodes[node_index];
            let Some(target) = plan.positions.get(&node.id) else {
                continue;
            };
            if (target.x - node.position.x).abs() > 0.5 || (target.y - node.position.y).abs() > 0.5
            {
                plan.moved_count += 1;
            }
        }

        plan
    }

    /// Apply a computed layout plan as one undoable edit. Returns false when the
    /// plan would not change any position or boundary size.
    pub fn apply_layout_plan(&mut self, plan: &LayoutPlan) -> bool {
        let mut changed = false;
        for (id, target) in &plan.positions {
            let Some(node) = self.get_node(id) else {
                continue;
            };
            if node.locked || node.pinned {
                continue;
            }
            if (node.position.x - target.x).abs() > 0.5 || (node.position.y - target.y).abs() > 0.5
            {
                changed = true;
                break;
            }
        }
        if !changed {
            for (id, &(width, height)) in &plan.sizes {
                let Some(node) = self.get_node(id) else {
                    continue;
                };
                if node.locked || node.collapsed || node.pinned {
                    continue;
                }
                let (current_w, current_h) =
                    node.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT);
                if (current_w - width).abs() > 0.5 || (current_h - height).abs() > 0.5 {
                    changed = true;
                    break;
                }
            }
        }
        if !changed {
            return false;
        }

        self.push_undo();

        let mut moved_collapsed: Vec<(NodeId, FlowPoint, FlowPoint)> = Vec::new();
        for node in &self.nodes {
            if node.locked || node.pinned || !node.collapsed {
                continue;
            }
            let Some(&target) = plan.positions.get(&node.id) else {
                continue;
            };
            if node.position != target {
                moved_collapsed.push((node.id.clone(), node.position, target));
            }
        }

        for node in &mut self.nodes {
            let Some(&target) = plan.positions.get(&node.id) else {
                continue;
            };
            if node.locked || node.pinned {
                continue;
            }
            node.position = target;
        }
        for node in &mut self.nodes {
            let Some(&(width, height)) = plan.sizes.get(&node.id) else {
                continue;
            };
            if node.locked || node.collapsed || node.pinned {
                continue;
            }
            node.width = Some(width);
            node.height = Some(height);
        }

        for (boundary_id, old_pos, new_pos) in moved_collapsed {
            let dx = new_pos.x - old_pos.x;
            let dy = new_pos.y - old_pos.y;
            let descendant_indices: Vec<usize> = self
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, node)| {
                    node.id != boundary_id
                        && node.hidden
                        && self.is_ancestor(boundary_id.as_str(), node.id.as_str())
                })
                .map(|(index, _)| index)
                .collect();
            for index in descendant_indices {
                self.nodes[index].position.x += dx;
                self.nodes[index].position.y += dy;
            }
        }

        self.sync_boundary_collapse();
        true
    }

    /// Compute and apply a layout preset in one undoable step.
    pub fn apply_layout_preset(&mut self, preset: LayoutPreset) -> bool {
        let plan = self.compute_layout(preset);
        self.apply_layout_plan(&plan)
    }
}

fn layout_size_for_node(
    node: &FlowNode,
    boundary_container: bool,
    expanded_size: Option<(f32, f32)>,
) -> (f32, f32) {
    if let Some(size) = expanded_size {
        return size;
    }
    if boundary_container && node.collapsed {
        return (COLLAPSED_BOUNDARY_WIDTH, COLLAPSED_BOUNDARY_HEIGHT);
    }
    node.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT)
}

fn lane_tier(node_type: Option<&str>) -> u8 {
    let Some(node_type) = node_type else {
        return 1;
    };
    let lower = node_type.to_ascii_lowercase();
    match lower.as_str() {
        "person" | "externalsystem" | "system" => 0,
        "containerdb" | "database" | "cylinder" => 2,
        "text" | "note" | "notes" => 3,
        "container" | "component" | "rectangle" | "diamond" | "ellipse" | "triangle"
        | "boundary" => 1,
        // Unknown node types use the services/logic lane.
        _ => 1,
    }
}

fn make_layout_item(
    node: &FlowNode,
    size: (f32, f32),
    pinned: bool,
    is_expanded_boundary: bool,
) -> LayoutItem {
    let node_type = node.node_type.as_deref().map(str::to_owned);
    let kind_group = lane_tier(node_type.as_deref());
    LayoutItem {
        id: node.id.clone(),
        orig_pos: node.position,
        size,
        kind_group,
        node_type,
        pinned,
        is_expanded_boundary,
    }
}

fn expanded_parent_of(
    part: usize,
    parent_part: &[Option<usize>],
    expanded_boundary: &[bool],
) -> Option<usize> {
    parent_part[part].filter(|&parent| expanded_boundary[parent])
}

fn boundary_depth(
    mut part: usize,
    parent_part: &[Option<usize>],
    expanded_boundary: &[bool],
) -> usize {
    let mut depth = 0usize;
    for _ in 0..32 {
        let Some(parent) = parent_part[part] else {
            break;
        };
        if expanded_boundary[parent] {
            depth += 1;
        }
        part = parent;
    }
    depth
}

fn root_ancestor(
    mut part: usize,
    parent_part: &[Option<usize>],
    expanded_boundary: &[bool],
) -> usize {
    for _ in 0..32 {
        let Some(parent) = expanded_parent_of(part, parent_part, expanded_boundary) else {
            break;
        };
        part = parent;
    }
    part
}

fn direct_child_under(
    mut part: usize,
    boundary_part: usize,
    parent_part: &[Option<usize>],
) -> Option<usize> {
    for _ in 0..32 {
        let parent = parent_part[part]?;
        if parent == boundary_part {
            return Some(part);
        }
        part = parent;
    }
    None
}

fn boundary_child_edges(
    resolved_edges: &[(usize, usize)],
    boundary_part: usize,
    parent_part: &[Option<usize>],
    item_index_by_child: &HashMap<usize, usize>,
) -> Vec<(usize, usize)> {
    let mut edges = Vec::new();
    let mut seen = HashSet::new();
    for &(source_part, target_part) in resolved_edges {
        let Some(source_child) = direct_child_under(source_part, boundary_part, parent_part) else {
            continue;
        };
        let Some(target_child) = direct_child_under(target_part, boundary_part, parent_part) else {
            continue;
        };
        let Some(&source_idx) = item_index_by_child.get(&source_child) else {
            continue;
        };
        let Some(&target_idx) = item_index_by_child.get(&target_child) else {
            continue;
        };
        if source_idx != target_idx && seen.insert((source_idx, target_idx)) {
            edges.push((source_idx, target_idx));
        }
    }
    edges
}

fn propagate_boundary_positions(
    boundary_part: usize,
    boundary_final_pos: FlowPoint,
    boundary_layouts: &[Option<BoundaryLayout>],
    visible_indices: &[usize],
    nodes: &[FlowNode],
    pinned: &[bool],
    positions: &mut HashMap<NodeId, FlowPoint>,
) {
    let mut visited = vec![false; visible_indices.len()];
    let mut stack = vec![(boundary_part, boundary_final_pos)];
    while let Some((part, final_pos)) = stack.pop() {
        if visited[part] {
            continue;
        }
        visited[part] = true;
        let Some(layout) = boundary_layouts[part].as_ref() else {
            continue;
        };
        for &(child_part, offset) in &layout.offsets {
            let child_node = &nodes[visible_indices[child_part]];
            let child_final = if pinned[child_part] {
                child_node.position
            } else {
                let pos = FlowPoint::new(final_pos.x + offset.x, final_pos.y + offset.y);
                positions.insert(child_node.id.clone(), pos);
                pos
            };
            if boundary_layouts[child_part].is_some() {
                stack.push((child_part, child_final));
            }
        }
    }
}

fn normalize_min_zero(positions: &mut [FlowPoint]) {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    for pos in positions.iter() {
        min_x = min_x.min(pos.x);
        min_y = min_y.min(pos.y);
    }
    if !min_x.is_finite() || !min_y.is_finite() {
        return;
    }
    for pos in positions.iter_mut() {
        pos.x -= min_x;
        pos.y -= min_y;
    }
}

fn finalize_positions(
    items: &[LayoutItem],
    mut positions: Vec<FlowPoint>,
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    for (item, pos) in items.iter().zip(positions.iter_mut()) {
        if item.pinned {
            *pos = item.orig_pos;
        } else {
            min_x = min_x.min(pos.x);
            min_y = min_y.min(pos.y);
        }
    }
    if min_x.is_finite() && min_y.is_finite() {
        let dx = anchor.x - min_x;
        let dy = anchor.y - min_y;
        for (item, pos) in items.iter().zip(positions.iter_mut()) {
            if !item.pinned {
                pos.x += dx;
                pos.y += dy;
            }
        }
    }
    positions
}

#[derive(Debug, Clone, Copy)]
struct ConstraintSpec {
    subject: usize,
    anchor: usize,
    kind: ConstraintKind,
    offset: Option<FlowPoint>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlapAxis {
    PreferX,
    PreferY,
}

fn enforce_constraints(
    items: &[LayoutItem],
    positions: &mut [FlowPoint],
    constraints: &[ConstraintSpec],
) -> bool {
    let mut moved = false;
    for constraint in constraints {
        let s = constraint.subject;
        let a = constraint.anchor;
        if s >= items.len() || a >= items.len() || s == a {
            continue;
        }
        let s_pinned = items[s].pinned;
        let a_pinned = items[a].pinned;
        if s_pinned && a_pinned {
            continue;
        }
        let (sw, sh) = items[s].size;
        let (aw, ah) = items[a].size;
        let sx = positions[s].x;
        let sy = positions[s].y;
        let ax = positions[a].x;
        let ay = positions[a].y;
        match constraint.kind {
            ConstraintKind::LeftOf => {
                if sx + sw + CONSTRAINT_GAP > ax {
                    if !s_pinned {
                        positions[s].x = ax - sw - CONSTRAINT_GAP;
                    } else {
                        positions[a].x = sx + sw + CONSTRAINT_GAP;
                    }
                    moved = true;
                }
            }
            ConstraintKind::RightOf => {
                if sx < ax + aw + CONSTRAINT_GAP {
                    if !s_pinned {
                        positions[s].x = ax + aw + CONSTRAINT_GAP;
                    } else {
                        positions[a].x = sx - aw - CONSTRAINT_GAP;
                    }
                    moved = true;
                }
            }
            ConstraintKind::Above => {
                if sy + sh + CONSTRAINT_GAP > ay {
                    if !s_pinned {
                        positions[s].y = ay - sh - CONSTRAINT_GAP;
                    } else {
                        positions[a].y = sy + sh + CONSTRAINT_GAP;
                    }
                    moved = true;
                }
            }
            ConstraintKind::Below => {
                if sy < ay + ah + CONSTRAINT_GAP {
                    if !s_pinned {
                        positions[s].y = ay + ah + CONSTRAINT_GAP;
                    } else {
                        positions[a].y = sy - ah - CONSTRAINT_GAP;
                    }
                    moved = true;
                }
            }
            ConstraintKind::SameRow => {
                let center_y = if s_pinned {
                    let target = sy + sh * 0.5 - ah * 0.5;
                    if (target - ay).abs() > 0.001 {
                        moved = true;
                    }
                    target
                } else {
                    let target = ay + ah * 0.5 - sh * 0.5;
                    if (target - sy).abs() > 0.001 {
                        moved = true;
                    }
                    target
                };
                if s_pinned {
                    positions[a].y = center_y;
                } else {
                    positions[s].y = center_y;
                }
            }
            ConstraintKind::SameColumn => {
                let center_x = if s_pinned {
                    let target = sx + sw * 0.5 - aw * 0.5;
                    if (target - ax).abs() > 0.001 {
                        moved = true;
                    }
                    target
                } else {
                    let target = ax + aw * 0.5 - sw * 0.5;
                    if (target - sx).abs() > 0.001 {
                        moved = true;
                    }
                    target
                };
                if s_pinned {
                    positions[a].x = center_x;
                } else {
                    positions[s].x = center_x;
                }
            }
            ConstraintKind::RelativeOffset => {
                let Some(offset) = constraint.offset else {
                    continue;
                };
                if s_pinned {
                    let target = FlowPoint::new(sx - offset.x, sy - offset.y);
                    if (target.x - ax).abs() > 0.001 || (target.y - ay).abs() > 0.001 {
                        moved = true;
                    }
                    positions[a] = target;
                } else {
                    let target = FlowPoint::new(ax + offset.x, ay + offset.y);
                    if (target.x - sx).abs() > 0.001 || (target.y - sy).abs() > 0.001 {
                        moved = true;
                    }
                    positions[s] = target;
                }
            }
        }
    }
    moved
}

fn constraint_axis_hints(constraints: &[ConstraintSpec]) -> HashMap<(usize, usize), OverlapAxis> {
    let mut hints = HashMap::new();
    for constraint in constraints {
        let axis = match constraint.kind {
            ConstraintKind::LeftOf | ConstraintKind::RightOf | ConstraintKind::SameRow => {
                OverlapAxis::PreferX
            }
            ConstraintKind::Above | ConstraintKind::Below | ConstraintKind::SameColumn => {
                OverlapAxis::PreferY
            }
            ConstraintKind::RelativeOffset => continue,
        };
        let key = if constraint.subject < constraint.anchor {
            (constraint.subject, constraint.anchor)
        } else {
            (constraint.anchor, constraint.subject)
        };
        hints.insert(key, axis);
    }
    hints
}

fn enforce_constraints_with_overlaps(
    items: &[LayoutItem],
    positions: &mut [FlowPoint],
    constraints: &[ConstraintSpec],
    padding: f32,
    clearance_passes: usize,
) -> bool {
    if constraints.is_empty() {
        return false;
    }
    if items.len() < 2 {
        return enforce_constraints(items, positions, constraints);
    }
    let hints = constraint_axis_hints(constraints);
    let mut moved_any = false;
    for _ in 0..CONSTRAINT_ROUNDS {
        moved_any |= enforce_constraints(items, positions, constraints);
        let resolved =
            resolve_overlaps_preferred(items, positions, padding, clearance_passes, &hints);
        if !resolved {
            moved_any |= enforce_constraints(items, positions, constraints);
            return moved_any;
        }
        moved_any = true;
    }
    moved_any |= enforce_constraints(items, positions, constraints);
    moved_any
}

fn resolve_overlaps(
    items: &[LayoutItem],
    positions: &mut [FlowPoint],
    padding: f32,
    max_passes: usize,
) -> bool {
    resolve_overlaps_preferred(items, positions, padding, max_passes, &HashMap::new())
}

fn resolve_overlaps_preferred(
    items: &[LayoutItem],
    positions: &mut [FlowPoint],
    padding: f32,
    max_passes: usize,
    hints: &HashMap<(usize, usize), OverlapAxis>,
) -> bool {
    let n = items.len();
    let mut moved_any = false;
    for pass in 0..(max_passes * 2) {
        let alternate_axis = pass >= max_passes;
        let mut moved = false;
        for i in 0..n {
            for j in (i + 1)..n {
                if items[i].pinned && items[j].pinned {
                    continue;
                }
                let (wi, hi) = items[i].size;
                let (wj, hj) = items[j].size;
                let cxi = positions[i].x + wi * 0.5;
                let cyi = positions[i].y + hi * 0.5;
                let cxj = positions[j].x + wj * 0.5;
                let cyj = positions[j].y + hj * 0.5;
                let dx = cxj - cxi;
                let dy = cyj - cyi;
                let overlap_x = (wi + wj) * 0.5 + padding - dx.abs();
                let overlap_y = (hi + hj) * 0.5 + padding - dy.abs();
                if overlap_x <= 0.0 || overlap_y <= 0.0 {
                    continue;
                }
                let push_x_axis = match hints.get(&(i, j)) {
                    Some(OverlapAxis::PreferX) => true,
                    Some(OverlapAxis::PreferY) => false,
                    None => {
                        if alternate_axis {
                            overlap_x >= overlap_y
                        } else {
                            overlap_x < overlap_y
                        }
                    }
                };
                let (push_x, push_y) = if push_x_axis {
                    let sign = if dx >= 0.0 { 1.0 } else { -1.0 };
                    (sign * (overlap_x + 0.01), 0.0)
                } else {
                    let sign = if dy >= 0.0 { 1.0 } else { -1.0 };
                    (0.0, sign * (overlap_y + 0.01))
                };
                if items[i].pinned {
                    positions[j].x += push_x;
                    positions[j].y += push_y;
                } else if items[j].pinned {
                    positions[i].x -= push_x;
                    positions[i].y -= push_y;
                } else {
                    positions[i].x -= push_x * 0.5;
                    positions[i].y -= push_y * 0.5;
                    positions[j].x += push_x * 0.5;
                    positions[j].y += push_y * 0.5;
                }
                moved = true;
                moved_any = true;
            }
        }
        if !moved {
            break;
        }
    }
    moved_any
}

fn layout_preset_items(
    preset: LayoutPreset,
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    if items.is_empty() {
        return Vec::new();
    }
    match preset {
        LayoutPreset::Hierarchical => layout_hierarchical(items, edges, anchor),
        LayoutPreset::Horizontal => layout_horizontal(items, edges, anchor),
        LayoutPreset::Radial => layout_radial(items, edges, anchor),
        LayoutPreset::Grid => layout_grid(items, edges, anchor),
        LayoutPreset::Swimlane => layout_swimlane(items, edges, anchor),
        LayoutPreset::Dependency => layout_dependency(items, edges, anchor),
        LayoutPreset::Organic => layout_organic(items, edges, anchor),
    }
}

fn condense(n: usize, edges: &[(usize, usize)]) -> Condensation {
    let mut adj = vec![Vec::new(); n];
    let mut rev = vec![Vec::new(); n];
    for &(source, target) in edges {
        if source == target || source >= n || target >= n {
            continue;
        }
        adj[source].push(target);
        rev[target].push(source);
    }

    let mut visited = vec![false; n];
    let mut order = Vec::with_capacity(n);
    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut stack = vec![(start, 0usize)];
        while let Some(&(node, edge_index)) = stack.last() {
            if edge_index < adj[node].len() {
                let next = adj[node][edge_index];
                if let Some(top) = stack.last_mut() {
                    top.1 = edge_index + 1;
                }
                if !visited[next] {
                    visited[next] = true;
                    stack.push((next, 0));
                }
            } else {
                order.push(node);
                stack.pop();
            }
        }
    }

    let mut comp_of = vec![usize::MAX; n];
    let mut comp_count = 0usize;
    for &start in order.iter().rev() {
        if comp_of[start] != usize::MAX {
            continue;
        }
        comp_of[start] = comp_count;
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            for &next in &rev[node] {
                if comp_of[next] == usize::MAX {
                    comp_of[next] = comp_count;
                    stack.push(next);
                }
            }
        }
        comp_count += 1;
    }

    let mut comp_adj = vec![Vec::new(); comp_count];
    let mut comp_in = vec![0usize; comp_count];
    let mut seen = HashSet::new();
    for &(source, target) in edges {
        if source == target || source >= n || target >= n {
            continue;
        }
        let source_comp = comp_of[source];
        let target_comp = comp_of[target];
        if source_comp != target_comp && seen.insert((source_comp, target_comp)) {
            comp_adj[source_comp].push(target_comp);
            comp_in[target_comp] += 1;
        }
    }

    let mut indegree = comp_in.clone();
    let mut queue = VecDeque::new();
    for (comp, &deg) in indegree.iter().enumerate() {
        if deg == 0 {
            queue.push_back(comp);
        }
    }
    let mut comp_rank = vec![0usize; comp_count];
    let mut topo = Vec::with_capacity(comp_count);
    while let Some(comp) = queue.pop_front() {
        topo.push(comp);
        for &next in &comp_adj[comp] {
            if comp_rank[next] < comp_rank[comp] + 1 {
                comp_rank[next] = comp_rank[comp] + 1;
            }
            indegree[next] -= 1;
            if indegree[next] == 0 {
                queue.push_back(next);
            }
        }
    }
    let rank: Vec<usize> = comp_of.iter().map(|&comp| comp_rank[comp]).collect();
    Condensation {
        comp_of,
        rank,
        comp_adj,
        comp_in,
        topo,
    }
}

fn ranks_to_layers(rank: &[usize]) -> Vec<Vec<usize>> {
    let max_rank = rank.iter().copied().max().unwrap_or(0);
    let mut layers = vec![Vec::new(); max_rank + 1];
    for (item, &item_rank) in rank.iter().enumerate() {
        layers[item_rank].push(item);
    }
    layers
}

fn compare_tie_break(items: &[LayoutItem], a: usize, b: usize) -> std::cmp::Ordering {
    items[a]
        .orig_pos
        .x
        .total_cmp(&items[b].orig_pos.x)
        .then_with(|| items[a].id.as_str().cmp(items[b].id.as_str()))
}

fn order_layers_barycenter(
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    layers: &mut [Vec<usize>],
) {
    let n = items.len();
    let mut layer_of = vec![0usize; n];
    for (layer_index, layer) in layers.iter().enumerate() {
        for &item in layer {
            layer_of[item] = layer_index;
        }
    }
    for layer in layers.iter_mut() {
        layer.sort_by(|&a, &b| compare_tie_break(items, a, b));
    }
    let mut slot = vec![0usize; n];
    for layer in layers.iter() {
        for (index, &item) in layer.iter().enumerate() {
            slot[item] = index;
        }
    }

    let mut incoming = vec![Vec::new(); n];
    let mut outgoing = vec![Vec::new(); n];
    for &(source, target) in edges {
        if source == target || source >= n || target >= n {
            continue;
        }
        outgoing[source].push(target);
        incoming[target].push(source);
    }

    for (layer_index, layer) in layers.iter_mut().enumerate().skip(1) {
        let mut keyed: Vec<(usize, f32)> = layer
            .iter()
            .map(|&item| {
                let mut sum = 0.0f32;
                let mut count = 0usize;
                for &neighbor in &incoming[item] {
                    if layer_of[neighbor] + 1 == layer_index {
                        sum += slot[neighbor] as f32;
                        count += 1;
                    }
                }
                let barycenter = if count > 0 {
                    sum / count as f32
                } else {
                    slot[item] as f32
                };
                (item, barycenter)
            })
            .collect();
        keyed.sort_by(|&(a, bary_a), &(b, bary_b)| {
            bary_a
                .total_cmp(&bary_b)
                .then_with(|| compare_tie_break(items, a, b))
        });
        *layer = keyed.into_iter().map(|(item, _)| item).collect();
        for (index, &item) in layer.iter().enumerate() {
            slot[item] = index;
        }
    }

    if layers.len() < 2 {
        return;
    }
    for (layer_index, layer) in layers.iter_mut().enumerate().rev().skip(1) {
        let mut keyed: Vec<(usize, f32)> = layer
            .iter()
            .map(|&item| {
                let mut sum = 0.0f32;
                let mut count = 0usize;
                for &neighbor in &outgoing[item] {
                    if layer_of[neighbor] == layer_index + 1 {
                        sum += slot[neighbor] as f32;
                        count += 1;
                    }
                }
                let barycenter = if count > 0 {
                    sum / count as f32
                } else {
                    slot[item] as f32
                };
                (item, barycenter)
            })
            .collect();
        keyed.sort_by(|&(a, bary_a), &(b, bary_b)| {
            bary_a
                .total_cmp(&bary_b)
                .then_with(|| compare_tie_break(items, a, b))
        });
        *layer = keyed.into_iter().map(|(item, _)| item).collect();
        for (index, &item) in layer.iter().enumerate() {
            slot[item] = index;
        }
    }
}

fn layout_hierarchical(
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    let n = items.len();
    let condensation = condense(n, edges);
    let mut layers = ranks_to_layers(&condensation.rank);
    order_layers_barycenter(items, edges, &mut layers);

    let row_widths: Vec<f32> = layers
        .iter()
        .map(|layer| {
            let total: f32 = layer.iter().map(|&item| items[item].size.0).sum();
            total + SIBLING_GAP * layer.len().saturating_sub(1) as f32
        })
        .collect();
    let widest = row_widths.iter().copied().fold(0.0f32, f32::max);

    let mut positions = vec![FlowPoint::default(); n];
    let mut cursor_y = 0.0f32;
    for (layer_index, layer) in layers.iter().enumerate() {
        let row_height = layer
            .iter()
            .map(|&item| items[item].size.1)
            .fold(0.0f32, f32::max);
        let mut cursor_x = (widest - row_widths[layer_index]) * 0.5;
        for &item in layer {
            let (width, height) = items[item].size;
            positions[item] = FlowPoint::new(cursor_x, cursor_y + (row_height - height) * 0.5);
            cursor_x += width + SIBLING_GAP;
        }
        cursor_y += row_height + RANK_GAP;
    }
    finalize_positions(items, positions, anchor)
}

fn layout_horizontal(
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    let n = items.len();
    let condensation = condense(n, edges);
    let mut layers = ranks_to_layers(&condensation.rank);
    order_layers_barycenter(items, edges, &mut layers);

    let col_heights: Vec<f32> = layers
        .iter()
        .map(|layer| {
            let total: f32 = layer.iter().map(|&item| items[item].size.1).sum();
            total + HORIZONTAL_ROW_GAP * layer.len().saturating_sub(1) as f32
        })
        .collect();
    let tallest = col_heights.iter().copied().fold(0.0f32, f32::max);

    let mut positions = vec![FlowPoint::default(); n];
    let mut cursor_x = 0.0f32;
    for (layer_index, layer) in layers.iter().enumerate() {
        let col_width = layer
            .iter()
            .map(|&item| items[item].size.0)
            .fold(0.0f32, f32::max);
        let mut cursor_y = (tallest - col_heights[layer_index]) * 0.5;
        for &item in layer {
            let (width, height) = items[item].size;
            positions[item] = FlowPoint::new(cursor_x + (col_width - width) * 0.5, cursor_y);
            cursor_y += height + HORIZONTAL_ROW_GAP;
        }
        cursor_x += col_width + HORIZONTAL_COL_GAP;
    }
    finalize_positions(items, positions, anchor)
}

fn layout_radial(
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    let n = items.len();
    if n == 0 {
        return Vec::new();
    }
    let mut total_degree = vec![0usize; n];
    let mut in_degree = vec![0usize; n];
    let mut undirected = vec![Vec::new(); n];
    for &(source, target) in edges {
        if source == target || source >= n || target >= n {
            continue;
        }
        total_degree[source] += 1;
        total_degree[target] += 1;
        in_degree[target] += 1;
        undirected[source].push(target);
        undirected[target].push(source);
    }

    let mut hub = 0usize;
    for index in 1..n {
        let better = total_degree[index] > total_degree[hub]
            || (total_degree[index] == total_degree[hub] && in_degree[index] < in_degree[hub]);
        if better {
            hub = index;
        }
    }

    let mut ring = vec![usize::MAX; n];
    let mut parent: Vec<Option<usize>> = vec![None; n];
    let mut queue = VecDeque::new();
    ring[hub] = 0;
    queue.push_back(hub);
    let mut max_ring = 0usize;
    while let Some(node) = queue.pop_front() {
        for &neighbor in &undirected[node] {
            if ring[neighbor] != usize::MAX {
                continue;
            }
            ring[neighbor] = ring[node] + 1;
            parent[neighbor] = Some(node);
            max_ring = max_ring.max(ring[neighbor]);
            queue.push_back(neighbor);
        }
    }
    let disconnected_ring = max_ring + 1;
    for item_ring in &mut ring {
        if *item_ring == usize::MAX {
            *item_ring = disconnected_ring;
        }
    }

    let mut ring_members = vec![Vec::new(); max_ring + 2];
    for (item, &item_ring) in ring.iter().enumerate() {
        if item_ring < ring_members.len() {
            ring_members[item_ring].push(item);
        }
    }

    let mut positions = vec![FlowPoint::default(); n];
    let mut angles = vec![0.0f32; n];
    let hub_size = items[hub].size;
    positions[hub] = FlowPoint::new(-hub_size.0 * 0.5, -hub_size.1 * 0.5);
    angles[hub] = 0.0;

    for (ring_index, ring_slot) in ring_members.iter_mut().enumerate().skip(1) {
        let mut members = std::mem::take(ring_slot);
        if members.is_empty() {
            continue;
        }
        members.sort_by(|&a, &b| {
            let angle_a = parent[a].map_or(0.0, |parent_item| angles[parent_item]);
            let angle_b = parent[b].map_or(0.0, |parent_item| angles[parent_item]);
            angle_a.total_cmp(&angle_b).then_with(|| a.cmp(&b))
        });
        let mut circumference_needed = 0.0f32;
        for &item in &members {
            let (width, height) = items[item].size;
            circumference_needed += width.hypot(height) + RADIAL_ITEM_GAP;
        }
        let min_step_radius = ring_index as f32 * RADIAL_RING_STEP;
        let radius = min_step_radius.max(circumference_needed / (2.0 * PI));
        let count = members.len();
        for (slot, &item) in members.iter().enumerate() {
            let theta = -PI * 0.5 + 2.0 * PI * slot as f32 / count as f32;
            angles[item] = theta;
            let (width, height) = items[item].size;
            let center_x = radius * theta.cos();
            let center_y = radius * theta.sin();
            positions[item] = FlowPoint::new(center_x - width * 0.5, center_y - height * 0.5);
        }
    }
    finalize_positions(items, positions, anchor)
}

fn layout_grid(
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    let n = items.len();
    let condensation = condense(n, edges);
    let mut order: Vec<usize> = (0..n).filter(|&item| !items[item].pinned).collect();
    order.sort_by(|&a, &b| {
        condensation.rank[a]
            .cmp(&condensation.rank[b])
            .then_with(|| items[a].orig_pos.y.total_cmp(&items[b].orig_pos.y))
            .then_with(|| items[a].orig_pos.x.total_cmp(&items[b].orig_pos.x))
            .then_with(|| items[a].id.as_str().cmp(items[b].id.as_str()))
    });
    let mut positions = vec![FlowPoint::default(); n];
    if order.is_empty() {
        return finalize_positions(items, positions, anchor);
    }
    let cols = (order.len() as f32).sqrt().ceil().max(1.0) as usize;
    let rows = order.len().div_ceil(cols);
    let mut col_widths = vec![0.0f32; cols];
    let mut row_heights = vec![0.0f32; rows];
    for (slot, &item) in order.iter().enumerate() {
        let row = slot / cols;
        let col = slot % cols;
        col_widths[col] = col_widths[col].max(items[item].size.0);
        row_heights[row] = row_heights[row].max(items[item].size.1);
    }
    let mut col_x = vec![0.0f32; cols];
    let mut cursor = 0.0f32;
    for (col, width) in col_widths.iter().enumerate() {
        col_x[col] = cursor;
        cursor += width + GRID_GAP_X;
    }
    let mut row_y = vec![0.0f32; rows];
    let mut cursor = 0.0f32;
    for (row, height) in row_heights.iter().enumerate() {
        row_y[row] = cursor;
        cursor += height + GRID_GAP_Y;
    }
    for (slot, &item) in order.iter().enumerate() {
        let row = slot / cols;
        let col = slot % cols;
        let (width, height) = items[item].size;
        positions[item] = FlowPoint::new(
            col_x[col] + (col_widths[col] - width) * 0.5,
            row_y[row] + (row_heights[row] - height) * 0.5,
        );
    }
    finalize_positions(items, positions, anchor)
}

fn layout_internal_row(
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    let n = items.len();
    if n == 0 {
        return Vec::new();
    }
    let condensation = condense(n, edges);
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        condensation.rank[a]
            .cmp(&condensation.rank[b])
            .then_with(|| compare_tie_break(items, a, b))
    });
    let row_height = items.iter().map(|item| item.size.1).fold(0.0f32, f32::max);
    let mut positions = vec![FlowPoint::default(); n];
    let mut cursor_x = 0.0f32;
    for item in order {
        let (width, height) = items[item].size;
        positions[item] = FlowPoint::new(cursor_x, (row_height - height) * 0.5);
        cursor_x += width + SWIMLANE_GAP_X;
    }
    finalize_positions(items, positions, anchor)
}

fn sort_lane_items(lane: &mut [usize], items: &[LayoutItem], rank: &[usize]) {
    lane.sort_by(|&a, &b| {
        rank[a]
            .cmp(&rank[b])
            .then_with(|| compare_tie_break(items, a, b))
    });
}

fn average_rank(lane: &[usize], rank: &[usize]) -> f32 {
    if lane.is_empty() {
        return 0.0;
    }
    let total: usize = lane.iter().map(|&item| rank[item]).sum();
    total as f32 / lane.len() as f32
}

fn layout_swimlane(
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    let n = items.len();
    let condensation = condense(n, edges);
    let rank = &condensation.rank;

    let mut boundary_lanes: Vec<Vec<usize>> = Vec::new();
    let mut non_boundary: Vec<usize> = Vec::new();
    for (item, entry) in items.iter().enumerate() {
        if entry.is_expanded_boundary {
            boundary_lanes.push(vec![item]);
        } else {
            non_boundary.push(item);
        }
    }
    boundary_lanes.sort_by(|a, b| {
        let a_item = a[0];
        let b_item = b[0];
        items[a_item]
            .orig_pos
            .y
            .total_cmp(&items[b_item].orig_pos.y)
            .then_with(|| items[a_item].id.as_str().cmp(items[b_item].id.as_str()))
    });

    let mut semantic_lanes: Vec<(u8, f32, Vec<usize>)> = Vec::new();
    if !non_boundary.is_empty() {
        let first_tier = items[non_boundary[0]].kind_group;
        let single_tier = non_boundary
            .iter()
            .all(|&item| items[item].kind_group == first_tier);
        if single_tier {
            let mut by_type: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for &item in &non_boundary {
                let key = items[item].node_type.clone().unwrap_or_default();
                by_type.entry(key).or_default().push(item);
            }
            if by_type.len() > 1 {
                for (key, mut lane) in by_type {
                    sort_lane_items(&mut lane, items, rank);
                    let average = average_rank(&lane, rank);
                    let _ = key;
                    semantic_lanes.push((first_tier, average, lane));
                }
            } else if non_boundary.len() >= 4 {
                let mut ordered = non_boundary.clone();
                sort_lane_items(&mut ordered, items, rank);
                let mid = ordered.len().div_ceil(2);
                let second = ordered.split_off(mid);
                let average_first = average_rank(&ordered, rank);
                let average_second = average_rank(&second, rank);
                semantic_lanes.push((first_tier, average_first, ordered));
                semantic_lanes.push((first_tier, average_second, second));
            } else {
                let mut lane = non_boundary.clone();
                sort_lane_items(&mut lane, items, rank);
                let average = average_rank(&lane, rank);
                semantic_lanes.push((first_tier, average, lane));
            }
        } else {
            let mut by_tier: BTreeMap<u8, Vec<usize>> = BTreeMap::new();
            for &item in &non_boundary {
                by_tier
                    .entry(items[item].kind_group)
                    .or_default()
                    .push(item);
            }
            for (tier, mut lane) in by_tier {
                sort_lane_items(&mut lane, items, rank);
                let average = average_rank(&lane, rank);
                semantic_lanes.push((tier, average, lane));
            }
        }
    }
    semantic_lanes.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| {
                let a_first = a.2.first().copied();
                let b_first = b.2.first().copied();
                match (a_first, b_first) {
                    (Some(a_item), Some(b_item)) => {
                        items[a_item].id.as_str().cmp(items[b_item].id.as_str())
                    }
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                }
            })
    });

    let lanes = boundary_lanes
        .into_iter()
        .chain(semantic_lanes.into_iter().map(|(_, _, lane)| lane));
    let mut positions = vec![FlowPoint::default(); n];
    let mut cursor_y = 0.0f32;
    for lane in lanes {
        let lane_height = lane
            .iter()
            .map(|&item| items[item].size.1)
            .fold(0.0f32, f32::max);
        let mut cursor_x = 0.0f32;
        for item in lane {
            let (width, height) = items[item].size;
            positions[item] = FlowPoint::new(cursor_x, cursor_y + (lane_height - height) * 0.5);
            cursor_x += width + SWIMLANE_GAP_X;
        }
        cursor_y += lane_height + SWIMLANE_LANE_GAP_Y;
    }
    finalize_positions(items, positions, anchor)
}

fn layout_dependency(
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    let n = items.len();
    let condensation = condense(n, edges);
    let comp_count = condensation.comp_adj.len();
    let mut asap = vec![0usize; comp_count];
    for (item, &item_rank) in condensation.rank.iter().enumerate() {
        asap[condensation.comp_of[item]] = item_rank;
    }
    let max_rank = asap.iter().copied().max().unwrap_or(0);
    let mut alap = vec![0usize; comp_count];
    for &comp in condensation.topo.iter().rev() {
        if condensation.comp_adj[comp].is_empty() {
            if condensation.comp_in[comp] == 0 {
                alap[comp] = 0;
            } else {
                alap[comp] = max_rank;
            }
            continue;
        }
        let mut value = usize::MAX;
        for &target in &condensation.comp_adj[comp] {
            value = value.min(alap[target].saturating_sub(1));
        }
        alap[comp] = if value == usize::MAX { 0 } else { value };
    }

    let column_of: Vec<usize> = condensation
        .comp_of
        .iter()
        .map(|&comp| alap[comp])
        .collect();
    let max_column = column_of.iter().copied().max().unwrap_or(0);
    let mut columns = vec![Vec::new(); max_column + 1];
    for (item, &column) in column_of.iter().enumerate() {
        columns[column].push(item);
    }
    for column in &mut columns {
        column.sort_by(|&a, &b| {
            items[a]
                .orig_pos
                .y
                .total_cmp(&items[b].orig_pos.y)
                .then_with(|| items[a].orig_pos.x.total_cmp(&items[b].orig_pos.x))
                .then_with(|| items[a].id.as_str().cmp(items[b].id.as_str()))
        });
    }
    let mut slot = vec![0.0f32; n];
    for column in &columns {
        for (index, &item) in column.iter().enumerate() {
            slot[item] = index as f32;
        }
    }
    let mut outgoing = vec![Vec::new(); n];
    for &(source, target) in edges {
        if source == target || source >= n || target >= n {
            continue;
        }
        outgoing[source].push(target);
    }
    for column_index in (0..columns.len()).rev() {
        if columns[column_index].is_empty() {
            continue;
        }
        let mut keyed: Vec<(usize, f32)> = columns[column_index]
            .iter()
            .map(|&item| {
                let mut sum = 0.0f32;
                let mut count = 0usize;
                for &consumer in &outgoing[item] {
                    if column_of[consumer] > column_index {
                        sum += slot[consumer];
                        count += 1;
                    }
                }
                let barycenter = if count > 0 {
                    sum / count as f32
                } else {
                    slot[item]
                };
                (item, barycenter)
            })
            .collect();
        keyed.sort_by(|&(a, bary_a), &(b, bary_b)| {
            bary_a
                .total_cmp(&bary_b)
                .then_with(|| items[a].orig_pos.y.total_cmp(&items[b].orig_pos.y))
                .then_with(|| items[a].orig_pos.x.total_cmp(&items[b].orig_pos.x))
                .then_with(|| items[a].id.as_str().cmp(items[b].id.as_str()))
        });
        columns[column_index] = keyed.into_iter().map(|(item, _)| item).collect();
        for (index, &item) in columns[column_index].iter().enumerate() {
            slot[item] = index as f32;
        }
    }

    let non_empty: Vec<&Vec<usize>> = columns.iter().filter(|column| !column.is_empty()).collect();
    let col_widths: Vec<f32> = non_empty
        .iter()
        .map(|column| {
            column
                .iter()
                .map(|&item| items[item].size.0)
                .fold(0.0f32, f32::max)
        })
        .collect();
    let col_heights: Vec<f32> = non_empty
        .iter()
        .map(|column| {
            let total: f32 = column.iter().map(|&item| items[item].size.1).sum();
            total + DEPENDENCY_ROW_GAP * column.len().saturating_sub(1) as f32
        })
        .collect();
    let tallest = col_heights.iter().copied().fold(0.0f32, f32::max);
    let mut positions = vec![FlowPoint::default(); n];
    let mut cursor_x = 0.0f32;
    for (column_index, column) in non_empty.iter().enumerate() {
        let col_width = col_widths[column_index];
        let mut cursor_y = (tallest - col_heights[column_index]) * 0.5;
        for &item in column.iter() {
            let (width, height) = items[item].size;
            positions[item] = FlowPoint::new(cursor_x + (col_width - width) * 0.5, cursor_y);
            cursor_y += height + DEPENDENCY_ROW_GAP;
        }
        cursor_x += col_width + DEPENDENCY_COL_GAP;
    }
    finalize_positions(items, positions, anchor)
}

fn layout_organic(
    items: &[LayoutItem],
    edges: &[(usize, usize)],
    anchor: FlowPoint,
) -> Vec<FlowPoint> {
    let n = items.len();
    let condensation = condense(n, edges);

    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for item in items {
        min_x = min_x.min(item.orig_pos.x);
        min_y = min_y.min(item.orig_pos.y);
        max_x = max_x.max(item.orig_pos.x + item.size.0);
        max_y = max_y.max(item.orig_pos.y + item.size.1);
    }
    let center = ((min_x + max_x) * 0.5, (min_y + max_y) * 0.5);

    let mut order: Vec<usize> = (0..n).filter(|&item| !items[item].pinned).collect();
    order.sort_by(|&a, &b| {
        condensation.rank[a]
            .cmp(&condensation.rank[b])
            .then_with(|| items[a].id.as_str().cmp(items[b].id.as_str()))
    });

    let mut positions = vec![FlowPoint::default(); n];
    for (item, entry) in items.iter().enumerate() {
        if entry.pinned {
            positions[item] = entry.orig_pos;
        }
    }
    for (slot, &item) in order.iter().enumerate() {
        let (width, height) = items[item].size;
        let angle = slot as f32 * ORGANIC_GOLDEN_ANGLE;
        let radius = 120.0 * ((slot + 1) as f32).sqrt();
        positions[item] = FlowPoint::new(
            center.0 + angle.cos() * radius - width * 0.5,
            center.1 + angle.sin() * radius - height * 0.5,
        );
    }

    for iteration in 0..ORGANIC_ITERATIONS {
        let mut fx = vec![0.0f32; n];
        let mut fy = vec![0.0f32; n];
        let centers: Vec<(f32, f32)> = items
            .iter()
            .enumerate()
            .map(|(item, entry)| entry.center(positions[item]))
            .collect();

        for i in 0..n {
            for j in (i + 1)..n {
                let (cxi, cyi) = centers[i];
                let (cxj, cyj) = centers[j];
                let dx = cxj - cxi;
                let dy = cyj - cyi;
                let dist_sq = (dx * dx + dy * dy).max(400.0);
                let dist = dist_sq.sqrt();
                let size_factor =
                    ((items[i].size.0 + items[i].size.1 + items[j].size.0 + items[j].size.1)
                        / 480.0)
                        .max(0.5);
                let force = 60_000.0 * size_factor / dist_sq;
                let ux = dx / dist;
                let uy = dy / dist;
                fx[i] -= ux * force;
                fy[i] -= uy * force;
                fx[j] += ux * force;
                fy[j] += uy * force;
            }
        }

        for &(source, target) in edges {
            if source == target || source >= n || target >= n {
                continue;
            }
            let (cx_s, cy_s) = centers[source];
            let (cx_t, cy_t) = centers[target];
            let dx = cx_t - cx_s;
            let dy = cy_t - cy_s;
            let dist = (dx * dx + dy * dy).sqrt().max(1.0);
            let displacement = dist - ORGANIC_IDEAL_LENGTH;
            let force = displacement * 0.06;
            let ux = dx / dist;
            let uy = dy / dist;
            fx[source] += ux * force;
            fy[source] += uy * force;
            fx[target] -= ux * force;
            fy[target] -= uy * force;
        }

        let progress = iteration as f32 / (ORGANIC_ITERATIONS - 1) as f32;
        let max_step = 28.0 + (3.0 - 28.0) * progress;
        for item in 0..n {
            if items[item].pinned {
                continue;
            }
            let (cx, cy) = centers[item];
            fx[item] += (center.0 - cx) * 0.02;
            fy[item] += (center.1 - cy) * 0.02;
            let magnitude = (fx[item] * fx[item] + fy[item] * fy[item]).sqrt();
            let scale = if magnitude > max_step {
                max_step / magnitude
            } else if magnitude > 0.0 {
                1.0
            } else {
                0.0
            };
            positions[item].x += fx[item] * scale;
            positions[item].y += fy[item] * scale;
        }
    }

    let mut positions = finalize_positions(items, positions, anchor);
    resolve_overlaps(
        items,
        &mut positions,
        ORGANIC_OVERLAP_PADDING,
        ORGANIC_OVERLAP_PASSES,
    );
    positions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{FlowEdge, FlowNode, FrameStyle, FrameTitleStyle, LayoutConstraint};

    #[test]
    fn force_step_separates_nodes_and_respects_pinned_dragging_nodes() {
        let mut a = FlowNode::new("a", 100.0, 100.0);
        a.dragging = true;
        let b = FlowNode::new("b", 120.0, 105.0);
        let mut hidden = FlowNode::new("h", 100.0, 100.0);
        hidden.hidden = true;
        let mut state = FlowState::new(vec![a, b, hidden], vec![FlowEdge::new("e", "a", "b")]);

        let disp = state.apply_force_step(&ForceLayoutConfig::default());
        assert!(disp > 0.0);
        assert_eq!(state.nodes[0].position, FlowPoint::new(100.0, 100.0));
        assert_ne!(state.nodes[1].position, FlowPoint::new(120.0, 105.0));
        assert_eq!(state.nodes[2].position, FlowPoint::new(100.0, 100.0));
    }

    #[test]
    fn resolve_collisions_separates_overlapping_nodes() {
        let mut state = FlowState::new(
            vec![FlowNode::new("a", 0.0, 0.0), FlowNode::new("b", 10.0, 5.0)],
            vec![],
        );
        assert!(state.resolve_collisions(20.0));
        let dist = (state.nodes[1].position.x - state.nodes[0].position.x)
            .hypot(state.nodes[1].position.y - state.nodes[0].position.y);
        assert!(dist > 12.0);
    }

    fn branching_cycle_state() -> FlowState {
        let nodes = vec![
            FlowNode::new("a", 900.0, 700.0),
            FlowNode::new("b", 1100.0, 650.0),
            FlowNode::new("c", 960.0, 880.0),
            FlowNode::new("d", 1220.0, 860.0),
            FlowNode::new("e", 1070.0, 1000.0),
            FlowNode::new("f", 820.0, 950.0),
        ];
        let edges = vec![
            FlowEdge::new("ab", "a", "b"),
            FlowEdge::new("ac", "a", "c"),
            FlowEdge::new("bd", "b", "d"),
            FlowEdge::new("cd", "c", "d"),
            FlowEdge::new("de", "d", "e"),
            FlowEdge::new("eb", "e", "b"),
            FlowEdge::new("cf", "c", "f"),
        ];
        FlowState::new(nodes, edges)
    }

    fn rects_overlap(a: FlowPoint, a_size: (f32, f32), b: FlowPoint, b_size: (f32, f32)) -> bool {
        a.x < b.x + b_size.0 && a.x + a_size.0 > b.x && a.y < b.y + b_size.1 && a.y + a_size.1 > b.y
    }

    #[test]
    fn preset_ids_labels_summaries_round_trip_and_serde() {
        assert_eq!(LayoutPreset::ALL.len(), 7);
        let expected = [
            ("hierarchical", "Hierarchical", "Top-to-bottom flow ranks"),
            ("horizontal", "Horizontal", "Left-to-right pipeline stages"),
            ("radial", "Radial", "Hub-centered concentric rings"),
            ("grid", "Grid", "Balanced rows and columns"),
            ("swimlane", "Swimlane", "Grouped horizontal lanes"),
            ("dependency", "Dependency", "Critical-path dependency tiers"),
            ("organic", "Organic", "Force-settled natural cluster"),
        ];
        for (preset, (id, label, summary)) in LayoutPreset::ALL.into_iter().zip(expected) {
            assert_eq!(preset.id(), id);
            assert_eq!(preset.label(), label);
            assert_eq!(preset.summary(), summary);
            assert_eq!(LayoutPreset::from_id(id), Some(preset));
            assert_eq!(LayoutPreset::from_id(&id.to_uppercase()), Some(preset));
            assert_eq!(LayoutPreset::from_id("unknown"), None);
            let json = serde_json::to_string(&preset).expect("serialize preset");
            assert_eq!(json, format!("\"{id}\""));
            let decoded: LayoutPreset = serde_json::from_str(&json).expect("deserialize preset");
            assert_eq!(decoded, preset);
        }
    }

    #[test]
    fn all_presets_are_deterministic_overlap_free_and_distinct() {
        let state = branching_cycle_state();
        let dims: HashMap<NodeId, (f32, f32)> = state
            .nodes
            .iter()
            .map(|node| {
                (
                    node.id.clone(),
                    node.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT),
                )
            })
            .collect();
        let mut plans = Vec::new();
        for preset in LayoutPreset::ALL {
            let first = state.compute_layout(preset);
            let second = state.compute_layout(preset);
            assert_eq!(first, second, "preset {preset:?} must be deterministic");
            assert_eq!(first.preset, preset);
            assert_eq!(first.pinned_count, 0);
            assert_eq!(first.positions.len(), state.nodes.len());
            assert!(first.moved_count > 0);

            for i in 0..state.nodes.len() {
                for j in (i + 1)..state.nodes.len() {
                    let a = &state.nodes[i];
                    let b = &state.nodes[j];
                    let Some(&pos_a) = first.positions.get(&a.id) else {
                        panic!("missing position for {}", a.id);
                    };
                    let Some(&pos_b) = first.positions.get(&b.id) else {
                        panic!("missing position for {}", b.id);
                    };
                    assert!(
                        !rects_overlap(pos_a, dims[&a.id], pos_b, dims[&b.id]),
                        "preset {preset:?} overlaps {} and {}",
                        a.id,
                        b.id
                    );
                }
            }
            plans.push(first);
        }
        for i in 0..plans.len() {
            for j in (i + 1)..plans.len() {
                assert_ne!(
                    plans[i].positions, plans[j].positions,
                    "{:?} and {:?} must produce distinct geometry",
                    plans[i].preset, plans[j].preset
                );
            }
        }

        let by_preset = |preset: LayoutPreset| -> &LayoutPlan {
            plans
                .iter()
                .find(|plan| plan.preset == preset)
                .expect("preset present")
        };

        let hierarchical = by_preset(LayoutPreset::Hierarchical);
        let pos = |plan: &LayoutPlan, id: &str| plan.positions[&NodeId::from(id)];
        assert!(pos(hierarchical, "c").y > pos(hierarchical, "a").y);
        assert!(pos(hierarchical, "b").y > pos(hierarchical, "c").y);
        assert!(pos(hierarchical, "f").y > pos(hierarchical, "c").y);

        let horizontal = by_preset(LayoutPreset::Horizontal);
        assert!(pos(horizontal, "c").x > pos(horizontal, "a").x);
        assert!(pos(horizontal, "b").x > pos(horizontal, "c").x);
        assert!(pos(horizontal, "d").x > pos(horizontal, "c").x);
        assert!(pos(horizontal, "f").x > pos(horizontal, "c").x);

        let radial = by_preset(LayoutPreset::Radial);
        let center_of = |id: &str| {
            let p = pos(radial, id);
            (
                p.x + dims[&NodeId::from(id)].0 * 0.5,
                p.y + dims[&NodeId::from(id)].1 * 0.5,
            )
        };
        let hub = center_of("c");
        let radius = |id: &str| {
            let c = center_of(id);
            (c.0 - hub.0).hypot(c.1 - hub.1)
        };
        assert!((radius("a") - radius("d")).abs() < 0.5);
        assert!((radius("d") - radius("f")).abs() < 0.5);
        assert!(radius("b") > radius("a") + 100.0);
        assert!((radius("b") - radius("e")).abs() < 0.5);

        let grid = by_preset(LayoutPreset::Grid);
        let mut grid_xs: Vec<f32> = grid.positions.values().map(|p| p.x.round()).collect();
        grid_xs.sort_by(|a, b| a.total_cmp(b));
        grid_xs.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        assert_eq!(grid_xs.len(), 3);
        let mut grid_ys: Vec<f32> = grid.positions.values().map(|p| p.y.round()).collect();
        grid_ys.sort_by(|a, b| a.total_cmp(b));
        grid_ys.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        assert_eq!(grid_ys.len(), 2);

        let swimlane = by_preset(LayoutPreset::Swimlane);
        let mut lane_ys: Vec<f32> = swimlane.positions.values().map(|p| p.y.round()).collect();
        lane_ys.sort_by(|a, b| a.total_cmp(b));
        lane_ys.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        assert_eq!(lane_ys.len(), 2);

        let dependency = by_preset(LayoutPreset::Dependency);
        assert!((pos(dependency, "f").x - pos(dependency, "b").x).abs() < 0.5);
        assert!((pos(dependency, "f").x - pos(dependency, "d").x).abs() < 0.5);
        assert!(pos(dependency, "f").x > pos(dependency, "c").x);
        assert!(pos(horizontal, "f").x > pos(horizontal, "c").x);
    }

    #[test]
    fn locked_and_non_draggable_nodes_stay_pinned_across_all_presets() {
        for preset in LayoutPreset::ALL {
            let mut state = branching_cycle_state();
            let locked_id: NodeId = "c".into();
            let non_draggable_id: NodeId = "e".into();
            let locked_index = state.node_index(&locked_id).expect("locked node");
            let non_draggable_index = state
                .node_index(&non_draggable_id)
                .expect("non-draggable node");
            state.nodes[locked_index].locked = true;
            state.nodes[non_draggable_index].draggable = false;
            let locked_orig = state.nodes[locked_index].position;
            let non_draggable_orig = state.nodes[non_draggable_index].position;

            let plan = state.compute_layout(preset);
            assert_eq!(plan.pinned_count, 2);
            assert!(!plan.positions.contains_key(&locked_id));
            assert!(!plan.positions.contains_key(&non_draggable_id));
            assert_eq!(plan.positions.len(), state.nodes.len() - 2);

            assert!(state.apply_layout_plan(&plan));
            let locked_pos = state.nodes[locked_index].position;
            let non_draggable_pos = state.nodes[non_draggable_index].position;
            assert_eq!(locked_pos, locked_orig);
            assert_eq!(non_draggable_pos, non_draggable_orig);

            let dims = |index: usize| {
                state.nodes[index].dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT)
            };
            for (index, node) in state.nodes.iter().enumerate() {
                if index == locked_index || index == non_draggable_index {
                    continue;
                }
                assert!(
                    !rects_overlap(node.position, dims(index), locked_pos, dims(locked_index)),
                    "preset {preset:?}: {} at {:?} overlaps locked c at {:?}",
                    node.id,
                    node.position,
                    locked_pos
                );
                assert!(
                    !rects_overlap(
                        node.position,
                        dims(index),
                        non_draggable_pos,
                        dims(non_draggable_index)
                    ),
                    "preset {preset:?}: {} overlaps non-draggable node",
                    node.id
                );
            }
        }
    }

    #[test]
    fn freehand_ink_nodes_are_skipped_and_untouched() {
        let mut ink = FlowNode::new("ink", 42.0, 77.0);
        ink.stroke_points = vec![FlowPoint::new(0.1, 0.2), FlowPoint::new(0.8, 0.9)];
        let mut state = branching_cycle_state();
        state.nodes.push(ink);
        let ink_index = state.nodes.len() - 1;
        let ink_orig = state.nodes[ink_index].position;

        for preset in LayoutPreset::ALL {
            let plan = state.compute_layout(preset);
            assert!(!plan.positions.contains_key(&NodeId::from("ink")));
            assert!(!plan.sizes.contains_key(&NodeId::from("ink")));
            assert_eq!(plan.pinned_count, 0);
            assert_eq!(plan.positions.len(), 6);
            let applied = state.apply_layout_plan(&plan);
            if applied {
                assert_eq!(state.nodes[ink_index].position, ink_orig);
            }
        }
    }

    fn boundary_state(boundary_locked: bool) -> FlowState {
        let mut boundary = FlowNode::new("box", 100.0, 100.0)
            .node_type("Boundary")
            .size(520.0, 360.0);
        boundary.locked = boundary_locked;
        let children = ["c1", "c2", "c3", "c4"]
            .into_iter()
            .enumerate()
            .map(|(index, id)| {
                FlowNode::new(
                    id,
                    140.0 + index as f32 * 70.0,
                    160.0 + (index % 2) as f32 * 90.0,
                )
                .parent("box")
                .size(160.0, 70.0)
            });
        let mut nodes = vec![boundary];
        nodes.extend(children);
        let edges = vec![
            FlowEdge::new("e1", "c1", "c2"),
            FlowEdge::new("e2", "c1", "c3"),
            FlowEdge::new("e3", "c2", "c4"),
            FlowEdge::new("e4", "c3", "c4"),
        ];
        FlowState::new(nodes, edges)
    }

    #[test]
    fn expanded_boundaries_wrap_children_with_header_padding() {
        for preset in LayoutPreset::ALL {
            let mut state = boundary_state(false);
            let box_index = state.node_index(&NodeId::from("box")).expect("box");
            let original_box = state.nodes[box_index].position;
            let original_size = (
                state.nodes[box_index].width.unwrap_or(0.0),
                state.nodes[box_index].height.unwrap_or(0.0),
            );

            let plan = state.compute_layout(preset);
            assert!(plan.positions.contains_key(&NodeId::from("box")));
            assert_eq!(plan.pinned_count, 0);

            assert!(state.apply_layout_plan(&plan));
            let box_pos = state.nodes[box_index].position;
            let box_size = (
                state.nodes[box_index].width.expect("computed width"),
                state.nodes[box_index].height.expect("computed height"),
            );
            assert!(box_size.0 >= MIN_BOUNDARY_WIDTH - 0.01);
            assert!(box_size.1 >= MIN_BOUNDARY_HEIGHT - 0.01);
            if (box_size.0 - original_size.0).abs() > 0.5
                || (box_size.1 - original_size.1).abs() > 0.5
            {
                assert!(plan.sizes.contains_key(&NodeId::from("box")));
            }
            if box_pos != original_box {
                assert!(original_box != box_pos);
            }

            for id in ["c1", "c2", "c3", "c4"] {
                let index = state.node_index(&NodeId::from(id)).expect("child");
                let child_pos = state.nodes[index].position;
                let (child_w, child_h) = state.nodes[index].dimensions_or(180.0, 80.0);
                let offset_x = child_pos.x - box_pos.x;
                let offset_y = child_pos.y - box_pos.y;
                assert!(
                    offset_x >= BOUNDARY_PAD_LEFT - 0.6 && offset_y >= BOUNDARY_PAD_TOP - 0.6,
                    "preset {preset:?} child {id} header padding: x={offset_x}, y={offset_y}"
                );
                assert!(
                    offset_x + child_w <= box_size.0 - BOUNDARY_PAD_RIGHT + 0.6,
                    "preset {preset:?} child {id} right overflow"
                );
                assert!(
                    offset_y + child_h <= box_size.1 - BOUNDARY_PAD_BOTTOM + 0.6,
                    "preset {preset:?} child {id} bottom overflow"
                );
            }
        }
    }

    #[test]
    fn locked_expanded_boundary_stays_fixed_and_contains_unlocked_children() {
        let mut state = boundary_state(true);
        let box_index = state.node_index(&NodeId::from("box")).expect("box");
        let box_orig = state.nodes[box_index].position;
        let box_size = state.nodes[box_index].dimensions_or(180.0, 80.0);
        let plan = state.compute_layout(LayoutPreset::Hierarchical);
        assert!(!plan.positions.contains_key(&NodeId::from("box")));
        assert!(!plan.sizes.contains_key(&NodeId::from("box")));
        assert_eq!(plan.pinned_count, 1);
        assert!(state.apply_layout_plan(&plan));
        assert_eq!(state.nodes[box_index].position, box_orig);
        assert_eq!(state.nodes[box_index].dimensions_or(180.0, 80.0), box_size);
        for id in ["c1", "c2", "c3", "c4"] {
            let index = state.node_index(&NodeId::from(id)).expect("child");
            let pos = state.nodes[index].position;
            let (w, h) = state.nodes[index].dimensions_or(180.0, 80.0);
            assert!(pos.x >= box_orig.x + BOUNDARY_PAD_LEFT - 0.6);
            assert!(pos.y >= box_orig.y + BOUNDARY_PAD_TOP - 0.6);
            assert!(pos.x + w <= box_orig.x + box_size.0 - BOUNDARY_PAD_RIGHT + 0.6);
            assert!(pos.y + h <= box_orig.y + box_size.1 - BOUNDARY_PAD_BOTTOM + 0.6);
        }
    }

    #[test]
    fn nested_expanded_boundaries_process_bottom_up() {
        let nodes = vec![
            FlowNode::new("outer", 50.0, 50.0)
                .node_type("Boundary")
                .size(600.0, 500.0),
            FlowNode::new("inner", 100.0, 120.0)
                .node_type("Boundary")
                .parent("outer")
                .size(360.0, 260.0),
            FlowNode::new("leaf1", 120.0, 190.0)
                .parent("inner")
                .size(140.0, 60.0),
            FlowNode::new("leaf2", 290.0, 190.0)
                .parent("inner")
                .size(140.0, 60.0),
            FlowNode::new("sibling", 500.0, 130.0)
                .parent("outer")
                .size(150.0, 70.0),
        ];
        let edges = vec![
            FlowEdge::new("e1", "leaf1", "leaf2"),
            FlowEdge::new("e2", "leaf2", "sibling"),
        ];
        let mut state = FlowState::new(nodes, edges);
        let plan = state.compute_layout(LayoutPreset::Horizontal);
        assert!(plan.positions.contains_key(&NodeId::from("outer")));
        assert!(plan.positions.contains_key(&NodeId::from("inner")));
        assert!(plan.positions.contains_key(&NodeId::from("leaf1")));
        assert!(plan.positions.contains_key(&NodeId::from("leaf2")));
        assert!(plan.positions.contains_key(&NodeId::from("sibling")));
        assert!(state.apply_layout_plan(&plan));

        let get = |s: &FlowState, id: &str| {
            let idx = s.node_index(&NodeId::from(id)).expect("node");
            (
                s.nodes[idx].position,
                (
                    s.nodes[idx].width.unwrap_or(0.0),
                    s.nodes[idx].height.unwrap_or(0.0),
                ),
            )
        };
        let (outer_pos, outer_size) = get(&state, "outer");
        let (inner_pos, inner_size) = get(&state, "inner");
        assert!(inner_pos.x >= outer_pos.x + BOUNDARY_PAD_LEFT - 0.6);
        assert!(inner_pos.y >= outer_pos.y + BOUNDARY_PAD_TOP - 0.6);
        assert!(
            inner_pos.x + inner_size.0 <= outer_pos.x + outer_size.0 - BOUNDARY_PAD_RIGHT + 0.6
        );
        assert!(
            inner_pos.y + inner_size.1 <= outer_pos.y + outer_size.1 - BOUNDARY_PAD_BOTTOM + 0.6
        );
        for id in ["leaf1", "leaf2"] {
            let (pos, (w, h)) = get(&state, id);
            assert!(pos.x >= inner_pos.x + BOUNDARY_PAD_LEFT - 0.6);
            assert!(pos.y >= inner_pos.y + BOUNDARY_PAD_TOP - 0.6);
            assert!(pos.x + w <= inner_pos.x + inner_size.0 - BOUNDARY_PAD_RIGHT + 0.6);
            assert!(pos.y + h <= inner_pos.y + inner_size.1 - BOUNDARY_PAD_BOTTOM + 0.6);
        }
    }

    #[test]
    fn collapsed_boundaries_move_as_blocks_and_translate_hidden_descendants() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("box", 500.0, 400.0)
                    .node_type("Boundary")
                    .size(420.0, 300.0),
                FlowNode::new("child1", 560.0, 490.0)
                    .parent("box")
                    .size(150.0, 70.0),
                FlowNode::new("child2", 740.0, 570.0)
                    .parent("box")
                    .size(150.0, 70.0),
                FlowNode::new("other1", 0.0, 0.0),
                FlowNode::new("other2", 10.0, 10.0),
            ],
            vec![FlowEdge::new("e", "child1", "other1")],
        );
        assert!(state.set_boundary_collapsed("box", true));
        let box_idx = state.node_index(&NodeId::from("box")).expect("box");
        let child1_idx = state.node_index(&NodeId::from("child1")).expect("child1");
        let child2_idx = state.node_index(&NodeId::from("child2")).expect("child2");
        assert!(state.nodes[child1_idx].hidden);
        assert!(state.nodes[child2_idx].hidden);
        let box_before = state.nodes[box_idx].position;
        let child1_before = state.nodes[child1_idx].position;
        let child2_before = state.nodes[child2_idx].position;
        let box_size_before = state.nodes[box_idx].dimensions_or(180.0, 80.0);

        let plan = state.compute_layout(LayoutPreset::Grid);
        assert!(plan.positions.contains_key(&NodeId::from("box")));
        assert!(!plan.positions.contains_key(&NodeId::from("child1")));
        assert!(!plan.positions.contains_key(&NodeId::from("child2")));
        assert!(!plan.sizes.contains_key(&NodeId::from("box")));
        let target_box = plan.positions[&NodeId::from("box")];
        assert_ne!(target_box, box_before);

        assert!(state.apply_layout_plan(&plan));
        let box_after = state.nodes[box_idx].position;
        assert_eq!(box_after, target_box);
        let delta_x = box_after.x - box_before.x;
        let delta_y = box_after.y - box_before.y;
        assert_ne!((delta_x, delta_y), (0.0, 0.0));
        assert_eq!(
            state.nodes[child1_idx].position,
            FlowPoint::new(child1_before.x + delta_x, child1_before.y + delta_y)
        );
        assert_eq!(
            state.nodes[child2_idx].position,
            FlowPoint::new(child2_before.x + delta_x, child2_before.y + delta_y)
        );
        assert!(state.nodes[child1_idx].hidden);
        assert!(state.nodes[child2_idx].hidden);
        assert_eq!(
            state.nodes[box_idx].dimensions_or(180.0, 80.0),
            box_size_before
        );
    }

    #[test]
    fn apply_layout_preset_pushes_exactly_one_undo_step_with_redo() {
        let mut state = boundary_state(false);
        state.nodes.push(FlowNode::new("outside", 700.0, 700.0));
        let before_depth = state.undo_depth();
        let initial_nodes: Vec<(FlowPoint, Option<f32>, Option<f32>)> = state
            .nodes
            .iter()
            .map(|node| (node.position, node.width, node.height))
            .collect();
        let plan = state.compute_layout(LayoutPreset::Hierarchical);
        assert!(plan.moved_count > 0);
        assert!(state.apply_layout_plan(&plan));
        assert_eq!(state.undo_depth(), before_depth + 1);
        assert!(!state.apply_layout_plan(&plan));
        assert_eq!(state.undo_depth(), before_depth + 1);
        let applied_nodes: Vec<(FlowPoint, Option<f32>, Option<f32>)> = state
            .nodes
            .iter()
            .map(|node| (node.position, node.width, node.height))
            .collect();
        assert_ne!(applied_nodes, initial_nodes);

        assert!(state.undo());
        let after_undo: Vec<(FlowPoint, Option<f32>, Option<f32>)> = state
            .nodes
            .iter()
            .map(|node| (node.position, node.width, node.height))
            .collect();
        assert_eq!(after_undo, initial_nodes);
        assert_eq!(state.undo_depth(), before_depth);

        assert!(state.redo());
        let after_redo: Vec<(FlowPoint, Option<f32>, Option<f32>)> = state
            .nodes
            .iter()
            .map(|node| (node.position, node.width, node.height))
            .collect();
        assert_eq!(after_redo, applied_nodes);

        let depth = state.undo_depth();
        assert!(state.apply_layout_preset(LayoutPreset::Grid));
        assert_eq!(state.undo_depth(), depth + 1);
    }

    #[test]
    fn swimlane_groups_semantic_tiers_into_ordered_lanes() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("note", 900.0, 900.0).node_type("text"),
                FlowNode::new("db", 700.0, 800.0).node_type("ContainerDb"),
                FlowNode::new("svc", 500.0, 700.0).node_type("Container"),
                FlowNode::new("actor", 300.0, 600.0).node_type("Person"),
            ],
            vec![
                FlowEdge::new("e1", "actor", "svc"),
                FlowEdge::new("e2", "svc", "db"),
                FlowEdge::new("e3", "db", "note"),
            ],
        );
        let plan = state.compute_layout(LayoutPreset::Swimlane);
        let y = |id: &str| plan.positions[&NodeId::from(id)].y;
        let x = |id: &str| plan.positions[&NodeId::from(id)].x;
        assert!(y("actor") < y("svc"));
        assert!(y("svc") < y("db"));
        assert!(y("db") < y("note"));
        assert!((x("actor") - x("svc")).abs() < 0.5);
        assert!((x("svc") - x("db")).abs() < 0.5);
        assert!((x("db") - x("note")).abs() < 0.5);
        assert!(state.apply_layout_plan(&plan));
    }

    #[test]
    fn apply_layout_plan_returns_false_when_nothing_changes() {
        let mut state = branching_cycle_state();
        let empty_plan = LayoutPlan {
            preset: LayoutPreset::Grid,
            positions: HashMap::new(),
            sizes: HashMap::new(),
            moved_count: 0,
            pinned_count: 0,
            constraints_applied: 0,
        };
        assert!(!state.apply_layout_plan(&empty_plan));
        assert_eq!(state.undo_depth(), 0);
    }

    #[test]
    fn pinned_unlocked_nodes_stay_fixed_and_draggable_across_all_presets() {
        for preset in LayoutPreset::ALL {
            let mut state = branching_cycle_state();
            let pinned_id: NodeId = "c".into();
            let pinned_index = state.node_index(&pinned_id).expect("pinned node");
            state.nodes[pinned_index].pinned = true;
            let pinned_orig = state.nodes[pinned_index].position;
            assert!(!state.nodes[pinned_index].locked);
            assert!(state.nodes[pinned_index].draggable);
            assert!(state.nodes[pinned_index].can_start_drag_at(0.0));

            let plan = state.compute_layout(preset);
            assert_eq!(plan.pinned_count, 1, "preset {preset:?}");
            assert_eq!(plan.constraints_applied, 0);
            assert!(!plan.positions.contains_key(&pinned_id));
            assert_eq!(plan.positions.len(), state.nodes.len() - 1);
            assert!(state.apply_layout_plan(&plan), "preset {preset:?}");
            assert_eq!(state.nodes[pinned_index].position, pinned_orig);

            let dims = |index: usize| {
                state.nodes[index].dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT)
            };
            for (index, node) in state.nodes.iter().enumerate() {
                if index == pinned_index {
                    continue;
                }
                assert!(
                    !rects_overlap(node.position, dims(index), pinned_orig, dims(pinned_index)),
                    "preset {preset:?}: {} overlaps pinned node",
                    node.id
                );
            }
        }

        let mut state = branching_cycle_state();
        let pinned_id: NodeId = "c".into();
        let pinned_index = state.node_index(&pinned_id).expect("pinned node");
        state.nodes[pinned_index].pinned = true;
        let pinned_orig = state.nodes[pinned_index].position;
        state.start_node_drag(
            &pinned_id,
            false,
            (pinned_orig.x + 5.0, pinned_orig.y + 5.0),
        );
        assert!(state.drag_state.is_some());
        assert_eq!(state.nodes[pinned_index].position, pinned_orig);
        state.cancel_gestures();
    }

    #[test]
    fn force_step_and_collision_resolution_keep_pinned_nodes_fixed() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("pinned", 100.0, 100.0).pinned(true),
                FlowNode::new("free", 120.0, 105.0),
            ],
            vec![FlowEdge::new("e", "pinned", "free")],
        );
        let pinned_orig = state.nodes[0].position;
        let free_orig = state.nodes[1].position;
        let displacement = state.apply_force_step(&ForceLayoutConfig::default());
        assert!(displacement > 0.0);
        assert_eq!(state.nodes[0].position, pinned_orig);
        assert_ne!(state.nodes[1].position, free_orig);

        let mut collision_state = FlowState::new(
            vec![
                FlowNode::new("pinned", 100.0, 100.0).pinned(true),
                FlowNode::new("other", 110.0, 105.0),
            ],
            vec![],
        );
        assert!(collision_state.resolve_collisions(20.0));
        assert_eq!(collision_state.nodes[0].position, pinned_orig);
        assert_ne!(
            collision_state.nodes[1].position,
            FlowPoint::new(110.0, 105.0)
        );
    }

    fn assert_constraint_satisfied(
        state: &FlowState,
        constraint: &LayoutConstraint,
        tolerance: f32,
        context: &str,
    ) {
        let subject = state.get_node(&constraint.subject).expect("subject node");
        let anchor = state.get_node(&constraint.anchor).expect("anchor node");
        let (sw, sh) = subject.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT);
        let (aw, ah) = anchor.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT);
        let s = subject.position;
        let a = anchor.position;
        match constraint.kind {
            ConstraintKind::LeftOf => assert!(
                s.x + sw + CONSTRAINT_GAP <= a.x + tolerance,
                "{context}: left_of gap {}",
                a.x - (s.x + sw)
            ),
            ConstraintKind::RightOf => assert!(
                a.x + aw + CONSTRAINT_GAP <= s.x + tolerance,
                "{context}: right_of gap {}",
                s.x - (a.x + aw)
            ),
            ConstraintKind::Above => assert!(
                s.y + sh + CONSTRAINT_GAP <= a.y + tolerance,
                "{context}: above gap {}",
                a.y - (s.y + sh)
            ),
            ConstraintKind::Below => assert!(
                a.y + ah + CONSTRAINT_GAP <= s.y + tolerance,
                "{context}: below gap {}",
                s.y - (a.y + ah)
            ),
            ConstraintKind::SameRow => assert!(
                ((s.y + sh * 0.5) - (a.y + ah * 0.5)).abs() <= tolerance,
                "{context}: same_row center delta {}",
                (s.y + sh * 0.5) - (a.y + ah * 0.5)
            ),
            ConstraintKind::SameColumn => assert!(
                ((s.x + sw * 0.5) - (a.x + aw * 0.5)).abs() <= tolerance,
                "{context}: same_column center delta {}",
                (s.x + sw * 0.5) - (a.x + aw * 0.5)
            ),
            ConstraintKind::RelativeOffset => {
                let offset = constraint.offset.expect("offset");
                assert!(
                    ((s.x - a.x) - offset.x).abs() <= tolerance
                        && ((s.y - a.y) - offset.y).abs() <= tolerance,
                    "{context}: relative offset {:?} vs {offset:?}",
                    FlowPoint::new(s.x - a.x, s.y - a.y)
                );
            }
        }
    }

    fn assert_no_overlaps(state: &FlowState, context: &str) {
        let dims = |index: usize| {
            state.nodes[index].dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT)
        };
        for i in 0..state.nodes.len() {
            for j in (i + 1)..state.nodes.len() {
                assert!(
                    !rects_overlap(
                        state.nodes[i].position,
                        dims(i),
                        state.nodes[j].position,
                        dims(j)
                    ),
                    "{context}: {} and {} overlap",
                    state.nodes[i].id,
                    state.nodes[j].id
                );
            }
        }
    }

    #[test]
    fn all_constraint_kinds_hold_without_overlaps_across_all_presets() {
        for kind in ConstraintKind::ALL {
            for preset in LayoutPreset::ALL {
                let mut state = branching_cycle_state();
                let subject_id: NodeId = "d".into();
                let anchor_id: NodeId = "b".into();
                let added = state
                    .add_layout_constraint("d", "b", kind)
                    .expect("constraint added");
                let constraint = state
                    .layout_constraints
                    .iter()
                    .find(|constraint| constraint.id == added)
                    .expect("stored constraint")
                    .clone();
                assert_eq!(state.undo_depth(), 1);
                if kind == ConstraintKind::RelativeOffset {
                    let subject_pos = state.get_node(&subject_id).unwrap().position;
                    let anchor_pos = state.get_node(&anchor_id).unwrap().position;
                    assert_eq!(
                        constraint.offset,
                        Some(FlowPoint::new(
                            subject_pos.x - anchor_pos.x,
                            subject_pos.y - anchor_pos.y
                        ))
                    );
                }

                let plan = state.compute_layout(preset);
                assert_eq!(
                    plan.constraints_applied, 1,
                    "{kind:?} on {preset:?} constraint count"
                );
                assert_eq!(plan.pinned_count, 0);
                assert_eq!(plan, state.compute_layout(preset));
                assert!(
                    state.apply_layout_plan(&plan),
                    "{kind:?} on {preset:?} should move nodes"
                );
                assert_eq!(
                    state.undo_depth(),
                    2,
                    "{kind:?} on {preset:?} single layout undo"
                );
                assert_constraint_satisfied(
                    &state,
                    &constraint,
                    0.05,
                    &format!("{kind:?}/{preset:?}"),
                );
                assert_no_overlaps(&state, &format!("{kind:?}/{preset:?}"));

                assert!(state.undo());
                assert_eq!(state.undo_depth(), 1);
                assert_eq!(state.layout_constraints, vec![constraint]);
            }
        }
    }

    #[test]
    fn apply_layout_preset_with_constraint_is_single_undo_and_preserves_constraint() {
        let mut state = branching_cycle_state();
        state
            .add_layout_constraint("a", "b", ConstraintKind::RightOf)
            .expect("constraint");
        let before: Vec<FlowPoint> = state.nodes.iter().map(|node| node.position).collect();
        assert!(state.apply_layout_preset(LayoutPreset::Grid));
        assert_eq!(state.undo_depth(), 2);
        let constraint = state.layout_constraints[0].clone();
        assert_constraint_satisfied(&state, &constraint, 0.05, "grid apply preset");
        assert!(state.undo());
        assert_eq!(state.undo_depth(), 1);
        let after_undo: Vec<FlowPoint> = state.nodes.iter().map(|node| node.position).collect();
        assert_eq!(after_undo, before);
        assert_eq!(state.layout_constraints, vec![constraint]);
    }

    #[test]
    fn boundary_local_constraints_enforce_inside_expanded_boundary_and_resize_it() {
        for preset in LayoutPreset::ALL {
            let mut state = boundary_state(false);
            let box_id: NodeId = "box".into();
            let box_index = state.node_index(&box_id).expect("box node");
            state.nodes[box_index].width = Some(MIN_BOUNDARY_WIDTH);
            state.nodes[box_index].height = Some(MIN_BOUNDARY_HEIGHT);
            let added = state
                .add_layout_constraint("c4", "c1", ConstraintKind::Below)
                .expect("boundary constraint");
            let constraint = state
                .layout_constraints
                .iter()
                .find(|constraint| constraint.id == added)
                .expect("stored constraint")
                .clone();
            let plan = state.compute_layout(preset);
            assert_eq!(plan.constraints_applied, 1, "preset {preset:?}");
            assert_eq!(plan.pinned_count, 0);
            assert!(
                plan.sizes.contains_key(&box_id),
                "preset {preset:?}: boundary should resize to enclose constrained children"
            );
            assert!(state.apply_layout_plan(&plan), "preset {preset:?}");
            assert_eq!(state.undo_depth(), 2);
            assert_constraint_satisfied(&state, &constraint, 0.05, &format!("boundary/{preset:?}"));

            let box_node = &state.nodes[box_index];
            let box_pos = box_node.position;
            let box_w = box_node.width.expect("resized width");
            let box_h = box_node.height.expect("resized height");
            assert!(box_w >= MIN_BOUNDARY_WIDTH);
            assert!(box_h >= MIN_BOUNDARY_HEIGHT);
            let children = ["c1", "c2", "c3", "c4"];
            let mut child_positions = Vec::new();
            for id in children {
                let index = state.node_index(&NodeId::from(id)).expect("child");
                let child = &state.nodes[index];
                let (child_w, child_h) =
                    child.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT);
                assert!(
                    child.position.x >= box_pos.x + BOUNDARY_PAD_LEFT - 0.05,
                    "preset {preset:?}: {id} left out of boundary"
                );
                assert!(
                    child.position.y >= box_pos.y + BOUNDARY_PAD_TOP - 0.05,
                    "preset {preset:?}: {id} top out of boundary"
                );
                assert!(
                    child.position.x + child_w <= box_pos.x + box_w - BOUNDARY_PAD_RIGHT + 0.05,
                    "preset {preset:?}: {id} right out of boundary"
                );
                assert!(
                    child.position.y + child_h <= box_pos.y + box_h - BOUNDARY_PAD_BOTTOM + 0.05,
                    "preset {preset:?}: {id} bottom out of boundary"
                );
                child_positions.push((child.position, (child_w, child_h), child.id.clone()));
            }
            for i in 0..child_positions.len() {
                for j in (i + 1)..child_positions.len() {
                    assert!(
                        !rects_overlap(
                            child_positions[i].0,
                            child_positions[i].1,
                            child_positions[j].0,
                            child_positions[j].1
                        ),
                        "preset {preset:?}: {} and {} overlap inside boundary",
                        child_positions[i].2,
                        child_positions[j].2
                    );
                }
            }
        }
    }

    #[test]
    fn compute_layout_honors_frame_style_padding_and_title_insets() {
        let configs = [
            (
                FrameStyle {
                    padding: 12,
                    title: FrameTitleStyle::Hidden,
                    ..FrameStyle::default()
                },
                12.0,
                12.0,
            ),
            (
                FrameStyle {
                    padding: 12,
                    title: FrameTitleStyle::Banner,
                    ..FrameStyle::default()
                },
                12.0,
                50.0,
            ),
            (
                FrameStyle {
                    padding: 12,
                    title: FrameTitleStyle::Inline,
                    ..FrameStyle::default()
                },
                12.0,
                44.0,
            ),
            (
                FrameStyle {
                    padding: 12,
                    title: FrameTitleStyle::Pill,
                    ..FrameStyle::default()
                },
                12.0,
                44.0,
            ),
        ];
        for (style, pad, top) in configs {
            for preset in [
                LayoutPreset::Hierarchical,
                LayoutPreset::Horizontal,
                LayoutPreset::Grid,
            ] {
                let mut state = boundary_state(false);
                let box_id: NodeId = "box".into();
                let box_index = state.node_index(&box_id).expect("box");
                state.nodes[box_index].frame_style = style;
                let plan = state.compute_layout(preset);
                assert!(state.apply_layout_plan(&plan));
                let box_pos = state.nodes[box_index].position;
                let box_size = (
                    state.nodes[box_index].width.expect("width"),
                    state.nodes[box_index].height.expect("height"),
                );
                let mut min_dx = f32::INFINITY;
                let mut min_dy = f32::INFINITY;
                for id in ["c1", "c2", "c3", "c4"] {
                    let child = state.get_node(&id.into()).expect("child");
                    let (cw, ch) = child.dimensions_or(DEFAULT_ITEM_WIDTH, DEFAULT_ITEM_HEIGHT);
                    let offset_x = child.position.x - box_pos.x;
                    let offset_y = child.position.y - box_pos.y;
                    assert!(
                        offset_x >= pad - 0.05,
                        "preset {preset:?} title {:?} left padding",
                        style.title
                    );
                    assert!(
                        offset_y >= top - 0.05,
                        "preset {preset:?} title {:?} top inset",
                        style.title
                    );
                    assert!(
                        offset_x + cw <= box_size.0 - pad + 0.05,
                        "preset {preset:?} title {:?} right padding",
                        style.title
                    );
                    assert!(
                        offset_y + ch <= box_size.1 - pad + 0.05,
                        "preset {preset:?} title {:?} bottom padding",
                        style.title
                    );
                    min_dx = min_dx.min(offset_x);
                    min_dy = min_dy.min(offset_y);
                }
                assert!(
                    (min_dx - pad).abs() < 0.6,
                    "preset {preset:?} title {:?} min dx {min_dx}",
                    style.title
                );
                assert!(
                    (min_dy - top).abs() < 0.6,
                    "preset {preset:?} title {:?} min dy {min_dy}",
                    style.title
                );
            }
        }
    }
}

//! Force-directed layout and AABB collision resolution for `FlowState`.
//!
//! Inspired by React Flow's d3-force and Node Collisions examples.

use crate::store::FlowState;
use crate::types::FlowPoint;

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
            if self.nodes[i].hidden || self.nodes[i].dragging || !self.nodes[i].draggable {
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
                    let i_pinned = self.nodes[i].dragging || !self.nodes[i].draggable;
                    let j_pinned = self.nodes[j].dragging || !self.nodes[j].draggable;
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{FlowEdge, FlowNode};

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
}

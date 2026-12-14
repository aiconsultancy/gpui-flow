use crate::{FlowEdge, FlowNode, FlowPoint, FlowState, Viewport};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

#[derive(Clone)]
pub(crate) struct HistoryCue {
    pub created: Instant,
    pub label: String,
    center: FlowPoint,
}

impl HistoryCue {
    pub fn between(
        state: &FlowState,
        nodes: &[FlowNode],
        edges: &[FlowEdge],
        action: &str,
    ) -> Option<Self> {
        state.canvas_size()?;
        let cue = |node: &FlowNode, change: &str| {
            let (w, h) = node.dimensions();
            let (x, y) = state.viewport.flow_to_screen(node.position);
            let (cw, ch) = state.canvas_size()?;
            if node.hidden
                || (x < cw
                    && y < ch
                    && x + w * state.viewport.zoom > 0.
                    && y + h * state.viewport.zoom > 0.)
            {
                return None;
            }
            let name = if node.label.is_empty() {
                &node.id
            } else {
                &node.label
            };
            Some(Self {
                created: Instant::now(),
                label: format!(
                    "{action} {change} · {}",
                    name.chars().take(24).collect::<String>()
                ),
                center: FlowPoint::new(node.position.x + w * 0.5, node.position.y + h * 0.5),
            })
        };
        for node in nodes {
            let Some(old) = state.get_node(&node.id) else {
                return cue(
                    node,
                    if action == "Undo" {
                        "deletion"
                    } else {
                        "insertion"
                    },
                );
            };
            if node.position != old.position {
                return cue(node, "move");
            }
            if node.dimensions() != old.dimensions() {
                return cue(node, "resize");
            }
            if node.label != old.label {
                return cue(node, "rename");
            }
        }
        if nodes.len() < state.nodes.len() {
            let ids: HashSet<_> = nodes.iter().map(|n| &n.id).collect();
            let removed = state.nodes.iter().find(|n| !ids.contains(&n.id))?;
            return cue(
                removed,
                if action == "Undo" {
                    "insertion"
                } else {
                    "deletion"
                },
            );
        }
        let old: HashMap<_, _> = state.edges.iter().map(|e| (&e.id, e)).collect();
        for edge in edges {
            if old.get(&edge.id).is_none_or(|e| {
                e.source != edge.source
                    || e.target != edge.target
                    || e.waypoints != edge.waypoints
                    || e.source_handle != edge.source_handle
                    || e.target_handle != edge.target_handle
            }) {
                return cue(state.get_node(&edge.target)?, "connection");
            }
        }
        if edges.len() < state.edges.len() {
            let ids: HashSet<_> = edges.iter().map(|e| &e.id).collect();
            let removed = state.edges.iter().find(|e| !ids.contains(&e.id))?;
            return cue(state.get_node(&removed.target)?, "connection");
        }
        None
    }

    pub fn direction(&self, state: &FlowState) -> Option<&'static str> {
        let (x, y) = state.viewport.flow_to_screen(self.center);
        let (width, height) = state.canvas_size()?;
        if x < 0. {
            Some("←")
        } else if x > width {
            Some("→")
        } else if y < 0. {
            Some("↑")
        } else if y > height {
            Some("↓")
        } else {
            None
        }
    }
}

impl FlowState {
    pub(crate) fn reveal_history(&mut self) {
        let Some((width, height)) = self.canvas_size() else {
            return;
        };
        let Some(cue) = self.history_cue.take() else {
            return;
        };
        let zoom = self.viewport.zoom;
        self.animate_viewport_to(
            Viewport {
                x: width * 0.5 - cue.center.x * zoom,
                y: height * 0.5 - cue.center.y * zoom,
                zoom,
            },
            180,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offscreen_undo_preserves_the_camera_until_revealed() {
        let mut state = FlowState::new(vec![FlowNode::new("n", 1000., 30.)], vec![]);
        state.canvas_size = Some((400., 300.));
        state.push_undo();
        state.nodes[0].position.x = 50.;
        assert!(state.undo());
        assert_eq!(
            state.history_cue.as_ref().unwrap().direction(&state),
            Some("→")
        );
        assert!(state.viewport_transition.is_none());
        state.reveal_history();
        assert!(state.viewport_transition.unwrap().to.x < -700.);
        assert!(state.redo());
        assert!(state.history_cue.is_none());
    }
}

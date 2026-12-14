use crate::{EdgeId, FlowState, FocusedElement, NodeId};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

#[derive(Default)]
pub(crate) struct Spotlight {
    pub held: bool,
    pub strength: f32,
    last: Option<Instant>,
}

pub(crate) struct Path {
    pub nodes: HashSet<NodeId>,
    pub edges: HashSet<EdgeId>,
    pub upstream: usize,
    pub downstream: usize,
    pub strength: f32,
}

fn root(state: &FlowState) -> Option<NodeId> {
    if let Some(FocusedElement::Node(id)) = &state.focused_element
        && state.get_node(id).is_some_and(|n| !n.hidden)
    {
        return Some(id.clone());
    }
    state
        .nodes
        .iter()
        .find(|n| n.selected && !n.hidden)
        .map(|n| n.id.clone())
}

impl Spotlight {
    pub fn frame(&mut self, state: &FlowState, reduced: bool, now: Instant) -> Option<Path> {
        if !self.held && self.strength == 0.0 {
            return None;
        }
        let Some(id) = root(state) else {
            *self = Self::default();
            return None;
        };
        let elapsed = self
            .last
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        let target = if self.held { 1.0 } else { 0.0 };
        let step = if reduced { 1.0 } else { elapsed * 10.0 };
        self.strength += (target - self.strength).clamp(-step, step);
        if self.strength == target {
            self.last = None;
        }
        let mut path = Path {
            nodes: HashSet::new(),
            edges: HashSet::new(),
            upstream: 0,
            downstream: 0,
            strength: 1.0 - (1.0 - self.strength).powi(3),
        };
        path.upstream = path.walk(state, &id, false);
        path.downstream = path.walk(state, &id, true);
        Some(path)
    }

    pub fn moving(&self) -> bool {
        self.last.is_some()
    }
}

impl Path {
    // Two directed searches, not a single undirected flood: sibling branches
    // sharing an ancestor aren't dependencies of each other.
    fn walk(&mut self, state: &FlowState, root: &NodeId, forward: bool) -> usize {
        let mut adjacent = HashMap::<_, Vec<_>>::new();
        for edge in state.edges.iter().filter(|e| !e.hidden) {
            let (from, to) = if forward {
                (&edge.source, &edge.target)
            } else {
                (&edge.target, &edge.source)
            };
            adjacent.entry(from).or_default().push((to, &edge.id));
        }
        let mut queue = VecDeque::from([root]);
        let mut seen = HashSet::from([root]);
        while let Some(id) = queue.pop_front() {
            self.nodes.insert(id.clone());
            for &(next, edge) in adjacent.get(id).into_iter().flatten() {
                if !state.get_node(next).is_some_and(|n| !n.hidden) {
                    continue;
                }
                self.edges.insert(edge.clone());
                if seen.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        seen.len() - 1
    }
}

pub(crate) fn follow(state: &mut FlowState, forward: bool, last: bool) {
    let Some(id) = root(state) else { return };
    let mut choices = state.edges.iter().filter(|e| !e.hidden).filter_map(|edge| {
        let (from, to) = if forward {
            (&edge.source, &edge.target)
        } else {
            (&edge.target, &edge.source)
        };
        (from == &id && state.get_node(to).is_some_and(|n| !n.hidden)).then_some(to)
    });
    let Some(next) = (if last {
        choices.next_back()
    } else {
        choices.next()
    })
    .cloned() else {
        return;
    };
    state.viewport_transition = None;
    state.focused_element = Some(FocusedElement::Node(next.clone()));
    if let Some((w, h)) = state.canvas_size()
        && let Some(node) = state.get_node(&next)
    {
        let (x, y) = state.viewport.flow_to_screen(node.position);
        let (nw, nh) = node.dimensions();
        let z = state.viewport.zoom;
        if x < 0.0 || y < 0.0 || x + nw * z > w || y + nh * z > h {
            state.focus_node_animated(&next, z, w, h, 180);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlowEdge, FlowNode};

    #[test]
    fn reversing_trace_cancels_an_unfinished_pan() {
        let mut state = FlowState::new(
            vec![FlowNode::new("a", 20., 20.), FlowNode::new("b", 1200., 20.)],
            vec![FlowEdge::new("ab", "a", "b")],
        );
        state.canvas_size = Some((500., 400.));
        state.nodes[0].selected = true;
        follow(&mut state, true, false);
        assert!(state.viewport_transition.is_some());
        follow(&mut state, false, false);
        assert_eq!(root(&state).as_deref(), Some("a"));
        assert!(state.viewport_transition.is_none());
    }

    #[test]
    fn trace_stops_at_hidden_nodes_and_does_not_follow_siblings() {
        let mut state = FlowState::new(
            ["a", "b", "c", "d", "e"]
                .into_iter()
                .map(|id| FlowNode::new(id, 0., 0.))
                .collect(),
            vec![
                FlowEdge::new("ab", "a", "b"),
                FlowEdge::new("ac", "a", "c"),
                FlowEdge::new("bd", "b", "d"),
                FlowEdge::new("db", "d", "b"),
                FlowEdge::new("de", "d", "e"),
            ],
        );
        state.nodes[1].selected = true;
        state.nodes[4].hidden = true;
        let mut light = Spotlight {
            held: true,
            ..Default::default()
        };
        let path = light.frame(&state, true, Instant::now()).unwrap();
        assert_eq!(path.nodes.len(), 3);
        assert_eq!(path.edges.len(), 3);
        assert_eq!(path.strength, 1.0);
        assert!(!light.moving());
        follow(&mut state, true, false);
        assert_eq!(root(&state).as_deref(), Some("d"));
        assert!(state.nodes[1].selected);
        assert!(!state.can_undo());
    }
}

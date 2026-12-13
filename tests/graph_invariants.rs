use std::collections::HashSet;

use gpui_flow::{Connection, FlowEdge, FlowNode, FlowState, NodeChange};

#[test]
fn mixed_graph_edits_keep_identity_and_references_consistent() {
    for seed in 0..32_u64 {
        let mut random = seed;
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 180.0, 0.0).parent("a"),
                FlowNode::new("c", 360.0, 0.0),
            ],
            vec![FlowEdge::new("a-to-b", "a", "b"), FlowEdge::new("b-to-c", "b", "c")],
        );
        for _ in 0..80 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            let choice = (random >> 32) as usize;
            let ids: Vec<_> = state.nodes.iter().map(|node| node.id.clone()).collect();
            match (choice % 6, ids.len()) {
                (0, 2..) => {
                    let first = &ids[choice % ids.len()];
                    let second = &ids[(choice + 1) % ids.len()];
                    state.push_undo();
                    state.apply_node_changes(&[
                        NodeChange::Remove { id: first.clone() },
                        NodeChange::Remove { id: second.clone() },
                    ]);
                }
                (1, 1..=12) => {
                    state.select_all();
                    state.copy_selected();
                    state.paste_clipboard();
                }
                (2, 2..) => {
                    let connection = Connection {
                        source: ids[choice % ids.len()].clone(),
                        target: ids[(choice + 1) % ids.len()].clone(),
                        source_handle: None,
                        target_handle: None,
                    };
                    if state.is_valid_connection(&connection) {
                        state.push_undo();
                        let id = state.unique_id("edge");
                        state.add_edge_from_connection(&connection, id);
                    }
                }
                (3, 1..) => {
                    state.delete_node(&ids[choice % ids.len()]);
                }
                (4, _) => {
                    state.undo();
                }
                _ => {
                    state.redo();
                }
            }

            let present: HashSet<_> = state.nodes.iter().map(|node| &node.id).collect();
            assert_eq!(present.len(), state.nodes.len());
            for node in &state.nodes {
                assert!(std::ptr::eq(state.get_node(&node.id).unwrap(), node));
                if let Some(parent) = &node.parent_id {
                    assert!(present.contains(parent));
                }
            }
            let edge_ids: HashSet<_> = state.edges.iter().map(|edge| &edge.id).collect();
            assert_eq!(edge_ids.len(), state.edges.len());
            for edge in &state.edges {
                assert!(present.contains(&edge.source));
                assert!(present.contains(&edge.target));
            }
        }
    }
}

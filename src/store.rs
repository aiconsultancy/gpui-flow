use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
};

use gpui::{Bounds, Pixels, SharedString};

use crate::gestures::GestureMatch;
use crate::types::*;

fn can_edit_text_style(node: &FlowNode) -> bool {
    !node.locked && !node.hidden && node.stroke_points.is_empty()
}

fn component_name_for_node(node: &FlowNode, name: Option<&str>) -> String {
    if let Some(name) = name {
        let trimmed = name.trim();
        if !trimmed.is_empty() && is_valid_component_name(trimmed) {
            return trimmed.to_string();
        }
    }
    let stripped = crate::strip_rich_markup(&node.label);
    let first_line = stripped.lines().next().unwrap_or("").trim();
    let truncated: String = first_line.chars().take(MAX_COMPONENT_NAME_LEN).collect();
    let candidate = truncated.trim();
    if candidate.is_empty() || !is_valid_component_name(candidate) {
        "Component".to_string()
    } else {
        candidate.to_string()
    }
}

#[cfg(test)]
mod remediation_tests {
    use super::*;

    #[test]
    fn resize_anchors_the_opposite_corner_and_snaps_in_screen_pixels() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 100., 100.).size(200., 100.),
                FlowNode::new("b", 50., 300.).size(90., 80.),
            ],
            vec![],
        );
        state.viewport.zoom = 2.;
        state.begin_gesture();
        state.resize_state = Some(ResizeState {
            node_id: "a".into(),
            origin_position: state.nodes[0].position,
            origin_mouse: (200., 200.),
            origin_size: (200., 100.),
            direction: (-1, -1),
        });
        state.update_resize((104., 180.), false, false);
        assert_eq!(state.helper_lines.vertical, Some(50.));
        assert_eq!(state.nodes[0].position, FlowPoint::new(50., 90.));
        assert_eq!(state.nodes[0].dimensions(), (250., 110.));
        state.update_resize((104., 180.), false, true);
        assert_eq!(state.nodes[0].dimensions(), (248., 110.));
        assert_eq!(state.helper_lines.vertical, None);
        state.update_resize((100., 180.), true, true);
        assert_eq!(state.nodes[0].position, FlowPoint::new(50., 75.));
        assert_eq!(state.nodes[0].dimensions(), (250., 125.));
        state.resize_state = None;
        state.end_gesture();
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert_eq!(state.nodes[0].position, FlowPoint::new(100., 100.));
        assert_eq!(state.nodes[0].dimensions(), (200., 100.));
    }

    #[test]
    fn grouping_preserves_children_wires_and_undo() {
        let mut s = FlowState::new(
            vec![FlowNode::new("a", 0., 0.), FlowNode::new("b", 200., 0.)],
            vec![FlowEdge::new("wire", "a", "b")],
        );
        s.select_all();
        assert!(s.group_selected(FlowNode::new("box", 0., 0.)));
        assert_eq!(s.copy_selected(), 3);
        assert_eq!(s.paste_clipboard(), 3);
        assert_eq!(s.edges.len(), 2);
        assert_eq!(
            s.get_node(&"b-copy-1".into()).unwrap().parent_id.as_deref(),
            Some("box-copy-1")
        );
        assert!(s.undo());
        assert!(s.ungroup(&"box".into()));
        assert_eq!(s.edges.len(), 1);
        assert!(s.nodes.iter().all(|n| n.selected && n.parent_id.is_none()));
        assert!(s.undo());
        assert_eq!(s.nodes[0].parent_id.as_deref(), Some("box"));
    }

    #[test]
    fn row_alignment_is_atomic_and_counts_distribution_only_changes() {
        let mut s = FlowState::new(
            vec![
                FlowNode::new("a", 0., 10.).size(100., 50.),
                FlowNode::new("b", 205., 10.).size(80., 50.),
                FlowNode::new("c", 400., 10.).size(100., 50.),
            ],
            vec![],
        );
        s.nodes[0].selected = true;
        assert_eq!(s.align_selected_row(), 0);
        s.select_all();
        assert_eq!(s.align_selected_row(), 1);
        assert_eq!(s.nodes[1].position.x, 210.);
        assert_eq!(s.align_selected_row(), 0);
        assert_eq!(s.undo_depth(), 1);
        s.undo();
        assert_eq!(s.nodes[1].position.x, 205.);
        s.nodes[1].position.y = 50.;
        assert_eq!(s.align_selected_row(), 1);
        s.undo();
        assert_eq!(s.nodes[1].position, FlowPoint::new(205., 50.));
    }

    #[test]
    fn drag_deadzone_is_screen_space_and_anchors_grabbed_node() {
        for zoom in [0.25, 2.0] {
            let mut nodes = nodes();
            nodes[0].selected = true;
            nodes[1].selected = true;
            let mut state = FlowState::new(nodes, vec![]);
            state.viewport.zoom = zoom;
            state.snap_to_grid = true;
            state.proximity_connect_radius = Some(1000.0);
            let mouse = state.viewport.flow_to_screen(state.nodes[1].position);
            state.start_node_drag(&"b".into(), false, mouse);
            assert!(!state.update_node_drag((mouse.0 + 2.0, mouse.1), false));
            assert_eq!(state.nodes[1].position, FlowPoint::new(200.0, 20.0));
            assert!(state.proximity_preview.is_none());
            assert!(!state.nodes.iter().any(|node| node.dragging));
            assert_eq!(
                state.drag_state.as_ref().unwrap().node_origins[0]
                    .0
                    .as_ref(),
                "b"
            );
            state.update_node_drag((mouse.0 + 31.0, mouse.1 + 11.0), false);
            let offset = state.nodes[1].position.x - state.nodes[0].position.x;
            assert_eq!(offset, 190.0);
            state.end_gesture();
            assert_eq!(state.undo_depth(), 1);
            assert!(state.undo());
            assert_eq!(state.nodes[0].position, FlowPoint::new(10.0, 20.0));
        }
    }

    #[test]
    fn cancelling_geometry_restores_redo_and_focus_without_history_mutation() {
        let mut state = FlowState::new(nodes(), vec![]);
        state.push_undo();
        state.nodes[0].position.x = 99.0;
        state.undo();
        state.focused_element = Some(FocusedElement::Node("a".into()));
        state.start_node_drag(&"a".into(), false, (10.0, 20.0));
        state.update_node_drag((70.0, 60.0), true);
        assert_eq!((state.undo_depth(), state.redo_depth()), (0, 1));
        assert!(state.cancel_active_gesture());
        assert_eq!(state.nodes[0].position, FlowPoint::new(10.0, 20.0));
        assert!(state.focused_element.is_some());
        assert_eq!((state.undo_depth(), state.redo_depth()), (0, 1));
        assert!(state.redo());
        assert_eq!(state.nodes[0].position.x, 99.0);
    }

    #[test]
    fn guide_acquisition_and_release_are_screen_space_and_alt_suspends_magnets() {
        for zoom in [0.25, 2.0] {
            let mut state = FlowState::new(
                vec![
                    FlowNode::new("a", 0.0, 0.0).size(10.0, 10.0),
                    FlowNode::new("b", 200.0, 200.0).size(10.0, 10.0),
                ],
                vec![],
            );
            state.viewport.zoom = zoom;
            state.start_node_drag(&"a".into(), false, (0.0, 0.0));
            state.update_node_drag((200.0 * zoom - 7.0, 0.0), false);
            assert_eq!(state.nodes[0].position.x, 200.0);
            state.update_node_drag((200.0 * zoom - 10.0, 0.0), false);
            assert_eq!(state.nodes[0].position.x, 200.0);
            state.update_node_drag((200.0 * zoom - 10.0, 0.0), true);
            assert_eq!(state.nodes[0].position.x, 200.0 - 10.0 / zoom);
            assert!(state.helper_lines.vertical.is_none());
        }
    }

    #[test]
    fn equal_spacing_brackets_report_actual_gap_and_grid_keeps_guides_visible() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 150.0, 0.0).size(100.0, 50.0),
                FlowNode::new("left", 0.0, 0.0).size(100.0, 50.0),
                FlowNode::new("right", 400.0, 0.0).size(100.0, 50.0),
            ],
            vec![],
        );
        state.start_node_drag(&"a".into(), false, (150.0, 0.0));
        state.update_node_drag((203.0, 0.0), false);
        assert_eq!(state.nodes[0].position.x, 200.0);
        assert_eq!(state.helper_lines.spacing[0].unwrap().gap, 100.0);
        assert_eq!(state.helper_lines.spacing[1].unwrap().gap, 100.0);
        state.snap_to_grid = true;
        state.update_node_drag((203.0, 0.0), false);
        assert_eq!(state.helper_lines.horizontal, Some(0.0));
    }

    #[test]
    fn cancelled_wire_and_reconnect_leave_no_releasable_draft_or_history() {
        for reconnect in [false, true] {
            let mut state = FlowState::new(nodes(), vec![FlowEdge::new("edge", "a", "b")]);
            state.connecting = Some(ConnectionDraft {
                from_node: "a".into(),
                from_handle: Some("out".into()),
                from_type: HandleType::Source,
                from_position: HandlePosition::Right,
                from_point: (110.0, 45.0),
                to_point: (400.0, 45.0),
                snap_target: None,
                reconnecting_edge: reconnect.then(|| "edge".into()),
            });
            assert!(state.cancel_active_gesture());
            assert!(state.connecting.take().is_none());
            assert_eq!(state.edges.len(), 1);
            assert_eq!(state.edges[0].target.as_ref(), "b");
            assert_eq!((state.undo_depth(), state.redo_depth()), (0, 0));
        }
    }

    #[test]
    fn resize_and_bend_cancellation_restore_geometry_and_commits_are_atomic() {
        let mut state = FlowState::new(
            nodes(),
            vec![FlowEdge::new("edge", "a", "b").waypoints(vec![FlowPoint::new(120.0, 90.0)])],
        );
        state.begin_gesture();
        state.resize_state = Some(ResizeState {
            node_id: "a".into(),
            origin_position: state.nodes[0].position,
            direction: (1, 1),
            origin_mouse: (0.0, 0.0),
            origin_size: (100.0, 50.0),
        });
        state.record_gesture_change();
        state.nodes[0].width = Some(300.0);
        state.nodes[0].height = Some(150.0);
        assert!(state.cancel_active_gesture());
        assert_eq!(state.nodes[0].dimensions(), (100.0, 50.0));
        state.begin_gesture();
        state.waypoint_drag = Some(WaypointDragState {
            edge_id: "edge".into(),
            index: 0,
        });
        state.record_gesture_change();
        state.edges[0].waypoints[0] = FlowPoint::new(200.0, 200.0);
        assert!(state.cancel_active_gesture());
        assert_eq!(state.edges[0].waypoints[0], FlowPoint::new(120.0, 90.0));
        assert_eq!(state.undo_depth(), 0);
        state.begin_gesture();
        state.record_gesture_change();
        state.nodes[0].width = Some(300.0);
        state.record_gesture_change();
        state.nodes[0].width = Some(400.0);
        state.end_gesture();
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert_eq!(state.nodes[0].dimensions(), (100.0, 50.0));
        assert!(state.redo());
        assert_eq!(state.nodes[0].width, Some(400.0));
    }

    #[test]
    fn returning_to_original_geometry_preserves_both_history_depths() {
        let mut state = FlowState::new(nodes(), vec![]);
        state.push_undo();
        state.nodes[0].position.x = 99.0;
        state.undo();
        state.start_node_drag(&"a".into(), false, (10.0, 20.0));
        state.update_node_drag((80.0, 80.0), true);
        state.update_node_drag((10.0, 20.0), true);
        state.end_gesture();
        assert_eq!((state.undo_depth(), state.redo_depth()), (0, 1));
    }

    #[test]
    fn direct_pan_interrupts_camera_at_displayed_transform() {
        let mut state = FlowState::new(nodes(), vec![]);
        state.animate_viewport_to(
            Viewport {
                x: 100.0,
                y: 200.0,
                zoom: 2.0,
            },
            200,
        );
        let started = state.viewport_transition.unwrap().started_at;
        state.step_viewport_transition(started + std::time::Duration::from_millis(100));
        let displayed = state.viewport;
        state.start_pan((10.0, 20.0));
        assert!(state.viewport_transition.is_none());
        state.update_pan((35.0, 14.0));
        assert_eq!(state.viewport.x, displayed.x + 25.0);
        assert_eq!(state.viewport.y, displayed.y - 6.0);
        assert!(!state.step_viewport_transition(started + std::time::Duration::from_secs(1)));
        assert_eq!(state.viewport.x, displayed.x + 25.0);
        assert_eq!(state.viewport.zoom, displayed.zoom);
    }

    #[test]
    fn proximity_connection_and_drag_commit_as_one_history_step() {
        let mut state = FlowState::new(nodes(), vec![]);
        state.start_node_drag(&"a".into(), false, (10.0, 20.0));
        state.update_node_drag((80.0, 80.0), true);
        assert!(state.complete_connection(&connection(), None, None, None));
        assert_eq!(state.undo_depth(), 0);
        state.end_gesture();
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert!(state.edges.is_empty());
        assert_eq!(state.nodes[0].position, FlowPoint::new(10.0, 20.0));
        assert!(state.redo());
        assert_eq!(state.edges.len(), 1);
        assert_eq!(state.nodes[0].position, FlowPoint::new(80.0, 80.0));
    }

    #[test]
    fn boundary_collapse_hides_descendants_proxies_external_edges_and_restores_size() {
        let boundary = FlowNode::new("b", 0.0, 0.0)
            .size(640.0, 420.0)
            .node_type("Boundary");
        let mut child = FlowNode::new("child", 40.0, 60.0).size(120.0, 60.0);
        child.parent_id = Some("b".into());
        let mut grandchild = FlowNode::new("grandchild", 80.0, 140.0).size(100.0, 50.0);
        grandchild.parent_id = Some("child".into());
        let outside = FlowNode::new("out", 900.0, 0.0).size(120.0, 60.0);
        let mut state = FlowState::new(
            vec![boundary, child, grandchild, outside],
            vec![
                FlowEdge::new("external", "child", "out"),
                FlowEdge::new("incoming", "out", "grandchild"),
                FlowEdge::new("internal", "child", "grandchild"),
            ],
        );
        assert!(state.is_boundary_container("b"));
        assert!(!state.is_boundary_container("out"));
        assert_eq!(state.boundary_descendant_count("b"), 2);

        assert!(state.set_boundary_collapsed("b", true));
        assert!(state.get_node(&"b".into()).unwrap().collapsed);
        assert_eq!(
            state.get_node(&"b".into()).unwrap().dimensions(),
            (COLLAPSED_BOUNDARY_WIDTH, COLLAPSED_BOUNDARY_HEIGHT)
        );
        assert_eq!(
            state.get_node(&"b".into()).unwrap().expanded_size,
            Some((640.0, 420.0))
        );
        for id in ["child", "grandchild"] {
            let node = state.get_node(&id.into()).unwrap();
            assert!(node.hidden, "{id} should be hidden");
            assert!(!node.selected);
        }
        assert!(!state.get_node(&"out".into()).unwrap().hidden);
        assert_eq!(state.boundary_descendant_count("b"), 2);
        assert_eq!(state.boundary_proxy_edge_count("b"), 2);

        let external = state
            .edges
            .iter()
            .find(|edge| edge.id == "external")
            .unwrap();
        assert!(!external.hidden);
        assert!(state.is_edge_proxied(external));
        let incoming = state
            .edges
            .iter()
            .find(|edge| edge.id == "incoming")
            .unwrap();
        assert!(!incoming.hidden);
        assert!(state.is_edge_proxied(incoming));
        let internal = state
            .edges
            .iter()
            .find(|edge| edge.id == "internal")
            .unwrap();
        assert!(internal.hidden);
        assert!(!state.is_edge_proxied(internal));

        assert!(state.set_boundary_collapsed("b", false));
        let expanded = state.get_node(&"b".into()).unwrap();
        assert!(!expanded.collapsed);
        assert_eq!(expanded.dimensions(), (640.0, 420.0));
        assert_eq!(expanded.expanded_size, None);
        for id in ["child", "grandchild"] {
            assert!(!state.get_node(&id.into()).unwrap().hidden);
        }
        for edge in &state.edges {
            assert!(
                !edge.hidden,
                "{} should be visible after expanding",
                edge.id
            );
            assert!(!state.is_edge_proxied(edge));
        }
        assert!(!state.set_boundary_collapsed("b", false));

        // Undo/redo restores collapse geometry, descendant visibility and edges atomically.
        assert!(state.toggle_boundary_collapse("b"));
        assert!(state.get_node(&"b".into()).unwrap().collapsed);
        assert!(state.undo());
        let restored = state.get_node(&"b".into()).unwrap();
        assert!(!restored.collapsed);
        assert_eq!(restored.dimensions(), (640.0, 420.0));
        assert!(!state.get_node(&"child".into()).unwrap().hidden);
        assert!(state.edges.iter().all(|edge| !edge.hidden));
        assert!(state.redo());
        assert!(state.get_node(&"b".into()).unwrap().collapsed);
        assert_eq!(
            state.get_node(&"b".into()).unwrap().dimensions(),
            (COLLAPSED_BOUNDARY_WIDTH, COLLAPSED_BOUNDARY_HEIGHT)
        );
        assert!(state.get_node(&"child".into()).unwrap().hidden);
        assert!(
            state
                .edges
                .iter()
                .find(|edge| edge.id == "internal")
                .unwrap()
                .hidden
        );
        assert!(
            !state
                .edges
                .iter()
                .find(|edge| edge.id == "external")
                .unwrap()
                .hidden
        );
    }

    #[test]
    fn nested_boundaries_proxy_to_outermost_collapsed_and_preserve_inner_state() {
        let outer = FlowNode::new("outer", 0.0, 0.0)
            .size(800.0, 600.0)
            .node_type("Boundary");
        let mut inner = FlowNode::new("inner", 40.0, 60.0)
            .size(300.0, 200.0)
            .node_type("Boundary");
        inner.parent_id = Some("outer".into());
        let mut deep = FlowNode::new("deep", 80.0, 120.0).size(100.0, 50.0);
        deep.parent_id = Some("inner".into());
        let outside = FlowNode::new("out", 1000.0, 0.0).size(120.0, 60.0);
        let mut state = FlowState::new(
            vec![outer, inner, deep, outside],
            vec![FlowEdge::new("deep-out", "deep", "out")],
        );

        assert!(state.set_boundary_collapsed("inner", true));
        assert!(state.is_edge_proxied(&state.edges[0]));
        assert_eq!(state.resolved_endpoint_id("deep").as_deref(), Some("inner"));
        assert_eq!(state.boundary_proxy_edge_count("inner"), 1);

        assert!(state.set_boundary_collapsed("outer", true));
        assert!(state.get_node(&"inner".into()).unwrap().hidden);
        assert!(state.get_node(&"deep".into()).unwrap().hidden);
        // Inner boundary cannot be changed while hidden inside the collapsed outer boundary.
        assert!(!state.set_boundary_collapsed("inner", false));
        assert!(state.get_node(&"inner".into()).unwrap().collapsed);
        assert_eq!(state.resolved_endpoint_id("deep").as_deref(), Some("outer"));
        assert_eq!(state.boundary_proxy_edge_count("outer"), 1);
        assert_eq!(state.boundary_proxy_edge_count("inner"), 0);
        assert!(!state.edges[0].hidden);
        assert!(state.is_edge_proxied(&state.edges[0]));

        assert!(state.set_boundary_collapsed("outer", false));
        assert!(!state.get_node(&"inner".into()).unwrap().hidden);
        assert!(state.get_node(&"inner".into()).unwrap().collapsed);
        assert!(state.get_node(&"deep".into()).unwrap().hidden);
        assert_eq!(state.resolved_endpoint_id("deep").as_deref(), Some("inner"));
        assert_eq!(state.boundary_proxy_edge_count("inner"), 1);
        assert_eq!(state.boundary_proxy_edge_count("outer"), 0);
        assert!(!state.edges[0].hidden);

        assert!(state.set_boundary_collapsed("inner", false));
        assert!(!state.get_node(&"deep".into()).unwrap().hidden);
        assert!(!state.is_edge_proxied(&state.edges[0]));
    }

    #[test]
    fn moving_collapsed_boundary_carries_hidden_children_until_expanded() {
        let boundary = FlowNode::new("b", 100.0, 100.0)
            .size(400.0, 300.0)
            .node_type("Boundary");
        let mut child = FlowNode::new("child", 140.0, 160.0).size(100.0, 50.0);
        child.parent_id = Some("b".into());
        let outside = FlowNode::new("out", 800.0, 0.0).size(120.0, 60.0);
        let mut state = FlowState::new(
            vec![boundary, child, outside],
            vec![FlowEdge::new("external", "child", "out")],
        );
        assert!(state.set_boundary_collapsed("b", true));
        assert!(state.get_node(&"child".into()).unwrap().hidden);

        state.start_node_drag(&"b".into(), false, (110.0, 110.0));
        assert!(state.update_node_drag((160.0, 160.0), true));
        state.end_gesture();
        let moved_boundary = state.get_node(&"b".into()).unwrap();
        assert_eq!(moved_boundary.position, FlowPoint::new(150.0, 150.0));
        let hidden_child = state.get_node(&"child".into()).unwrap();
        assert!(hidden_child.hidden);
        assert_eq!(hidden_child.position, FlowPoint::new(190.0, 210.0));

        assert!(state.set_boundary_collapsed("b", false));
        let child = state.get_node(&"child".into()).unwrap();
        assert!(!child.hidden);
        assert_eq!(child.position, FlowPoint::new(190.0, 210.0));

        // Keyboard nudging follows the same hidden-descendant rule.
        state.clear_selection();
        state.get_node_mut(&"b".into()).unwrap().selected = true;
        assert!(state.set_boundary_collapsed("b", true));
        assert!(state.nudge_selected_nodes(10.0, -5.0));
        assert!(state.set_boundary_collapsed("b", false));
        assert_eq!(
            state.get_node(&"child".into()).unwrap().position,
            FlowPoint::new(200.0, 205.0)
        );
    }

    #[test]
    fn ungroup_expands_collapsed_parent_boundary_before_reparenting() {
        let boundary = FlowNode::new("b", 0.0, 0.0).size(400.0, 300.0);
        let mut child = FlowNode::new("child", 40.0, 60.0).size(100.0, 50.0);
        child.parent_id = Some("b".into());
        let mut state = FlowState::new(vec![boundary, child], vec![]);
        assert!(state.is_boundary_container("b"));
        assert!(state.set_boundary_collapsed("b", true));
        assert!(state.get_node(&"child".into()).unwrap().hidden);

        assert!(state.ungroup(&"b".into()));
        assert!(state.get_node(&"b".into()).is_none());
        let child = state.get_node(&"child".into()).unwrap();
        assert!(!child.hidden);
        assert!(child.parent_id.is_none());
        assert!(child.selected);
    }

    #[test]
    fn open_document_syncs_collapsed_boundaries_and_visibility() {
        let mut boundary = FlowNode::new("b", 0.0, 0.0)
            .size(COLLAPSED_BOUNDARY_WIDTH, COLLAPSED_BOUNDARY_HEIGHT)
            .node_type("Boundary");
        boundary.collapsed = true;
        boundary.expanded_size = Some((488.0, 320.0));
        let mut child = FlowNode::new("child", 40.0, 60.0).size(100.0, 50.0);
        child.parent_id = Some("b".into());
        let outside = FlowNode::new("out", 700.0, 0.0).size(120.0, 60.0);
        let mut state = FlowState::new(vec![], vec![]);
        state.open_document(
            vec![boundary, child, outside],
            vec![FlowEdge::new("external", "child", "out")],
            Viewport::default(),
        );
        assert!(state.get_node(&"child".into()).unwrap().hidden);
        assert!(!state.edges[0].hidden);
        assert!(state.is_edge_proxied(&state.edges[0]));

        assert!(state.set_boundary_collapsed("b", false));
        let expanded = state.get_node(&"b".into()).unwrap();
        assert_eq!(expanded.dimensions(), (488.0, 320.0));
        assert!(!state.get_node(&"child".into()).unwrap().hidden);
    }

    #[test]
    fn user_hidden_survives_boundary_toggle_manual_sync_and_open_document() {
        let boundary = FlowNode::new("box", 0., 0.)
            .size(600., 500.)
            .node_type("Boundary");
        let child = FlowNode::new("child", 40., 80.)
            .size(120., 60.)
            .parent("box");
        let grandchild = FlowNode::new("grandchild", 80., 180.)
            .size(100., 50.)
            .parent("child");
        let sibling = FlowNode::new("sibling", 300., 80.)
            .size(120., 60.)
            .parent("box");
        let outside = FlowNode::new("outside", 800., 0.).size(120., 60.);
        let mut state = FlowState::new(
            vec![boundary, child, grandchild, sibling, outside],
            vec![FlowEdge::new("child-sibling", "child", "sibling")],
        );

        assert!(state.set_node_user_hidden("child", true));
        assert!(state.get_node(&"child".into()).unwrap().hidden);
        assert!(state.get_node(&"child".into()).unwrap().user_hidden);
        assert!(state.get_node(&"grandchild".into()).unwrap().hidden);
        assert!(state.edges[0].hidden);
        assert!(!state.set_node_user_hidden("child", true));

        assert!(state.set_boundary_collapsed("box", true));
        assert!(state.get_node(&"sibling".into()).unwrap().hidden);
        assert!(state.get_node(&"grandchild".into()).unwrap().hidden);
        assert!(state.get_node(&"child".into()).unwrap().user_hidden);
        assert!(!state.get_node(&"sibling".into()).unwrap().user_hidden);

        assert!(state.set_boundary_collapsed("box", false));
        assert!(!state.get_node(&"sibling".into()).unwrap().hidden);
        assert!(state.get_node(&"child".into()).unwrap().hidden);
        assert!(state.get_node(&"grandchild".into()).unwrap().hidden);
        assert!(state.edges[0].hidden);

        state.sync_boundary_collapse();
        assert!(state.get_node(&"child".into()).unwrap().user_hidden);
        assert!(state.get_node(&"child".into()).unwrap().hidden);
        assert!(state.get_node(&"grandchild".into()).unwrap().hidden);
        assert!(!state.get_node(&"sibling".into()).unwrap().hidden);

        assert!(state.set_node_user_hidden("box", true));
        assert!(state.get_node(&"box".into()).unwrap().hidden);
        assert!(state.get_node(&"sibling".into()).unwrap().hidden);
        assert!(state.get_node(&"child".into()).unwrap().hidden);
        assert!(!state.get_node(&"sibling".into()).unwrap().user_hidden);
        assert!(state.get_node(&"child".into()).unwrap().user_hidden);

        assert!(state.set_node_user_hidden("box", false));
        assert!(!state.get_node(&"box".into()).unwrap().hidden);
        assert!(!state.get_node(&"sibling".into()).unwrap().hidden);
        assert!(state.get_node(&"child".into()).unwrap().hidden);
        assert!(state.get_node(&"grandchild".into()).unwrap().hidden);
        assert!(state.get_node(&"child".into()).unwrap().user_hidden);

        assert!(state.set_node_user_hidden("child", false));
        assert!(!state.get_node(&"child".into()).unwrap().hidden);
        assert!(!state.get_node(&"grandchild".into()).unwrap().hidden);
        assert!(!state.edges[0].hidden);

        let persisted_box = FlowNode::new("persisted-box", 0., 0.)
            .size(600., 500.)
            .node_type("Boundary");
        let mut persisted_child = FlowNode::new("persisted-child", 40., 80.)
            .size(120., 60.)
            .parent("persisted-box");
        persisted_child.user_hidden = true;
        let persisted_grandchild = FlowNode::new("persisted-grandchild", 80., 180.)
            .size(100., 50.)
            .parent("persisted-child");
        let mut fresh = FlowState::new(vec![], vec![]);
        fresh.open_document(
            vec![persisted_box, persisted_child, persisted_grandchild],
            vec![],
            Viewport::default(),
        );
        assert!(fresh.get_node(&"persisted-child".into()).unwrap().hidden);
        assert!(
            fresh
                .get_node(&"persisted-child".into())
                .unwrap()
                .user_hidden
        );
        assert!(
            fresh
                .get_node(&"persisted-grandchild".into())
                .unwrap()
                .hidden
        );
    }

    #[test]
    fn locked_layers_can_be_selected_but_reject_mutations() {
        let box_node = FlowNode::new("box", 0., 0.)
            .size(400., 300.)
            .node_type("Boundary");
        let child = FlowNode::new("child", 40., 60.)
            .size(100., 50.)
            .parent("box");
        let a = FlowNode::new("a", 500., 0.).size(100., 50.).resizable(true);
        let b = FlowNode::new("b", 700., 0.).size(100., 50.);
        let mut state = FlowState::new(vec![box_node, child, a, b], vec![]);
        assert!(state.set_node_locked("a", true));
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.set_node_locked("a", true));

        state.start_node_drag(&"a".into(), false, (510., 10.));
        assert!(state.get_node(&"a".into()).unwrap().selected);
        assert!(state.drag_state.is_none());
        assert_eq!(
            state.get_node(&"a".into()).unwrap().position,
            FlowPoint::new(500., 0.)
        );

        assert!(!state.nudge_selected_nodes(10., 0.));
        assert_eq!(
            state.get_node(&"a".into()).unwrap().position,
            FlowPoint::new(500., 0.)
        );

        state.get_node_mut(&"b".into()).unwrap().selected = true;
        assert_eq!(state.align_selected_left(), 0);
        assert_eq!(
            state.get_node(&"b".into()).unwrap().position,
            FlowPoint::new(700., 0.)
        );
        state.get_node_mut(&"b".into()).unwrap().selected = false;

        assert!(!state.delete_selected());
        assert!(!state.delete_node(&"a".into()));
        assert!(state.get_node(&"a".into()).is_some());

        assert!(state.set_node_locked("box", true));
        assert!(!state.toggle_boundary_collapse("box"));
        assert!(!state.get_node(&"box".into()).unwrap().collapsed);
        assert!(!state.ungroup(&"box".into()));
        assert!(state.get_node(&"box".into()).is_some());

        assert!(!state.reorder_layer("a", LayerOrder::Front));
        assert!(!state.reorder_layer("box", LayerOrder::Back));
        assert!(!state.reparent_node("a", Some("box")));
        assert_eq!(state.get_node(&"a".into()).unwrap().parent_id, None);

        let drag = ResizeState {
            node_id: "a".into(),
            origin_position: state.get_node(&"a".into()).unwrap().position,
            origin_mouse: (0., 0.),
            origin_size: (100., 50.),
            direction: (1, 1),
        };
        state.resize_state = Some(drag);
        assert!(!state.update_resize((50., 50.), false, true));
        state.resize_state = None;
    }

    #[test]
    fn selecting_and_dragging_preserve_explicit_z_order() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("top", 0., 0.).z_index(5),
                FlowNode::new("low", 200., 0.).z_index(1),
            ],
            vec![],
        );
        state.start_node_drag(&"low".into(), false, (210., 10.));
        assert!(state.get_node(&"low".into()).unwrap().selected);
        assert!(state.drag_state.is_some());
        assert_eq!(state.get_node(&"low".into()).unwrap().z_index, 1);
        assert_eq!(state.get_node(&"top".into()).unwrap().z_index, 5);
        state.end_gesture();
        state.start_node_drag(&"top".into(), false, (10., 10.));
        assert_eq!(state.get_node(&"top".into()).unwrap().z_index, 5);
        assert_eq!(state.get_node(&"low".into()).unwrap().z_index, 1);
        assert!(!state.get_node(&"low".into()).unwrap().selected);
    }

    #[test]
    fn reorder_layer_normalizes_planes_respects_boundaries_and_undoes_once() {
        let outer = FlowNode::new("outer", 0., 0.)
            .size(400., 300.)
            .node_type("Boundary")
            .z_index(-10);
        let mut inner = FlowNode::new("inner", 40., 60.)
            .size(200., 150.)
            .node_type("Boundary")
            .z_index(-5);
        inner.parent_id = Some("outer".into());
        let top = FlowNode::new("top", 100., 100.)
            .size(100., 50.)
            .node_type("Boundary")
            .z_index(-1);
        let mut state = FlowState::new(
            vec![
                outer,
                inner,
                top,
                FlowNode::new("a", 600., 0.).z_index(0),
                FlowNode::new("b", 700., 0.).z_index(1),
                FlowNode::new("c", 800., 0.).z_index(2),
            ],
            vec![],
        );

        assert!(state.reorder_layer("a", LayerOrder::Front));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.get_node(&"b".into()).unwrap().z_index, 0);
        assert_eq!(state.get_node(&"c".into()).unwrap().z_index, 1);
        assert_eq!(state.get_node(&"a".into()).unwrap().z_index, 2);
        assert!(!state.reorder_layer("a", LayerOrder::Forward));
        assert!(!state.reorder_layer("b", LayerOrder::Backward));
        assert_eq!(state.undo_depth(), 1);

        assert!(state.reorder_layer("c", LayerOrder::Backward));
        assert_eq!(state.undo_depth(), 2);
        assert_eq!(state.get_node(&"c".into()).unwrap().z_index, 0);
        assert_eq!(state.get_node(&"b".into()).unwrap().z_index, 1);
        assert_eq!(state.get_node(&"a".into()).unwrap().z_index, 2);
        assert!(!state.reorder_layer("c", LayerOrder::Back));

        assert!(state.reorder_layer("a", LayerOrder::Back));
        assert_eq!(state.get_node(&"a".into()).unwrap().z_index, 0);
        assert_eq!(state.get_node(&"c".into()).unwrap().z_index, 1);
        assert_eq!(state.get_node(&"b".into()).unwrap().z_index, 2);
        assert!(state.undo());
        assert_eq!(state.get_node(&"a".into()).unwrap().z_index, 2);
        assert_eq!(state.get_node(&"c".into()).unwrap().z_index, 0);
        assert_eq!(state.get_node(&"b".into()).unwrap().z_index, 1);

        let bg_depth = state.undo_depth();
        assert!(!state.reorder_layer("inner", LayerOrder::Back));
        assert!(!state.reorder_layer("outer", LayerOrder::Forward));
        assert_eq!(state.undo_depth(), bg_depth);
        assert!(state.reorder_layer("inner", LayerOrder::Front));
        assert_eq!(state.undo_depth(), bg_depth + 1);
        assert_eq!(state.get_node(&"outer".into()).unwrap().z_index, -3);
        assert_eq!(state.get_node(&"top".into()).unwrap().z_index, -2);
        assert_eq!(state.get_node(&"inner".into()).unwrap().z_index, -1);
        assert!(state.undo());
        assert!(state.reorder_layer("top", LayerOrder::Back));
        assert_eq!(state.get_node(&"top".into()).unwrap().z_index, -3);
        assert_eq!(state.get_node(&"outer".into()).unwrap().z_index, -2);
        assert_eq!(state.get_node(&"inner".into()).unwrap().z_index, -1);

        assert!(state.set_node_locked("top", true));
        let depth = state.undo_depth();
        assert!(!state.reorder_layer("top", LayerOrder::Front));
        assert_eq!(state.undo_depth(), depth);
    }

    #[test]
    fn reparent_node_updates_parent_bounds_collapse_state_and_cycle_guards() {
        let outer = FlowNode::new("outer", 0., 0.)
            .size(400., 300.)
            .node_type("Boundary");
        let plain = FlowNode::new("plain", 0., 400.).size(100., 50.);
        let mut inner = FlowNode::new("inner", 40., 60.)
            .size(200., 150.)
            .node_type("Boundary");
        inner.parent_id = Some("outer".into());
        let a = FlowNode::new("a", 500., 500.).size(100., 50.);
        let folded = FlowNode::new("folded", 900., 0.)
            .size(200., 100.)
            .node_type("Boundary");
        let mut state = FlowState::new(vec![outer, plain, inner, a, folded], vec![]);
        assert!(state.set_boundary_collapsed("folded", true));
        assert_eq!(state.undo_depth(), 0);

        assert!(!state.reparent_node("outer", Some("inner")));
        assert!(!state.reparent_node("outer", Some("outer")));
        assert!(!state.reparent_node("a", Some("a")));
        assert!(!state.reparent_node("a", Some("plain")));
        assert!(!state.reparent_node("a", Some("missing")));
        assert_eq!(state.undo_depth(), 0);

        assert!(state.reparent_node("a", Some("outer")));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(
            state.get_node(&"a".into()).unwrap().parent_id.as_deref(),
            Some("outer")
        );
        assert_eq!(
            state.get_node(&"outer".into()).unwrap().position,
            FlowPoint::new(0., 0.)
        );
        assert_eq!(
            state.get_node(&"outer".into()).unwrap().dimensions(),
            (624., 574.)
        );
        assert_eq!(
            state.get_node(&"inner".into()).unwrap().dimensions(),
            (200., 150.)
        );
        assert!(state.undo());
        assert_eq!(state.undo_depth(), 0);
        assert_eq!(state.get_node(&"a".into()).unwrap().parent_id, None);
        assert_eq!(
            state.get_node(&"outer".into()).unwrap().dimensions(),
            (400., 300.)
        );

        assert!(state.redo());
        assert_eq!(
            state.get_node(&"a".into()).unwrap().parent_id.as_deref(),
            Some("outer")
        );
        assert!(state.reparent_node("a", None));
        assert_eq!(state.undo_depth(), 2);
        assert_eq!(state.get_node(&"a".into()).unwrap().parent_id, None);
        assert_eq!(
            state.get_node(&"outer".into()).unwrap().dimensions(),
            (624., 574.)
        );
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"a".into()).unwrap().parent_id.as_deref(),
            Some("outer")
        );

        let depth = state.undo_depth();
        assert!(state.reparent_node("a", Some("folded")));
        assert_eq!(state.undo_depth(), depth + 1);
        assert_eq!(
            state.get_node(&"a".into()).unwrap().parent_id.as_deref(),
            Some("folded")
        );
        assert!(state.get_node(&"a".into()).unwrap().hidden);
        assert_eq!(
            state.get_node(&"folded".into()).unwrap().dimensions(),
            (COLLAPSED_BOUNDARY_WIDTH, COLLAPSED_BOUNDARY_HEIGHT)
        );
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"a".into()).unwrap().parent_id.as_deref(),
            Some("outer")
        );
        assert!(!state.get_node(&"a".into()).unwrap().hidden);
        assert!(state.redo());
        assert!(state.get_node(&"a".into()).unwrap().hidden);
        assert!(state.set_boundary_collapsed("folded", false));
        assert!(!state.get_node(&"a".into()).unwrap().hidden);
        assert_eq!(
            state.get_node(&"folded".into()).unwrap().dimensions(),
            (200., 100.)
        );

        let mut depth_chain = FlowState::new(
            vec![
                FlowNode::new("gp", 0., 0.)
                    .size(600., 400.)
                    .node_type("Boundary")
                    .z_index(-1),
                FlowNode::new("p", 20., 20.)
                    .size(500., 300.)
                    .node_type("Boundary")
                    .z_index(0)
                    .parent("gp"),
                FlowNode::new("b", 100., 100.)
                    .size(50., 50.)
                    .node_type("Boundary")
                    .z_index(4),
            ],
            vec![],
        );
        assert!(depth_chain.reparent_node("b", Some("p")));
        assert_eq!(depth_chain.undo_depth(), 1);
        assert_eq!(depth_chain.get_node(&"b".into()).unwrap().z_index, -1);
        assert_eq!(depth_chain.get_node(&"p".into()).unwrap().z_index, -2);
        assert_eq!(depth_chain.get_node(&"gp".into()).unwrap().z_index, -3);

        let mut chain = vec![FlowNode::new("level1", 0., 0.).node_type("Boundary")];
        for level in 1..=32 {
            let mut node =
                FlowNode::new(format!("level{}", level + 1), 0., 0.).node_type("Boundary");
            node.parent_id = Some(format!("level{}", level).into());
            chain.push(node);
        }
        chain.push(FlowNode::new("loose", 0., 0.).node_type("Boundary"));
        let mut deep_state = FlowState::new(chain, vec![]);
        assert_eq!(deep_state.node_parent_depth("level33"), 32);
        assert!(!deep_state.reparent_node("loose", Some("level33")));
        assert_eq!(deep_state.undo_depth(), 0);
    }

    #[test]
    fn isolated_layer_is_ephemeral_and_tracks_boundary_descendants() {
        let outer = FlowNode::new("outer", 0., 0.)
            .size(500., 400.)
            .node_type("Boundary");
        let mut inner = FlowNode::new("inner", 40., 60.)
            .size(200., 150.)
            .node_type("Boundary");
        inner.parent_id = Some("outer".into());
        let mut deep = FlowNode::new("deep", 80., 120.).size(100., 50.);
        deep.parent_id = Some("inner".into());
        let mut hidden_child = FlowNode::new("hidden-child", 80., 200.)
            .size(100., 50.)
            .parent("outer");
        hidden_child.user_hidden = true;
        hidden_child.hidden = true;
        let outside = FlowNode::new("outside", 700., 0.).size(100., 50.);
        let mut state = FlowState::new(vec![outer, inner, deep, hidden_child, outside], vec![]);
        assert!(state.isolated_layer_set().is_none());

        state.set_isolated_layer(Some("outer".into()));
        let isolated = state.isolated_layer_set().unwrap();
        assert_eq!(isolated.len(), 4);
        for id in ["outer", "inner", "deep", "hidden-child"] {
            assert!(
                isolated.contains(&NodeId::from(id)),
                "{id} should be isolated"
            );
        }
        assert!(!isolated.contains(&NodeId::from("outside")));

        let depth = state.undo_depth();
        assert!(state.set_node_locked("outside", true));
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(state.undo());
        assert_eq!(state.undo_depth(), depth);
        assert_eq!(state.isolated_layer.as_deref(), Some("outer"));
        assert!(!state.get_node(&"outside".into()).unwrap().locked);

        state.toggle_isolated_layer("inner");
        let inner_set = state.isolated_layer_set().unwrap();
        assert!(inner_set.contains(&NodeId::from("inner")));
        assert!(inner_set.contains(&NodeId::from("deep")));
        assert!(!inner_set.contains(&NodeId::from("outer")));
        assert!(!inner_set.contains(&NodeId::from("hidden-child")));
        state.toggle_isolated_layer("inner");
        assert!(state.isolated_layer.is_none());
        assert!(state.isolated_layer_set().is_none());

        state.set_isolated_layer(Some("missing".into()));
        assert!(state.isolated_layer.is_none());
        state.set_isolated_layer(Some("hidden-child".into()));
        assert!(state.isolated_layer.is_none());

        state.set_isolated_layer(Some("outer".into()));
        assert!(state.set_node_user_hidden("outer", true));
        assert!(state.isolated_layer.is_none());
        assert!(state.isolated_layer_set().is_none());
        assert!(state.set_node_user_hidden("outer", false));

        state.set_isolated_layer(Some("inner".into()));
        assert!(state.set_boundary_collapsed("outer", true));
        assert!(state.get_node(&"inner".into()).unwrap().hidden);
        assert!(state.isolated_layer.is_none());
        assert!(state.isolated_layer_set().is_none());
        assert!(state.set_boundary_collapsed("outer", false));

        state.set_isolated_layer(Some("outer".into()));
        state.clear_isolated_layer();
        assert!(state.isolated_layer.is_none());
        state.set_isolated_layer(Some("outer".into()));
        state.open_document(
            vec![FlowNode::new("fresh", 0., 0.)],
            vec![],
            Viewport::default(),
        );
        assert!(state.isolated_layer.is_none());
        assert!(state.isolated_layer_set().is_none());
    }

    fn nodes() -> Vec<FlowNode> {
        vec![
            FlowNode::new("a", 10.0, 20.0)
                .size(100.0, 50.0)
                .handles(vec![
                    HandleDef::source(HandlePosition::Right)
                        .id("out")
                        .max_connections(1),
                ]),
            FlowNode::new("b", 200.0, 20.0)
                .handles(vec![HandleDef::target(HandlePosition::Left).id("in")]),
            FlowNode::new("c", 400.0, 20.0),
        ]
    }

    fn connection() -> Connection {
        Connection {
            source: "a".into(),
            target: "b".into(),
            source_handle: Some("out".into()),
            target_handle: Some("in".into()),
        }
    }

    #[test]
    fn sequential_node_batch_removal_keeps_lookup_and_edges_consistent() {
        let mut state = FlowState::new(nodes(), vec![FlowEdge::new("edge", "a", "b")]);
        state.apply_node_changes(&[
            NodeChange::Remove { id: "a".into() },
            NodeChange::Position {
                id: "b".into(),
                position: FlowPoint::new(9.0, 8.0),
                dragging: false,
            },
            NodeChange::Remove { id: "c".into() },
        ]);
        assert_eq!(state.nodes.len(), 1);
        assert_eq!(state.get_node(&"b".into()).unwrap().position.x, 9.0);
        assert!(state.edges.is_empty());
    }

    #[test]
    fn validation_rejects_missing_or_disabled_endpoints_and_wrong_roles() {
        let mut state = FlowState::new(nodes(), vec![]);
        assert!(state.is_valid_connection(&connection()));
        let mut invalid = connection();
        invalid.source = "missing".into();
        assert!(!state.is_valid_connection(&invalid));
        invalid = connection();
        invalid.source_handle = Some("missing".into());
        assert!(!state.is_valid_connection(&invalid));
        state.nodes[0].handles[0].handle_type = HandleType::Target;
        assert!(!state.is_valid_connection(&connection()));
        state.nodes[0].handles[0].handle_type = HandleType::Source;
        state.nodes[0].connectable = false;
        assert!(!state.is_valid_connection(&connection()));
    }

    #[test]
    fn handle_offsets_scale_with_world_dimensions() {
        let mut state = FlowState::new(nodes(), vec![]);
        state.viewport = Viewport {
            x: 7.0,
            y: 9.0,
            zoom: 2.0,
        };
        assert_eq!(
            state.find_handle_center(&"a".into(), &Some("out".into()), HandlePosition::Right),
            Some((227.0, 99.0))
        );
    }

    #[test]
    fn connection_commit_validates_once_notifies_once_and_reconnects_in_place() {
        use std::cell::Cell;
        let mut state = FlowState::new(nodes(), vec![]);
        let validations = Cell::new(0);
        let callbacks = Cell::new(0);
        let validator = |_: &Connection, _: &FlowState| {
            validations.set(validations.get() + 1);
            true
        };
        let callback = |_: &Connection, id: &EdgeId, state: &mut FlowState| {
            callbacks.set(callbacks.get() + 1);
            state.get_edge_mut(id).unwrap().label = Some("custom".into());
        };
        assert!(state.complete_connection(&connection(), None, Some(&validator), Some(&callback)));
        assert_eq!((validations.get(), callbacks.get()), (1, 1));
        assert_eq!(state.edges.len(), 1);
        let id = state.edges[0].id.clone();
        assert!(!state.complete_connection(
            &connection(),
            Some(&id),
            Some(&validator),
            Some(&callback)
        ));
        assert_eq!(state.undo_depth(), 1);
        state.nodes[2].handles = vec![HandleDef::target(HandlePosition::Left).id("in")];
        let mut replacement = connection();
        replacement.target = "c".into();
        assert!(state.complete_connection(
            &replacement,
            Some(&id),
            Some(&validator),
            Some(&callback)
        ));
        assert_eq!((validations.get(), callbacks.get()), (2, 2));
        assert_eq!(state.edges.len(), 1);
        assert_eq!(state.edges[0].id, id);
        assert_eq!(state.edges[0].label.as_deref(), Some("custom"));
        assert!(state.undo());
        assert_eq!(state.edges[0].target.as_ref(), "b");
    }

    #[test]
    fn rejected_connections_do_not_record_history_or_invoke_callback() {
        let mut state = FlowState::new(nodes(), vec![]);
        let reject = |_: &Connection, _: &FlowState| false;
        let callback = |_: &Connection, _: &EdgeId, _: &mut FlowState| panic!("rejected callback");
        assert!(!state.complete_connection(&connection(), None, Some(&reject), Some(&callback)));
        assert!(state.edges.is_empty());
        assert_eq!(state.undo_depth(), 0);
        state.interactive = false;
        assert!(!state.complete_connection(&connection(), None, None, Some(&callback)));
    }

    #[test]
    fn connection_insertion_is_idempotent_and_ids_do_not_alias_other_ports() {
        let mut state = FlowState::new(nodes(), vec![FlowEdge::new("edge-1", "b", "c")]);
        state.add_edge_from_connection(&connection(), "edge-1");
        assert_eq!(state.edges.len(), 1);
        let id = state.unique_id("edge");
        assert_eq!(id.as_ref(), "edge-2");
        state.add_edge_from_connection(&connection(), id);
        state.add_edge_from_connection(&connection(), "another");
        assert_eq!(state.edges.len(), 2);
        assert!(!state.is_valid_connection(&connection()));
        assert!(state.is_valid_reconnection(&connection(), Some(&"edge-2".into())));
    }

    #[test]
    fn handleless_middle_node_deletion_bridges_and_detaches_children() {
        let mut children = nodes();
        for node in &mut children {
            node.handles.clear();
        }
        children[2].parent_id = Some("b".into());
        let mut state = FlowState::new(
            children,
            vec![
                FlowEdge::new("first", "a", "b"),
                FlowEdge::new("second", "b", "c"),
            ],
        );
        assert!(state.delete_node_reconnect(&"b".into()));
        assert!(
            state
                .edges
                .iter()
                .any(|edge| edge.source.as_ref() == "a" && edge.target.as_ref() == "c")
        );
        assert_eq!(state.nodes[1].parent_id, None);
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"c".into()).unwrap().parent_id.as_deref(),
            Some("b")
        );
    }

    #[test]
    fn gesture_history_ignores_clicks_and_undo_clears_transient_drag_state() {
        let mut state = FlowState::new(nodes(), vec![]);
        state.begin_gesture();
        state.end_gesture();
        assert_eq!(state.undo_depth(), 0);
        state.begin_gesture();
        state.record_gesture_change();
        state.nodes[0].position.x = 90.0;
        state.nodes[0].dragging = true;
        state.record_gesture_change();
        assert_eq!(state.undo_depth(), 0);
        state.drag_state = Some(DragState {
            origin_mouse: (0.0, 0.0),
            node_origins: vec![],
        });
        assert!(state.undo());
        assert_eq!(state.nodes[0].position.x, 10.0);
        assert!(state.drag_state.is_none());
        assert!(state.nodes.iter().all(|node| !node.dragging));
        assert!(state.redo());
        assert_eq!(state.nodes[0].position.x, 90.0);
        assert!(!state.nodes[0].dragging);
    }

    #[test]
    fn collapse_restores_explicit_visibility_and_history() {
        let mut nodes = nodes();
        nodes[2].hidden = true;
        let mut state = FlowState::new(nodes, vec![FlowEdge::new("ab", "a", "b")]);
        assert!(state.toggle_subtree_collapse(&"a".into()));
        assert!(state.nodes[1].hidden);
        assert!(state.undo());
        assert!(!state.is_node_collapsed(&"a".into()));
        assert!(!state.nodes[1].hidden);
        assert!(state.nodes[2].hidden);
        assert!(state.redo());
        state.expand_all_subtrees();
        assert!(!state.nodes[1].hidden);
        assert!(state.nodes[2].hidden);
    }

    #[test]
    fn clipboard_empty_copy_clears_stale_data_and_paste_detaches_external_parent() {
        let mut nodes = nodes();
        nodes[1].selected = true;
        nodes[1].parent_id = Some("a".into());
        let mut state = FlowState::new(nodes, vec![]);
        assert_eq!(state.copy_selected(), 1);
        assert_eq!(state.paste_clipboard(), 1);
        assert_eq!(state.nodes.last().unwrap().parent_id, None);
        for node in &mut state.nodes {
            node.selected = false;
        }
        assert_eq!(state.copy_selected(), 0);
        assert_eq!(state.paste_clipboard(), 0);
    }

    #[test]
    fn paste_translates_waypoints_with_their_endpoints() {
        let edge = FlowEdge::new("a-b", "a", "b").waypoints(vec![FlowPoint::new(80.0, 70.0)]);
        let mut state = FlowState::new(nodes(), vec![edge]);
        state.nodes[0].selected = true;
        state.nodes[1].selected = true;
        assert_eq!(state.copy_selected(), 2);
        assert_eq!(state.paste_clipboard(), 2);
        let original = &state.edges[0];
        let pasted = &state.edges[1];
        let source = state.get_node(&original.source).unwrap().position;
        let pasted_source = state.get_node(&pasted.source).unwrap().position;
        assert_eq!(
            pasted.waypoints[0],
            FlowPoint::new(
                80.0 + pasted_source.x - source.x,
                70.0 + pasted_source.y - source.y
            )
        );
        assert_eq!(original.waypoints[0], FlowPoint::new(80.0, 70.0));
    }

    #[test]
    fn bypass_adds_a_second_edge_when_the_ports_are_different() {
        let source = FlowNode::new("source", 0.0, 0.0).handles(vec![
            HandleDef::source(HandlePosition::Right).id("first"),
            HandleDef::source(HandlePosition::Right).id("second"),
        ]);
        let target = FlowNode::new("target", 200.0, 0.0).handles(vec![
            HandleDef::target(HandlePosition::Left).id("first"),
            HandleDef::target(HandlePosition::Left).id("second"),
        ]);
        let edges = vec![
            FlowEdge::new("direct", "source", "target")
                .source_handle("first")
                .target_handle("first"),
            FlowEdge::new("incoming", "source", "middle").source_handle("second"),
            FlowEdge::new("outgoing", "middle", "target").target_handle("second"),
        ];
        let mut state = FlowState::new(
            vec![source, FlowNode::new("middle", 100.0, 0.0), target],
            edges,
        );
        assert!(state.delete_node_reconnect(&"middle".into()));
        assert_eq!(state.edges.len(), 2);
        assert_eq!(state.edges[1].source_handle.as_deref(), Some("second"));
        assert_eq!(state.edges[1].target_handle.as_deref(), Some("second"));
    }

    #[test]
    fn selection_and_deletion_respect_global_and_element_flags() {
        let mut nodes = nodes();
        nodes[1].selectable = false;
        nodes[2].hidden = true;
        let mut state = FlowState::new(nodes, vec![]);
        state.select_all();
        assert!(state.nodes[0].selected);
        assert!(!state.nodes[1].selected);
        assert!(!state.nodes[2].selected);
        state.interactive = false;
        assert!(!state.delete_selected());
        assert_eq!(state.undo_depth(), 0);
        state.interactive = true;
        state.nodes[1].parent_id = Some("a".into());
        assert!(state.delete_selected());
        assert_eq!(state.nodes[0].parent_id, None);
        assert!(state.undo());
        assert_eq!(state.nodes.len(), 3);
    }

    #[test]
    fn resize_preserves_ratio_with_grid_and_both_axis_limits() {
        let mut node = FlowNode::new("node", 0.0, 0.0);
        node.keep_aspect_ratio = true;
        node.min_width = Some(100.0);
        node.min_height = Some(60.0);
        node.max_width = Some(300.0);
        node.max_height = Some(90.0);
        assert_eq!(
            node.resized_dimensions((200.0, 100.0), (200.0, 80.0), Some((32.0, 32.0)), false),
            Some((180.0, 90.0))
        );
        assert_eq!(
            node.resized_dimensions((200.0, 100.0), (-200.0, -80.0), None, false),
            Some((120.0, 60.0))
        );
        node.min_height = Some(200.0);
        assert_eq!(
            node.resized_dimensions((200.0, 100.0), (0.0, 0.0), None, false),
            None
        );
    }

    #[test]
    fn opening_a_different_document_discards_old_history_and_gestures() {
        let mut state = FlowState::new(nodes(), vec![]);
        state.selection_on_drag = true;
        state.push_undo();
        state.nodes[0].label = "changed".into();
        state.push_undo();
        state.nodes[0].label = "again".into();
        assert!(state.undo());
        assert!(state.can_undo() && state.can_redo());
        state.start_node_drag(&"a".into(), false, (0., 0.));
        state.update_node_drag((50., 0.), true);
        let mut node = FlowNode::new("fresh", 1., 2.);
        node.selected = true;
        state.open_document(vec![node], vec![], Viewport::default());
        assert!(state.drag_state.is_none() && state.selection_on_drag);
        assert!(!state.undo() && !state.redo());
        assert!(!state.get_node(&"fresh".into()).unwrap().selected);
        assert!(state.get_node(&"a".into()).is_none());
    }

    #[test]
    fn document_history_round_trips_viewports_but_plain_edits_do_not() {
        let mut state = FlowState::new(nodes(), vec![]);
        let first = Viewport {
            x: 10.0,
            y: 20.0,
            zoom: 1.2,
        };
        let second = Viewport {
            x: 30.0,
            y: 40.0,
            zoom: 1.8,
        };
        state.viewport = first;
        state.push_document_undo();
        state.set_nodes(vec![FlowNode::new("replacement", 0.0, 0.0)]);
        state.viewport = second;
        assert!(state.undo());
        assert_eq!(state.viewport, first);
        assert!(state.redo());
        assert_eq!(state.viewport, second);
        state.push_undo();
        state.nodes[0].position.x = 100.0;
        state.viewport = first;
        assert!(state.undo());
        assert_eq!(state.viewport, first);
        assert_eq!(state.nodes[0].position.x, 0.0);
    }

    #[test]
    fn edge_drop_origin_checks_capacity_and_current_connectability() {
        let mut state = FlowState::new(nodes(), vec![]);
        let id = "a".into();
        let handle = Some("out".into());
        assert!(state.can_start_connection(&id, &handle, HandleType::Source));
        state.add_edge_from_connection(&connection(), "edge");
        assert!(!state.can_start_connection(&id, &handle, HandleType::Source));
        state.edges.clear();
        state.nodes[0].handles[0].is_connectable = false;
        assert!(!state.can_start_connection(&id, &handle, HandleType::Source));
        state.nodes[0].handles.clear();
        assert!(!state.can_start_connection(&id, &handle, HandleType::Source));
        assert!(state.node_at_screen_point(20.0, 30.0));
        assert!(!state.node_at_screen_point(-20.0, -30.0));
    }

    #[test]
    fn named_ports_receive_distinct_edge_ids_and_unnamed_roles_have_independent_limits() {
        let mut state = FlowState::new(nodes(), vec![]);
        state.nodes[0]
            .handles
            .push(HandleDef::source(HandlePosition::Right).id("out2"));
        assert!(state.complete_connection(&connection(), None, None, None));
        let mut second = connection();
        second.source_handle = Some("out2".into());
        assert!(state.complete_connection(&second, None, None, None));
        assert_ne!(state.edges[0].id, state.edges[1].id);

        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).handles(vec![
                    HandleDef::source(HandlePosition::Right).max_connections(1),
                    HandleDef::target(HandlePosition::Left).max_connections(1),
                ]),
                FlowNode::new("b", 200.0, 0.0),
                FlowNode::new("c", -200.0, 0.0),
            ],
            vec![FlowEdge::new("incoming", "c", "a")],
        );
        let outgoing = state.connection_between(&"a".into(), &"b".into()).unwrap();
        assert!(state.complete_connection(&outgoing, None, None, None));
        assert!(!state.can_start_connection(&"a".into(), &None, HandleType::Source));
    }

    fn draft() -> ConnectionDraft {
        ConnectionDraft {
            from_node: "a".into(),
            from_handle: Some("out".into()),
            from_type: HandleType::Source,
            from_position: HandlePosition::Right,
            from_point: (110.0, 45.0),
            to_point: (195.0, 48.0),
            snap_target: None,
            reconnecting_edge: Some("original".into()),
        }
    }

    #[test]
    fn rejected_handle_drop_outside_node_is_not_empty_pane() {
        for limited in [false, true] {
            let mut nodes = nodes();
            nodes[0].handles[0].max_connections = None;
            let occupied = if limited {
                nodes[1].handles[0].max_connections = Some(1);
                FlowEdge::new("occupied", "c", "b").target_handle("in")
            } else {
                FlowEdge::new("occupied", "a", "b")
                    .source_handle("out")
                    .target_handle("in")
            };
            let state = FlowState::new(
                nodes,
                vec![
                    FlowEdge::new("original", "a", "c").source_handle("out"),
                    occupied,
                ],
            );
            assert!(!state.node_at_screen_point(195.0, 48.0));
            assert!(state.find_snap_target(&draft(), 195.0, 48.0).is_none());
            assert!(state.connection_target_at_screen_point(195.0, 48.0));
            assert!(!state.connection_target_at_screen_point(195.0, -100.0));
        }
    }

    #[test]
    fn elements_added_during_collapse_recover_their_original_visibility() {
        let mut state = FlowState::new(nodes()[..2].to_vec(), vec![FlowEdge::new("ab", "a", "b")]);
        state.toggle_subtree_collapse(&"a".into());
        state.nodes.push(FlowNode::new("new", 400.0, 20.0));
        let mut hidden = FlowNode::new("hidden", 600.0, 20.0);
        hidden.hidden = true;
        state.nodes.push(hidden);
        state.edges.push(FlowEdge::new("new-edge", "b", "new"));
        state.rebuild_lookup();
        state.toggle_subtree_collapse(&"b".into());
        assert!(state.get_node(&"new".into()).unwrap().hidden);
        assert!(
            state
                .edges
                .iter()
                .find(|edge| edge.id.as_ref() == "new-edge")
                .unwrap()
                .hidden
        );
        state.toggle_subtree_collapse(&"b".into());
        state.expand_all_subtrees();
        assert!(!state.get_node(&"new".into()).unwrap().hidden);
        assert!(state.get_node(&"hidden".into()).unwrap().hidden);
        assert!(
            !state
                .edges
                .iter()
                .find(|edge| edge.id.as_ref() == "new-edge")
                .unwrap()
                .hidden
        );
    }

    #[test]
    fn loose_unnamed_validation_skips_disabled_handle_of_another_type() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).handles(vec![
                    HandleDef::target(HandlePosition::Left).connectable(false),
                    HandleDef::source(HandlePosition::Right),
                ]),
                FlowNode::new("b", 200.0, 0.0)
                    .handles(vec![HandleDef::target(HandlePosition::Left)]),
            ],
            vec![],
        );
        state.connection_mode = ConnectionMode::Loose;
        let connection = Connection {
            source: "a".into(),
            target: "b".into(),
            source_handle: None,
            target_handle: None,
        };
        assert!(state.is_valid_connection(&connection));
        assert!(state.complete_connection(&connection, None, None, None));
        assert_eq!(state.edges.len(), 1);
    }

    #[test]
    fn strict_interactive_drop_preserves_concrete_unnamed_handle_roles() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0)
                    .handles(vec![HandleDef::source(HandlePosition::Right)]),
                FlowNode::new("b", 200.0, 0.0).handles(vec![
                    HandleDef::target(HandlePosition::Left),
                    HandleDef::source(HandlePosition::Right),
                ]),
            ],
            vec![],
        );
        let mut draft = draft();
        draft.from_handle = None;
        draft.reconnecting_edge = None;
        let mut target = SnapTarget {
            node_id: "b".into(),
            handle_id: None,
            handle_type: HandleType::Source,
            position: HandlePosition::Right,
            point: (360.0, 28.0),
        };
        assert!(!state.interactive_endpoints_valid(&draft, &target));
        target.handle_type = HandleType::Target;
        target.position = HandlePosition::Left;
        assert!(state.interactive_endpoints_valid(&draft, &target));
        state.connection_mode = ConnectionMode::Loose;
        state.nodes[1].handles[1].is_connectable = false;
        target.handle_type = HandleType::Source;
        target.position = HandlePosition::Right;
        assert!(!state.interactive_endpoints_valid(&draft, &target));
    }

    #[test]
    fn selection_flags_do_not_disable_an_otherwise_draggable_node() {
        for globally_selectable in [false, true] {
            let mut nodes = nodes();
            nodes[0].selectable = false;
            nodes[1].selected = true;
            let mut state = FlowState::new(nodes, vec![]);
            state.elements_selectable = globally_selectable;
            state.start_node_drag(&"a".into(), false, (20.0, 30.0));
            assert!(!state.nodes[0].dragging);
            assert!(!state.nodes[0].selected);
            assert!(state.nodes[1].selected);
            assert!(!state.nodes[1].dragging);
            assert_eq!(state.drag_state.as_ref().unwrap().node_origins.len(), 1);
            state.cancel_gestures();
            state.nodes_draggable = false;
            state.start_node_drag(&"a".into(), false, (20.0, 30.0));
            assert!(state.drag_state.is_none());
        }
    }

    #[test]
    fn alignment_zoom_edge_setters_and_intersections_preserve_invariants() {
        let mut s = FlowState::new(
            vec![
                FlowNode::new("a", 50.0, 40.0).size(100.0, 50.0),
                FlowNode::new("b", 120.0, 60.0).size(100.0, 50.0),
                FlowNode::new("c", 400.0, 400.0).size(100.0, 50.0),
            ],
            vec![FlowEdge::new("e1", "a", "b")],
        );
        assert_eq!(s.get_intersecting_nodes(&"a".into()), vec!["b"]);
        assert!(s.get_intersecting_nodes(&"c".into()).is_empty());

        s.nodes[0].selected = true;
        s.nodes[1].selected = true;
        assert_eq!(s.align_selected_left(), 2);
        assert_eq!(s.nodes[1].position.x, 50.0);
        assert_eq!(s.align_selected_top(), 2);
        assert_eq!(s.nodes[1].position.y, 40.0);
        assert!(s.undo());
        assert_eq!(s.nodes[1].position.y, 60.0);
        assert!(s.redo());
        assert_eq!(s.nodes[1].position.y, 40.0);

        let before_zoom = s.viewport.zoom;
        s.zoom_in(800.0, 600.0);
        assert!(s.viewport.zoom > before_zoom);
        s.zoom_out(800.0, 600.0);
        assert!((s.viewport.zoom - before_zoom).abs() < 1e-4);

        assert!(s.fit_selection_animated(24.0, 800.0, 600.0, 120));
        assert!(s.viewport_transition.is_some());
        assert!(s.focus_node_animated(&"c".into(), 1.2, 800.0, 600.0, 120));
        assert!(s.viewport_transition.is_some());

        assert!(s.set_edge_animated(&"e1".into(), true));
        assert!(s.set_edge_particle(&"e1".into(), true));
        assert!(s.set_edge_color(&"e1".into(), Some(0xff0000)));
        assert!(s.set_edge_label(&"e1".into(), Some("hi".into())));
        assert!(!s.set_edge_animated(&"missing".into(), true));
        assert!(s.edges[0].animated && s.edges[0].particle);
        assert_eq!(s.edges[0].color, Some(0xff0000));
        assert_eq!(s.edges[0].label.as_deref(), Some("hi"));
    }

    #[test]
    fn paper_participates_in_undo_redo_and_resets_when_opening_a_document() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        assert_eq!(state.paper, Paper::default());

        let warm_lines = Paper {
            pattern: PaperPattern::Lines,
            tone: PaperTone::Warm,
        };
        state.push_undo();
        state.paper = warm_lines;
        state.push_undo();
        state.paper = Paper {
            pattern: PaperPattern::Plain,
            tone: PaperTone::Cool,
        };

        assert!(state.undo());
        assert_eq!(state.paper, warm_lines);
        assert!(state.undo());
        assert_eq!(state.paper, Paper::default());
        assert!(state.redo());
        assert_eq!(state.paper, warm_lines);

        state.open_document(
            vec![FlowNode::new("b", 0.0, 0.0)],
            vec![],
            Viewport::default(),
        );
        assert_eq!(state.paper, Paper::default());
    }

    #[test]
    fn bookmarks_participate_in_undo_redo_and_reset_on_open_document() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        assert!(state.bookmarks.is_empty());

        let overview = ViewportBookmark {
            id: "overview".into(),
            name: "Overview".into(),
            viewport: Viewport {
                x: 10.0,
                y: 20.0,
                zoom: 1.0,
            },
        };
        let detail = ViewportBookmark {
            id: "detail".into(),
            name: "Detail".into(),
            viewport: Viewport {
                x: -40.0,
                y: 12.0,
                zoom: 1.8,
            },
        };

        state.push_undo();
        state.bookmarks.push(overview.clone());
        state.push_undo();
        state.bookmarks.push(detail);

        assert!(state.undo());
        assert_eq!(state.bookmarks, vec![overview.clone()]);
        assert!(state.undo());
        assert!(state.bookmarks.is_empty());
        assert!(state.redo());
        assert_eq!(state.bookmarks, vec![overview]);

        state.open_document(
            vec![FlowNode::new("b", 0.0, 0.0)],
            vec![],
            Viewport::default(),
        );
        assert!(state.bookmarks.is_empty());
        assert!(!state.can_undo());
        assert!(!state.can_redo());
    }

    #[test]
    fn direct_camera_and_minimap_mutations_interrupt_viewport_transition() {
        let target = Viewport {
            x: 100.0,
            y: 200.0,
            zoom: 2.0,
        };
        let start_transition = |state: &mut FlowState| {
            state.animate_viewport_to(target, 200);
            let started = state.viewport_transition.unwrap().started_at;
            assert!(
                state.step_viewport_transition(started + std::time::Duration::from_millis(100))
            );
            assert!(state.viewport_transition.is_some());
            (started, state.viewport)
        };

        // set_center (minimap click/drag)
        let mut state = FlowState::new(nodes(), vec![]);
        let (started, displayed) = start_transition(&mut state);
        state.set_center(50.0, 40.0, 800.0, 600.0);
        assert!(state.viewport_transition.is_none());
        assert!((state.viewport.x - (400.0 - 50.0 * displayed.zoom)).abs() < 1e-3);
        assert!((state.viewport.y - (300.0 - 40.0 * displayed.zoom)).abs() < 1e-3);
        let after = state.viewport;
        assert!(!state.step_viewport_transition(started + std::time::Duration::from_secs(1)));
        assert_eq!(state.viewport, after);

        // zoom_at (minimap wheel)
        let mut state = FlowState::new(nodes(), vec![]);
        let (started, displayed) = start_transition(&mut state);
        let anchor = (320.0, 240.0);
        let new_zoom = 1.1;
        let ratio = new_zoom / displayed.zoom;
        state.zoom_at(new_zoom, anchor);
        assert!(state.viewport_transition.is_none());
        assert!((state.viewport.zoom - new_zoom).abs() < 1e-5);
        assert!((state.viewport.x - (anchor.0 - (anchor.0 - displayed.x) * ratio)).abs() < 1e-3);
        assert!((state.viewport.y - (anchor.1 - (anchor.1 - displayed.y) * ratio)).abs() < 1e-3);
        let after = state.viewport;
        assert!(!state.step_viewport_transition(started + std::time::Duration::from_secs(1)));
        assert_eq!(state.viewport, after);

        // set_viewport
        let mut state = FlowState::new(nodes(), vec![]);
        let (started, _) = start_transition(&mut state);
        let explicit = Viewport {
            x: -12.0,
            y: 34.0,
            zoom: 1.3,
        };
        state.set_viewport(explicit);
        assert!(state.viewport_transition.is_none());
        assert_eq!(state.viewport, explicit);
        let after = state.viewport;
        assert!(!state.step_viewport_transition(started + std::time::Duration::from_secs(1)));
        assert_eq!(state.viewport, after);

        // clamp_viewport_extent (minimap pan post-clamp)
        let mut state = FlowState::new(nodes(), vec![]);
        state.translate_extent = Some(((0.0, 0.0), (50.0, 50.0)));
        let (_, displayed) = start_transition(&mut state);
        assert_eq!(displayed.x, 50.0);
        assert_eq!(displayed.y, 50.0);
        state.clamp_viewport_extent();
        assert!(state.viewport_transition.is_none());
        assert_eq!(state.viewport, displayed);

        // Escape/cancel freezes the camera at the displayed transform.
        let mut state = FlowState::new(nodes(), vec![]);
        let (started, displayed) = start_transition(&mut state);
        assert!(state.cancel_active_gesture());
        assert!(state.viewport_transition.is_none());
        assert_eq!(state.viewport, displayed);
        assert!(!state.cancel_active_gesture());
        assert!(!state.step_viewport_transition(started + std::time::Duration::from_secs(1)));
        assert_eq!(state.viewport, displayed);
    }

    #[test]
    fn retargeting_viewport_transition_starts_from_displayed_interpolated_position() {
        let first = Viewport {
            x: 200.0,
            y: 100.0,
            zoom: 2.0,
        };
        let mut state = FlowState::new(nodes(), vec![]);
        state.animate_viewport_to(first, CAMERA_TRANSITION_MS);
        let started = state.viewport_transition.unwrap().started_at;
        assert!(state.step_viewport_transition(
            started + std::time::Duration::from_millis(CAMERA_TRANSITION_MS / 2)
        ));
        let displayed = state.viewport;
        assert!(displayed != Viewport::default());
        assert!(displayed != first);
        assert!(state.viewport_transition.is_some());

        let second = Viewport {
            x: -40.0,
            y: 80.0,
            zoom: 1.25,
        };
        state.animate_viewport_to(second, CAMERA_TRANSITION_MS);
        let tr = state.viewport_transition.unwrap();
        assert_eq!(tr.from, displayed);
        assert_eq!(tr.to, second);
        assert_eq!(state.viewport, displayed);

        // Retargeting through animate_viewport_change also captures the displayed
        // midpoint even though apply internals clear the active transition.
        state.animate_viewport_to(first, CAMERA_TRANSITION_MS);
        let started = state.viewport_transition.unwrap().started_at;
        assert!(state.step_viewport_transition(
            started + std::time::Duration::from_millis(CAMERA_TRANSITION_MS / 2)
        ));
        let midpoint = state.viewport;
        assert!(state.focus_node_animated(&"c".into(), 1.2, 800.0, 600.0, CAMERA_TRANSITION_MS));
        let tr = state.viewport_transition.unwrap();
        assert_eq!(tr.from, midpoint);
        assert_eq!(state.viewport, midpoint);
        assert_ne!(tr.to, midpoint);
    }

    #[test]
    fn jump_to_bookmark_respects_reduced_motion() {
        let bookmark = ViewportBookmark {
            id: "overview".into(),
            name: "Overview".into(),
            viewport: Viewport {
                x: 42.0,
                y: -24.0,
                zoom: 1.5,
            },
        };
        let mut state = FlowState::new(nodes(), vec![]);
        state.bookmarks.push(bookmark.clone());

        assert!(state.jump_to_bookmark(0, true));
        assert!(state.viewport_transition.is_none());
        assert_eq!(state.viewport, bookmark.viewport);

        let origin = Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        };
        state.set_viewport(origin);
        assert!(state.jump_to_bookmark_id("overview", false));
        let tr = state
            .viewport_transition
            .expect("animated bookmark jump should start a transition");
        assert_eq!(tr.duration_ms, CAMERA_TRANSITION_MS);
        assert_eq!(tr.from, origin);
        assert_eq!(tr.to, bookmark.viewport);
        let started = tr.started_at;
        assert!(!state.step_viewport_transition(
            started
                + std::time::Duration::from_millis(CAMERA_TRANSITION_MS)
                + std::time::Duration::from_millis(1)
        ));
        assert!(state.viewport_transition.is_none());
        assert_eq!(state.viewport, bookmark.viewport);

        let before = state.viewport;
        assert!(!state.jump_to_bookmark(1, false));
        assert!(!state.jump_to_bookmark_id("missing", true));
        assert_eq!(state.viewport, before);
        assert!(state.viewport_transition.is_none());
    }

    #[test]
    fn collaborator_presence_tracks_validity_dedupes_caps_and_resets_on_open_document() {
        let collaborator = |id: &str| CollaboratorPresence {
            id: id.into(),
            name: "Ada Lovelace".into(),
            color: 0x3b82f6,
            cursor: None,
            selection: Vec::new(),
            viewport: None,
        };
        let mut state = FlowState::new(nodes(), vec![]);
        assert!(state.collaborators.is_empty());

        let mut invalid = collaborator("bad");
        invalid.name = "   ".into();
        let mut updated = collaborator("alice");
        updated.name = "Alice Updated".into();
        state.set_collaborators(vec![
            invalid.clone(),
            collaborator("alice"),
            collaborator("bob"),
            updated.clone(),
        ]);
        assert_eq!(state.collaborators.len(), 2);
        assert_eq!(state.collaborators[0], updated);
        assert_eq!(state.collaborators[1].id, "bob");

        let capped: Vec<CollaboratorPresence> = (0..MAX_COLLABORATORS + 5)
            .map(|index| collaborator(&format!("user-{index}")))
            .collect();
        state.set_collaborators(capped);
        assert_eq!(state.collaborators.len(), MAX_COLLABORATORS);

        assert!(!state.upsert_collaborator(invalid));
        assert!(!state.upsert_collaborator(collaborator("overflow")));
        let mut changed = collaborator("user-0");
        changed.color = 0x0f766e;
        assert!(state.upsert_collaborator(changed));
        assert_eq!(state.collaborators.len(), MAX_COLLABORATORS);
        assert_eq!(state.collaborators[0].color, 0x0f766e);

        assert!(state.remove_collaborator("user-0"));
        assert!(!state.remove_collaborator("user-0"));
        assert_eq!(state.collaborators.len(), MAX_COLLABORATORS - 1);
        assert!(state.upsert_collaborator(collaborator("newcomer")));
        assert_eq!(state.collaborators.len(), MAX_COLLABORATORS);

        state.open_document(nodes(), vec![], Viewport::default());
        assert!(state.collaborators.is_empty());
    }

    #[test]
    fn focus_region_animates_or_snaps_with_clamped_zoom_and_rejects_unavailable_regions() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("region", 100.0, 80.0).size(300.0, 160.0),
                FlowNode::new("hidden", 0.0, 0.0).size(100.0, 100.0),
            ],
            vec![],
        );
        state.nodes[1].hidden = true;

        assert!(state.focus_region("region", 44.0, 800.0, 600.0, false));
        let transition = state
            .viewport_transition
            .expect("animated focus should create a transition");
        assert_eq!(transition.duration_ms, CAMERA_TRANSITION_MS);
        assert_eq!(transition.from, Viewport::default());
        assert_eq!(
            transition.to,
            Viewport {
                x: 25.0,
                y: 60.0,
                zoom: 1.5,
            }
        );
        let started = transition.started_at;
        assert!(!state.step_viewport_transition(
            started
                + std::time::Duration::from_millis(CAMERA_TRANSITION_MS)
                + std::time::Duration::from_millis(1)
        ));
        assert_eq!(state.viewport, transition.to);

        assert!(state.focus_region("region", 44.0, 800.0, 600.0, true));
        assert!(state.viewport_transition.is_none());
        assert_eq!(
            state.viewport,
            Viewport {
                x: 25.0,
                y: 60.0,
                zoom: 1.5,
            }
        );

        // Tiny region clamps to 1.5 at the top even when max_zoom is larger.
        state
            .nodes
            .push(FlowNode::new("tiny", 0.0, 0.0).size(10.0, 10.0));
        assert!(state.focus_region("tiny", 0.0, 800.0, 600.0, true));
        assert_eq!(state.viewport.zoom, 1.5);

        // Huge region clamps to min_zoom at the bottom.
        state
            .nodes
            .push(FlowNode::new("huge", 0.0, 0.0).size(5000.0, 5000.0));
        assert!(state.focus_region("huge", 0.0, 800.0, 600.0, true));
        assert_eq!(state.viewport.zoom, state.min_zoom);

        // Disabling normal zoom room lowers the upper clamp with max_zoom.
        state.max_zoom = 1.2;
        assert!(state.focus_region("tiny", 0.0, 800.0, 600.0, true));
        assert_eq!(state.viewport.zoom, 1.2);

        let before = state.viewport;
        state.viewport_transition = None;
        assert!(!state.focus_region("hidden", 44.0, 800.0, 600.0, false));
        assert!(!state.focus_region("missing", 44.0, 800.0, 600.0, false));
        assert!(!state.focus_region("region", 44.0, 0.0, 600.0, false));
        assert!(!state.focus_region("region", 44.0, 800.0, -1.0, false));
        assert!(state.viewport_transition.is_none());
        assert_eq!(state.viewport, before);
    }

    #[test]
    fn semantic_zoom_follows_zoom_respects_pins_stays_ephemeral_and_resets_on_open_document() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0., 0.)], vec![]);
        state.min_zoom = 0.1;
        assert_eq!(state.semantic_zoom, SemanticZoom::Auto);

        for (zoom, expected) in [
            (0.25, DetailLevel::System),
            (0.54, DetailLevel::System),
            (0.55, DetailLevel::Service),
            (0.89, DetailLevel::Service),
            (0.90, DetailLevel::Detail),
            (1.5, DetailLevel::Detail),
        ] {
            state.set_viewport(Viewport {
                x: 0.0,
                y: 0.0,
                zoom,
            });
            assert_eq!(state.detail_level(), expected, "zoom {zoom}");
        }

        state.set_viewport(Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 0.25,
        });
        state.set_semantic_zoom(SemanticZoom::Detail);
        assert_eq!(state.detail_level(), DetailLevel::Detail);
        state.set_viewport(Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 1.5,
        });
        state.set_semantic_zoom(SemanticZoom::System);
        assert_eq!(state.detail_level(), DetailLevel::System);
        state.set_semantic_zoom(SemanticZoom::Service);
        assert_eq!(state.detail_level(), DetailLevel::Service);

        state.set_semantic_zoom(SemanticZoom::Auto);
        assert_eq!(state.cycle_semantic_zoom(), SemanticZoom::System);
        assert_eq!(state.cycle_semantic_zoom(), SemanticZoom::Service);
        assert_eq!(state.cycle_semantic_zoom(), SemanticZoom::Detail);
        assert_eq!(state.cycle_semantic_zoom(), SemanticZoom::Auto);

        let undo_before = state.undo_stack.len();
        let redo_before = state.redo_stack.len();
        state.set_semantic_zoom(SemanticZoom::System);
        state.cycle_semantic_zoom();
        state.cycle_semantic_zoom();
        assert_eq!(state.undo_stack.len(), undo_before);
        assert_eq!(state.redo_stack.len(), redo_before);

        state.set_semantic_zoom(SemanticZoom::Detail);
        state.open_document(
            vec![FlowNode::new("b", 0., 0.)],
            vec![],
            Viewport {
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
            },
        );
        assert_eq!(state.semantic_zoom, SemanticZoom::Auto);
        assert_eq!(state.detail_level(), DetailLevel::Detail);
    }

    #[test]
    fn search_highlight_is_ephemeral_excluded_from_undo_and_reset_on_open_document() {
        let mut state = FlowState::new(nodes(), vec![]);
        let highlight = SearchHighlight {
            active: true,
            nodes: ["a".into()].into_iter().collect(),
            edges: HashSet::new(),
            active_node: Some("a".into()),
            active_edge: None,
        };
        let undo_before = state.undo_depth();
        state.set_search_highlight(highlight.clone());
        assert_eq!(state.search_highlight, highlight);
        assert_eq!(state.undo_depth(), undo_before);

        state.push_undo();
        state.nodes[0].position = FlowPoint::new(50.0, 50.0);
        assert!(state.undo());
        assert_eq!(state.nodes[0].position, FlowPoint::new(10.0, 20.0));
        assert_eq!(state.search_highlight, highlight);
        assert!(state.redo());
        assert_eq!(state.nodes[0].position, FlowPoint::new(50.0, 50.0));
        assert_eq!(state.search_highlight, highlight);

        state.clear_search_highlight();
        assert!(!state.search_highlight.is_active());
        assert!(state.search_highlight.nodes.is_empty());
        assert!(state.search_highlight.edges.is_empty());
        assert!(state.search_highlight.active_node.is_none());
        assert!(state.search_highlight.active_edge.is_none());

        state.set_search_highlight(highlight);
        state.open_document(
            vec![FlowNode::new("fresh", 0.0, 0.0)],
            vec![],
            Viewport::default(),
        );
        assert!(!state.search_highlight.is_active());
        assert!(state.search_highlight.nodes.is_empty());
        assert!(state.search_highlight.edges.is_empty());
    }

    #[test]
    fn collapsed_boundary_ancestors_are_outermost_first_and_expand_in_one_undo() {
        let outer = FlowNode::new("outer", 0.0, 0.0)
            .size(800.0, 600.0)
            .node_type("Boundary");
        let mut inner = FlowNode::new("inner", 40.0, 60.0)
            .size(300.0, 200.0)
            .node_type("Boundary");
        inner.parent_id = Some("outer".into());
        let mut deep = FlowNode::new("deep", 80.0, 120.0).size(100.0, 50.0);
        deep.parent_id = Some("inner".into());
        let mut state = FlowState::new(vec![outer, inner, deep], vec![]);
        assert!(state.collapsed_boundary_ancestors("deep").is_empty());

        assert!(state.set_boundary_collapsed("inner", true));
        assert_eq!(
            state.collapsed_boundary_ancestors("deep"),
            vec![NodeId::from("inner")]
        );
        assert!(state.set_boundary_collapsed("outer", true));
        assert_eq!(
            state.collapsed_boundary_ancestors("deep"),
            vec![NodeId::from("outer"), NodeId::from("inner")]
        );
        assert!(state.collapsed_boundary_ancestors("outer").is_empty());
        assert!(state.collapsed_boundary_ancestors("missing").is_empty());

        let before = state.undo_depth();
        state.interactive = false;
        assert!(!state.expand_collapsed_ancestors("deep"));
        assert_eq!(state.undo_depth(), before);
        assert!(state.get_node(&"outer".into()).unwrap().collapsed);
        assert!(state.get_node(&"inner".into()).unwrap().collapsed);
        state.interactive = true;

        assert!(state.expand_collapsed_ancestors("deep"));
        assert_eq!(state.undo_depth(), before + 1);
        assert!(!state.get_node(&"outer".into()).unwrap().collapsed);
        assert!(!state.get_node(&"inner".into()).unwrap().collapsed);
        assert!(!state.get_node(&"deep".into()).unwrap().hidden);
        assert!(!state.expand_collapsed_ancestors("deep"));
        assert_eq!(state.undo_depth(), before + 1);

        assert!(state.undo());
        assert!(state.get_node(&"outer".into()).unwrap().collapsed);
        assert!(state.get_node(&"inner".into()).unwrap().collapsed);
        assert!(state.get_node(&"deep".into()).unwrap().hidden);
        assert!(state.redo());
        assert!(!state.get_node(&"outer".into()).unwrap().collapsed);
        assert!(!state.get_node(&"inner".into()).unwrap().collapsed);
        assert!(!state.get_node(&"deep".into()).unwrap().hidden);
    }

    #[test]
    fn search_proxy_nodes_resolves_hidden_nodes_and_internal_edges_to_outermost_boundary() {
        let outer = FlowNode::new("outer", 0.0, 0.0)
            .size(800.0, 600.0)
            .node_type("Boundary");
        let mut inner = FlowNode::new("inner", 40.0, 60.0)
            .size(300.0, 200.0)
            .node_type("Boundary");
        inner.parent_id = Some("outer".into());
        let mut deep = FlowNode::new("deep", 80.0, 120.0).size(100.0, 50.0);
        deep.parent_id = Some("inner".into());
        let mut other = FlowNode::new("other", 320.0, 120.0).size(100.0, 50.0);
        other.parent_id = Some("outer".into());
        let outside = FlowNode::new("out", 1000.0, 0.0).size(120.0, 60.0);
        let mut state = FlowState::new(
            vec![outer, inner, deep, other, outside],
            vec![
                FlowEdge::new("external", "deep", "out"),
                FlowEdge::new("internal", "deep", "other"),
            ],
        );
        let mut highlight = SearchHighlight {
            active: true,
            nodes: ["deep".into()].into_iter().collect(),
            edges: ["internal".into()].into_iter().collect(),
            active_node: None,
            active_edge: None,
        };
        state.set_search_highlight(highlight.clone());
        assert!(state.set_boundary_collapsed("inner", true));
        assert!(state.set_boundary_collapsed("outer", true));
        assert!(
            state
                .edges
                .iter()
                .find(|edge| edge.id == "internal")
                .unwrap()
                .hidden
        );

        let (matches, active) = state.search_proxy_nodes();
        assert!(matches.contains(&NodeId::from("outer")));
        assert_eq!(matches.len(), 1);
        assert!(active.is_none());

        highlight.nodes.insert("out".into());
        highlight.active_node = Some("deep".into());
        highlight.active_edge = Some("internal".into());
        state.set_search_highlight(highlight.clone());
        let (matches, active) = state.search_proxy_nodes();
        assert!(matches.contains(&NodeId::from("outer")));
        assert!(!matches.contains(&NodeId::from("out")));
        assert_eq!(active.as_deref(), Some("outer"));

        highlight.active = false;
        state.set_search_highlight(highlight);
        let (matches, active) = state.search_proxy_nodes();
        assert!(matches.is_empty());
        assert!(active.is_none());
    }

    #[test]
    fn focus_search_node_centers_visible_proxy_and_respects_reduced_motion() {
        let boundary = FlowNode::new("outer", 200.0, 100.0)
            .size(400.0, 300.0)
            .node_type("Boundary");
        let mut deep = FlowNode::new("deep", 900.0, 900.0).size(100.0, 50.0);
        deep.parent_id = Some("outer".into());
        let small = FlowNode::new("small", 100.0, 50.0).size(160.0, 80.0);
        let big = FlowNode::new("big", 0.0, 0.0).size(400.0, 240.0);
        let mut state = FlowState::new(vec![boundary, deep, small, big], vec![]);
        assert!(state.focus_search_node("small", 800.0, 600.0, true));
        assert!(state.viewport_transition.is_none());
        assert_eq!(
            state.viewport,
            Viewport {
                x: 220.0,
                y: 210.0,
                zoom: 1.0,
            }
        );
        assert_eq!(state.undo_depth(), 0);
        assert!(state.nodes.iter().all(|node| !node.selected));

        state.set_viewport(Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 1.2,
        });
        assert!(state.focus_search_node("small", 800.0, 600.0, false));
        let transition = state.viewport_transition.expect("animated search focus");
        assert_eq!(transition.duration_ms, CAMERA_TRANSITION_MS);
        assert_eq!(
            transition.to,
            Viewport {
                x: 400.0 - 180.0 * 1.2,
                y: 300.0 - 90.0 * 1.2,
                zoom: 1.2,
            }
        );
        let started = transition.started_at;
        assert!(!state.step_viewport_transition(
            started + std::time::Duration::from_millis(CAMERA_TRANSITION_MS + 1)
        ));
        assert_eq!(state.viewport, transition.to);

        assert!(state.focus_search_node("big", 800.0, 600.0, true));
        assert_eq!(state.viewport.zoom, 1.25);
        assert_eq!(
            state.viewport,
            Viewport {
                x: 400.0 - 200.0 * 1.25,
                y: 300.0 - 120.0 * 1.25,
                zoom: 1.25,
            }
        );

        state.set_viewport(Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 2.0,
        });
        assert!(state.focus_search_node("small", 800.0, 600.0, true));
        assert_eq!(
            state.viewport,
            Viewport {
                x: 220.0,
                y: 210.0,
                zoom: 1.0,
            }
        );

        assert!(state.set_boundary_collapsed("outer", true));
        assert!(state.focus_search_node("deep", 800.0, 600.0, true));
        assert_eq!(
            state.viewport,
            Viewport {
                x: 400.0 - 312.0,
                y: 300.0 - 142.0,
                zoom: 1.0,
            }
        );
        assert!(!state.focus_search_node("missing", 800.0, 600.0, true));
        for (width, height) in [
            (0.0, 600.0),
            (800.0, -1.0),
            (f32::NAN, 600.0),
            (800.0, f32::INFINITY),
        ] {
            assert!(!state.focus_search_node("small", width, height, false));
        }
    }

    #[test]
    fn focus_edge_animated_frames_visible_and_hidden_edges_with_motion_controls() {
        let source = FlowNode::new("source", 100.0, 100.0).size(100.0, 50.0);
        let target = FlowNode::new("target", 400.0, 100.0).size(100.0, 50.0);
        let edge = FlowEdge::new("edge", "source", "target").edge_type(EdgeType::Straight);
        let mut state = FlowState::new(vec![source.clone(), target.clone()], vec![edge]);
        assert!(state.focus_edge_animated("edge", 800.0, 600.0, true));
        assert!(state.viewport_transition.is_none());
        assert_eq!(
            state.viewport,
            Viewport {
                x: 100.0,
                y: 175.0,
                zoom: 1.0,
            }
        );

        state.set_viewport(Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 2.0,
        });
        assert!(state.focus_edge_animated("edge", 800.0, 600.0, false));
        let transition = state.viewport_transition.expect("animated edge focus");
        assert_eq!(transition.duration_ms, CAMERA_TRANSITION_MS);
        assert_eq!(
            transition.to,
            Viewport {
                x: 400.0 - 300.0 * 1.25,
                y: 300.0 - 125.0 * 1.25,
                zoom: 1.25,
            }
        );

        state.viewport_transition = None;
        state.set_viewport(Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        });
        assert!(state.focus_edge_animated("edge", 200.0, 200.0, true));
        assert_eq!(state.viewport.zoom, state.min_zoom);
        assert_eq!(
            state.viewport,
            Viewport {
                x: 100.0 - 300.0 * state.min_zoom,
                y: 100.0 - 125.0 * state.min_zoom,
                zoom: state.min_zoom,
            }
        );

        let boundary = FlowNode::new("outer", 200.0, 100.0)
            .size(400.0, 300.0)
            .node_type("Boundary");
        let mut a = FlowNode::new("a", 240.0, 160.0).size(100.0, 50.0);
        a.parent_id = Some("outer".into());
        let mut b = FlowNode::new("b", 420.0, 160.0).size(100.0, 50.0);
        b.parent_id = Some("outer".into());
        let hidden_edge = FlowEdge::new("internal", "a", "b").edge_type(EdgeType::Straight);
        let mut collapsed = FlowState::new(vec![boundary, a, b], vec![hidden_edge]);
        assert!(collapsed.set_boundary_collapsed("outer", true));
        assert!(collapsed.focus_edge_animated("internal", 800.0, 600.0, true));
        assert_eq!(
            collapsed.viewport,
            Viewport {
                x: 400.0 - 312.0,
                y: 300.0 - 142.0,
                zoom: 1.0,
            }
        );

        let temporary = FlowEdge::new("temp", "source", "target").temporary(true);
        let mut temp_state = FlowState::new(vec![source, target], vec![temporary]);
        let before = temp_state.viewport;
        assert!(!temp_state.focus_edge_animated("temp", 800.0, 600.0, false));
        assert_eq!(temp_state.viewport, before);
        assert!(!temp_state.focus_edge_animated("missing", 800.0, 600.0, false));
        for (width, height) in [
            (0.0, 600.0),
            (800.0, -1.0),
            (f32::NAN, 600.0),
            (800.0, f32::INFINITY),
        ] {
            assert!(!temp_state.focus_edge_animated("temp", width, height, false));
        }
        assert!(temp_state.viewport_transition.is_none());
    }

    #[test]
    fn edge_label_apis_edit_placement_text_and_extra_labels_with_undo() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(100.0, 50.0),
                FlowNode::new("b", 300.0, 0.0).size(100.0, 50.0),
            ],
            vec![FlowEdge::new("e", "a", "b").label("Old")],
        );
        assert_eq!(FlowState::next_edge_label_t(&state.edges[0]), 0.22);
        assert_eq!(state.add_edge_extra_label("missing", "x", 0.5), None);
        let first = state.add_edge_extra_label("e", "many", 0.22).unwrap();
        assert_eq!(first.as_ref(), "lbl-1");
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.edges[0].extra_labels[0].t, 0.22);
        let second = state.add_edge_extra_label("e", "card", 2.0).unwrap();
        assert_eq!(second.as_ref(), "lbl-2");
        assert_eq!(state.edges[0].extra_labels[1].t, 0.95);
        assert_eq!(state.undo_depth(), 2);
        let projected = FlowEdge::new("x", "a", "b").label("P").extra_labels(vec![
            EdgeLabel::new("a", "x", 0.22),
            EdgeLabel::new("b", "y", 0.95),
        ]);
        assert_eq!(FlowState::next_edge_label_t(&projected), 0.78);

        let placement = EdgeLabelPlacement {
            t: 0.3,
            offset_x: 40.0,
            offset_y: -12.0,
        };
        assert!(state.set_edge_label_placement("e", &EdgeLabelTarget::Primary, placement));
        assert_eq!(state.edges[0].label_placement, Some(placement));
        assert!(!state.set_edge_label_placement("e", &EdgeLabelTarget::Primary, placement));
        assert!(!state.set_edge_label_placement(
            "e",
            &EdgeLabelTarget::Primary,
            EdgeLabelPlacement {
                t: 2.0,
                ..Default::default()
            }
        ));
        let depth = state.undo_depth();
        assert!(state.set_edge_label_text("e", &EdgeLabelTarget::Primary, Some("New".into())));
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(!state.set_edge_label_text("e", &EdgeLabelTarget::Primary, Some("New".into())));
        assert_eq!(state.undo_depth(), depth + 1);
        assert_eq!(state.edges[0].label.as_deref(), Some("New"));
        assert_eq!(state.edges[0].label_placement, Some(placement));

        let extra_target = EdgeLabelTarget::Extra(first.clone());
        assert!(state.set_edge_label_text("e", &extra_target, Some("1:N".into())));
        assert_eq!(state.edges[0].extra_labels[0].text.as_ref(), "1:N");
        assert!(state.set_edge_label_placement("e", &extra_target, placement));
        assert_eq!(state.edges[0].extra_labels[0].offset_x, 40.0);
        assert!(!state.set_edge_label_placement("e", &extra_target, placement));

        let before_clear = state.undo_depth();
        assert!(state.set_edge_label_text("e", &EdgeLabelTarget::Primary, None));
        assert_eq!(state.edges[0].label, None);
        assert_eq!(state.edges[0].label_placement, None);
        assert_eq!(state.undo_depth(), before_clear + 1);
        assert!(!state.set_edge_label_text("e", &EdgeLabelTarget::Primary, None));
        assert!(state.undo());
        assert_eq!(state.edges[0].label.as_deref(), Some("New"));
        assert_eq!(state.edges[0].label_placement, Some(placement));
        assert!(state.redo());
        assert_eq!(state.edges[0].label, None);
        assert!(state.undo());

        let before_remove = state.undo_depth();
        assert!(state.set_edge_label_text("e", &extra_target, None));
        assert_eq!(state.edges[0].extra_labels.len(), 1);
        assert_eq!(state.undo_depth(), before_remove + 1);
        assert!(!state.set_edge_label_text("e", &extra_target, None));
        assert!(state.undo());
        assert_eq!(state.edges[0].extra_labels.len(), 2);

        for _ in 0..3 {
            assert!(state.add_edge_extra_label("e", "x", 0.5).is_some());
        }
        assert_eq!(state.edges[0].extra_labels.len(), MAX_EDGE_EXTRA_LABELS);
        let depth = state.undo_depth();
        assert_eq!(state.add_edge_extra_label("e", "overflow", 0.5), None);
        assert_eq!(state.undo_depth(), depth);

        state.interactive = false;
        assert_eq!(state.add_edge_extra_label("e", "x", 0.5), None);
        assert!(!state.set_edge_label_text("e", &EdgeLabelTarget::Primary, Some("X".into())));
        assert!(!state.set_edge_label_placement("e", &extra_target, placement));
        state.interactive = true;
    }

    #[test]
    fn label_drag_gesture_records_one_undo_and_cancels_cleanly() {
        let placement_a = EdgeLabelPlacement {
            t: 0.3,
            offset_x: 12.0,
            offset_y: 0.0,
        };
        let placement_b = EdgeLabelPlacement {
            t: 0.7,
            offset_x: 25.0,
            offset_y: 4.0,
        };
        let mut state = FlowState::new(
            nodes(),
            vec![
                FlowEdge::new("e", "a", "b")
                    .label("L")
                    .label_placement(placement_a)
                    .extra_labels(vec![EdgeLabel::new("lbl-1", "E", 0.4)]),
            ],
        );
        state.begin_gesture();
        state.label_drag = Some(LabelDragState {
            edge_id: "e".into(),
            target: EdgeLabelTarget::Primary,
            grab_offset: FlowPoint::new(2.0, -3.0),
        });
        assert!(state.cancel_active_gesture());
        assert!(state.label_drag.is_none());
        assert_eq!(state.undo_depth(), 0);
        assert_eq!(state.edges[0].label_placement, Some(placement_a));

        state.begin_gesture();
        state.label_drag = Some(LabelDragState {
            edge_id: "e".into(),
            target: EdgeLabelTarget::Primary,
            grab_offset: FlowPoint::new(2.0, -3.0),
        });
        state.record_gesture_change();
        state.edges[0].label_placement = Some(placement_b);
        state.record_gesture_change();
        state.label_drag = None;
        state.end_gesture();
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.edges[0].label_placement, Some(placement_b));
        assert!(state.undo());
        assert_eq!(state.edges[0].label_placement, Some(placement_a));
        assert!(state.redo());
        assert_eq!(state.edges[0].label_placement, Some(placement_b));

        let extra_target = EdgeLabelTarget::Extra("lbl-1".into());
        state.begin_gesture();
        state.label_drag = Some(LabelDragState {
            edge_id: "e".into(),
            target: extra_target.clone(),
            grab_offset: FlowPoint::new(0.0, 0.0),
        });
        state.record_gesture_change();
        state.edges[0].extra_labels[0].offset_x = 42.0;
        assert!(state.cancel_active_gesture());
        assert!(state.label_drag.is_none());
        assert_eq!(state.edges[0].extra_labels[0].offset_x, 0.0);
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.redo_depth(), 0);

        state.begin_gesture();
        state.label_drag = Some(LabelDragState {
            edge_id: "e".into(),
            target: extra_target,
            grab_offset: FlowPoint::new(0.0, 0.0),
        });
        state.record_gesture_change();
        state.edges[0].extra_labels[0].t = 0.6;
        state.edges[0].extra_labels[0].offset_x = 18.0;
        state.label_drag = None;
        state.end_gesture();
        assert_eq!(state.undo_depth(), 2);
        assert!(state.undo());
        assert_eq!(state.edges[0].extra_labels[0].t, 0.4);
        assert_eq!(state.edges[0].extra_labels[0].offset_x, 0.0);

        state.label_drag = Some(LabelDragState {
            edge_id: "e".into(),
            target: EdgeLabelTarget::Primary,
            grab_offset: FlowPoint::new(0.0, 0.0),
        });
        state.cancel_gestures();
        assert!(state.label_drag.is_none());
    }

    fn frame_row_state() -> FlowState {
        let style = FrameStyle {
            padding: 20,
            gap: 10,
            reflow: FrameReflow::Row,
            ..FrameStyle::default()
        };
        let frame = FlowNode::new("frame", 100.0, 100.0)
            .node_type("Boundary")
            .size(600.0, 400.0)
            .frame_style(style);
        let first = FlowNode::new("first", 300.0, 100.0)
            .parent("frame")
            .size(150.0, 70.0);
        let second = FlowNode::new("second", 400.0, 100.0)
            .parent("frame")
            .size(150.0, 70.0);
        let third = FlowNode::new("third", 600.0, 200.0)
            .parent("frame")
            .size(150.0, 70.0);
        FlowState::new(vec![frame, first, second, third], vec![])
    }

    #[test]
    fn frame_style_guards_noops_and_single_undo_appearance() {
        let frame = FlowNode::new("frame", 100.0, 100.0)
            .node_type("Boundary")
            .size(600.0, 400.0);
        let card = FlowNode::new("card", 500.0, 300.0)
            .parent("frame")
            .size(160.0, 80.0);
        let plain = FlowNode::new("plain", 0.0, 0.0).size(100.0, 50.0);
        let mut state = FlowState::new(vec![frame, card, plain], vec![]);
        let row_style = FrameStyle {
            padding: 20,
            gap: 10,
            reflow: FrameReflow::Row,
            ..FrameStyle::default()
        };
        let invalid = FrameStyle {
            gap: 0,
            ..FrameStyle::default()
        };
        assert!(!state.set_frame_style(&"frame".into(), invalid));
        assert!(!state.set_frame_style(&"plain".into(), row_style));
        assert!(!state.set_frame_style(&"missing".into(), row_style));
        assert!(!state.set_frame_appearance(
            &"plain".into(),
            Some(0x112233),
            Some(0x445566),
            FrameStyle::default(),
        ));
        assert_eq!(state.undo_depth(), 0);

        state.get_node_mut(&"frame".into()).unwrap().locked = true;
        assert!(!state.set_frame_style(&"frame".into(), row_style));
        assert!(!state.set_frame_appearance(
            &"frame".into(),
            Some(0x112233),
            Some(0x445566),
            FrameStyle::default(),
        ));
        state.get_node_mut(&"frame".into()).unwrap().locked = false;
        state.get_node_mut(&"frame".into()).unwrap().user_hidden = true;
        assert!(!state.set_frame_style(&"frame".into(), row_style));
        state.get_node_mut(&"frame".into()).unwrap().user_hidden = false;

        assert!(!state.set_frame_style(&"frame".into(), FrameStyle::default()));
        assert_eq!(state.undo_depth(), 0);

        assert!(state.set_frame_style(&"frame".into(), row_style));
        assert_eq!(state.undo_depth(), 1);
        let frame_after = state.get_node(&"frame".into()).unwrap();
        assert_eq!(frame_after.frame_style, row_style);
        assert_eq!(frame_after.dimensions(), (200.0, 152.0));
        let card_after = state.get_node(&"card".into()).unwrap();
        assert_eq!(card_after.position, FlowPoint::new(120.0, 152.0));
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().frame_style,
            FrameStyle::default()
        );
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (600.0, 400.0)
        );
        assert_eq!(
            state.get_node(&"card".into()).unwrap().position,
            FlowPoint::new(500.0, 300.0)
        );
        assert!(state.redo());
        assert_eq!(
            state.get_node(&"card".into()).unwrap().position,
            FlowPoint::new(120.0, 152.0)
        );
        assert_eq!(state.undo_depth(), 1);

        let mut appearance = FlowState::new(
            vec![
                FlowNode::new("frame", 100.0, 100.0)
                    .node_type("Boundary")
                    .size(600.0, 400.0),
                FlowNode::new("card", 580.0, 300.0)
                    .parent("frame")
                    .size(160.0, 80.0),
            ],
            vec![],
        );
        let hidden_style = FrameStyle {
            padding: 30,
            title: FrameTitleStyle::Hidden,
            ..FrameStyle::default()
        };
        assert!(appearance.set_frame_appearance(
            &"frame".into(),
            Some(0x112233),
            Some(0x445566),
            hidden_style,
        ));
        assert_eq!(appearance.undo_depth(), 1);
        let node = appearance.get_node(&"frame".into()).unwrap();
        assert_eq!(node.fill_color, Some(0x112233));
        assert_eq!(node.stroke_color, Some(0x445566));
        assert_eq!(node.frame_style, hidden_style);
        assert_eq!(node.dimensions(), (670.0, 400.0));
        assert!(!appearance.set_frame_appearance(
            &"frame".into(),
            Some(0x112233),
            Some(0x445566),
            hidden_style,
        ));
        assert_eq!(appearance.undo_depth(), 1);
        assert!(appearance.undo());
        let restored = appearance.get_node(&"frame".into()).unwrap();
        assert_eq!(restored.fill_color, None);
        assert_eq!(restored.stroke_color, None);
        assert_eq!(restored.frame_style, FrameStyle::default());
        assert_eq!(restored.dimensions(), (600.0, 400.0));
        assert!(appearance.redo());
        assert_eq!(
            appearance.get_node(&"frame".into()).unwrap().fill_color,
            Some(0x112233)
        );
    }

    #[test]
    fn frame_none_enclosure_uses_custom_padding_header_inset_and_min_size() {
        let style = FrameStyle {
            padding: 40,
            title: FrameTitleStyle::Banner,
            ..FrameStyle::default()
        };
        let frame = FlowNode::new("frame", 100.0, 100.0)
            .node_type("Boundary")
            .size(500.0, 300.0)
            .frame_style(style);
        let child = FlowNode::new("child", 0.0, 0.0)
            .parent("frame")
            .size(100.0, 60.0);
        let mut state = FlowState::new(vec![frame, child], vec![]);
        assert!(!state.reflow_frame(&"frame".into(), Some(900.0)));
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (500.0, 300.0)
        );
        assert!(state.reflow_frame(&"frame".into(), None));
        let frame_after = state.get_node(&"frame".into()).unwrap();
        assert_eq!(frame_after.position, FlowPoint::new(-40.0, -78.0));
        assert_eq!(frame_after.dimensions(), (640.0, 478.0));
        assert_eq!(
            state.get_node(&"child".into()).unwrap().position,
            FlowPoint::new(0.0, 0.0)
        );
        assert!(!state.reflow_frame(&"frame".into(), None));
        assert_eq!(state.undo_depth(), 0);

        let tiny = FlowNode::new("tiny", 0.0, 0.0)
            .node_type("Boundary")
            .size(100.0, 50.0);
        let tiny_child = FlowNode::new("inner", 10.0, 20.0)
            .parent("tiny")
            .size(10.0, 10.0);
        let mut small = FlowState::new(vec![tiny, tiny_child], vec![]);
        assert!(small.reflow_frame(&"tiny".into(), None));
        let tiny_after = small.get_node(&"tiny".into()).unwrap();
        assert_eq!(tiny_after.position, FlowPoint::new(-14.0, -36.0));
        assert_eq!(tiny_after.dimensions(), (160.0, 96.0));
    }

    #[test]
    fn frame_row_reflow_wraps_unwraps_and_resizes_in_one_undo_step() {
        let mut state = frame_row_state();
        let frame_id: NodeId = "frame".into();
        assert!(state.reflow_frame(&frame_id, None));
        assert_eq!(
            state.get_node(&"first".into()).unwrap().position,
            FlowPoint::new(120.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"second".into()).unwrap().position,
            FlowPoint::new(280.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );
        assert_eq!(
            state.get_node(&frame_id).unwrap().dimensions(),
            (510.0, 142.0)
        );
        assert!(!state.reflow_frame(&frame_id, None));

        assert!(state.reflow_frame(&frame_id, Some(360.0)));
        assert_eq!(
            state.get_node(&"first".into()).unwrap().position,
            FlowPoint::new(120.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"second".into()).unwrap().position,
            FlowPoint::new(280.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(120.0, 232.0)
        );
        assert_eq!(
            state.get_node(&frame_id).unwrap().dimensions(),
            (360.0, 222.0)
        );

        assert!(state.reflow_frame(&frame_id, Some(600.0)));
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );
        assert_eq!(
            state.get_node(&frame_id).unwrap().dimensions(),
            (600.0, 142.0)
        );
        assert_eq!(state.undo_depth(), 0);

        assert!(state.reflow_frame(&frame_id, Some(510.0)));
        assert_eq!(
            state.get_node(&frame_id).unwrap().dimensions(),
            (510.0, 142.0)
        );
        state.begin_gesture();
        state.resize_state = Some(ResizeState {
            node_id: frame_id.clone(),
            origin_position: state.get_node(&frame_id).unwrap().position,
            origin_mouse: (0.0, 0.0),
            origin_size: (510.0, 142.0),
            direction: (1, 0),
        });
        assert!(state.update_resize((-150.0, 0.0), false, false));
        assert_eq!(
            state.get_node(&frame_id).unwrap().dimensions(),
            (360.0, 222.0)
        );
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(120.0, 232.0)
        );
        assert!(state.update_resize((90.0, 0.0), false, false));
        assert_eq!(
            state.get_node(&frame_id).unwrap().dimensions(),
            (600.0, 142.0)
        );
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );
        assert!(state.update_resize((-150.0, 0.0), false, false));
        state.resize_state = None;
        state.end_gesture();
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert_eq!(
            state.get_node(&frame_id).unwrap().dimensions(),
            (510.0, 142.0)
        );
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );
        assert!(state.redo());
        assert_eq!(
            state.get_node(&frame_id).unwrap().dimensions(),
            (360.0, 222.0)
        );
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(120.0, 232.0)
        );
        assert_eq!(state.undo_depth(), 1);
    }

    #[test]
    fn frame_column_and_grid_reflow_order_and_constrain_columns() {
        let column_style = FrameStyle {
            padding: 16,
            gap: 8,
            title: FrameTitleStyle::Hidden,
            reflow: FrameReflow::Column,
            ..FrameStyle::default()
        };
        let frame = FlowNode::new("frame", 100.0, 100.0)
            .node_type("Boundary")
            .size(400.0, 300.0);
        let a = FlowNode::new("a", 400.0, 120.0)
            .parent("frame")
            .size(120.0, 60.0);
        let b = FlowNode::new("b", 100.0, 180.0)
            .parent("frame")
            .size(140.0, 70.0);
        let c = FlowNode::new("c", 500.0, 300.0)
            .parent("frame")
            .size(100.0, 50.0);
        let mut state = FlowState::new(vec![frame, a, b, c], vec![]);
        assert!(state.set_frame_style(&"frame".into(), column_style));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(
            state.get_node(&"a".into()).unwrap().position,
            FlowPoint::new(116.0, 116.0)
        );
        assert_eq!(
            state.get_node(&"b".into()).unwrap().position,
            FlowPoint::new(116.0, 184.0)
        );
        assert_eq!(
            state.get_node(&"c".into()).unwrap().position,
            FlowPoint::new(116.0, 262.0)
        );
        let frame_after = state.get_node(&"frame".into()).unwrap();
        assert_eq!(frame_after.dimensions(), (172.0, 228.0));
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"b".into()).unwrap().position,
            FlowPoint::new(100.0, 180.0)
        );
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().frame_style,
            FrameStyle::default()
        );

        let grid_style = FrameStyle {
            padding: 24,
            gap: 20,
            reflow: FrameReflow::Grid,
            ..FrameStyle::default()
        };
        let frame = FlowNode::new("grid", 100.0, 100.0)
            .node_type("Boundary")
            .size(900.0, 500.0);
        let nodes = [
            FlowNode::new("p2", 500.0, 120.0)
                .parent("grid")
                .size(180.0, 80.0),
            FlowNode::new("p1", 300.0, 110.0)
                .parent("grid")
                .size(180.0, 80.0),
            FlowNode::new("p4", 400.0, 200.0)
                .parent("grid")
                .size(180.0, 80.0),
            FlowNode::new("p3", 200.0, 190.0)
                .parent("grid")
                .size(180.0, 80.0),
        ];
        let mut state = FlowState::new(std::iter::once(frame).chain(nodes).collect(), vec![]);
        assert!(state.set_frame_style(&"grid".into(), grid_style));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(
            state.get_node(&"p1".into()).unwrap().position,
            FlowPoint::new(124.0, 156.0)
        );
        assert_eq!(
            state.get_node(&"p2".into()).unwrap().position,
            FlowPoint::new(324.0, 156.0)
        );
        assert_eq!(
            state.get_node(&"p3".into()).unwrap().position,
            FlowPoint::new(124.0, 256.0)
        );
        assert_eq!(
            state.get_node(&"p4".into()).unwrap().position,
            FlowPoint::new(324.0, 256.0)
        );
        assert_eq!(
            state.get_node(&"grid".into()).unwrap().dimensions(),
            (428.0, 260.0)
        );

        assert!(state.reflow_frame(&"grid".into(), Some(800.0)));
        assert_eq!(
            state.get_node(&"p3".into()).unwrap().position,
            FlowPoint::new(524.0, 156.0)
        );
        assert_eq!(
            state.get_node(&"p4".into()).unwrap().position,
            FlowPoint::new(124.0, 256.0)
        );
        assert_eq!(
            state.get_node(&"grid".into()).unwrap().dimensions(),
            (800.0, 260.0)
        );
        assert!(state.reflow_frame(&"grid".into(), Some(320.0)));
        assert_eq!(
            state.get_node(&"p4".into()).unwrap().position,
            FlowPoint::new(124.0, 456.0)
        );
        assert_eq!(
            state.get_node(&"grid".into()).unwrap().dimensions(),
            (320.0, 460.0)
        );
    }

    #[test]
    fn frame_reflow_keeps_pinned_and_locked_cards_fixed_and_clears_overlaps() {
        let style = FrameStyle {
            padding: 24,
            gap: 20,
            reflow: FrameReflow::Row,
            ..FrameStyle::default()
        };
        let frame = FlowNode::new("frame", 100.0, 100.0)
            .node_type("Boundary")
            .size(700.0, 400.0)
            .frame_style(style);
        let pinned = FlowNode::new("pinned", 124.0, 156.0)
            .parent("frame")
            .size(100.0, 200.0)
            .pinned(true);
        let locked = FlowNode::new("locked", 500.0, 156.0)
            .parent("frame")
            .size(150.0, 70.0)
            .locked(true);
        let m2 = FlowNode::new("m2", 330.0, 110.0)
            .parent("frame")
            .size(150.0, 70.0);
        let m1 = FlowNode::new("m1", 350.0, 100.0)
            .parent("frame")
            .size(150.0, 70.0);
        let mut state = FlowState::new(vec![frame, pinned, locked, m2, m1], vec![]);
        assert!(state.reflow_frame(&"frame".into(), None));
        assert_eq!(
            state.get_node(&"pinned".into()).unwrap().position,
            FlowPoint::new(124.0, 156.0)
        );
        assert_eq!(
            state.get_node(&"locked".into()).unwrap().position,
            FlowPoint::new(500.0, 156.0)
        );
        assert_eq!(
            state.get_node(&"m2".into()).unwrap().position,
            FlowPoint::new(234.0, 156.0)
        );
        assert_eq!(
            state.get_node(&"m1".into()).unwrap().position,
            FlowPoint::new(294.0, 236.0)
        );
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (574.0, 280.0)
        );
        let rects: Vec<(FlowNode, (f32, f32))> = ["pinned", "locked", "m1", "m2"]
            .into_iter()
            .map(|id| {
                let node = state.get_node(&id.into()).unwrap().clone();
                let dims = node.dimensions();
                (node, dims)
            })
            .collect();
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let (a, (aw, ah)) = &rects[i];
                let (b, (bw, bh)) = &rects[j];
                let overlap = a.position.x < b.position.x + bw
                    && a.position.x + aw > b.position.x
                    && a.position.y < b.position.y + bh
                    && a.position.y + ah > b.position.y;
                assert!(!overlap, "{} overlaps {} after clearance", a.id, b.id);
            }
        }
    }

    #[test]
    fn frame_reflow_cascades_nested_boundaries_and_translates_descendants() {
        let outer = FlowNode::new("outer", 100.0, 100.0)
            .node_type("Boundary")
            .size(800.0, 400.0);
        let inner = FlowNode::new("inner", 150.0, 170.0)
            .node_type("Boundary")
            .parent("outer")
            .size(300.0, 200.0);
        let leaf1 = FlowNode::new("leaf1", 170.0, 230.0)
            .parent("inner")
            .size(120.0, 60.0);
        let leaf2 = FlowNode::new("leaf2", 170.0, 300.0)
            .parent("inner")
            .size(120.0, 60.0);
        let sibling = FlowNode::new("sibling", 650.0, 170.0)
            .parent("outer")
            .size(160.0, 80.0);
        let mut state = FlowState::new(vec![outer, inner, leaf1, leaf2, sibling], vec![]);
        let outer_style = FrameStyle {
            padding: 24,
            gap: 20,
            reflow: FrameReflow::Row,
            ..FrameStyle::default()
        };
        assert!(state.set_frame_style(&"outer".into(), outer_style));
        assert_eq!(
            state.get_node(&"inner".into()).unwrap().position,
            FlowPoint::new(124.0, 156.0)
        );
        assert_eq!(
            state.get_node(&"leaf1".into()).unwrap().position,
            FlowPoint::new(144.0, 216.0)
        );
        assert_eq!(
            state.get_node(&"leaf2".into()).unwrap().position,
            FlowPoint::new(144.0, 286.0)
        );
        assert_eq!(
            state.get_node(&"sibling".into()).unwrap().position,
            FlowPoint::new(444.0, 156.0)
        );
        assert_eq!(
            state.get_node(&"outer".into()).unwrap().dimensions(),
            (528.0, 280.0)
        );

        let inner_style = FrameStyle {
            padding: 16,
            gap: 8,
            title: FrameTitleStyle::Hidden,
            reflow: FrameReflow::Column,
            ..FrameStyle::default()
        };
        assert!(state.set_frame_style(&"inner".into(), inner_style));
        assert_eq!(state.undo_depth(), 2);
        assert_eq!(
            state.get_node(&"inner".into()).unwrap().dimensions(),
            (160.0, 160.0)
        );
        assert_eq!(
            state.get_node(&"leaf1".into()).unwrap().position,
            FlowPoint::new(140.0, 172.0)
        );
        assert_eq!(
            state.get_node(&"leaf2".into()).unwrap().position,
            FlowPoint::new(140.0, 240.0)
        );
        assert_eq!(
            state.get_node(&"sibling".into()).unwrap().position,
            FlowPoint::new(304.0, 156.0)
        );
        let outer_after = state.get_node(&"outer".into()).unwrap();
        assert_eq!(outer_after.dimensions(), (388.0, 240.0));

        assert!(state.undo());
        assert_eq!(
            state.get_node(&"inner".into()).unwrap().frame_style,
            FrameStyle::default()
        );
        assert_eq!(
            state.get_node(&"inner".into()).unwrap().dimensions(),
            (300.0, 200.0)
        );
        assert_eq!(
            state.get_node(&"leaf1".into()).unwrap().position,
            FlowPoint::new(144.0, 216.0)
        );
        assert_eq!(
            state.get_node(&"sibling".into()).unwrap().position,
            FlowPoint::new(444.0, 156.0)
        );
        assert_eq!(
            state.get_node(&"outer".into()).unwrap().dimensions(),
            (528.0, 280.0)
        );
    }

    #[test]
    fn frame_reflow_translates_hidden_descendants_of_collapsed_boundaries() {
        let style = FrameStyle {
            padding: 20,
            gap: 10,
            reflow: FrameReflow::Row,
            ..FrameStyle::default()
        };
        let frame = FlowNode::new("frame", 100.0, 100.0)
            .node_type("Boundary")
            .size(800.0, 400.0)
            .frame_style(style);
        let card = FlowNode::new("card", 600.0, 100.0)
            .parent("frame")
            .size(140.0, 70.0);
        let sub = FlowNode::new("sub", 500.0, 200.0)
            .node_type("Boundary")
            .parent("frame")
            .size(300.0, 200.0);
        let leaf = FlowNode::new("leaf", 520.0, 210.0)
            .parent("sub")
            .size(100.0, 50.0);
        let mut state = FlowState::new(vec![frame, card, sub, leaf], vec![]);
        assert!(state.set_boundary_collapsed("sub", true));
        let old_sub = state.get_node(&"sub".into()).unwrap().position;
        let old_leaf = state.get_node(&"leaf".into()).unwrap().position;
        assert!(state.get_node(&"leaf".into()).unwrap().hidden);
        assert!(state.reflow_frame(&"frame".into(), None));
        let new_sub = state.get_node(&"sub".into()).unwrap().position;
        let new_leaf = state.get_node(&"leaf".into()).unwrap().position;
        let delta = FlowPoint::new(new_sub.x - old_sub.x, new_sub.y - old_sub.y);
        assert!(delta.x != 0.0 || delta.y != 0.0);
        assert_eq!(
            new_leaf,
            FlowPoint::new(old_leaf.x + delta.x, old_leaf.y + delta.y)
        );
        assert!(state.get_node(&"leaf".into()).unwrap().hidden);
        assert_eq!(
            state.get_node(&"sub".into()).unwrap().position,
            FlowPoint::new(270.0, 152.0)
        );
    }

    #[test]
    fn dragging_a_card_inside_a_reflow_frame_reorders_on_release_in_one_undo() {
        let mut state = frame_row_state();
        assert!(state.reflow_frame(&"frame".into(), None));
        state.snap_helper_lines = false;
        state.snap_to_grid = false;
        let mouse = {
            let pos = state.get_node(&"third".into()).unwrap().position;
            state.viewport.flow_to_screen(pos)
        };
        state.start_node_drag(&"third".into(), false, mouse);
        assert!(state.update_node_drag((mouse.0 - 380.0, mouse.1), false));
        assert_eq!(state.get_node(&"third".into()).unwrap().position.x, 60.0);
        state.end_gesture();
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(120.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"first".into()).unwrap().position,
            FlowPoint::new(280.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"second".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (510.0, 142.0)
        );
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"first".into()).unwrap().position,
            FlowPoint::new(120.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"second".into()).unwrap().position,
            FlowPoint::new(280.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );
        assert!(state.redo());
        assert_eq!(
            state.get_node(&"third".into()).unwrap().position,
            FlowPoint::new(120.0, 152.0)
        );
    }

    #[test]
    fn reparenting_and_deleting_inside_a_reflow_frame_reflows_in_one_undo() {
        let style = FrameStyle {
            padding: 20,
            gap: 10,
            reflow: FrameReflow::Row,
            ..FrameStyle::default()
        };
        let frame = FlowNode::new("frame", 100.0, 100.0)
            .node_type("Boundary")
            .size(600.0, 400.0)
            .frame_style(style);
        let a = FlowNode::new("a", 300.0, 100.0)
            .parent("frame")
            .size(150.0, 70.0);
        let b = FlowNode::new("b", 400.0, 100.0)
            .parent("frame")
            .size(150.0, 70.0);
        let d = FlowNode::new("d", 700.0, 300.0).size(150.0, 70.0);
        let mut state = FlowState::new(vec![frame, a, b, d], vec![]);
        assert!(state.reflow_frame(&"frame".into(), None));
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (350.0, 142.0)
        );
        assert_eq!(
            state.get_node(&"a".into()).unwrap().position,
            FlowPoint::new(120.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"b".into()).unwrap().position,
            FlowPoint::new(280.0, 152.0)
        );

        assert!(state.reparent_node("d", Some("frame")));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(
            state.get_node(&"d".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (510.0, 142.0)
        );
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"d".into()).unwrap().position,
            FlowPoint::new(700.0, 300.0)
        );
        assert_eq!(state.get_node(&"d".into()).unwrap().parent_id, None);
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (350.0, 142.0)
        );
        assert!(state.redo());
        assert_eq!(
            state.get_node(&"d".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );

        assert!(state.delete_node(&"b".into()));
        assert_eq!(state.undo_depth(), 2);
        assert_eq!(
            state.get_node(&"d".into()).unwrap().position,
            FlowPoint::new(280.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (350.0, 142.0)
        );
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"b".into()).unwrap().position,
            FlowPoint::new(280.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"d".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (510.0, 142.0)
        );

        assert!(!state.delete_selected());
        state.get_node_mut(&"d".into()).unwrap().selected = true;
        assert!(state.delete_selected());
        assert_eq!(state.undo_depth(), 2);
        assert_eq!(
            state.get_node(&"frame".into()).unwrap().dimensions(),
            (350.0, 142.0)
        );
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"d".into()).unwrap().position,
            FlowPoint::new(440.0, 152.0)
        );
        assert_eq!(
            state.get_node(&"d".into()).unwrap().parent_id,
            Some("frame".into())
        );
    }

    #[test]
    fn reflow_frame_rejects_ineligible_targets_without_history() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("plain", 0.0, 0.0).size(100.0, 50.0),
                FlowNode::new("frame", 0.0, 0.0)
                    .node_type("Boundary")
                    .size(300.0, 200.0),
            ],
            vec![],
        );
        assert!(!state.reflow_frame(&"missing".into(), None));
        assert!(!state.reflow_frame(&"plain".into(), None));
        assert!(!state.reflow_frame(&"frame".into(), Some(400.0)));
        state.get_node_mut(&"frame".into()).unwrap().locked = true;
        assert!(!state.reflow_frame(&"frame".into(), None));
        state.get_node_mut(&"frame".into()).unwrap().locked = false;
        state.get_node_mut(&"frame".into()).unwrap().hidden = true;
        assert!(!state.reflow_frame(&"frame".into(), None));
        state.get_node_mut(&"frame".into()).unwrap().hidden = false;
        state.get_node_mut(&"frame".into()).unwrap().user_hidden = true;
        assert!(!state.reflow_frame(&"frame".into(), None));
        state.get_node_mut(&"frame".into()).unwrap().user_hidden = false;
        assert!(state.set_boundary_collapsed("frame", true));
        assert!(!state.reflow_frame(&"frame".into(), None));
        assert_eq!(state.undo_depth(), 0);
    }
}

/// Resolved handle position in screen coordinates, stored after layout.
#[derive(Debug, Clone)]
pub struct ResolvedHandle {
    pub node_id: NodeId,
    pub handle_id: Option<SharedString>,
    pub handle_type: HandleType,
    pub position: HandlePosition,
    pub bounds: Bounds<Pixels>,
}

/// Key for looking up a handle: (node_id, handle_id).
pub type HandleKey = (NodeId, Option<SharedString>);

/// Snapshot of a direct child used while computing a frame reflow.
struct FrameReflowChild {
    id: NodeId,
    orig_x: f32,
    orig_y: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fixed: bool,
}

/// A snapshot of the graph state for undo/redo.
#[derive(Debug, Clone)]
struct HistoryEntry {
    nodes: Vec<FlowNode>,
    edges: Vec<FlowEdge>,
    collapsed_nodes: Vec<NodeId>,
    collapse_node_visibility: HashMap<NodeId, bool>,
    collapse_edge_visibility: HashMap<EdgeId, bool>,
    viewport: Option<Viewport>,
    paper: Paper,
    style: VisualStyle,
    design_system: DesignSystem,
    bookmarks: Vec<ViewportBookmark>,
    expanded_trunks: Vec<String>,
    layout_constraints: Vec<LayoutConstraint>,
    presentation_frames: Vec<PresentationFrame>,
    components: Vec<ComponentDef>,
    tool_defaults: ToolDefaults,
}

/// Opaque undo/redo stacks for a single page, used to preserve per-page
/// history across page switches.
#[derive(Debug, Clone, Default)]
pub struct PageHistory {
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
}

/// The central state store for a flow graph. Wrapped in `Entity<FlowState>`.
pub struct FlowState {
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
    node_lookup: HashMap<NodeId, usize>,
    next_id: Cell<u64>,
    pub viewport: Viewport,
    /// Ephemeral semantic zoom mode (auto or pinned tier), not part of document history.
    pub semantic_zoom: SemanticZoom,
    pub paper: Paper,
    pub style: VisualStyle,
    /// Document design system resolving semantic roles into visual tokens.
    pub design_system: DesignSystem,
    pub bookmarks: Vec<ViewportBookmark>,
    /// Canonical IDs of shared trunks explicitly expanded into parallel lanes.
    pub expanded_trunks: Vec<String>,
    /// Persistent relative placement constraints enforced during layout runs.
    pub layout_constraints: Vec<LayoutConstraint>,
    /// Saved presentation slides belonging to this document.
    pub presentation_frames: Vec<PresentationFrame>,
    /// Reusable component masters defined in this document.
    pub components: Vec<ComponentDef>,
    /// Persistent document-scoped tool defaults.
    pub tool_defaults: ToolDefaults,
    /// Saved version snapshots belonging to this document (not part of undo history).
    pub version_snapshots: Vec<VersionSnapshot>,
    /// Ephemeral snapshot-diff highlight overlay (not part of document history).
    pub version_diff: VersionDiffOverlay,
    /// Ephemeral presentation playback state (not part of document history).
    pub presentation: PresentationPlayback,
    /// Ephemeral collaborator presence (not part of document history).
    pub collaborators: Vec<CollaboratorPresence>,
    /// Ephemeral search highlight (not part of document history).
    pub search_highlight: SearchHighlight,
    /// Ephemeral isolated layer root (not part of document history).
    pub isolated_layer: Option<NodeId>,
    pub(crate) canvas_size: Option<(f32, f32)>,
    pub handle_bounds: HashMap<HandleKey, ResolvedHandle>,
    // Interaction state
    pub drag_state: Option<DragState>,
    pub resize_state: Option<ResizeState>,
    pub waypoint_drag: Option<WaypointDragState>,
    pub label_drag: Option<LabelDragState>,
    pub pan_drag: Option<PanDragState>,
    pub connecting: Option<ConnectionDraft>,
    pub selection_box: Option<SelectionBox>,
    pub helper_lines: HelperLines,
    pub context_menu: Option<ContextMenuState>,
    /// Currently keyboard-focused node or edge (Tab / Shift+Tab cycling).
    pub focused_element: Option<FocusedElement>,
    /// Active smooth viewport transition (cubic ease-out).
    pub viewport_transition: Option<ViewportTransition>,
    pub(crate) history_cue: Option<crate::history_cue::HistoryCue>,
    /// Optional radius (in flow pixels) for Proximity Auto-Connect while dragging.
    pub proximity_connect_radius: Option<f32>,
    /// Active `(source, target)` preview edge computed while dragging near a neighbor.
    pub proximity_preview: Option<(NodeId, NodeId)>,
    // Undo/redo
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    gesture_active: bool,
    gesture_recorded: bool,
    gesture_snapshot: Option<HistoryEntry>,
    // Clipboard for copy/paste (Cmd+C / Cmd+V)
    clipboard_nodes: Vec<FlowNode>,
    clipboard_edges: Vec<FlowEdge>,
    paste_count: u32,
    // Collapsed tree roots (Expand & Collapse subtrees)
    collapsed_nodes: Vec<NodeId>,
    collapse_node_visibility: HashMap<NodeId, bool>,
    collapse_edge_visibility: HashMap<EdgeId, bool>,
    // Config
    pub min_zoom: f32,
    pub max_zoom: f32,
    pub snap_to_grid: bool,
    pub snap_grid: (f32, f32),
    pub snap_helper_lines: bool,
    pub connection_radius: f32,
    /// When false (locked via Controls), node dragging and new connections are disabled.
    pub interactive: bool,
    /// When true, selecting node(s) highlights connected edges and subtly dims unrelated edges.
    pub highlight_connected_edges: bool,
    /// When true, dropping a reconnecting edge onto empty canvas deletes that edge (React Flow Delete Edge on Drop).
    pub delete_edge_on_drop: bool,
    /// `Strict` requires Source↔Target; `Loose` allows connecting any handle types.
    pub connection_mode: ConnectionMode,
    /// When true, dragging a connection anywhere over a target node snaps to its closest valid handle (React Flow Easy Connect).
    pub easy_connect: bool,
    /// Granular interaction toggles (React Flow parity).
    pub nodes_draggable: bool,
    pub nodes_connectable: bool,
    pub elements_selectable: bool,
    /// When true (default), plain scroll wheel pans the canvas; when false, plain scroll zooms (if `zoom_on_scroll`).
    pub pan_on_scroll: bool,
    /// When true (default), scroll wheel zooming is enabled.
    pub zoom_on_scroll: bool,
    /// When true, left-dragging on empty canvas starts a box selection without requiring Shift.
    pub selection_on_drag: bool,
    /// Configurable key names that delete selected nodes/edges (default: `["backspace", "delete"]`).
    pub delete_key_codes: Vec<SharedString>,
    /// Optional viewport pan bounds `((min_x, min_y), (max_x, max_y))` in screen offset coordinates.
    pub translate_extent: Option<((f32, f32), (f32, f32))>,
    /// Optional node position bounds `((min_x, min_y), (max_x, max_y))` in flow coordinates.
    pub node_extent: Option<((f32, f32), (f32, f32))>,
}

impl FlowState {
    /// Actual canvas dimensions from the most recent layout, in screen pixels.
    pub fn canvas_size(&self) -> Option<(f32, f32)> {
        self.canvas_size
    }

    /// Resolve the active semantic detail tier from the current mode and viewport zoom.
    pub fn detail_level(&self) -> DetailLevel {
        self.semantic_zoom.resolve(self.viewport.zoom)
    }

    /// Pin or unpin the semantic zoom mode without touching undo history.
    pub fn set_semantic_zoom(&mut self, mode: SemanticZoom) {
        self.semantic_zoom = mode;
    }

    /// Advance Auto -> System -> Service -> Detail -> Auto and return the new mode.
    pub fn cycle_semantic_zoom(&mut self) -> SemanticZoom {
        self.semantic_zoom = self.semantic_zoom.next();
        self.semantic_zoom
    }

    /// Replace the ephemeral search highlight without touching undo history.
    pub fn set_search_highlight(&mut self, highlight: SearchHighlight) {
        self.search_highlight = highlight;
    }

    /// Clear the ephemeral search highlight without touching undo history.
    pub fn clear_search_highlight(&mut self) {
        self.search_highlight.clear();
    }

    /// Whether the shared trunk with `trunk_id` is currently expanded into lanes.
    pub fn is_trunk_expanded(&self, trunk_id: &str) -> bool {
        self.expanded_trunks.iter().any(|id| id == trunk_id)
    }

    /// Replace the expanded trunk set from a document load or external restore.
    pub fn set_expanded_trunks(&mut self, trunks: Vec<String>) {
        let mut filtered: Vec<String> = trunks
            .into_iter()
            .filter(|id| is_valid_trunk_id(id))
            .collect();
        filtered.sort();
        filtered.dedup();
        filtered.truncate(MAX_EXPANDED_TRUNKS);
        self.expanded_trunks = filtered;
    }

    /// Expand or collapse a shared trunk, recording an undo step only on change.
    pub fn set_trunk_expanded(&mut self, trunk_id: impl Into<String>, expanded: bool) -> bool {
        let trunk_id = trunk_id.into();
        if !is_valid_trunk_id(&trunk_id) || self.is_trunk_expanded(&trunk_id) == expanded {
            return false;
        }
        self.push_undo();
        if expanded {
            self.expanded_trunks.push(trunk_id);
        } else {
            self.expanded_trunks.retain(|id| id != &trunk_id);
        }
        self.expanded_trunks.sort();
        self.expanded_trunks.dedup();
        self.expanded_trunks.truncate(MAX_EXPANDED_TRUNKS);
        true
    }

    /// Toggle a shared trunk and report whether its expansion state changed.
    pub fn toggle_trunk(&mut self, trunk_id: impl Into<String>) -> bool {
        let trunk_id = trunk_id.into();
        let was_expanded = self.is_trunk_expanded(&trunk_id);
        self.set_trunk_expanded(trunk_id, !was_expanded)
    }

    /// Expand the shared trunk containing `edge_id`, if it is currently collapsed.
    pub fn expand_trunk_for_edge(&mut self, edge_id: &EdgeId) -> bool {
        match crate::edges::trunk_for_edge(self, edge_id) {
            Some(trunk) if !trunk.expanded => self.set_trunk_expanded(trunk.id, true),
            _ => false,
        }
    }

    pub fn new(nodes: Vec<FlowNode>, edges: Vec<FlowEdge>) -> Self {
        let mut node_lookup = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            node_lookup.insert(node.id.clone(), i);
        }

        Self {
            nodes,
            edges,
            node_lookup,
            next_id: Cell::new(1),
            viewport: Viewport::default(),
            semantic_zoom: SemanticZoom::Auto,
            paper: Paper::default(),
            style: VisualStyle::Clean,
            design_system: DesignSystem::default(),
            bookmarks: Vec::new(),
            expanded_trunks: Vec::new(),
            layout_constraints: Vec::new(),
            presentation_frames: Vec::new(),
            components: Vec::new(),
            tool_defaults: ToolDefaults::default(),
            version_snapshots: Vec::new(),
            version_diff: VersionDiffOverlay::default(),
            presentation: PresentationPlayback::default(),
            collaborators: Vec::new(),
            search_highlight: SearchHighlight::default(),
            isolated_layer: None,
            canvas_size: None,
            handle_bounds: HashMap::new(),
            drag_state: None,
            resize_state: None,
            waypoint_drag: None,
            label_drag: None,
            pan_drag: None,
            connecting: None,
            selection_box: None,
            helper_lines: HelperLines::default(),
            context_menu: None,
            focused_element: None,
            viewport_transition: None,
            history_cue: None,
            proximity_connect_radius: None,
            proximity_preview: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            gesture_active: false,
            gesture_recorded: false,
            gesture_snapshot: None,
            clipboard_nodes: Vec::new(),
            clipboard_edges: Vec::new(),
            paste_count: 0,
            collapsed_nodes: Vec::new(),
            collapse_node_visibility: HashMap::new(),
            collapse_edge_visibility: HashMap::new(),
            min_zoom: 0.8,
            max_zoom: 2.5,
            snap_to_grid: false,
            snap_grid: (20.0, 20.0),
            snap_helper_lines: true,
            connection_radius: 20.0,
            interactive: true,
            highlight_connected_edges: true,
            delete_edge_on_drop: true,
            connection_mode: ConnectionMode::Strict,
            easy_connect: false,
            nodes_draggable: true,
            nodes_connectable: true,
            elements_selectable: true,
            pan_on_scroll: true,
            zoom_on_scroll: true,
            selection_on_drag: false,
            delete_key_codes: vec!["backspace".into(), "delete".into()],
            translate_extent: None,
            node_extent: None,
        }
    }

    /// Rebuild the node lookup index.
    pub fn rebuild_lookup(&mut self) {
        self.node_lookup.clear();
        for (i, node) in self.nodes.iter().enumerate() {
            self.node_lookup.insert(node.id.clone(), i);
        }
    }

    fn push_history(&mut self, entry: HistoryEntry) {
        self.history_cue = None;
        self.undo_stack.push(entry);
        self.redo_stack.clear();
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
    }

    /// Start an independent document without carrying over edits or selection.
    /// Canvas preferences and dimensions belong to the editor and stay in place.
    pub fn open_document(
        &mut self,
        nodes: Vec<FlowNode>,
        edges: Vec<FlowEdge>,
        viewport: Viewport,
    ) {
        self.set_nodes(nodes);
        self.set_edges(edges);
        if self
            .nodes
            .iter()
            .any(|node| node.collapsed || node.user_hidden)
        {
            self.sync_boundary_collapse();
        }
        self.clear_selection();
        self.set_viewport(viewport);
        self.semantic_zoom = SemanticZoom::Auto;
        self.paper = Paper::default();
        self.style = VisualStyle::Clean;
        self.design_system = DesignSystem::default();
        self.bookmarks.clear();
        self.expanded_trunks.clear();
        self.layout_constraints.clear();
        self.presentation_frames.clear();
        self.components.clear();
        self.tool_defaults = ToolDefaults::default();
        self.version_snapshots.clear();
        self.version_diff.clear();
        self.presentation.clear();
        self.collaborators.clear();
        self.search_highlight.clear();
        self.isolated_layer = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Resolve the visual style actually in effect, honoring legacy per-node sketch flags.
    pub fn active_visual_style(&self) -> VisualStyle {
        if self.style != VisualStyle::Clean {
            self.style
        } else if self.nodes.first().is_some_and(|n| n.sketch) {
            VisualStyle::Pencil
        } else {
            VisualStyle::Clean
        }
    }

    /// Switch the document visual style, clearing legacy per-element sketch flags.
    pub fn set_visual_style(&mut self, style: VisualStyle) -> bool {
        if !self.interactive {
            return false;
        }
        let legacy_active =
            self.nodes.iter().any(|n| n.sketch) || self.edges.iter().any(|e| e.sketch);
        if self.style == style && (style != VisualStyle::Clean || !legacy_active) {
            return false;
        }
        self.push_undo();
        self.style = style;
        for node in &mut self.nodes {
            node.sketch = false;
        }
        for edge in &mut self.edges {
            edge.sketch = false;
        }
        true
    }

    /// Replace the document design system as one undoable edit.
    pub fn set_design_system(&mut self, next: DesignSystem) -> bool {
        if !self.interactive || !next.is_valid() || self.design_system == next {
            return false;
        }
        self.push_undo();
        self.design_system = next;
        true
    }

    /// Switch the document design system to a built-in preset in one undo step.
    pub fn set_design_system_preset(&mut self, preset: DesignSystemPreset) -> bool {
        self.set_design_system(DesignSystem::from_preset(preset))
    }

    /// Override one semantic role token in one undo step, pruning values that
    /// match the active preset default.
    pub fn set_design_system_role_token(&mut self, role: SemanticRole, token: RoleToken) -> bool {
        if !self.interactive || !token.is_valid() {
            return false;
        }
        let mut next = self.design_system.clone();
        next.set_role_token(role, token);
        self.set_design_system(next)
    }

    /// Clear all role token overrides in one undo step.
    pub fn reset_design_system_overrides(&mut self) -> bool {
        if !self.interactive || self.design_system.overrides.is_empty() {
            return false;
        }
        let mut next = self.design_system.clone();
        next.overrides.clear();
        self.set_design_system(next)
    }

    /// Replace the document-scoped tool defaults as one undoable edit.
    pub fn set_tool_defaults(&mut self, defaults: ToolDefaults) -> bool {
        if !self.interactive || !defaults.is_valid() || self.tool_defaults == defaults {
            return false;
        }
        self.push_undo();
        self.tool_defaults = defaults;
        true
    }

    /// Clear one tool's document-scoped defaults as one undoable edit.
    pub fn clear_tool_defaults_for(&mut self, tool: &str) -> bool {
        if !self.interactive {
            return false;
        }
        let mut next = self.tool_defaults.clone();
        if !next.clear_tool(tool) {
            return false;
        }
        self.push_undo();
        self.tool_defaults = next;
        true
    }

    /// Detach this page's undo/redo stacks, resetting any active gesture.
    pub fn take_page_history(&mut self) -> PageHistory {
        self.gesture_active = false;
        self.gesture_recorded = false;
        self.gesture_snapshot = None;
        PageHistory {
            undo: std::mem::take(&mut self.undo_stack),
            redo: std::mem::take(&mut self.redo_stack),
        }
    }

    /// Replace this page's undo/redo stacks without recording new history.
    pub fn restore_page_history(&mut self, history: PageHistory) {
        self.gesture_active = false;
        self.gesture_recorded = false;
        self.gesture_snapshot = None;
        self.undo_stack = history.undo;
        self.redo_stack = history.redo;
    }

    /// Push the current state onto the undo stack. Call before destructive operations.
    pub fn push_undo(&mut self) {
        self.end_gesture();
        let snapshot = self.snapshot();
        self.push_history(snapshot);
    }

    /// Record a document replacement, including the viewport in both directions.
    pub fn push_document_undo(&mut self) {
        self.push_undo();
        if let Some(entry) = self.undo_stack.last_mut() {
            entry.viewport = Some(self.viewport);
        }
    }

    fn snapshot(&self) -> HistoryEntry {
        let mut nodes = self.nodes.clone();
        for node in &mut nodes {
            node.dragging = false;
        }
        HistoryEntry {
            nodes,
            edges: self.edges.clone(),
            collapsed_nodes: self.collapsed_nodes.clone(),
            collapse_node_visibility: self.collapse_node_visibility.clone(),
            collapse_edge_visibility: self.collapse_edge_visibility.clone(),
            viewport: None,
            paper: self.paper,
            style: self.style,
            design_system: self.design_system.clone(),
            bookmarks: self.bookmarks.clone(),
            expanded_trunks: self.expanded_trunks.clone(),
            layout_constraints: self.layout_constraints.clone(),
            presentation_frames: self.presentation_frames.clone(),
            components: self.components.clone(),
            tool_defaults: self.tool_defaults.clone(),
        }
    }

    fn restore(&mut self, entry: HistoryEntry) {
        self.nodes = entry.nodes;
        self.edges = entry.edges;
        self.collapsed_nodes = entry.collapsed_nodes;
        self.collapse_node_visibility = entry.collapse_node_visibility;
        self.collapse_edge_visibility = entry.collapse_edge_visibility;
        self.paper = entry.paper;
        self.style = entry.style;
        self.design_system = entry.design_system;
        self.bookmarks = entry.bookmarks;
        self.expanded_trunks = entry.expanded_trunks;
        self.layout_constraints = entry.layout_constraints;
        self.presentation_frames = entry.presentation_frames;
        self.components = entry.components;
        self.tool_defaults = entry.tool_defaults;
        if let Some(viewport) = entry.viewport {
            self.viewport = viewport;
        }
        self.version_diff.clear();
        self.clear_interactions();
        self.rebuild_lookup();
        self.prune_isolated_layer();
        self.refresh_active_presentation();
    }

    /// Cancel gestures and clear cached presentation state after document replacement.
    pub fn clear_interactions(&mut self) {
        self.history_cue = None;
        self.cancel_gestures();
        self.context_menu = None;
        self.viewport_transition = None;
        self.focused_element = None;
        self.handle_bounds.clear();
    }

    /// End active gestures without changing the document, selection, or viewport.
    pub fn cancel_gestures(&mut self) {
        self.cancel_viewport_transition();
        self.drag_state = None;
        self.resize_state = None;
        self.waypoint_drag = None;
        self.label_drag = None;
        self.pan_drag = None;
        self.connecting = None;
        self.selection_box = None;
        self.helper_lines = HelperLines::default();
        self.proximity_preview = None;
        self.gesture_active = false;
        self.gesture_recorded = false;
        self.gesture_snapshot = None;
        for node in &mut self.nodes {
            node.dragging = false;
        }
    }

    /// Delete selected deletable elements as one guarded, undoable edit.
    pub fn delete_selected(&mut self) -> bool {
        if !self.interactive {
            return false;
        }
        let removed: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|node| node.selected && node.deletable && !node.locked)
            .map(|node| node.id.clone())
            .collect();
        if removed.is_empty()
            && !self
                .edges
                .iter()
                .any(|edge| edge.selected && edge.deletable)
        {
            return false;
        }
        let mut affected_parents: Vec<NodeId> = removed
            .iter()
            .filter_map(|id| self.get_node(id).and_then(|node| node.parent_id.clone()))
            .collect();
        let mut seen_parents: HashSet<NodeId> = HashSet::new();
        affected_parents.retain(|parent_id| seen_parents.insert(parent_id.clone()));
        self.push_undo();
        let removed_nodes: HashSet<NodeId> = removed.iter().cloned().collect();
        let removed_edges: HashSet<EdgeId> = self
            .edges
            .iter()
            .filter(|edge| {
                removed_nodes.contains(&edge.source)
                    || removed_nodes.contains(&edge.target)
                    || (edge.selected && edge.deletable)
            })
            .map(|edge| edge.id.clone())
            .collect();
        self.edges.retain(|edge| {
            !removed.contains(&edge.source)
                && !removed.contains(&edge.target)
                && !(edge.selected && edge.deletable)
        });
        for id in &removed {
            self.remove_node_topology(id);
        }
        self.prune_presentation_frames(&removed_nodes, &removed_edges);
        self.reflow_affected_parents(&affected_parents);
        self.clear_interactions();
        self.rebuild_lookup();
        true
    }

    /// Apply a recognized drawing gesture as one guarded, undoable edit.
    pub fn apply_gesture(&mut self, gesture: &GestureMatch) -> bool {
        if !self.interactive {
            return false;
        }
        match gesture {
            GestureMatch::ScratchDelete { node_ids, edge_ids } => {
                let mut removed_nodes: HashSet<NodeId> = HashSet::new();
                let mut removed_order: Vec<NodeId> = Vec::new();
                for id in node_ids {
                    if !removed_nodes.contains(id)
                        && self
                            .get_node(id)
                            .is_some_and(|node| node.deletable && !node.locked)
                    {
                        removed_nodes.insert(id.clone());
                        removed_order.push(id.clone());
                    }
                }
                let mut requested_edges: HashSet<EdgeId> = HashSet::new();
                for id in edge_ids {
                    if self
                        .edges
                        .iter()
                        .any(|edge| edge.id == *id && edge.deletable)
                    {
                        requested_edges.insert(id.clone());
                    }
                }
                if removed_nodes.is_empty() && requested_edges.is_empty() {
                    return false;
                }
                let affected_parents: Vec<NodeId> = removed_order
                    .iter()
                    .filter_map(|id| self.get_node(id).and_then(|node| node.parent_id.clone()))
                    .collect();
                let removed_edges: HashSet<EdgeId> = self
                    .edges
                    .iter()
                    .filter(|edge| {
                        requested_edges.contains(&edge.id)
                            || removed_nodes.contains(&edge.source)
                            || removed_nodes.contains(&edge.target)
                    })
                    .map(|edge| edge.id.clone())
                    .collect();
                self.push_undo();
                self.edges.retain(|edge| !removed_edges.contains(&edge.id));
                for id in &removed_order {
                    self.remove_node_topology(id);
                }
                self.prune_presentation_frames(&removed_nodes, &removed_edges);
                self.reflow_affected_parents(&affected_parents);
                let active_trunks: HashSet<String> = crate::edges::detect_trunks(self)
                    .into_iter()
                    .map(|trunk| trunk.id)
                    .collect();
                self.expanded_trunks
                    .retain(|trunk_id| active_trunks.contains(trunk_id));
                self.clear_interactions();
                self.rebuild_lookup();
                true
            }
            GestureMatch::AlignLine {
                node_ids, action, ..
            } => {
                let target_ids: HashSet<NodeId> = node_ids
                    .iter()
                    .filter(|id| self.get_node(id).is_some())
                    .cloned()
                    .collect();
                if target_ids.is_empty() {
                    return false;
                }
                let before_snapshot = self.snapshot();
                let prior_nodes: Vec<(NodeId, bool)> = self
                    .nodes
                    .iter()
                    .map(|node| (node.id.clone(), node.selected))
                    .collect();
                let prior_edges: Vec<(EdgeId, bool)> = self
                    .edges
                    .iter()
                    .map(|edge| (edge.id.clone(), edge.selected))
                    .collect();
                for node in &mut self.nodes {
                    node.selected = target_ids.contains(&node.id);
                }
                for edge in &mut self.edges {
                    edge.selected = false;
                }
                let moved = self.apply_alignment(*action);
                for (id, selected) in prior_nodes {
                    if let Some(node) = self.get_node_mut(&id) {
                        node.selected = selected;
                    }
                }
                for (id, selected) in prior_edges {
                    if let Some(edge) = self.get_edge_mut(&id) {
                        edge.selected = selected;
                    }
                }
                if moved == 0 {
                    return false;
                }
                if let Some(last) = self.undo_stack.last_mut() {
                    *last = before_snapshot;
                }
                true
            }
            GestureMatch::LassoSelect { node_ids } => {
                let requested: HashSet<NodeId> = node_ids.iter().cloned().collect();
                let target_set: HashSet<NodeId> = self
                    .nodes
                    .iter()
                    .filter(|node| {
                        node.selectable
                            && !node.hidden
                            && !node.user_hidden
                            && requested.contains(&node.id)
                    })
                    .map(|node| node.id.clone())
                    .collect();
                if target_set.is_empty() {
                    return false;
                }
                let unchanged = self
                    .nodes
                    .iter()
                    .all(|node| node.selected == target_set.contains(&node.id))
                    && self.edges.iter().all(|edge| !edge.selected);
                if unchanged {
                    return false;
                }
                self.push_undo();
                for node in &mut self.nodes {
                    node.selected = target_set.contains(&node.id);
                }
                for edge in &mut self.edges {
                    edge.selected = false;
                }
                true
            }
        }
    }

    /// Remove a node and incident edges, detaching surviving children.
    pub fn delete_node(&mut self, id: &NodeId) -> bool {
        if !self.interactive
            || !self
                .get_node(id)
                .is_some_and(|node| node.deletable && !node.locked)
        {
            return false;
        }
        let parent_id = self.get_node(id).and_then(|node| node.parent_id.clone());
        self.push_undo();
        self.remove_node_topology(id);
        if let Some(parent_id) = parent_id {
            self.reflow_affected_parents(std::slice::from_ref(&parent_id));
        }
        self.clear_interactions();
        true
    }

    pub(crate) fn delete_edge(&mut self, id: &EdgeId) -> bool {
        if !self.interactive || !self.edges.iter().any(|e| e.id == *id && e.deletable) {
            return false;
        }
        self.push_undo();
        self.edges.retain(|e| e.id != *id);
        let removed_edges = HashSet::from([id.clone()]);
        self.prune_presentation_frames(&HashSet::new(), &removed_edges);
        true
    }

    fn remove_node_topology(&mut self, id: &NodeId) {
        let removed_edges: HashSet<EdgeId> = self
            .edges
            .iter()
            .filter(|edge| edge.source == *id || edge.target == *id)
            .map(|edge| edge.id.clone())
            .collect();
        self.nodes.retain(|node| node.id != *id);
        self.edges
            .retain(|edge| edge.source != *id && edge.target != *id);
        for node in &mut self.nodes {
            if node.parent_id.as_ref() == Some(id) {
                node.parent_id = None;
            }
        }
        self.collapsed_nodes.retain(|root| root != id);
        self.collapse_node_visibility.remove(id);
        self.layout_constraints
            .retain(|constraint| constraint.subject != *id && constraint.anchor != *id);
        self.handle_bounds.retain(|(node, _), _| node != id);
        self.rebuild_lookup();
        self.prune_isolated_layer();
        if !self.collapse_node_visibility.is_empty() {
            self.recompute_collapsed_visibility();
        }
        let removed_nodes = HashSet::from([id.clone()]);
        self.prune_presentation_frames(&removed_nodes, &removed_edges);
        self.clear_interactions();
    }

    pub(crate) fn begin_gesture(&mut self) {
        self.gesture_active = true;
        self.gesture_recorded = false;
        self.gesture_snapshot = None;
    }

    pub fn clear_selection(&mut self) {
        for node in &mut self.nodes {
            node.selected = false;
        }
        for edge in &mut self.edges {
            edge.selected = false;
        }
    }

    fn expand_subflow_children(&self, ids: &mut Vec<NodeId>, respect_locks: bool) {
        let mut cursor = 0;
        while cursor < ids.len() {
            let parent = ids[cursor].clone();
            cursor += 1;
            for child in &self.nodes {
                if child.parent_id.as_ref() != Some(&parent) || ids.contains(&child.id) {
                    continue;
                }
                if respect_locks
                    && child.locked
                    && !self.has_collapsed_boundary_ancestor(child.id.as_str())
                {
                    continue;
                }
                ids.push(child.id.clone());
            }
        }
    }

    pub(crate) fn start_node_drag(&mut self, id: &NodeId, multi: bool, mouse: (f32, f32)) {
        if !self.interactive || self.connecting.is_some() || self.resize_state.is_some() {
            return;
        }
        self.viewport_transition = None;
        let Some(node) = self.get_node(id).filter(|node| !node.hidden) else {
            return;
        };
        let selectable = self.elements_selectable && node.selectable;
        let already_selected = node.selected;
        if selectable {
            if !multi && !already_selected {
                self.clear_selection();
            }
            if let Some(node) = self.get_node_mut(id) {
                node.selected = !node.selected || !multi;
            }
        }
        let Some(node) = self.get_node(id) else {
            return;
        };
        let (_, screen_y) = self.viewport.flow_to_screen(node.position);
        let local_y = (mouse.1 - screen_y) / self.viewport.zoom;
        if !self.nodes_draggable
            || node.locked
            || !node.draggable
            || !node.can_start_drag_at(local_y)
            || (selectable && !node.selected)
        {
            return;
        }
        let mut ids = if selectable {
            self.nodes
                .iter()
                .filter(|node| node.selected && !node.locked && node.draggable && !node.hidden)
                .map(|node| node.id.clone())
                .collect::<Vec<_>>()
        } else {
            vec![id.clone()]
        };
        self.expand_subflow_children(&mut ids, true);
        // Keep the grabbed node first, independent of document storage order.
        ids.retain(|candidate| candidate != id);
        ids.insert(0, id.clone());
        let node_origins = ids
            .iter()
            .filter_map(|id| {
                self.get_node(id)
                    .map(|node| (node.id.clone(), node.position))
            })
            .collect();
        self.begin_gesture();
        self.drag_state = Some(DragState {
            origin_mouse: mouse,
            node_origins,
        });
    }

    pub(crate) fn record_gesture_change(&mut self) {
        if self.gesture_active && !self.gesture_recorded {
            self.gesture_recorded = true;
            self.gesture_snapshot = Some(self.snapshot());
        }
    }

    pub(crate) fn reflow_dragged_parents(&mut self, origins: &[(NodeId, FlowPoint)]) -> bool {
        if origins.is_empty() {
            return false;
        }
        let moved = origins.iter().any(|(id, origin)| {
            self.get_node(id).is_some_and(|node| {
                (node.position.x - origin.x).abs() > 0.01
                    || (node.position.y - origin.y).abs() > 0.01
            })
        });
        if !moved {
            return false;
        }
        let dragged: HashSet<NodeId> = origins.iter().map(|(id, _)| id.clone()).collect();
        let mut parents: Vec<NodeId> = Vec::new();
        let mut seen: HashSet<NodeId> = HashSet::new();
        for (id, _) in origins {
            let Some(parent_id) = self.get_node(id).and_then(|node| node.parent_id.clone()) else {
                continue;
            };
            if dragged.contains(&parent_id) || !seen.insert(parent_id.clone()) {
                continue;
            }
            let Some(parent) = self.get_node(&parent_id) else {
                continue;
            };
            if parent.node_type.as_deref() != Some("Boundary")
                || parent.collapsed
                || parent.hidden
                || parent.user_hidden
                || parent.locked
                || parent.frame_style.reflow == FrameReflow::None
            {
                continue;
            }
            parents.push(parent_id);
        }
        let mut changed = false;
        for parent_id in parents {
            changed |= self.reflow_frame(&parent_id, None);
        }
        changed
    }

    pub(crate) fn end_gesture(&mut self) {
        if let Some(origins) = self
            .drag_state
            .as_ref()
            .map(|drag| drag.node_origins.clone())
        {
            self.reflow_dragged_parents(&origins);
        }
        if let Some(snapshot) = self.gesture_snapshot.take() {
            let changed = snapshot.nodes.len() != self.nodes.len()
                || snapshot.edges.len() != self.edges.len()
                || snapshot
                    .nodes
                    .iter()
                    .zip(&self.nodes)
                    .any(|(before, after)| {
                        before.id != after.id
                            || before.position != after.position
                            || before.width != after.width
                            || before.height != after.height
                    })
                || snapshot
                    .edges
                    .iter()
                    .zip(&self.edges)
                    .any(|(before, after)| {
                        before.id != after.id
                            || before.waypoints != after.waypoints
                            || before.label != after.label
                            || before.label_placement != after.label_placement
                            || before.extra_labels != after.extra_labels
                            || before.source != after.source
                            || before.target != after.target
                            || before.source_handle != after.source_handle
                            || before.target_handle != after.target_handle
                    });
            if changed {
                self.push_history(snapshot);
            }
        }
        self.sync_component_overrides();
        self.gesture_active = false;
        self.gesture_recorded = false;
    }

    /// Roll back direct manipulation without consuming undo or redo history.
    pub fn cancel_active_gesture(&mut self) -> bool {
        let active = self.drag_state.is_some()
            || self.resize_state.is_some()
            || self.waypoint_drag.is_some()
            || self.label_drag.is_some()
            || self.connecting.is_some()
            || self.pan_drag.is_some()
            || self.selection_box.is_some()
            || self.viewport_transition.is_some();
        if let Some(snapshot) = self.gesture_snapshot.take() {
            // Preserve keyboard focus and the displayed camera when rolling back geometry.
            let focus = self.focused_element.clone();
            self.restore(snapshot);
            self.focused_element = focus;
        }
        self.cancel_gestures();
        active
    }

    pub(crate) fn update_resize(
        &mut self,
        mouse: (f32, f32),
        proportional: bool,
        suspend: bool,
    ) -> bool {
        let Some(drag) = self.resize_state.as_ref() else {
            return false;
        };
        let Some(node) = self.get_node(&drag.node_id) else {
            return false;
        };
        if node.collapsed || node.locked {
            return false;
        }
        let reflow_frame = node.node_type.as_deref() == Some("Boundary")
            && node.frame_style.reflow != FrameReflow::None;
        let (sx, sy) = drag.direction;
        let (w, h) = drag.origin_size;
        let p = drag.origin_position;
        let zoom = self.viewport.zoom;
        let grid = self.snap_to_grid && !suspend;
        let mut guides = HelperLines::default();
        let delta = |axis: i8,
                     distance: f32,
                     start: f32,
                     size: f32,
                     horizontal: bool,
                     guide: &mut Option<f32>| {
            let delta = distance / zoom;
            if axis == 0 || grid || suspend || !self.snap_helper_lines {
                return delta * f32::from(axis);
            }
            let edge = start + if axis > 0 { size } else { 0. } + delta;
            let mut radius = 6. / zoom;
            for other in self
                .nodes
                .iter()
                .filter(|n| n.id != node.id && !n.hidden && n.z_index >= 0)
            {
                let (a, b) = if horizontal {
                    (other.position.x, other.dimensions().0)
                } else {
                    (other.position.y, other.dimensions().1)
                };
                for target in [a, a + b / 2., a + b] {
                    let distance = (edge - target).abs();
                    if distance < radius {
                        *guide = Some(target);
                        radius = distance;
                    }
                }
            }
            (delta + (guide.unwrap_or(edge) - edge)) * f32::from(axis)
        };
        let dx = delta(
            sx,
            mouse.0 - drag.origin_mouse.0,
            p.x,
            w,
            true,
            &mut guides.vertical,
        );
        let dy = delta(
            sy,
            mouse.1 - drag.origin_mouse.1,
            p.y,
            h,
            false,
            &mut guides.horizontal,
        );
        let Some((mut width, mut height)) = node.resized_dimensions(
            (w, h),
            (dx, dy),
            grid.then_some(self.snap_grid),
            proportional,
        ) else {
            return false;
        };
        if !(node.keep_aspect_ratio || proportional) {
            if sx == 0 {
                width = w;
            }
            if sy == 0 {
                height = h;
            }
        }
        let pos = FlowPoint::new(
            p.x + (w - width) * (1. - f32::from(sx)) / 2.,
            p.y + (h - height) * (1. - f32::from(sy)) / 2.,
        );
        if (w + dx - width).abs() > 0.01 {
            guides.vertical = None;
        }
        if (h + dy - height).abs() > 0.01 {
            guides.horizontal = None;
        }
        let changed = node.dimensions() != (width, height) || node.position != pos;
        let id = drag.node_id.clone();
        self.helper_lines = guides;
        if changed {
            self.record_gesture_change();
            {
                let node = self.get_node_mut(&id).unwrap();
                node.position = pos;
                node.width = Some(width);
                node.height = Some(height);
                node.measured_width = Some(gpui::px(width));
                node.measured_height = Some(gpui::px(height));
            }
            if reflow_frame {
                let min_height = if sx == 0 && sy != 0 {
                    Some(height)
                } else {
                    None
                };
                self.reflow_frame_sized(&id, Some(width), min_height);
            }
        }
        true
    }

    /// Move an armed selection. Alt suspends grid, alignment, spacing and proximity magnets.
    pub(crate) fn update_node_drag(&mut self, mouse: (f32, f32), suspend: bool) -> bool {
        let Some(drag) = self.drag_state.as_ref() else {
            return false;
        };
        let screen_dx = mouse.0 - drag.origin_mouse.0;
        let screen_dy = mouse.1 - drag.origin_mouse.1;
        let origins = drag.node_origins.clone();
        let Some((primary_id, primary_origin)) = origins.first() else {
            return false;
        };
        let armed = !self.nodes.iter().any(|node| node.dragging);
        if armed && screen_dx.hypot(screen_dy) < 3.0 {
            return false;
        }
        let ids: Vec<_> = origins.iter().map(|(id, _)| id.clone()).collect();
        let zoom = self.viewport.zoom;
        let mut x = primary_origin.x + screen_dx / zoom;
        let mut y = primary_origin.y + screen_dy / zoom;
        let grid = self.snap_to_grid && !suspend;
        if grid {
            let snapped = self.snap_point(FlowPoint::new(x, y));
            x = snapped.x;
            y = snapped.y;
        }
        let mut guides = HelperLines::default();
        if self.snap_helper_lines && !suspend {
            let (sx, sy, helper) = self.compute_helper_snap(&ids, primary_id, x, y, 8.0 / zoom);
            guides = helper;
            // With grid enabled the same guides remain informative, but never override the grid.
            if !grid {
                x = sx;
                y = sy;
            } else {
                if sx != x {
                    guides.spacing[0] = None;
                    guides.spacing[1] = None;
                }
                if sy != y {
                    guides.spacing[2] = None;
                    guides.spacing[3] = None;
                }
            }
        }
        let mut dx = x - primary_origin.x;
        let mut dy = y - primary_origin.y;
        // Constrain the shared delta, not each member independently.
        if let Some(((min_x, min_y), (max_x, max_y))) = self.node_extent {
            let clamp_axis = |delta: f32, min: f32, max: f32, coord: fn(&FlowPoint) -> f32| {
                let lower = origins
                    .iter()
                    .map(|(_, p)| min - coord(p))
                    .fold(f32::NEG_INFINITY, f32::max);
                let upper = origins
                    .iter()
                    .map(|(_, p)| max - coord(p))
                    .fold(f32::INFINITY, f32::min);
                if lower <= upper {
                    delta.clamp(lower, upper)
                } else {
                    delta
                }
            };
            dx = clamp_axis(dx, min_x, max_x, |p| p.x);
            dy = clamp_axis(dy, min_y, max_y, |p| p.y);
        }
        if origins.iter().any(|(id, origin)| {
            self.get_node(id)
                .is_some_and(|node| node.position != FlowPoint::new(origin.x + dx, origin.y + dy))
        }) {
            self.record_gesture_change();
        }
        for (id, origin) in &origins {
            if let Some(node) = self.get_node_mut(id) {
                node.position = FlowPoint::new(origin.x + dx, origin.y + dy);
                node.dragging = true;
            }
        }
        self.helper_lines = guides;
        self.proximity_preview = if suspend {
            None
        } else {
            self.proximity_connect_radius
                .and_then(|radius| self.find_proximity_candidate(primary_id, radius))
        };
        true
    }

    pub fn start_pan(&mut self, mouse: (f32, f32)) {
        self.viewport_transition = None;
        self.pan_drag = Some(PanDragState {
            start_mouse: mouse,
            start_viewport: (self.viewport.x, self.viewport.y),
        });
    }

    pub fn update_pan(&mut self, mouse: (f32, f32)) -> bool {
        let Some(pan) = self.pan_drag else {
            return false;
        };
        self.viewport_transition = None;
        self.viewport.x = pan.start_viewport.0 + mouse.0 - pan.start_mouse.0;
        self.viewport.y = pan.start_viewport.1 + mouse.1 - pan.start_mouse.1;
        self.clamp_viewport_extent();
        true
    }

    /// Returns true if at least one undo entry is available.
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Returns true if at least one redo entry is available.
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Number of recorded undo history steps.
    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    /// Number of recorded redo history steps.
    pub fn redo_depth(&self) -> usize {
        self.redo_stack.len()
    }

    fn step_history(&mut self, is_undo: bool) -> bool {
        self.end_gesture();
        let entry = if is_undo {
            self.undo_stack.pop()
        } else {
            self.redo_stack.pop()
        };
        let Some(entry) = entry else {
            return false;
        };
        let label = if is_undo { "Undo" } else { "Redo" };
        let cue = crate::history_cue::HistoryCue::between(self, &entry.nodes, &entry.edges, label);
        let mut snapshot = self.snapshot();
        snapshot.viewport = entry.viewport.map(|_| self.viewport);
        if is_undo {
            self.redo_stack.push(snapshot);
        } else {
            self.undo_stack.push(snapshot);
        }
        self.restore(entry);
        self.history_cue = cue;
        true
    }

    /// Undo the last operation. Returns true if undo was performed.
    pub fn undo(&mut self) -> bool {
        self.step_history(true)
    }

    /// Redo the last undone operation. Returns true if redo was performed.
    pub fn redo(&mut self) -> bool {
        self.step_history(false)
    }

    /// Get a node by ID.
    pub fn get_node(&self, id: &NodeId) -> Option<&FlowNode> {
        self.node_lookup.get(id).map(|&i| &self.nodes[i])
    }

    pub(crate) fn node_index(&self, id: &NodeId) -> Option<usize> {
        self.node_lookup.get(id).copied()
    }

    /// Get a mutable node by ID.
    pub fn get_node_mut(&mut self, id: &NodeId) -> Option<&mut FlowNode> {
        self.node_lookup.get(id).map(|&i| &mut self.nodes[i])
    }

    /// Return the ID of the first currently selected node, if any.
    pub fn selected_node_id(&self) -> Option<NodeId> {
        self.nodes
            .iter()
            .find(|node| node.selected)
            .map(|node| node.id.clone())
    }

    /// Update a node's label in place. Returns true if the node existed and changed.
    pub fn set_node_label(&mut self, id: &NodeId, label: impl Into<SharedString>) -> bool {
        let next = label.into();
        let Some(node) = self.get_node_mut(id) else {
            return false;
        };
        if node.label == next {
            return false;
        }
        node.label = next;
        self.sync_component_overrides();
        true
    }

    /// Set all nodes, rebuilding the index.
    pub fn set_nodes(&mut self, nodes: Vec<FlowNode>) {
        self.nodes = nodes;
        self.collapsed_nodes.clear();
        self.collapse_node_visibility.clear();
        self.collapse_edge_visibility.clear();
        self.clear_interactions();
        self.rebuild_lookup();
    }

    /// Set all edges.
    pub fn set_edges(&mut self, edges: Vec<FlowEdge>) {
        self.edges = edges;
    }

    /// Apply a batch of node changes.
    pub fn apply_node_changes(&mut self, changes: &[NodeChange]) {
        for change in changes {
            match change {
                NodeChange::Position {
                    id,
                    position,
                    dragging,
                } => {
                    if let Some(node) = self.get_node_mut(id) {
                        node.position = *position;
                        node.dragging = *dragging;
                    }
                }
                NodeChange::Dimensions { id, width, height } => {
                    if let Some(node) = self.get_node_mut(id) {
                        node.measured_width = Some(*width);
                        node.measured_height = Some(*height);
                    }
                }
                NodeChange::Select { id, selected } => {
                    if let Some(node) = self.get_node_mut(id) {
                        node.selected = *selected;
                    }
                }
                NodeChange::Remove { id } => {
                    self.remove_node_topology(id);
                }
            }
        }
    }

    /// Apply a batch of edge changes.
    pub fn apply_edge_changes(&mut self, changes: &[EdgeChange]) {
        for change in changes {
            match change {
                EdgeChange::Select { id, selected } => {
                    if let Some(edge) = self.edges.iter_mut().find(|e| e.id == *id) {
                        edge.selected = *selected;
                    }
                }
                EdgeChange::Remove { id } => {
                    self.edges.retain(|e| e.id != *id);
                    let removed_edges = HashSet::from([id.clone()]);
                    self.prune_presentation_frames(&HashSet::new(), &removed_edges);
                }
            }
        }
    }

    /// Set the viewport, clamping zoom to min/max and pan to `translate_extent`.
    pub fn set_viewport(&mut self, viewport: Viewport) {
        self.viewport_transition = None;
        self.apply_viewport_raw(viewport);
    }

    /// Apply a viewport without disturbing an in-flight camera transition.
    fn apply_viewport_raw(&mut self, viewport: Viewport) {
        self.viewport = Viewport {
            x: viewport.x,
            y: viewport.y,
            zoom: viewport.zoom.clamp(self.min_zoom, self.max_zoom),
        };
        self.clamp_viewport_extent_raw();
    }

    /// Cancel any in-flight camera transition, leaving the camera at its
    /// currently displayed transform. Returns `true` if one was active.
    pub fn cancel_viewport_transition(&mut self) -> bool {
        self.viewport_transition.take().is_some()
    }

    pub(crate) fn snap_point(&self, point: FlowPoint) -> FlowPoint {
        let (gx, gy) = self.snap_grid;
        FlowPoint::new((point.x / gx).round() * gx, (point.y / gy).round() * gy)
    }

    pub fn handle_slot_fraction(count: usize, slot_idx: usize) -> f32 {
        if count <= 1 {
            0.5
        } else {
            0.14 + 0.72 * (slot_idx as f32 / (count - 1) as f32)
        }
    }

    /// Clamp a flow-space point to `node_extent` when configured.
    pub fn clamp_node_position(&self, x: f32, y: f32) -> FlowPoint {
        if let Some(((min_x, min_y), (max_x, max_y))) = self.node_extent {
            FlowPoint::new(x.clamp(min_x, max_x), y.clamp(min_y, max_y))
        } else {
            FlowPoint::new(x, y)
        }
    }

    /// Clamp the current viewport pan offset to `translate_extent` when configured.
    pub fn clamp_viewport_extent(&mut self) {
        self.viewport_transition = None;
        self.clamp_viewport_extent_raw();
    }

    fn clamp_viewport_extent_raw(&mut self) {
        if let Some(((min_x, min_y), (max_x, max_y))) = self.translate_extent {
            self.viewport.x = self.viewport.x.clamp(min_x, max_x);
            self.viewport.y = self.viewport.y.clamp(min_y, max_y);
        }
    }

    /// Register a resolved handle position (called during layout).
    pub fn set_handle_bounds(&mut self, key: HandleKey, resolved: ResolvedHandle) {
        self.handle_bounds.insert(key, resolved);
    }

    /// Find the screen-space center of a handle.
    ///
    /// Computes the position directly from the node's flow coordinates + viewport,
    /// using measured wrapper dimensions when available.
    pub fn find_handle_center(
        &self,
        node_id: &NodeId,
        handle_id: &Option<SharedString>,
        handle_position: HandlePosition,
    ) -> Option<(f32, f32)> {
        let node = self.get_node(node_id)?;
        let (sx, sy) = self.viewport.flow_to_screen(node.position);

        let (w, h) = node.dimensions();
        let (w, h) = (w * self.viewport.zoom, h * self.viewport.zoom);

        let same_side: Vec<&HandleDef> = node
            .handles
            .iter()
            .filter(|hd| hd.position == handle_position)
            .collect();
        let slot_idx = handle_id
            .as_ref()
            .and_then(|target_id| {
                same_side
                    .iter()
                    .position(|hd| hd.id.as_ref() == Some(target_id))
            })
            .unwrap_or(0);
        let frac = Self::handle_slot_fraction(same_side.len(), slot_idx);

        let (cx, cy) = match handle_position {
            HandlePosition::Top => (sx + w * frac, sy),
            HandlePosition::Bottom => (sx + w * frac, sy + h),
            HandlePosition::Left => (sx, sy + h * frac),
            HandlePosition::Right => (sx + w, sy + h * frac),
        };
        Some((cx, cy))
    }

    /// Outer bounds of visible nodes in flow coordinates, optionally limited to the selection.
    pub fn visible_nodes_bounds(&self, selected_only: bool) -> Option<(f32, f32, f32, f32)> {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut any = false;
        for node in &self.nodes {
            if node.hidden || (selected_only && !node.selected) {
                continue;
            }
            let (w, h) = node.dimensions();
            min_x = min_x.min(node.position.x);
            min_y = min_y.min(node.position.y);
            max_x = max_x.max(node.position.x + w);
            max_y = max_y.max(node.position.y + h);
            any = true;
        }
        any.then_some((min_x, min_y, max_x, max_y))
    }

    /// Fit the viewport to show all nodes with padding.
    pub fn fit_view(&mut self, padding: f32, container_width: f32, container_height: f32) {
        let Some((min_x, min_y, max_x, max_y)) = self.visible_nodes_bounds(false) else {
            return;
        };
        let content_width = max_x - min_x + padding * 2.0;
        let content_height = max_y - min_y + padding * 2.0;
        if !content_width.is_finite()
            || !content_height.is_finite()
            || content_width <= 0.0
            || content_height <= 0.0
        {
            return;
        }
        let zoom = (container_width / content_width)
            .min(container_height / content_height)
            .clamp(self.min_zoom, self.max_zoom);
        self.viewport_transition = None;
        self.viewport.zoom = zoom;
        self.viewport.x = (container_width - content_width * zoom) / 2.0 - (min_x - padding) * zoom;
        self.viewport.y =
            (container_height - content_height * zoom) / 2.0 - (min_y - padding) * zoom;
    }

    pub(crate) fn zoom_at(&mut self, new_zoom: f32, (ax, ay): (f32, f32)) {
        self.viewport_transition = None;
        let old_zoom = self.viewport.zoom;
        let new_zoom = new_zoom.clamp(self.min_zoom, self.max_zoom);
        self.viewport.x = ax - (ax - self.viewport.x) * (new_zoom / old_zoom);
        self.viewport.y = ay - (ay - self.viewport.y) * (new_zoom / old_zoom);
        self.viewport.zoom = new_zoom;
    }

    fn zoom_by(&mut self, factor: f32, container_width: f32, container_height: f32) {
        self.zoom_at(
            self.viewport.zoom * factor,
            (container_width * 0.5, container_height * 0.5),
        );
    }

    /// Zoom in by a step, centered on the container center.
    pub fn zoom_in(&mut self, container_width: f32, container_height: f32) {
        self.zoom_by(1.2, container_width, container_height);
    }

    /// Zoom out by a step, centered on the container center.
    pub fn zoom_out(&mut self, container_width: f32, container_height: f32) {
        self.zoom_by(1.0 / 1.2, container_width, container_height);
    }

    /// Center the viewport on a specific flow coordinate.
    pub fn set_center(
        &mut self,
        flow_x: f32,
        flow_y: f32,
        container_width: f32,
        container_height: f32,
    ) {
        self.viewport_transition = None;
        self.viewport.x = container_width / 2.0 - flow_x * self.viewport.zoom;
        self.viewport.y = container_height / 2.0 - flow_y * self.viewport.zoom;
    }

    /// Select all nodes and edges.
    pub fn select_all(&mut self) {
        if !self.elements_selectable {
            return;
        }
        for node in &mut self.nodes {
            if node.selectable && !node.hidden {
                node.selected = true;
            }
        }
        for edge in &mut self.edges {
            if edge.selectable && !edge.hidden {
                edge.selected = true;
            }
        }
    }

    /// Get nodes that have edges pointing TO the given node.
    pub fn get_incomers(&self, node_id: &NodeId) -> Vec<&FlowNode> {
        self.edges
            .iter()
            .filter(|e| e.target == *node_id)
            .filter_map(|e| self.get_node(&e.source))
            .collect()
    }

    /// Get nodes that the given node has edges pointing TO.
    pub fn get_outgoers(&self, node_id: &NodeId) -> Vec<&FlowNode> {
        self.edges
            .iter()
            .filter(|e| e.source == *node_id)
            .filter_map(|e| self.get_node(&e.target))
            .collect()
    }

    /// Get all edges connected to a node (as source or target).
    pub fn get_connected_edges(&self, node_id: &NodeId) -> Vec<&FlowEdge> {
        self.edges
            .iter()
            .filter(|e| e.source == *node_id || e.target == *node_id)
            .collect()
    }

    /// Count how many existing edges are attached to `(node_id, handle_id)`.
    pub fn handle_connection_count(
        &self,
        node_id: &NodeId,
        handle_id: &Option<SharedString>,
    ) -> usize {
        self.edges
            .iter()
            .filter(|e| {
                (e.source == *node_id && e.source_handle == *handle_id)
                    || (e.target == *node_id && e.target_handle == *handle_id)
            })
            .count()
    }

    /// Whether a new connection may start from this current handle.
    pub fn can_start_connection(
        &self,
        node_id: &NodeId,
        handle_id: &Option<SharedString>,
        role: HandleType,
    ) -> bool {
        if !self.interactive || !self.nodes_connectable {
            return false;
        }
        let Some(node) = self.get_node(node_id) else {
            return false;
        };
        if node.hidden || !node.connectable {
            return false;
        }
        let Some(handle) = node
            .handles
            .iter()
            .find(|handle| handle.id == *handle_id && handle.handle_type == role)
        else {
            return node.handles.is_empty() && handle_id.is_none();
        };
        handle.is_connectable
            && handle.max_connections.is_none_or(|limit| {
                self.connection_count_excluding(node_id, handle_id, role, None) < limit
            })
    }

    fn connection_count_excluding(
        &self,
        node_id: &NodeId,
        handle_id: &Option<SharedString>,
        role: HandleType,
        replacing: Option<&EdgeId>,
    ) -> usize {
        self.edges
            .iter()
            .filter(|edge| {
                if Some(&edge.id) == replacing {
                    return false;
                }
                let source = edge.source == *node_id && edge.source_handle == *handle_id;
                let target = edge.target == *node_id && edge.target_handle == *handle_id;
                if self.connection_mode == ConnectionMode::Loose {
                    return source || target;
                }
                match role {
                    HandleType::Source => source,
                    HandleType::Target => target,
                }
            })
            .count()
    }

    fn node_contains_screen_point(&self, node: &FlowNode, x: f32, y: f32) -> bool {
        let (left, top) = self.viewport.flow_to_screen(node.position);
        let (width, height) = node.dimensions();
        x >= left
            && x <= left + width * self.viewport.zoom
            && y >= top
            && y <= top + height * self.viewport.zoom
    }

    pub(crate) fn node_at_screen_point(&self, x: f32, y: f32) -> bool {
        self.nodes
            .iter()
            .any(|node| !node.hidden && self.node_contains_screen_point(node, x, y))
    }

    /// Includes invalid/full handles so a rejected drop is never mistaken for empty pane.
    pub(crate) fn connection_target_at_screen_point(&self, x: f32, y: f32) -> bool {
        self.node_at_screen_point(x, y)
            || self.nodes.iter().filter(|node| !node.hidden).any(|node| {
                node.handles.iter().any(|handle| {
                    self.find_handle_center(&node.id, &handle.id, handle.position)
                        .is_some_and(|(hx, hy)| {
                            (hx - x).hypot(hy - y) <= self.connection_radius.max(5.0)
                        })
                })
            })
    }

    fn endpoint_available(
        &self,
        node_id: &NodeId,
        handle_id: &Option<SharedString>,
        role: HandleType,
        position: Option<HandlePosition>,
        allow_loose: bool,
        replacing: Option<&EdgeId>,
    ) -> bool {
        let Some(node) = self.get_node(node_id) else {
            return false;
        };
        if node.hidden || !node.connectable {
            return false;
        }
        if node.handles.is_empty() {
            return handle_id.is_none();
        }
        node.handles.iter().any(|handle| {
            handle.id == *handle_id
                && (allow_loose && self.connection_mode == ConnectionMode::Loose
                    || handle.handle_type == role)
                && position.is_none_or(|pos| handle.position == pos)
                && handle.is_connectable
                && handle.max_connections.is_none_or(|limit| {
                    self.connection_count_excluding(
                        node_id,
                        handle_id,
                        handle.handle_type,
                        replacing,
                    ) < limit
                })
        })
    }

    pub(crate) fn interactive_endpoints_valid(
        &self,
        draft: &ConnectionDraft,
        target: &SnapTarget,
    ) -> bool {
        if !self.interactive
            || !self.nodes_connectable
            || (self.connection_mode == ConnectionMode::Strict
                && draft.from_type == target.handle_type)
        {
            return false;
        }
        [
            (
                &draft.from_node,
                &draft.from_handle,
                draft.from_type,
                draft.from_position,
            ),
            (
                &target.node_id,
                &target.handle_id,
                target.handle_type,
                target.position,
            ),
        ]
        .into_iter()
        .all(|(node_id, handle_id, role, position)| {
            self.endpoint_available(
                node_id,
                handle_id,
                role,
                Some(position),
                false,
                draft.reconnecting_edge.as_ref(),
            )
        })
    }

    /// Find the nearest valid handle to snap to during connection dragging.
    pub fn find_snap_target(
        &self,
        draft: &ConnectionDraft,
        mouse_x: f32,
        mouse_y: f32,
    ) -> Option<SnapTarget> {
        let radius = self.connection_radius;
        let mut best: Option<(f32, SnapTarget)> = None;

        for node in &self.nodes {
            if node.hidden {
                continue;
            }
            // Can't connect to the same node
            if node.id == draft.from_node {
                continue;
            }

            for handle in &node.handles {
                let mut target = SnapTarget {
                    node_id: node.id.clone(),
                    handle_id: handle.id.clone(),
                    handle_type: handle.handle_type,
                    position: handle.position,
                    point: (0.0, 0.0),
                };
                if !self.interactive_endpoints_valid(draft, &target) {
                    continue;
                }
                let connection = if draft.from_type == HandleType::Source {
                    Connection {
                        source: draft.from_node.clone(),
                        source_handle: draft.from_handle.clone(),
                        target: node.id.clone(),
                        target_handle: handle.id.clone(),
                    }
                } else {
                    Connection {
                        target: draft.from_node.clone(),
                        target_handle: draft.from_handle.clone(),
                        source: node.id.clone(),
                        source_handle: handle.id.clone(),
                    }
                };
                if !self.is_valid_reconnection(&connection, draft.reconnecting_edge.as_ref()) {
                    continue;
                }

                if let Some((hx, hy)) =
                    self.find_handle_center(&node.id, &handle.id, handle.position)
                {
                    let dist = (mouse_x - hx).hypot(mouse_y - hy);
                    // In easy_connect mode, hovering anywhere inside the target node's screen rect qualifies
                    let inside_node = self.easy_connect
                        && self.node_contains_screen_point(node, mouse_x, mouse_y);

                    if (dist <= radius || inside_node)
                        && best.as_ref().is_none_or(|(distance, _)| dist < *distance)
                    {
                        target.point = (hx, hy);
                        best = Some((dist, target));
                    }
                }
            }
        }

        best.map(|(_, target)| target)
    }

    /// Check if a connection is valid (default rules).
    pub fn is_valid_connection(&self, connection: &Connection) -> bool {
        self.is_valid_reconnection(connection, None)
    }

    /// Validate against the graph with the edge being replaced excluded from
    /// duplicate checks and handle capacity counts.
    pub fn is_valid_reconnection(
        &self,
        connection: &Connection,
        replacing: Option<&EdgeId>,
    ) -> bool {
        // No self-connections
        if connection.source == connection.target {
            return false;
        }

        // No duplicate edges
        let duplicate = self.edges.iter().any(|e| {
            Some(&e.id) != replacing
                && e.source == connection.source
                && e.target == connection.target
                && e.source_handle == connection.source_handle
                && e.target_handle == connection.target_handle
        });
        if duplicate {
            return false;
        }

        [
            (
                &connection.source,
                &connection.source_handle,
                HandleType::Source,
            ),
            (
                &connection.target,
                &connection.target_handle,
                HandleType::Target,
            ),
        ]
        .into_iter()
        .all(|(node_id, handle_id, role)| {
            self.endpoint_available(node_id, handle_id, role, None, true, replacing)
        })
    }

    /// Add an edge from a completed connection.
    pub fn add_edge_from_connection(
        &mut self,
        connection: &Connection,
        edge_id: impl Into<SharedString>,
    ) {
        let edge_id = edge_id.into();
        if self.edges.iter().any(|edge| edge.id == edge_id) || !self.is_valid_connection(connection)
        {
            return;
        }
        let mut edge = FlowEdge::new(
            edge_id,
            connection.source.clone(),
            connection.target.clone(),
        );
        if let Some(ref sh) = connection.source_handle {
            edge.source_handle = Some(sh.clone());
        }
        if let Some(ref th) = connection.target_handle {
            edge.target_handle = Some(th.clone());
        }
        self.edges.push(edge);
    }

    /// Allocate an ID distinct from every current node and edge.
    pub fn unique_id(&self, prefix: &str) -> SharedString {
        loop {
            let suffix = self.next_id.get();
            self.next_id
                .set(suffix.checked_add(1).expect("graph ID space exhausted"));
            let id: SharedString = format!("{prefix}-{suffix}").into();
            if !self.nodes.iter().any(|node| node.id == id)
                && !self.edges.iter().any(|edge| edge.id == id)
            {
                return id;
            }
        }
    }

    /// Commit an already validated connection, preserving reconnect metadata.
    pub(crate) fn complete_connection(
        &mut self,
        connection: &Connection,
        replacing: Option<&EdgeId>,
        validator: Option<&dyn Fn(&Connection, &FlowState) -> bool>,
        on_connect: Option<&dyn Fn(&Connection, &EdgeId, &mut FlowState)>,
    ) -> bool {
        if !self.interactive
            || !self.nodes_connectable
            || !self.is_valid_reconnection(connection, replacing)
        {
            return false;
        }
        if let Some(id) = replacing {
            let Some(edge) = self.edges.iter().find(|edge| edge.id == *id) else {
                return false;
            };
            if edge.source == connection.source
                && edge.target == connection.target
                && edge.source_handle == connection.source_handle
                && edge.target_handle == connection.target_handle
            {
                return false;
            }
        }
        if validator.is_some_and(|validate| !validate(connection, self)) {
            return false;
        }
        if !self.gesture_recorded {
            self.push_undo();
        }
        let edge_id = match replacing {
            Some(id) => {
                let edge = self.get_edge_mut(id).unwrap();
                edge.source = connection.source.clone();
                edge.target = connection.target.clone();
                edge.source_handle = connection.source_handle.clone();
                edge.target_handle = connection.target_handle.clone();
                id.clone()
            }
            None => {
                let id = self.unique_id("edge");
                let mut edge = FlowEdge::new(
                    id.clone(),
                    connection.source.clone(),
                    connection.target.clone(),
                );
                edge.source_handle = connection.source_handle.clone();
                edge.target_handle = connection.target_handle.clone();
                self.edges.push(edge);
                id
            }
        };
        if let Some(callback) = on_connect {
            callback(connection, &edge_id, self);
        }
        true
    }

    /// Pick the first valid endpoint pair, respecting roles, connectability and capacity.
    pub fn connection_between(&self, source: &NodeId, target: &NodeId) -> Option<Connection> {
        let source_node = self.get_node(source)?;
        let target_node = self.get_node(target)?;
        let handles = |node: &FlowNode, role| -> Vec<Option<SharedString>> {
            if node.handles.is_empty() {
                return vec![None];
            }
            node.handles
                .iter()
                .filter(|handle| {
                    handle.is_connectable
                        && (self.connection_mode == ConnectionMode::Loose
                            || handle.handle_type == role)
                })
                .map(|handle| handle.id.clone())
                .collect()
        };
        for source_handle in handles(source_node, HandleType::Source) {
            for target_handle in handles(target_node, HandleType::Target) {
                let connection = Connection {
                    source: source.clone(),
                    target: target.clone(),
                    source_handle: source_handle.clone(),
                    target_handle,
                };
                if self.is_valid_connection(&connection) {
                    return Some(connection);
                }
            }
        }
        None
    }

    /// Look up a mutable reference to an edge by id.
    pub fn get_edge_mut(&mut self, id: &EdgeId) -> Option<&mut FlowEdge> {
        self.edges.iter_mut().find(|edge| edge.id == *id)
    }

    fn edit_edge(&mut self, id: &EdgeId, edit: impl FnOnce(&mut FlowEdge)) -> bool {
        let Some(edge) = self.get_edge_mut(id) else {
            return false;
        };
        edit(edge);
        true
    }

    /// Toggle marching-ant animation on an edge by id. Returns `true` if found.
    pub fn set_edge_animated(&mut self, id: &EdgeId, animated: bool) -> bool {
        self.edit_edge(id, |edge| edge.animated = animated)
    }

    /// Toggle animated pulse particle on an edge by id. Returns `true` if found.
    pub fn set_edge_particle(&mut self, id: &EdgeId, particle: bool) -> bool {
        self.edit_edge(id, |edge| edge.particle = particle)
    }

    /// Set the stroke color (or reset to theme default with `None`) on an edge by id.
    pub fn set_edge_color(&mut self, id: &EdgeId, color: Option<u32>) -> bool {
        self.edit_edge(id, |edge| edge.color = color)
    }

    /// Update the midpoint label of an edge by id.
    pub fn set_edge_label(&mut self, id: &EdgeId, label: Option<SharedString>) -> bool {
        self.edit_edge(id, |edge| edge.label = label)
    }

    /// Update both endpoint markers on an edge by id in one undo step.
    /// Returns false when interactive is disabled, the edge is missing, or the
    /// edge already has the requested markers.
    pub fn set_edge_markers(&mut self, id: &EdgeId, start: MarkerType, end: MarkerType) -> bool {
        if !self.interactive {
            return false;
        }
        let Some(edge) = self.edges.iter().find(|edge| edge.id == *id) else {
            return false;
        };
        if edge.marker_start == start && edge.marker_end == end {
            return false;
        }
        self.push_undo();
        if let Some(edge) = self.edges.iter_mut().find(|edge| edge.id == *id) {
            edge.marker_start = start;
            edge.marker_end = end;
        }
        true
    }

    /// Set the routing type of an edge by id in one undo step. Manual waypoints
    /// are preserved. Returns false when interactive is disabled, the edge is
    /// missing, or it already has the requested type.
    pub fn set_edge_type_for(&mut self, edge_id: &EdgeId, edge_type: EdgeType) -> bool {
        if !self.interactive {
            return false;
        }
        let Some(edge) = self.edges.iter().find(|edge| edge.id == *edge_id) else {
            return false;
        };
        if edge.edge_type == edge_type {
            return false;
        }
        self.push_undo();
        if let Some(edge) = self.edges.iter_mut().find(|edge| edge.id == *edge_id) {
            edge.edge_type = edge_type;
        }
        true
    }

    /// Flip the dashed rendering flag on an edge by id in one undo step.
    pub fn toggle_edge_dashed(&mut self, edge_id: &EdgeId) -> bool {
        if !self.interactive {
            return false;
        }
        if !self.edges.iter().any(|edge| edge.id == *edge_id) {
            return false;
        }
        self.push_undo();
        if let Some(edge) = self.edges.iter_mut().find(|edge| edge.id == *edge_id) {
            edge.dashed = !edge.dashed;
        }
        true
    }

    /// Reverse an edge's direction in one undo step, mirroring label positions,
    /// reversing waypoints, and clearing incompatible named handle references.
    pub fn reverse_edge(&mut self, edge_id: &EdgeId) -> bool {
        if !self.interactive {
            return false;
        }
        let Some(edge) = self.edges.iter().find(|edge| edge.id == *edge_id) else {
            return false;
        };
        let valid_handle = |node_id: &NodeId, handle: &Option<SharedString>, role: HandleType| {
            handle.as_ref().is_none_or(|id| {
                self.get_node(node_id).is_some_and(|node| {
                    node.handles.iter().any(|candidate| {
                        candidate.handle_type == role && candidate.id.as_ref() == Some(id)
                    })
                })
            })
        };
        let new_source_handle =
            if valid_handle(&edge.target, &edge.target_handle, HandleType::Source) {
                edge.target_handle.clone()
            } else {
                None
            };
        let new_target_handle =
            if valid_handle(&edge.source, &edge.source_handle, HandleType::Target) {
                edge.source_handle.clone()
            } else {
                None
            };

        self.push_undo();
        if let Some(edge) = self.edges.iter_mut().find(|edge| edge.id == *edge_id) {
            std::mem::swap(&mut edge.source, &mut edge.target);
            edge.source_handle = new_source_handle;
            edge.target_handle = new_target_handle;
            std::mem::swap(&mut edge.source_cardinality, &mut edge.target_cardinality);
            edge.waypoints.reverse();
            if let Some(placement) = edge.label_placement.as_mut() {
                placement.t = 1.0 - placement.t;
            }
            for label in &mut edge.extra_labels {
                label.t = 1.0 - label.t;
            }
        }
        true
    }

    /// Set or clear an endpoint cardinality label on a visible, selectable edge.
    pub fn set_edge_cardinality(
        &mut self,
        edge_id: &EdgeId,
        is_source: bool,
        value: Option<SharedString>,
    ) -> bool {
        if !self.interactive {
            return false;
        }
        let normalized = value.and_then(|value| {
            let trimmed = value.trim();
            (!trimmed.is_empty()).then(|| SharedString::from(trimmed))
        });
        if let Some(value) = &normalized
            && !is_valid_cardinality(value)
        {
            return false;
        }
        let Some(edge) = self.edges.iter().find(|edge| edge.id == *edge_id) else {
            return false;
        };
        if edge.hidden || !edge.selectable {
            return false;
        }
        let current = if is_source {
            edge.source_cardinality.as_ref()
        } else {
            edge.target_cardinality.as_ref()
        };
        if current == normalized.as_ref() {
            return false;
        }
        self.push_undo();
        if let Some(edge) = self.edges.iter_mut().find(|edge| edge.id == *edge_id) {
            if is_source {
                edge.source_cardinality = normalized;
            } else {
                edge.target_cardinality = normalized;
            }
        }
        true
    }

    /// Reassign an edge's source and target named handles in one undo step.
    pub fn set_edge_handles(
        &mut self,
        edge_id: &EdgeId,
        source_handle: Option<SharedString>,
        target_handle: Option<SharedString>,
    ) -> bool {
        if !self.interactive {
            return false;
        }
        let (source, target, changed) = {
            let Some(edge) = self.edges.iter().find(|edge| edge.id == *edge_id) else {
                return false;
            };
            if edge.hidden || !edge.selectable {
                return false;
            }
            let changed = edge.source_handle.as_ref() != source_handle.as_ref()
                || edge.target_handle.as_ref() != target_handle.as_ref();
            (edge.source.clone(), edge.target.clone(), changed)
        };
        let valid_handle = |node_id: &NodeId, handle: &Option<SharedString>| {
            handle.as_ref().is_none_or(|id| {
                self.get_node(node_id).is_some_and(|node| {
                    node.handles
                        .iter()
                        .any(|candidate| candidate.id.as_ref() == Some(id))
                })
            })
        };
        if !valid_handle(&source, &source_handle) || !valid_handle(&target, &target_handle) {
            return false;
        }
        let connection = Connection {
            source,
            target,
            source_handle: source_handle.clone(),
            target_handle: target_handle.clone(),
        };
        if !self.is_valid_reconnection(&connection, Some(edge_id)) || !changed {
            return false;
        }
        self.push_undo();
        if let Some(edge) = self.edges.iter_mut().find(|edge| edge.id == *edge_id) {
            edge.source_handle = source_handle;
            edge.target_handle = target_handle;
            if edge.source_handle.is_some() || edge.target_handle.is_some() {
                edge.floating = false;
            }
        }
        true
    }

    fn node_ports_editable(node: &FlowNode) -> bool {
        !node.locked
            && !node.hidden
            && !node.user_hidden
            && node.node_type.as_deref() != Some("Boundary")
            && node.stroke_points.is_empty()
    }

    /// Add a named port to an editable node, recording one undo step.
    pub fn add_node_port(
        &mut self,
        node_id: &NodeId,
        id: SharedString,
        handle_type: HandleType,
        position: HandlePosition,
    ) -> bool {
        if !self.interactive || !is_valid_handle_id(&id) {
            return false;
        }
        let Some(node) = self.get_node(node_id) else {
            return false;
        };
        if !Self::node_ports_editable(node) || node.handles.len() >= MAX_NODE_HANDLES {
            return false;
        }
        if node
            .handles
            .iter()
            .any(|handle| handle.handle_type == handle_type && handle.id.as_ref() == Some(&id))
        {
            return false;
        }
        self.push_undo();
        if let Some(node) = self.get_node_mut(node_id) {
            node.handles.push(HandleDef {
                id: Some(id),
                handle_type,
                position,
                is_connectable: true,
                max_connections: None,
                color: None,
            });
        }
        true
    }

    /// Rename a named port and cascade the new identifier to referencing edges.
    pub fn rename_node_port(
        &mut self,
        node_id: &NodeId,
        handle_type: HandleType,
        old_id: &str,
        new_id: SharedString,
    ) -> bool {
        if !self.interactive || !is_valid_handle_id(&new_id) || old_id == new_id.as_ref() {
            return false;
        }
        let Some(node) = self.get_node(node_id) else {
            return false;
        };
        if !Self::node_ports_editable(node) {
            return false;
        }
        let Some(index) = node.handles.iter().position(|handle| {
            handle.handle_type == handle_type && handle.id.as_deref() == Some(old_id)
        }) else {
            return false;
        };
        if node
            .handles
            .iter()
            .any(|handle| handle.handle_type == handle_type && handle.id.as_ref() == Some(&new_id))
        {
            return false;
        }
        self.push_undo();
        if let Some(node) = self.get_node_mut(node_id) {
            node.handles[index].id = Some(new_id.clone());
        }
        for edge in &mut self.edges {
            match handle_type {
                HandleType::Source => {
                    if edge.source == *node_id && edge.source_handle.as_deref() == Some(old_id) {
                        edge.source_handle = Some(new_id.clone());
                    }
                }
                HandleType::Target => {
                    if edge.target == *node_id && edge.target_handle.as_deref() == Some(old_id) {
                        edge.target_handle = Some(new_id.clone());
                    }
                }
            }
        }
        true
    }

    /// Move a named port to another side of its node in one undo step.
    pub fn move_node_port(
        &mut self,
        node_id: &NodeId,
        handle_type: HandleType,
        id: &str,
        position: HandlePosition,
    ) -> bool {
        if !self.interactive {
            return false;
        }
        let Some(node) = self.get_node(node_id) else {
            return false;
        };
        if !Self::node_ports_editable(node) {
            return false;
        }
        let Some(index) = node.handles.iter().position(|handle| {
            handle.handle_type == handle_type && handle.id.as_deref() == Some(id)
        }) else {
            return false;
        };
        if node.handles[index].position == position {
            return false;
        }
        self.push_undo();
        if let Some(node) = self.get_node_mut(node_id) {
            node.handles[index].position = position;
        }
        true
    }

    /// Remove a named port and detach any edge handles that referenced it.
    pub fn remove_node_port(
        &mut self,
        node_id: &NodeId,
        handle_type: HandleType,
        id: &str,
    ) -> bool {
        if !self.interactive {
            return false;
        }
        let Some(node) = self.get_node(node_id) else {
            return false;
        };
        if !Self::node_ports_editable(node) {
            return false;
        }
        if !node
            .handles
            .iter()
            .any(|handle| handle.handle_type == handle_type && handle.id.as_deref() == Some(id))
        {
            return false;
        }
        self.push_undo();
        if let Some(node) = self.get_node_mut(node_id) {
            node.handles.retain(|handle| {
                !(handle.handle_type == handle_type && handle.id.as_deref() == Some(id))
            });
        }
        for edge in &mut self.edges {
            match handle_type {
                HandleType::Source => {
                    if edge.source == *node_id && edge.source_handle.as_deref() == Some(id) {
                        edge.source_handle = None;
                    }
                }
                HandleType::Target => {
                    if edge.target == *node_id && edge.target_handle.as_deref() == Some(id) {
                        edge.target_handle = None;
                    }
                }
            }
        }
        true
    }

    /// Replace a node's handles, clearing any edge references to removed named ports.
    pub fn set_node_handles(&mut self, node_id: &NodeId, handles: Vec<HandleDef>) -> bool {
        if !self.interactive || handles.len() > MAX_NODE_HANDLES {
            return false;
        }
        let Some(node) = self.get_node(node_id) else {
            return false;
        };
        if !Self::node_ports_editable(node) {
            return false;
        }
        let mut seen: HashSet<(HandleType, SharedString)> = HashSet::new();
        for handle in &handles {
            if let Some(id) = handle.id.as_ref()
                && (!is_valid_handle_id(id) || !seen.insert((handle.handle_type, id.clone())))
            {
                return false;
            }
        }
        if node.handles == handles {
            return false;
        }
        let removed: HashSet<SharedString> = node
            .handles
            .iter()
            .filter_map(|handle| handle.id.clone())
            .filter(|id| !handles.iter().any(|new| new.id.as_ref() == Some(id)))
            .collect();
        self.push_undo();
        if let Some(node) = self.get_node_mut(node_id) {
            node.handles = handles;
        }
        for edge in &mut self.edges {
            if edge.source == *node_id
                && edge
                    .source_handle
                    .as_ref()
                    .is_some_and(|id| removed.contains(id))
            {
                edge.source_handle = None;
            }
            if edge.target == *node_id
                && edge
                    .target_handle
                    .as_ref()
                    .is_some_and(|id| removed.contains(id))
            {
                edge.target_handle = None;
            }
        }
        true
    }

    /// Pick a free position along an edge for a newly added extra label.
    pub fn next_edge_label_t(edge: &FlowEdge) -> f32 {
        let mut existing: Vec<f32> = Vec::new();
        if edge.label.is_some() {
            existing.push(edge.label_placement.map_or(0.5, |placement| placement.t));
        }
        existing.extend(edge.extra_labels.iter().map(|label| label.t));
        [0.22, 0.78, 0.36, 0.64, 0.5]
            .into_iter()
            .find(|slot| existing.iter().all(|t| (t - slot).abs() >= 0.10))
            .unwrap_or(0.5)
    }

    /// Add an additional positioned label to a connector, returning its generated id.
    pub fn add_edge_extra_label(
        &mut self,
        edge_id: &str,
        text: impl Into<SharedString>,
        t: f32,
    ) -> Option<SharedString> {
        if !self.interactive {
            return None;
        }
        let text = text.into();
        let edge = self.edges.iter().find(|edge| edge.id.as_ref() == edge_id)?;
        if edge.extra_labels.len() >= MAX_EDGE_EXTRA_LABELS {
            return None;
        }
        let mut index = 1usize;
        let id = loop {
            let candidate = format!("lbl-{index}");
            if !edge
                .extra_labels
                .iter()
                .any(|label| label.id.as_ref() == candidate)
            {
                break candidate;
            }
            index += 1;
        };
        self.push_undo();
        let id: SharedString = id.into();
        if let Some(edge) = self
            .edges
            .iter_mut()
            .find(|edge| edge.id.as_ref() == edge_id)
        {
            edge.extra_labels
                .push(EdgeLabel::new(id.clone(), text, t.clamp(0.05, 0.95)));
            Some(id)
        } else {
            None
        }
    }

    /// Update or clear the text of a connector label. Returns true when changed.
    pub fn set_edge_label_text(
        &mut self,
        edge_id: &str,
        target: &EdgeLabelTarget,
        text: Option<SharedString>,
    ) -> bool {
        if !self.interactive {
            return false;
        }
        let next = text.filter(|text| !text.trim().is_empty());
        let Some(edge) = self.edges.iter().find(|edge| edge.id.as_ref() == edge_id) else {
            return false;
        };
        let changed = match target {
            EdgeLabelTarget::Primary => {
                edge.label != next || (next.is_none() && edge.label_placement.is_some())
            }
            EdgeLabelTarget::Extra(id) => {
                let Some(extra) = edge.extra_labels.iter().find(|extra| extra.id == *id) else {
                    return false;
                };
                match &next {
                    Some(next) => extra.text != *next,
                    None => true,
                }
            }
        };
        if !changed {
            return false;
        }
        self.push_undo();
        if let Some(edge) = self
            .edges
            .iter_mut()
            .find(|edge| edge.id.as_ref() == edge_id)
        {
            match target {
                EdgeLabelTarget::Primary => {
                    edge.label = next;
                    if edge.label.is_none() {
                        edge.label_placement = None;
                    }
                }
                EdgeLabelTarget::Extra(id) => {
                    if let Some(next) = next {
                        if let Some(extra) =
                            edge.extra_labels.iter_mut().find(|extra| extra.id == *id)
                        {
                            extra.text = next;
                        }
                    } else {
                        edge.extra_labels.retain(|extra| extra.id != *id);
                    }
                }
            }
        }
        true
    }

    /// Update the persisted placement of a connector label. Returns true when changed.
    pub fn set_edge_label_placement(
        &mut self,
        edge_id: &str,
        target: &EdgeLabelTarget,
        placement: EdgeLabelPlacement,
    ) -> bool {
        if !self.interactive || !placement.is_valid() {
            return false;
        }
        let Some(edge) = self.edges.iter().find(|edge| edge.id.as_ref() == edge_id) else {
            return false;
        };
        let changed = match target {
            EdgeLabelTarget::Primary => edge.label_placement != Some(placement),
            EdgeLabelTarget::Extra(id) => {
                let Some(extra) = edge.extra_labels.iter().find(|extra| extra.id == *id) else {
                    return false;
                };
                extra.t != placement.t
                    || extra.offset_x != placement.offset_x
                    || extra.offset_y != placement.offset_y
            }
        };
        if !changed {
            return false;
        }
        self.push_undo();
        if let Some(edge) = self
            .edges
            .iter_mut()
            .find(|edge| edge.id.as_ref() == edge_id)
        {
            match target {
                EdgeLabelTarget::Primary => edge.label_placement = Some(placement),
                EdgeLabelTarget::Extra(id) => {
                    if let Some(extra) = edge.extra_labels.iter_mut().find(|extra| extra.id == *id)
                    {
                        extra.t = placement.t;
                        extra.offset_x = placement.offset_x;
                        extra.offset_y = placement.offset_y;
                    }
                }
            }
        }
        true
    }

    /// Nudge all selected draggable nodes (and their transitive Subflow
    /// descendants) by `(dx, dy)` in flow coordinates, recording an undo step.
    pub fn nudge_selected_nodes(&mut self, dx: f32, dy: f32) -> bool {
        if !self.interactive || !self.nodes_draggable || (dx == 0.0 && dy == 0.0) {
            return false;
        }
        let mut moving_ids: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|n| n.selected && !n.locked && n.draggable && !n.hidden)
            .map(|n| n.id.clone())
            .collect();
        if moving_ids.is_empty() {
            return false;
        }
        self.expand_subflow_children(&mut moving_ids, true);

        let changes: Vec<(NodeId, FlowPoint)> = moving_ids
            .into_iter()
            .filter_map(|id| {
                let node = self.get_node(&id)?;
                let position = self.clamp_node_position(node.position.x + dx, node.position.y + dy);
                (node.position != position).then_some((id, position))
            })
            .collect();
        if changes.is_empty() {
            return false;
        }
        self.push_undo();
        for (id, position) in changes {
            if let Some(node) = self.get_node_mut(&id) {
                node.position = position;
            }
        }
        true
    }

    /// Wrap visible selected siblings without changing their world coordinates.
    pub fn group_selected(&mut self, mut frame: FlowNode) -> bool {
        if !self.interactive || self.get_node(&frame.id).is_some() {
            return false;
        }
        let mut selected = self.nodes.iter().filter(|n| n.selected && !n.hidden);
        let Some(first) = selected.next() else {
            return false;
        };
        let parent = first.parent_id.clone();
        let (w, h) = first.dimensions();
        let (mut x, mut y) = (first.position.x, first.position.y);
        let (mut right, mut bottom) = (x + w, y + h);
        let mut z = first.z_index.min(0);
        let mut multiple = false;
        for node in selected {
            if node.parent_id != parent {
                return false;
            }
            multiple = true;
            let (w, h) = node.dimensions();
            x = x.min(node.position.x);
            y = y.min(node.position.y);
            right = right.max(node.position.x + w);
            bottom = bottom.max(node.position.y + h);
            z = z.min(node.z_index);
        }
        if !multiple {
            return false;
        }
        self.push_undo();
        let pad = f32::from(frame.frame_style.padding);
        let top = frame.frame_style.top_inset();
        frame.position = FlowPoint::new(x - pad, y - top);
        frame.width = Some(right - x + 2.0 * pad);
        frame.height = Some(bottom - y + top + pad);
        frame.parent_id = parent;
        frame.z_index = z.saturating_sub(1);
        frame.selected = true;
        for node in &mut self.nodes {
            if node.selected && !node.hidden {
                node.parent_id = Some(frame.id.clone());
            }
        }
        self.clear_selection();
        self.nodes.push(frame);
        self.rebuild_lookup();
        true
    }

    /// Remove a frame and return its direct children to the enclosing group.
    pub fn ungroup(&mut self, id: &NodeId) -> bool {
        let Some(group) = self.get_node(id) else {
            return false;
        };
        if !self.interactive
            || group.locked
            || !group.deletable
            || !self.nodes.iter().any(|n| n.parent_id.as_ref() == Some(id))
        {
            return false;
        }
        let parent = group.parent_id.clone();
        let was_collapsed = group.collapsed;
        self.push_undo();
        if was_collapsed {
            self.set_boundary_collapsed(id, false);
        }
        self.clear_selection();
        for node in &mut self.nodes {
            if node.parent_id.as_ref() == Some(id) {
                node.parent_id = parent.clone();
                node.selected = node.selectable && !node.hidden;
            }
        }
        self.remove_node_topology(id);
        self.clear_interactions();
        true
    }

    /// Snapshot selected nodes, their descendants and internal edges connecting
    /// them) into the internal clipboard. Returns the number of copied nodes.
    pub fn copy_selected(&mut self) -> usize {
        let mut copied_ids: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|n| n.selected && !n.hidden)
            .map(|n| n.id.clone())
            .collect();
        if copied_ids.is_empty() {
            self.clipboard_nodes.clear();
            self.clipboard_edges.clear();
            self.paste_count = 0;
            return 0;
        }
        self.expand_subflow_children(&mut copied_ids, false);
        let copied_nodes: Vec<_> = copied_ids
            .iter()
            .filter_map(|id| self.get_node(id).cloned())
            .collect();
        let copied_edges: Vec<FlowEdge> = self
            .edges
            .iter()
            .filter(|e| copied_ids.contains(&e.source) && copied_ids.contains(&e.target))
            .cloned()
            .collect();
        let count = copied_nodes.len();
        self.clipboard_nodes = copied_nodes;
        self.clipboard_edges = copied_edges;
        self.paste_count = 0;
        count
    }

    /// Paste the clipboard nodes and their internal edges offset from the
    /// originals, selecting the newly pasted nodes. Returns the pasted count.
    pub fn paste_clipboard(&mut self) -> usize {
        if !self.interactive || self.clipboard_nodes.is_empty() {
            return 0;
        }
        self.paste_count = self.paste_count.saturating_add(1);
        let offset = 36.0 * (self.paste_count as f32);

        self.push_undo();
        self.clear_selection();

        let mut id_map: HashMap<NodeId, NodeId> = HashMap::new();
        let mut new_nodes: Vec<FlowNode> = Vec::with_capacity(self.clipboard_nodes.len());

        for src in &self.clipboard_nodes {
            let mut suffix = self.paste_count;
            let mut candidate: NodeId = format!("{}-copy-{suffix}", src.id).into();
            while self.node_lookup.contains_key(&candidate)
                || id_map.values().any(|existing| *existing == candidate)
            {
                suffix = suffix.saturating_add(1);
                candidate = format!("{}-copy-{suffix}", src.id).into();
            }
            id_map.insert(src.id.clone(), candidate.clone());

            let mut cloned = src.clone();
            cloned.id = candidate;
            cloned.position.x += offset;
            cloned.position.y += offset;
            cloned.selected = true;
            cloned.dragging = false;
            if let Some(cid) = cloned.component_id.as_deref()
                && !self.components.iter().any(|def| def.id == cid)
            {
                cloned.component_id = None;
                cloned.component_overrides.clear();
            }
            new_nodes.push(cloned);
        }

        // Remap parent_id for pasted subflow children whose parent was also pasted.
        for node in &mut new_nodes {
            if let Some(ref pid) = node.parent_id {
                node.parent_id = id_map.get(pid).cloned();
            }
        }

        let pasted_count = new_nodes.len();
        self.nodes.extend(new_nodes);
        self.rebuild_lookup();

        for (idx, src_edge) in self.clipboard_edges.iter().enumerate() {
            let (Some(new_src), Some(new_dst)) =
                (id_map.get(&src_edge.source), id_map.get(&src_edge.target))
            else {
                continue;
            };
            let mut cloned_edge = src_edge.clone();
            cloned_edge.id =
                self.unique_id(&format!("{}-copy-{}-{idx}", src_edge.id, self.paste_count));
            cloned_edge.source = new_src.clone();
            cloned_edge.target = new_dst.clone();
            for waypoint in &mut cloned_edge.waypoints {
                waypoint.x += offset;
                waypoint.y += offset;
            }
            cloned_edge.selected = true;
            self.edges.push(cloned_edge);
        }

        let copied_constraints = self.layout_constraints.clone();
        for original in copied_constraints {
            if self.layout_constraints.len() >= MAX_LAYOUT_CONSTRAINTS {
                break;
            }
            let (Some(subject), Some(anchor)) =
                (id_map.get(&original.subject), id_map.get(&original.anchor))
            else {
                continue;
            };
            let mut cloned = original;
            cloned.id = self.unique_constraint_id();
            cloned.subject = subject.clone();
            cloned.anchor = anchor.clone();
            self.layout_constraints.push(cloned);
        }

        pasted_count
    }

    /// Duplicate the selected unlocked nodes (plus hidden descendants of selected
    /// collapsed boundaries) and their internal edges in one undo step, leaving the
    /// clipboard untouched. Returns the ids of the newly created nodes.
    pub fn duplicate_selected(&mut self) -> Vec<NodeId> {
        if !self.interactive {
            return Vec::new();
        }
        let mut ids: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|node| node.selected && !node.hidden && !node.locked)
            .map(|node| node.id.clone())
            .collect();
        if ids.is_empty() {
            return Vec::new();
        }

        let mut queue: Vec<NodeId> = ids
            .iter()
            .filter(|id| self.get_node(id).is_some_and(|node| node.collapsed))
            .cloned()
            .collect();
        while let Some(parent) = queue.pop() {
            for child in &self.nodes {
                if child.parent_id.as_ref() == Some(&parent)
                    && !child.locked
                    && !ids.contains(&child.id)
                {
                    ids.push(child.id.clone());
                    queue.push(child.id.clone());
                }
            }
        }

        let selected_nodes: Vec<FlowNode> = ids
            .iter()
            .filter_map(|id| self.get_node(id).cloned())
            .collect();
        if selected_nodes.is_empty() {
            return Vec::new();
        }
        let internal_edges: Vec<FlowEdge> = self
            .edges
            .iter()
            .filter(|edge| ids.contains(&edge.source) && ids.contains(&edge.target))
            .cloned()
            .collect();

        self.push_undo();
        self.clear_selection();

        let offset = 36.0_f32;
        let mut id_map: HashMap<NodeId, NodeId> = HashMap::new();
        let mut new_nodes: Vec<FlowNode> = Vec::with_capacity(selected_nodes.len());

        for src in &selected_nodes {
            let mut suffix = 1usize;
            let mut candidate: NodeId = format!("{}-copy-{suffix}", src.id).into();
            while self.node_lookup.contains_key(&candidate)
                || id_map.values().any(|existing| *existing == candidate)
            {
                suffix = suffix.saturating_add(1);
                candidate = format!("{}-copy-{suffix}", src.id).into();
            }
            id_map.insert(src.id.clone(), candidate.clone());

            let mut cloned = src.clone();
            cloned.id = candidate;
            cloned.position.x += offset;
            cloned.position.y += offset;
            cloned.selected = true;
            cloned.dragging = false;
            if let Some(cid) = cloned.component_id.as_deref()
                && !self.components.iter().any(|def| def.id == cid)
            {
                cloned.component_id = None;
                cloned.component_overrides.clear();
            }
            new_nodes.push(cloned);
        }

        for node in &mut new_nodes {
            if node.parent_id.is_some() {
                node.parent_id = node
                    .parent_id
                    .as_ref()
                    .and_then(|pid| id_map.get(pid).cloned());
            }
        }

        let new_ids: Vec<NodeId> = ids
            .iter()
            .filter_map(|id| id_map.get(id).cloned())
            .collect();
        self.nodes.extend(new_nodes);
        self.rebuild_lookup();

        for (idx, src_edge) in internal_edges.iter().enumerate() {
            let (Some(new_src), Some(new_dst)) =
                (id_map.get(&src_edge.source), id_map.get(&src_edge.target))
            else {
                continue;
            };
            let mut cloned_edge = src_edge.clone();
            cloned_edge.id = self.unique_id(&format!("{}-copy-{idx}", src_edge.id));
            cloned_edge.source = new_src.clone();
            cloned_edge.target = new_dst.clone();
            for waypoint in &mut cloned_edge.waypoints {
                waypoint.x += offset;
                waypoint.y += offset;
            }
            cloned_edge.selected = true;
            self.edges.push(cloned_edge);
        }

        let copied_constraints = self.layout_constraints.clone();
        for original in copied_constraints {
            if self.layout_constraints.len() >= MAX_LAYOUT_CONSTRAINTS {
                break;
            }
            let (Some(subject), Some(anchor)) =
                (id_map.get(&original.subject), id_map.get(&original.anchor))
            else {
                continue;
            };
            let mut cloned = original;
            cloned.id = self.unique_constraint_id();
            cloned.subject = subject.clone();
            cloned.anchor = anchor.clone();
            self.layout_constraints.push(cloned);
        }

        self.rebuild_lookup();
        self.sync_boundary_collapse();
        self.sync_component_overrides();
        new_ids
    }

    /// Compute smart alignment snap offsets and helper lines for a dragged node
    /// against all other visible foreground nodes within `threshold` flow pixels.
    pub fn compute_helper_snap(
        &self,
        dragged_ids: &[NodeId],
        primary_id: &NodeId,
        proposed_x: f32,
        proposed_y: f32,
        threshold: f32,
    ) -> (f32, f32, HelperLines) {
        let Some(primary) = self.get_node(primary_id) else {
            return (proposed_x, proposed_y, HelperLines::default());
        };
        let (pw, ph) = primary.dimensions_or(150.0, 54.0);
        let others: Vec<_> = self
            .nodes
            .iter()
            .filter(|node| !node.hidden && node.z_index >= 0 && !dragged_ids.contains(&node.id))
            .collect();

        let snap_axis = |proposed: f32,
                         size: f32,
                         previous: Option<f32>,
                         extract: fn(&FlowNode) -> (f32, f32)| {
            let mut best_dist = f32::INFINITY;
            let mut snapped = proposed;
            let mut guide = None;
            let mut retained_hit = false;
            for other in &others {
                let (o_pos, o_size) = extract(other);
                for frac in [0.0, 0.5, 1.0] {
                    let o_edge = o_pos + o_size * frac;
                    let dist = (proposed + size * frac - o_edge).abs();
                    let retained = previous == Some(o_edge);
                    let radius = threshold * if retained { 1.5 } else { 1.0 };
                    if dist <= radius
                        && ((retained && !retained_hit)
                            || (retained == retained_hit && dist < best_dist))
                    {
                        best_dist = dist;
                        snapped = o_edge - size * frac;
                        guide = Some(o_edge);
                        retained_hit = retained;
                    }
                }
            }
            (best_dist, snapped, guide, retained_hit)
        };

        let (best_dx, mut snap_x, mut guide_x, retained_x) =
            snap_axis(proposed_x, pw, self.helper_lines.vertical, |n| {
                (n.position.x, n.dimensions_or(150.0, 54.0).0)
            });
        let (best_dy, mut snap_y, mut guide_y, retained_y) =
            snap_axis(proposed_y, ph, self.helper_lines.horizontal, |n| {
                (n.position.y, n.dimensions_or(150.0, 54.0).1)
            });

        let mut spacing = [None; 4];
        for horizontal in [true, false] {
            let (p, size, cross, cross_size, index) = if horizontal {
                (proposed_x, pw, proposed_y, ph, 0)
            } else {
                (proposed_y, ph, proposed_x, pw, 2)
            };
            let mut before: Option<f32> = None;
            let mut after: Option<f32> = None;
            for node in &others {
                let (w, h) = node.dimensions();
                let (start, end, c, cs) = if horizontal {
                    (node.position.x, node.position.x + w, node.position.y, h)
                } else {
                    (node.position.y, node.position.y + h, node.position.x, w)
                };
                if c >= cross + cross_size || c + cs <= cross {
                    continue;
                }
                if end <= p && before.is_none_or(|old| end > old) {
                    before = Some(end);
                }
                if start >= p + size && after.is_none_or(|old| start < old) {
                    after = Some(start);
                }
            }
            let (Some(before), Some(after)) = (before, after) else {
                continue;
            };
            let target = (before + after - size) * 0.5;
            let distance = (target - p).abs();
            let retained = self.helper_lines.spacing[index].is_some();
            let radius = threshold * if retained { 1.5 } else { 1.0 };
            let best = if horizontal { best_dx } else { best_dy };
            if (horizontal && retained_x) || (!horizontal && retained_y) {
                continue;
            }
            if distance > radius || distance > best {
                continue;
            }
            let cross = cross + cross_size * 0.5;
            let point = |along| {
                if horizontal {
                    FlowPoint::new(along, cross)
                } else {
                    FlowPoint::new(cross, along)
                }
            };
            let gap = target - before;
            spacing[index] = Some(SpacingGuide {
                start: point(before),
                end: point(target),
                gap,
            });
            spacing[index + 1] = Some(SpacingGuide {
                start: point(target + size),
                end: point(after),
                gap,
            });
            if horizontal {
                snap_x = target;
                guide_x = None;
            } else {
                snap_y = target;
                guide_y = None;
            }
        }
        (
            snap_x,
            snap_y,
            HelperLines {
                horizontal: guide_y,
                vertical: guide_x,
                spacing,
            },
        )
    }

    /// Returns true if `node_id` currently has its downstream subtree collapsed.
    pub fn is_node_collapsed(&self, node_id: &NodeId) -> bool {
        self.collapsed_nodes.contains(node_id)
    }

    /// Count all unique downstream descendants reachable from `root_id` via outgoing edges.
    pub fn descendant_count(&self, root_id: &NodeId) -> usize {
        self.collect_descendants(root_id).len()
    }

    fn collect_descendants(&self, root_id: &NodeId) -> Vec<NodeId> {
        let mut visited: Vec<NodeId> = Vec::new();
        let mut stack: Vec<NodeId> = vec![root_id.clone()];
        while let Some(curr) = stack.pop() {
            for edge in &self.edges {
                if edge.source == curr && edge.target != *root_id && !visited.contains(&edge.target)
                {
                    visited.push(edge.target.clone());
                    stack.push(edge.target.clone());
                }
            }
        }
        visited
    }

    /// Whether `id` is a boundary container: either explicitly typed as a
    /// Boundary or acting as the parent of at least one other node.
    pub fn is_boundary_container(&self, id: &str) -> bool {
        let Some(node) = self.get_node(&id.into()) else {
            return false;
        };
        node.node_type.as_deref() == Some("Boundary")
            || self
                .nodes
                .iter()
                .any(|other| other.id.as_str() != id && other.parent_id.as_deref() == Some(id))
    }

    /// Resolve a node through its outermost collapsed, visible boundary ancestor.
    pub fn resolved_endpoint_id(&self, node_id: &str) -> Option<NodeId> {
        let node = self.get_node(&node_id.into())?;
        let mut outermost_collapsed: Option<NodeId> = None;
        let mut cursor = node.parent_id.clone();
        let mut steps = 0;
        while let Some(parent_id) = cursor {
            if steps >= 32 {
                break;
            }
            steps += 1;
            let Some(ancestor) = self.get_node(&parent_id) else {
                break;
            };
            if ancestor.collapsed && !ancestor.hidden {
                outermost_collapsed = Some(ancestor.id.clone());
            }
            cursor = ancestor.parent_id.clone();
        }
        if outermost_collapsed.is_some() {
            return outermost_collapsed;
        }
        (!node.hidden).then(|| node.id.clone())
    }

    /// Resolve highlighted hidden endpoints and internal edges to their
    /// outermost collapsed boundary proxies for rendering.
    pub(crate) fn search_proxy_nodes(&self) -> (HashSet<NodeId>, Option<NodeId>) {
        let highlight = &self.search_highlight;
        if !highlight.is_active() {
            return (HashSet::new(), None);
        }
        let mut proxy_matches: HashSet<NodeId> = HashSet::new();
        let mut proxy_active: Option<NodeId> = None;
        for id in &highlight.nodes {
            if let Some(proxy) = self.resolved_endpoint_id(id.as_str())
                && proxy != *id
            {
                proxy_matches.insert(proxy);
            }
        }
        if let Some(id) = &highlight.active_node
            && let Some(proxy) = self.resolved_endpoint_id(id.as_str())
            && proxy != *id
        {
            proxy_matches.insert(proxy.clone());
            proxy_active = Some(proxy);
        }
        for eid in &highlight.edges {
            if let Some(edge) = self.edges.iter().find(|edge| edge.id == *eid)
                && edge.hidden
                && let Some(proxy) = self.resolved_endpoint_id(edge.source.as_str())
            {
                proxy_matches.insert(proxy);
            }
        }
        if let Some(eid) = &highlight.active_edge
            && let Some(edge) = self.edges.iter().find(|edge| edge.id == *eid)
            && edge.hidden
            && let Some(proxy) = self.resolved_endpoint_id(edge.source.as_str())
        {
            proxy_matches.insert(proxy.clone());
            proxy_active = Some(proxy);
        }
        (proxy_matches, proxy_active)
    }

    /// Whether an edge now connects a collapsed boundary proxy to another
    /// resolved endpoint rather than its raw endpoints.
    pub fn is_edge_proxied(&self, edge: &FlowEdge) -> bool {
        if edge.hidden || edge.temporary {
            return false;
        }
        let (Some(s), Some(t)) = (
            self.resolved_endpoint_id(&edge.source),
            self.resolved_endpoint_id(&edge.target),
        ) else {
            return false;
        };
        s != t && (s != edge.source || t != edge.target)
    }

    /// Count non-boundary descendants beneath a boundary, including hidden ones.
    pub fn boundary_descendant_count(&self, boundary_id: &str) -> usize {
        self.nodes
            .iter()
            .filter(|node| {
                node.id.as_str() != boundary_id
                    && node.node_type.as_deref() != Some("Boundary")
                    && self.has_ancestor(node, boundary_id)
            })
            .count()
    }

    fn has_ancestor(&self, node: &FlowNode, ancestor_id: &str) -> bool {
        let mut cursor = node.parent_id.clone();
        let mut steps = 0;
        while let Some(parent_id) = cursor {
            if steps >= 32 {
                break;
            }
            steps += 1;
            if parent_id.as_str() == ancestor_id {
                return true;
            }
            cursor = self
                .get_node(&parent_id)
                .and_then(|ancestor| ancestor.parent_id.clone());
        }
        false
    }

    /// Count proxied edges currently touching a collapsed boundary.
    pub fn boundary_proxy_edge_count(&self, boundary_id: &str) -> usize {
        self.edges
            .iter()
            .filter(|edge| {
                !edge.hidden
                    && !edge.temporary
                    && self.is_edge_proxied(edge)
                    && (self.resolved_endpoint_id(&edge.source).as_deref() == Some(boundary_id)
                        || self.resolved_endpoint_id(&edge.target).as_deref() == Some(boundary_id))
            })
            .count()
    }

    /// Whether any strictly enclosing parent of `node_id` is collapsed.
    pub fn has_collapsed_boundary_ancestor(&self, node_id: &str) -> bool {
        let Some(node) = self.get_node(&node_id.into()) else {
            return false;
        };
        let mut cursor = node.parent_id.clone();
        let mut steps = 0;
        while let Some(parent_id) = cursor {
            if steps >= 32 {
                break;
            }
            steps += 1;
            let Some(ancestor) = self.get_node(&parent_id) else {
                break;
            };
            if ancestor.collapsed {
                return true;
            }
            cursor = ancestor.parent_id.clone();
        }
        false
    }

    /// Collapsed ancestors of a node, ordered outermost-first.
    pub fn collapsed_boundary_ancestors(&self, node_id: &str) -> Vec<NodeId> {
        let Some(node) = self.get_node(&node_id.into()) else {
            return Vec::new();
        };
        let mut ancestors: Vec<NodeId> = Vec::new();
        let mut seen: HashSet<NodeId> = HashSet::new();
        seen.insert(node.id.clone());
        let mut cursor = node.parent_id.clone();
        let mut steps = 0;
        while let Some(parent_id) = cursor {
            if steps >= 32 || !seen.insert(parent_id.clone()) {
                break;
            }
            steps += 1;
            let Some(ancestor) = self.get_node(&parent_id) else {
                break;
            };
            if ancestor.collapsed {
                ancestors.push(ancestor.id.clone());
            }
            cursor = ancestor.parent_id.clone();
        }
        ancestors.reverse();
        ancestors
    }

    /// Expand every collapsed ancestor of a node as a single undoable edit.
    pub fn expand_collapsed_ancestors(&mut self, node_id: &str) -> bool {
        if !self.interactive {
            return false;
        }
        let ancestors = self.collapsed_boundary_ancestors(node_id);
        if ancestors.is_empty() {
            return false;
        }
        self.push_undo();
        for ancestor in ancestors {
            self.set_boundary_collapsed(ancestor.as_str(), false);
        }
        true
    }

    fn has_user_hidden_ancestor(&self, node_id: &str) -> bool {
        let Some(node) = self.get_node(&node_id.into()) else {
            return false;
        };
        let mut cursor = node.parent_id.clone();
        let mut seen: HashSet<NodeId> = HashSet::new();
        seen.insert(node.id.clone());
        let mut steps = 0;
        while let Some(parent_id) = cursor {
            if steps >= 32 || !seen.insert(parent_id.clone()) {
                break;
            }
            steps += 1;
            let Some(ancestor) = self.get_node(&parent_id) else {
                break;
            };
            if ancestor.user_hidden {
                return true;
            }
            cursor = ancestor.parent_id.clone();
        }
        false
    }

    fn prune_isolated_layer(&mut self) {
        let Some(id) = self.isolated_layer.clone() else {
            return;
        };
        if !self.get_node(&id).is_some_and(|node| !node.hidden) {
            self.isolated_layer = None;
        }
    }

    /// Recompute node and edge visibility from collapsed boundaries and manual layer hiding.
    pub fn sync_boundary_collapse(&mut self) {
        if !self
            .nodes
            .iter()
            .any(|node| node.collapsed || node.parent_id.is_some() || node.user_hidden)
            && !self.edges.iter().any(|edge| edge.hidden)
            && self.isolated_layer.is_none()
        {
            return;
        }
        let hidden_by_user: HashSet<NodeId> = self
            .nodes
            .iter()
            .filter(|node| node.user_hidden || self.has_user_hidden_ancestor(node.id.as_str()))
            .map(|node| node.id.clone())
            .collect();
        let hidden_by_boundary: HashSet<NodeId> = self
            .nodes
            .iter()
            .filter(|node| self.has_collapsed_boundary_ancestor(node.id.as_str()))
            .map(|node| node.id.clone())
            .collect();
        let mindmap_controlled: HashSet<NodeId> =
            self.collapse_node_visibility.keys().cloned().collect();
        for node in &mut self.nodes {
            if mindmap_controlled.contains(&node.id) {
                continue;
            }
            if hidden_by_user.contains(&node.id) || hidden_by_boundary.contains(&node.id) {
                node.hidden = true;
                node.selected = false;
            } else if node.parent_id.is_some() {
                node.hidden = false;
            }
        }
        let layer_related: HashSet<NodeId> = self
            .nodes
            .iter()
            .filter(|node| {
                node.parent_id.is_some()
                    || node.collapsed
                    || hidden_by_boundary.contains(&node.id)
                    || hidden_by_user.contains(&node.id)
            })
            .map(|node| node.id.clone())
            .collect();
        let mut next_edge_hidden: Vec<Option<bool>> = Vec::with_capacity(self.edges.len());
        for edge in &self.edges {
            let related =
                layer_related.contains(&edge.source) || layer_related.contains(&edge.target);
            let mindmap_edge = self.collapse_edge_visibility.contains_key(&edge.id);
            let src = self.resolved_endpoint_id(&edge.source);
            let tgt = self.resolved_endpoint_id(&edge.target);
            if mindmap_edge {
                if !related {
                    next_edge_hidden.push(None);
                    continue;
                }
                if src.is_some()
                    && src == tgt
                    && (hidden_by_boundary.contains(&edge.source)
                        || hidden_by_boundary.contains(&edge.target)
                        || hidden_by_user.contains(&edge.source)
                        || hidden_by_user.contains(&edge.target))
                {
                    next_edge_hidden.push(Some(true));
                } else if let (Some(src), Some(tgt)) = (&src, &tgt)
                    && src != tgt
                {
                    let mindmap_hidden = self
                        .collapse_edge_visibility
                        .get(&edge.id)
                        .copied()
                        .unwrap_or(false);
                    next_edge_hidden.push(Some(mindmap_hidden));
                } else {
                    next_edge_hidden.push(None);
                }
                continue;
            }
            match (src, tgt) {
                (Some(src), Some(tgt)) if src != tgt => {
                    if related || edge.hidden {
                        next_edge_hidden.push(Some(false));
                    } else {
                        next_edge_hidden.push(None);
                    }
                }
                _ => next_edge_hidden.push(Some(true)),
            }
        }
        for (edge, hidden) in self.edges.iter_mut().zip(next_edge_hidden) {
            if let Some(hidden) = hidden {
                edge.hidden = hidden;
                if hidden {
                    edge.selected = false;
                }
            }
        }
        self.prune_isolated_layer();
    }

    /// Set whether a layer is explicitly hidden independently of boundary collapse.
    pub fn set_node_user_hidden(&mut self, node_id: &str, hidden: bool) -> bool {
        if !self.interactive {
            return false;
        }
        let id: NodeId = node_id.into();
        let Some(index) = self.node_index(&id) else {
            return false;
        };
        if self.nodes[index].user_hidden == hidden {
            return false;
        }
        self.push_undo();
        let node = &mut self.nodes[index];
        node.user_hidden = hidden;
        node.hidden = hidden;
        if hidden {
            node.selected = false;
        }
        self.sync_boundary_collapse();
        true
    }

    /// Toggle whether a layer is explicitly hidden.
    pub fn toggle_node_user_hidden(&mut self, node_id: &str) -> bool {
        let id: NodeId = node_id.into();
        let Some(node) = self.get_node(&id) else {
            return false;
        };
        let next = !node.user_hidden;
        self.set_node_user_hidden(node_id, next)
    }

    /// Set whether a layer is locked against dragging, resizing, editing, and deletion.
    pub fn set_node_locked(&mut self, node_id: &str, locked: bool) -> bool {
        if !self.interactive {
            return false;
        }
        let id: NodeId = node_id.into();
        let Some(index) = self.node_index(&id) else {
            return false;
        };
        if self.nodes[index].locked == locked {
            return false;
        }
        self.push_undo();
        self.nodes[index].locked = locked;
        true
    }

    /// Toggle whether a layer is locked.
    pub fn toggle_node_locked(&mut self, node_id: &str) -> bool {
        let id: NodeId = node_id.into();
        let Some(node) = self.get_node(&id) else {
            return false;
        };
        let next = !node.locked;
        self.set_node_locked(node_id, next)
    }

    /// Set whether a node stays fixed during layout runs while remaining manually editable.
    pub fn set_node_pinned(&mut self, node_id: &str, pinned: bool) -> bool {
        if !self.interactive {
            return false;
        }
        let id: NodeId = node_id.into();
        let Some(index) = self.node_index(&id) else {
            return false;
        };
        if self.nodes[index].locked || self.nodes[index].pinned == pinned {
            return false;
        }
        self.push_undo();
        self.nodes[index].pinned = pinned;
        true
    }

    /// Set the optional target page for drill-down navigation on a node.
    /// Trims the page ID; blank values clear the link.
    pub fn set_node_link_page(&mut self, id: &NodeId, page_id: Option<SharedString>) -> bool {
        if !self.interactive {
            return false;
        }
        let next = match page_id {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else if is_valid_page_id(trimmed) {
                    Some(SharedString::from(trimmed))
                } else {
                    return false;
                }
            }
            None => None,
        };
        let Some(index) = self.node_index(id) else {
            return false;
        };
        let node = &self.nodes[index];
        if node.locked
            || node.hidden
            || node.user_hidden
            || !node.stroke_points.is_empty()
            || node.link_page == next
        {
            return false;
        }
        self.push_undo();
        self.nodes[index].link_page = next;
        true
    }

    /// Find a reusable component master by ID.
    pub fn component(&self, id: &str) -> Option<&ComponentDef> {
        self.components.iter().find(|component| component.id == id)
    }

    /// Count nodes that are instances of `component_id`.
    pub fn component_instance_count(&self, component_id: &str) -> usize {
        self.nodes
            .iter()
            .filter(|node| node.component_id.as_deref() == Some(component_id))
            .count()
    }

    /// Replace the document's component masters without recording undo history.
    pub fn set_components(&mut self, components: Vec<ComponentDef>) {
        self.components = components;
    }

    /// Recompute each node's override flags from its current appearance relative
    /// to its component master, detaching references to missing components.
    pub fn sync_component_overrides(&mut self) {
        let components = &self.components;
        for node in &mut self.nodes {
            let Some(component_id) = node.component_id.as_deref() else {
                node.component_overrides.clear();
                continue;
            };
            if let Some(def) = components.iter().find(|def| def.id == component_id) {
                node.component_overrides = def.compute_overrides(node);
            } else {
                node.component_id = None;
                node.component_overrides.clear();
            }
        }
    }

    fn next_component_id(&self) -> String {
        let mut suffix = 1usize;
        loop {
            let candidate = format!("comp-{suffix}");
            if !self.components.iter().any(|def| def.id == candidate) {
                return candidate;
            }
            suffix = suffix.saturating_add(1);
        }
    }

    fn next_instance_id(&self, component_id: &str) -> NodeId {
        let mut suffix = 1usize;
        loop {
            let candidate: NodeId = format!("{component_id}-inst-{suffix}").into();
            if !self.node_lookup.contains_key(&candidate)
                && !self.nodes.iter().any(|node| node.id == candidate)
            {
                return candidate;
            }
            suffix = suffix.saturating_add(1);
        }
    }

    /// Create a reusable component master from an existing node.
    pub fn create_component_from_node(
        &mut self,
        node_id: &NodeId,
        name: Option<&str>,
    ) -> Option<String> {
        if !self.interactive || self.components.len() >= MAX_COMPONENTS {
            return None;
        }
        let node = self.get_node(node_id)?.clone();
        if !node.can_be_component() || node.component_id.is_some() {
            return None;
        }
        let final_name = component_name_for_node(&node, name);
        if !is_valid_component_name(&final_name) {
            return None;
        }
        let component_id = self.next_component_id();
        let def = ComponentDef::from_node(component_id.clone(), final_name, &node);
        if !def.is_valid() {
            return None;
        }
        self.push_undo();
        self.components.push(def);
        if let Some(index) = self.node_index(node_id) {
            self.nodes[index].component_id = Some(component_id.clone().into());
            self.nodes[index].component_overrides.clear();
        }
        Some(component_id)
    }

    /// Insert a new selected instance of `component_id` at `position`.
    pub fn instantiate_component(
        &mut self,
        component_id: &str,
        position: FlowPoint,
    ) -> Option<NodeId> {
        if !self.interactive {
            return None;
        }
        let def = self.component(component_id)?.clone();
        let node_id = self.next_instance_id(component_id);
        let is_boundary = def.node_type.as_deref() == Some("Boundary");
        let z_index = if is_boundary {
            -1
        } else {
            let max_foreground_z = self
                .nodes
                .iter()
                .filter(|node| node.z_index >= 0)
                .map(|node| node.z_index)
                .max()
                .unwrap_or(0);
            max_foreground_z.saturating_add(1).max(1)
        };
        let mut node = FlowNode::new(node_id.clone(), position.x, position.y);
        node.node_type = def.node_type.clone();
        node.shape = def.shape;
        node.label = def.label.clone();
        node.fill_color = def.fill_color;
        node.stroke_color = def.stroke_color;
        node.shape_style = def.shape_style;
        node.text_style = def.text_style;
        node.frame_style = def.frame_style;
        node.semantic_role = def.semantic_role;
        node.handles = def.handles.clone();
        node.width = Some(def.width);
        node.height = Some(def.height);
        node.component_id = Some(def.id.clone().into());
        node.component_overrides = ComponentOverrides::default();
        node.connectable = def.node_type.as_deref() != Some("Boundary")
            && def.node_type.as_deref() != Some("text");
        node.z_index = z_index;
        node.selected = true;
        self.push_undo();
        self.clear_selection();
        node.selected = true;
        self.nodes.push(node);
        self.rebuild_lookup();
        Some(node_id)
    }

    /// Promote an instance's current appearance to its component master and
    /// propagate non-overridden fields to sibling instances in one undo step.
    pub fn push_instance_to_component(&mut self, node_id: &NodeId) -> usize {
        if !self.interactive {
            return 0;
        }
        let Some(index) = self.node_index(node_id) else {
            return 0;
        };
        if !self.nodes[index].can_be_component() {
            return 0;
        }
        let Some(component_id) = self.nodes[index].component_id.clone() else {
            return 0;
        };
        let Some(component_index) = self
            .components
            .iter()
            .position(|def| def.id == component_id.as_ref())
        else {
            return 0;
        };
        self.sync_component_overrides();
        let old_def = self.components[component_index].clone();
        if old_def.compute_overrides(&self.nodes[index]).is_empty()
            && old_def.semantic_role == self.nodes[index].semantic_role
        {
            return 0;
        }
        let updated =
            ComponentDef::from_node(old_def.id.clone(), old_def.name.clone(), &self.nodes[index]);
        self.push_undo();
        self.components[component_index] = updated.clone();
        if let Some(index) = self.node_index(node_id) {
            self.nodes[index].component_overrides.clear();
        }
        let mut synced = 1usize;
        for node in &mut self.nodes {
            if node.id == *node_id
                || node.component_id.as_deref() != Some(component_id.as_ref())
                || node.locked
            {
                continue;
            }
            updated.apply_to_node(node, node.component_overrides);
            node.component_overrides = updated.compute_overrides(node);
            synced += 1;
        }
        synced
    }

    /// Restore a component instance to its master's values in one undo step.
    pub fn reset_instance_overrides(&mut self, node_id: &NodeId) -> bool {
        if !self.interactive {
            return false;
        }
        let Some(index) = self.node_index(node_id) else {
            return false;
        };
        if self.nodes[index].locked {
            return false;
        }
        let Some(component_id) = self.nodes[index].component_id.clone() else {
            return false;
        };
        let Some(def) = self.component(component_id.as_ref()).cloned() else {
            return false;
        };
        let overrides = def.compute_overrides(&self.nodes[index]);
        if overrides.is_empty()
            && self.nodes[index].component_overrides.is_empty()
            && self.nodes[index].semantic_role == def.semantic_role
        {
            return false;
        }
        self.push_undo();
        let Some(index) = self.node_index(node_id) else {
            return false;
        };
        def.apply_to_node(&mut self.nodes[index], ComponentOverrides::default());
        self.nodes[index].component_overrides.clear();
        true
    }

    /// Detach an instance from its component while preserving its current look.
    pub fn detach_component_instance(&mut self, node_id: &NodeId) -> bool {
        if !self.interactive {
            return false;
        }
        let Some(index) = self.node_index(node_id) else {
            return false;
        };
        if self.nodes[index].locked || self.nodes[index].component_id.is_none() {
            return false;
        }
        self.push_undo();
        if let Some(index) = self.node_index(node_id) {
            self.nodes[index].component_id = None;
            self.nodes[index].component_overrides.clear();
        }
        true
    }

    /// Rename a component master in one undo step.
    pub fn rename_component(&mut self, component_id: &str, name: &str) -> bool {
        if !self.interactive {
            return false;
        }
        let trimmed = name.trim();
        if !is_valid_component_name(trimmed) {
            return false;
        }
        let Some(index) = self
            .components
            .iter()
            .position(|def| def.id == component_id)
        else {
            return false;
        };
        if self.components[index].name == trimmed {
            return false;
        }
        self.push_undo();
        self.components[index].name = trimmed.to_string();
        true
    }

    /// Delete a component master and detach all of its instances in one undo step.
    pub fn delete_component(&mut self, component_id: &str) -> bool {
        if !self.interactive {
            return false;
        }
        let Some(index) = self
            .components
            .iter()
            .position(|def| def.id == component_id)
        else {
            return false;
        };
        self.push_undo();
        self.components.remove(index);
        for node in &mut self.nodes {
            if node.component_id.as_deref() == Some(component_id) {
                node.component_id = None;
                node.component_overrides.clear();
            }
        }
        true
    }

    /// Set a node's typography overrides as one undoable edit.
    pub fn set_node_text_style(&mut self, id: &str, style: TextStyle) -> bool {
        if !self.interactive {
            return false;
        }
        let id: NodeId = id.into();
        let Some(index) = self.node_index(&id) else {
            return false;
        };
        let node = &self.nodes[index];
        if !can_edit_text_style(node) || node.text_style == style {
            return false;
        }
        self.push_undo();
        self.nodes[index].text_style = style;
        self.sync_component_overrides();
        true
    }

    /// Apply typography overrides to every matching editable node in one undo step.
    pub fn set_nodes_text_style(&mut self, ids: &[NodeId], style: TextStyle) -> bool {
        if !self.interactive {
            return false;
        }
        let targets: Vec<usize> = ids
            .iter()
            .filter_map(|id| self.node_index(id))
            .filter(|&index| {
                let node = &self.nodes[index];
                can_edit_text_style(node) && node.text_style != style
            })
            .collect();
        if targets.is_empty() {
            return false;
        }
        self.push_undo();
        for index in targets {
            self.nodes[index].text_style = style;
        }
        self.sync_component_overrides();
        true
    }

    /// Assign or clear a node's semantic role as one undoable edit.
    pub fn set_node_semantic_role(&mut self, id: &NodeId, role: Option<SemanticRole>) -> bool {
        if !self.interactive {
            return false;
        }
        let Some(index) = self.node_index(id) else {
            return false;
        };
        let node = &self.nodes[index];
        if !node.can_be_component() || node.semantic_role == role {
            return false;
        }
        self.push_undo();
        self.nodes[index].semantic_role = role;
        true
    }

    /// Assign or clear a semantic role on every eligible node in one undo step.
    pub fn set_nodes_semantic_role(&mut self, ids: &[NodeId], role: Option<SemanticRole>) -> bool {
        if !self.interactive {
            return false;
        }
        let targets: Vec<usize> = ids
            .iter()
            .filter_map(|id| self.node_index(id))
            .filter(|&index| {
                let node = &self.nodes[index];
                node.can_be_component() && node.semantic_role != role
            })
            .collect();
        if targets.is_empty() {
            return false;
        }
        self.push_undo();
        for index in targets {
            self.nodes[index].semantic_role = role;
        }
        true
    }

    /// Toggle bold and/or italic on selected editable nodes using word-processor semantics.
    pub fn toggle_selected_text_emphasis(&mut self, bold: bool, italic: bool) -> bool {
        if !self.interactive || (!bold && !italic) {
            return false;
        }
        let targets: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.selected && can_edit_text_style(node))
            .map(|(index, _)| index)
            .collect();
        if targets.is_empty() {
            return false;
        }
        let turn_bold_on = bold
            && targets
                .iter()
                .any(|&index| !self.nodes[index].text_style.bold);
        let turn_italic_on = italic
            && targets
                .iter()
                .any(|&index| !self.nodes[index].text_style.italic);
        self.push_undo();
        for index in targets {
            let style = &mut self.nodes[index].text_style;
            if bold {
                style.bold = turn_bold_on;
            }
            if italic {
                style.italic = turn_italic_on;
            }
        }
        self.sync_component_overrides();
        true
    }

    /// Remove every link pointing at `page_id` without recording undo history.
    pub fn clear_links_to_page(&mut self, page_id: &str) -> usize {
        let mut cleared = 0;
        for node in &mut self.nodes {
            if node.link_page.as_deref() == Some(page_id) {
                node.link_page = None;
                cleared += 1;
            }
        }
        cleared
    }

    /// Toggle whether a node stays fixed during layout runs.
    pub fn toggle_node_pinned(&mut self, node_id: &str) -> bool {
        let id: NodeId = node_id.into();
        let Some(node) = self.get_node(&id) else {
            return false;
        };
        let next = !node.pinned;
        self.set_node_pinned(node_id, next)
    }

    /// Pin all unlocked selected visible nodes, or unpin them when all are already pinned.
    pub fn toggle_selected_pinned(&mut self) -> bool {
        if !self.interactive {
            return false;
        }
        let targets: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| {
                node.selected
                    && !node.locked
                    && !node.hidden
                    && !node.user_hidden
                    && node.stroke_points.is_empty()
            })
            .map(|(index, _)| index)
            .collect();
        if targets.is_empty() {
            return false;
        }
        let pin_all = targets.iter().any(|&index| !self.nodes[index].pinned);
        self.push_undo();
        for index in targets {
            self.nodes[index].pinned = pin_all;
        }
        true
    }

    /// Deterministic identifier for the next layout constraint.
    fn unique_constraint_id(&self) -> SharedString {
        let mut suffix = 1usize;
        loop {
            let candidate = format!("lc-{suffix}");
            if !self
                .layout_constraints
                .iter()
                .any(|constraint| constraint.id.as_str() == candidate)
            {
                return candidate.into();
            }
            suffix = suffix.saturating_add(1);
        }
    }

    /// Replace the document's layout constraints, filtering invalid, dangling, and duplicate entries.
    pub fn set_layout_constraints(&mut self, constraints: Vec<LayoutConstraint>) {
        let mut seen_ids: HashSet<NodeId> = HashSet::new();
        let mut seen_relations: HashSet<(NodeId, NodeId, ConstraintKind)> = HashSet::new();
        let mut filtered = Vec::new();
        for constraint in constraints {
            if filtered.len() >= MAX_LAYOUT_CONSTRAINTS {
                break;
            }
            if !constraint.is_valid()
                || !self.node_lookup.contains_key(&constraint.subject)
                || !self.node_lookup.contains_key(&constraint.anchor)
                || constraint.subject == constraint.anchor
                || !seen_ids.insert(constraint.id.clone())
                || !seen_relations.insert((
                    constraint.subject.clone(),
                    constraint.anchor.clone(),
                    constraint.kind,
                ))
            {
                continue;
            }
            filtered.push(constraint);
        }
        self.layout_constraints = filtered;
    }

    /// Whether adding `kind` between `subject` and `anchor` conflicts with an opposite ordering `existing`.
    fn constraint_conflicts(
        existing: &LayoutConstraint,
        subject: &NodeId,
        anchor: &NodeId,
        kind: ConstraintKind,
    ) -> bool {
        let same_ordered = existing.subject == *subject && existing.anchor == *anchor;
        let reversed = existing.subject == *anchor && existing.anchor == *subject;
        match kind {
            ConstraintKind::LeftOf => {
                (same_ordered && existing.kind == ConstraintKind::RightOf)
                    || (reversed && existing.kind == ConstraintKind::LeftOf)
            }
            ConstraintKind::RightOf => {
                (same_ordered && existing.kind == ConstraintKind::LeftOf)
                    || (reversed && existing.kind == ConstraintKind::RightOf)
            }
            ConstraintKind::Above => {
                (same_ordered && existing.kind == ConstraintKind::Below)
                    || (reversed && existing.kind == ConstraintKind::Above)
            }
            ConstraintKind::Below => {
                (same_ordered && existing.kind == ConstraintKind::Above)
                    || (reversed && existing.kind == ConstraintKind::Below)
            }
            _ => false,
        }
    }

    /// Add a relative placement constraint, capturing the current offset for `RelativeOffset`.
    pub fn add_layout_constraint(
        &mut self,
        subject: impl Into<NodeId>,
        anchor: impl Into<NodeId>,
        kind: ConstraintKind,
    ) -> Option<SharedString> {
        if !self.interactive || self.layout_constraints.len() >= MAX_LAYOUT_CONSTRAINTS {
            return None;
        }
        let subject: NodeId = subject.into();
        let anchor: NodeId = anchor.into();
        if subject == anchor {
            return None;
        }
        let subject_index = self.node_index(&subject)?;
        let anchor_index = self.node_index(&anchor)?;
        let captured_offset = (kind == ConstraintKind::RelativeOffset).then(|| {
            FlowPoint::new(
                self.nodes[subject_index].position.x - self.nodes[anchor_index].position.x,
                self.nodes[subject_index].position.y - self.nodes[anchor_index].position.y,
            )
        });

        if let Some(existing_index) = self.layout_constraints.iter().position(|constraint| {
            constraint.subject == subject && constraint.anchor == anchor && constraint.kind == kind
        }) {
            if let (Some(captured), Some(offset)) = (
                captured_offset,
                self.layout_constraints[existing_index].offset,
            ) && ((offset.x - captured.x).abs() > 0.5 || (offset.y - captured.y).abs() > 0.5)
            {
                let id = self.layout_constraints[existing_index].id.clone();
                self.push_undo();
                if let Some(existing) = self.layout_constraints.iter_mut().find(|c| c.id == id) {
                    existing.offset = Some(captured);
                }
                return Some(id);
            }
            return None;
        }

        let id = self.unique_constraint_id();
        let mut constraint =
            LayoutConstraint::new(id.clone(), subject.clone(), anchor.clone(), kind);
        if let Some(offset) = captured_offset {
            constraint = constraint.with_offset(offset);
        }
        self.push_undo();
        self.layout_constraints
            .retain(|existing| !Self::constraint_conflicts(existing, &subject, &anchor, kind));
        self.layout_constraints.push(constraint);
        Some(id)
    }

    /// Remove a layout constraint by identifier.
    pub fn remove_layout_constraint(&mut self, id: &str) -> bool {
        if !self.interactive
            || !self
                .layout_constraints
                .iter()
                .any(|constraint| constraint.id.as_str() == id)
        {
            return false;
        }
        self.push_undo();
        self.layout_constraints
            .retain(|constraint| constraint.id.as_str() != id);
        true
    }

    /// Whether a node belongs to the background plane (boundaries and negative z layers).
    pub fn is_background_layer(node: &FlowNode) -> bool {
        node.node_type.as_deref() == Some("Boundary") || node.z_index < 0
    }

    /// Move a layer within its rendering plane. Returns true when the order changed.
    pub fn reorder_layer(&mut self, node_id: &str, order: LayerOrder) -> bool {
        if !self.interactive {
            return false;
        }
        let id: NodeId = node_id.into();
        let Some(target_index) = self.node_index(&id) else {
            return false;
        };
        if self.nodes[target_index].locked {
            return false;
        }
        let background = Self::is_background_layer(&self.nodes[target_index]);
        let mut plane: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| Self::is_background_layer(node) == background)
            .map(|(index, _)| index)
            .collect();
        plane.sort_by_key(|&index| (self.nodes[index].z_index, index));
        let Some(pos) = plane.iter().position(|&index| index == target_index) else {
            return false;
        };
        let last = plane.len().saturating_sub(1);
        let target_pos = match order {
            LayerOrder::Front => last,
            LayerOrder::Forward => (pos + 1).min(last),
            LayerOrder::Backward => pos.saturating_sub(1),
            LayerOrder::Back => 0,
        };
        if target_pos == pos {
            return false;
        }
        let mut candidate = plane.clone();
        let moved = candidate.remove(pos);
        candidate.insert(target_pos, moved);
        if candidate == plane {
            return false;
        }
        if background {
            let positions: HashMap<NodeId, usize> = candidate
                .iter()
                .enumerate()
                .map(|(slot, &index)| (self.nodes[index].id.clone(), slot))
                .collect();
            for (slot, &index) in candidate.iter().enumerate() {
                let mut cursor = self.nodes[index].parent_id.clone();
                let mut seen: HashSet<NodeId> = HashSet::new();
                seen.insert(self.nodes[index].id.clone());
                let mut steps = 0;
                while let Some(parent_id) = cursor {
                    if steps >= 32 || !seen.insert(parent_id.clone()) {
                        break;
                    }
                    steps += 1;
                    if let Some(&parent_slot) = positions.get(&parent_id)
                        && parent_slot >= slot
                    {
                        return false;
                    }
                    cursor = self
                        .get_node(&parent_id)
                        .and_then(|ancestor| ancestor.parent_id.clone());
                }
            }
        }
        self.push_undo();
        let len = candidate.len() as i32;
        for (slot, &index) in candidate.iter().enumerate() {
            let slot = slot as i32;
            self.nodes[index].z_index = if background { slot - len } else { slot };
        }
        true
    }

    /// Whether `ancestor_id` encloses `node_id` through the parent chain.
    pub fn is_ancestor(&self, ancestor_id: &str, node_id: &str) -> bool {
        let Some(node) = self.get_node(&node_id.into()) else {
            return false;
        };
        let mut cursor = node.parent_id.clone();
        let mut seen: HashSet<NodeId> = HashSet::new();
        seen.insert(node.id.clone());
        let mut steps = 0;
        while let Some(parent_id) = cursor {
            if steps >= 32 || !seen.insert(parent_id.clone()) {
                break;
            }
            steps += 1;
            if parent_id.as_str() == ancestor_id {
                return true;
            }
            cursor = self
                .get_node(&parent_id)
                .and_then(|ancestor| ancestor.parent_id.clone());
        }
        false
    }

    /// Number of ancestors above a node in the parent chain (cycle-guarded).
    pub fn node_parent_depth(&self, node_id: &str) -> usize {
        let Some(node) = self.get_node(&node_id.into()) else {
            return 0;
        };
        let mut depth = 0;
        let mut cursor = node.parent_id.clone();
        let mut seen: HashSet<NodeId> = HashSet::new();
        seen.insert(node.id.clone());
        while let Some(parent_id) = cursor {
            if depth >= 32 || !seen.insert(parent_id.clone()) {
                break;
            }
            depth += 1;
            cursor = self
                .get_node(&parent_id)
                .and_then(|ancestor| ancestor.parent_id.clone());
        }
        depth
    }

    /// Deterministically lay out direct children inside a boundary frame and
    /// resize the frame to enclose them, without recording undo history.
    /// Returns true when any node moved or resized.
    pub fn reflow_frame(&mut self, frame_id: &NodeId, constrain_width: Option<f32>) -> bool {
        self.reflow_frame_inner(frame_id, constrain_width, None, 0)
    }

    /// Like [`Self::reflow_frame`], optionally preserving an explicit minimum height
    /// (used while vertically resizing a reflowing frame).
    pub fn reflow_frame_sized(
        &mut self,
        frame_id: &NodeId,
        constrain_width: Option<f32>,
        min_height: Option<f32>,
    ) -> bool {
        self.reflow_frame_inner(frame_id, constrain_width, min_height, 0)
    }

    fn collect_frame_descendants(&self, root_id: &NodeId) -> Vec<NodeId> {
        let mut descendants = Vec::new();
        let mut frontier = vec![root_id.clone()];
        let mut seen: HashSet<NodeId> = HashSet::new();
        seen.insert(root_id.clone());
        while let Some(parent_id) = frontier.pop() {
            for node in &self.nodes {
                if node.parent_id.as_ref() == Some(&parent_id) && seen.insert(node.id.clone()) {
                    descendants.push(node.id.clone());
                    frontier.push(node.id.clone());
                }
            }
        }
        descendants
    }

    fn reflow_affected_parents(&mut self, parents: &[NodeId]) {
        for parent_id in parents {
            let eligible = self.get_node(parent_id).is_some_and(|node| {
                node.node_type.as_deref() == Some("Boundary")
                    && !node.collapsed
                    && !node.hidden
                    && !node.user_hidden
                    && !node.locked
                    && node.frame_style.reflow != FrameReflow::None
            });
            if eligible {
                self.reflow_frame(parent_id, None);
            }
        }
    }

    fn reflow_frame_inner(
        &mut self,
        frame_id: &NodeId,
        constrain_width: Option<f32>,
        min_height: Option<f32>,
        depth: usize,
    ) -> bool {
        if depth >= 32 {
            return false;
        }
        let Some(frame) = self.get_node(frame_id).cloned() else {
            return false;
        };
        if frame.node_type.as_deref() != Some("Boundary")
            || frame.collapsed
            || frame.hidden
            || frame.user_hidden
            || frame.locked
        {
            return false;
        }
        let style = frame.frame_style;
        let pad = f32::from(style.padding);
        let top = style.top_inset();
        let mut children: Vec<FrameReflowChild> = Vec::new();
        for node in &self.nodes {
            if node.parent_id.as_ref() != Some(frame_id) {
                continue;
            }
            if node.hidden || node.user_hidden || !node.stroke_points.is_empty() {
                continue;
            }
            let (w, h) = if node.collapsed && node.node_type.as_deref() == Some("Boundary") {
                (COLLAPSED_BOUNDARY_WIDTH, COLLAPSED_BOUNDARY_HEIGHT)
            } else {
                node.dimensions_or(180.0, 80.0)
            };
            children.push(FrameReflowChild {
                id: node.id.clone(),
                orig_x: node.position.x,
                orig_y: node.position.y,
                x: node.position.x,
                y: node.position.y,
                w,
                h,
                fixed: node.pinned || node.locked || !node.draggable,
            });
        }
        let (fx, fy) = (frame.position.x, frame.position.y);
        let (fw, fh) = frame.dimensions_or(320.0, 220.0);

        if style.reflow == FrameReflow::None {
            if constrain_width.is_some() || children.is_empty() {
                return false;
            }
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for child in &children {
                min_x = min_x.min(child.x);
                min_y = min_y.min(child.y);
                max_x = max_x.max(child.x + child.w);
                max_y = max_y.max(child.y + child.h);
            }
            let req_left = min_x - pad;
            let req_top = min_y - top;
            let req_right = max_x + pad;
            let req_bottom = max_y + pad;
            let new_left = fx.min(req_left);
            let new_top = fy.min(req_top);
            let new_right = (fx + fw).max(req_right);
            let new_bottom = (fy + fh).max(req_bottom);
            let new_w = (new_right - new_left).max(MIN_FRAME_WIDTH);
            let new_h = (new_bottom - new_top).max(MIN_FRAME_HEIGHT);
            let moved = (new_left - fx).abs() > 0.5 || (new_top - fy).abs() > 0.5;
            let resized = (new_w - fw).abs() > 0.5 || (new_h - fh).abs() > 0.5;
            if !moved && !resized {
                return false;
            }
            let parent_id = frame.parent_id.clone();
            if let Some(node) = self.get_node_mut(frame_id) {
                node.position = FlowPoint::new(new_left, new_top);
                node.width = Some(new_w);
                node.height = Some(new_h);
                node.measured_width = None;
                node.measured_height = None;
            }
            if let Some(parent_id) = parent_id {
                let _ = self.reflow_frame_inner(&parent_id, None, None, depth + 1);
            }
            return true;
        }

        let mut fixed: Vec<FrameReflowChild> = Vec::new();
        let mut movable: Vec<FrameReflowChild> = Vec::new();
        for child in children {
            if child.fixed {
                fixed.push(child);
            } else {
                movable.push(child);
            }
        }
        match style.reflow {
            FrameReflow::Row => movable.sort_by(|a, b| {
                ((a.y / 28.0).round() as i32)
                    .cmp(&((b.y / 28.0).round() as i32))
                    .then_with(|| a.x.total_cmp(&b.x))
                    .then_with(|| a.id.as_str().cmp(b.id.as_str()))
            }),
            FrameReflow::Column => movable.sort_by(|a, b| {
                a.y.total_cmp(&b.y)
                    .then_with(|| a.x.total_cmp(&b.x))
                    .then_with(|| a.id.as_str().cmp(b.id.as_str()))
            }),
            FrameReflow::Grid => movable.sort_by(|a, b| {
                ((a.y / 40.0).round() as i32)
                    .cmp(&((b.y / 40.0).round() as i32))
                    .then_with(|| a.x.total_cmp(&b.x))
                    .then_with(|| a.id.as_str().cmp(b.id.as_str()))
            }),
            FrameReflow::None => {}
        }
        let gap = f32::from(style.gap);
        if !movable.is_empty() {
            let mut targets: Vec<(f32, f32)> = Vec::with_capacity(movable.len());
            match style.reflow {
                FrameReflow::Row => {
                    let avail_w = match constrain_width {
                        Some(w) => (w - 2.0 * pad).max(120.0),
                        None => (fw - 2.0 * pad).max(960.0),
                    };
                    let mut cx = fx + pad;
                    let mut cy = fy + top;
                    let mut row_h = 0.0_f32;
                    let mut row_has_items = false;
                    for item in &movable {
                        if row_has_items && cx + item.w > fx + pad + avail_w + 0.5 {
                            cx = fx + pad;
                            cy += row_h + gap;
                            row_h = 0.0;
                        }
                        targets.push((cx, cy));
                        cx += item.w + gap;
                        row_h = row_h.max(item.h);
                        row_has_items = true;
                    }
                }
                FrameReflow::Column => {
                    let mut y = fy + top;
                    for item in &movable {
                        targets.push((fx + pad, y));
                        y += item.h + gap;
                    }
                }
                FrameReflow::Grid => {
                    let max_w = movable.iter().map(|c| c.w).fold(120.0_f32, f32::max);
                    let cols = match constrain_width {
                        Some(w) => (((w - 2.0 * pad).max(120.0) + gap) / (max_w + gap))
                            .floor()
                            .max(1.0) as usize,
                        None => (movable.len() as f32).sqrt().ceil() as usize,
                    }
                    .clamp(1, movable.len().max(1));
                    let mut col_w = vec![0.0_f32; cols];
                    for (index, item) in movable.iter().enumerate() {
                        let col = index % cols;
                        col_w[col] = col_w[col].max(item.w);
                    }
                    let rows = movable.len().div_ceil(cols);
                    let mut row_h = vec![0.0_f32; rows];
                    for (index, item) in movable.iter().enumerate() {
                        let row = index / cols;
                        row_h[row] = row_h[row].max(item.h);
                    }
                    for index in 0..movable.len() {
                        let col = index % cols;
                        let row = index / cols;
                        let x = fx + pad + col_w[..col].iter().sum::<f32>() + col as f32 * gap;
                        let y = fy + top + row_h[..row].iter().sum::<f32>() + row as f32 * gap;
                        targets.push((x, y));
                    }
                }
                FrameReflow::None => {}
            }
            for (item, (x, y)) in movable.iter_mut().zip(targets) {
                item.x = x;
                item.y = y;
            }
        }
        if !fixed.is_empty() && !movable.is_empty() {
            let inflate = gap * 0.5;
            for _ in 0..16 {
                let mut nudged = false;
                for item in &mut movable {
                    for anchor in &fixed {
                        let left = anchor.x - inflate;
                        let top_y = anchor.y - inflate;
                        let right = anchor.x + anchor.w + inflate;
                        let bottom = anchor.y + anchor.h + inflate;
                        if item.x < right
                            && item.x + item.w > left
                            && item.y < bottom
                            && item.y + item.h > top_y
                        {
                            let shift_x = right - item.x;
                            let shift_y = bottom - item.y;
                            if shift_x <= shift_y {
                                item.x = right.max(fx + pad);
                            } else {
                                item.y = bottom.max(fy + top);
                            }
                            nudged = true;
                        }
                    }
                }
                for i in 0..movable.len() {
                    for j in 0..i {
                        let (left, top_y, right, bottom) = {
                            let other = &movable[j];
                            (
                                other.x - inflate,
                                other.y - inflate,
                                other.x + other.w + inflate,
                                other.y + other.h + inflate,
                            )
                        };
                        let item = &mut movable[i];
                        if item.x < right
                            && item.x + item.w > left
                            && item.y < bottom
                            && item.y + item.h > top_y
                        {
                            let shift_x = right - item.x;
                            let shift_y = bottom - item.y;
                            if shift_x <= shift_y {
                                item.x = right.max(fx + pad);
                            } else {
                                item.y = bottom.max(fy + top);
                            }
                            nudged = true;
                        }
                    }
                }
                if !nudged {
                    break;
                }
            }
        }
        let mut changed = false;
        for item in &movable {
            let dx = item.x - item.orig_x;
            let dy = item.y - item.orig_y;
            if dx == 0.0 && dy == 0.0 {
                continue;
            }
            let Some(node) = self.get_node_mut(&item.id) else {
                continue;
            };
            node.position = FlowPoint::new(item.x, item.y);
            changed = true;
            let descendants = self.collect_frame_descendants(&item.id);
            for descendant_id in descendants {
                if let Some(descendant) = self.get_node_mut(&descendant_id) {
                    descendant.position.x += dx;
                    descendant.position.y += dy;
                }
            }
        }
        let has_children = !fixed.is_empty() || !movable.is_empty();
        let (new_fx, new_fy, final_w, final_h) = if has_children {
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for item in fixed.iter().chain(movable.iter()) {
                max_x = max_x.max(item.x + item.w);
                max_y = max_y.max(item.y + item.h);
            }
            let mut new_fx = fx;
            let mut new_fy = fy;
            for item in &fixed {
                new_fx = new_fx.min(item.x - pad);
                new_fy = new_fy.min(item.y - top);
            }
            let req_w = ((max_x - new_fx) + pad).max(MIN_FRAME_WIDTH);
            let req_h = ((max_y - new_fy) + pad).max(MIN_FRAME_HEIGHT);
            let final_w = constrain_width.map_or(req_w, |target_w| target_w.max(req_w));
            let final_h = match min_height {
                Some(min_h) => req_h.max(min_h).max(MIN_FRAME_HEIGHT),
                None => req_h,
            };
            (new_fx, new_fy, final_w, final_h)
        } else {
            let final_w = match constrain_width {
                Some(target_w) => target_w.max(MIN_FRAME_WIDTH),
                None => fw.max(MIN_FRAME_WIDTH),
            };
            let final_h = match min_height {
                Some(min_h) => fh.max(min_h).max(MIN_FRAME_HEIGHT),
                None => fh.max(MIN_FRAME_HEIGHT),
            };
            (fx, fy, final_w, final_h)
        };
        let frame_pos_changed = (new_fx - fx).abs() > 0.01 || (new_fy - fy).abs() > 0.01;
        let frame_size_changed = (final_w - fw).abs() > 0.01 || (final_h - fh).abs() > 0.01;
        let frame_changed = frame_pos_changed || frame_size_changed;
        if let Some(node) = self.get_node_mut(frame_id) {
            node.position = FlowPoint::new(new_fx, new_fy);
            node.width = Some(final_w);
            node.height = Some(final_h);
            node.measured_width = None;
            node.measured_height = None;
        }
        if frame_changed {
            changed = true;
        }
        if frame_changed && let Some(parent_id) = frame.parent_id.clone() {
            let _ = self.reflow_frame_inner(&parent_id, None, None, depth + 1);
        }
        changed
    }

    /// Update a boundary frame's style as one undoable edit and reflow its children.
    pub fn set_frame_style(&mut self, id: &NodeId, style: FrameStyle) -> bool {
        if !self.interactive || !style.is_valid() {
            return false;
        }
        let Some(node) = self.get_node(id) else {
            return false;
        };
        if node.node_type.as_deref() != Some("Boundary")
            || node.locked
            || node.hidden
            || node.user_hidden
        {
            return false;
        }
        if node.frame_style == style && style.reflow == FrameReflow::None {
            return false;
        }
        self.push_undo();
        if let Some(node) = self.get_node_mut(id) {
            node.frame_style = style;
        }
        self.reflow_frame(id, None);
        self.sync_boundary_collapse();
        self.sync_component_overrides();
        true
    }

    /// Update a boundary frame's colors and style as one undoable edit.
    pub fn set_frame_appearance(
        &mut self,
        id: &NodeId,
        fill_color: Option<u32>,
        stroke_color: Option<u32>,
        style: FrameStyle,
    ) -> bool {
        if !self.interactive || !style.is_valid() {
            return false;
        }
        let Some(node) = self.get_node(id) else {
            return false;
        };
        if node.node_type.as_deref() != Some("Boundary")
            || node.locked
            || node.hidden
            || node.user_hidden
        {
            return false;
        }
        if node.frame_style == style
            && node.fill_color == fill_color
            && node.stroke_color == stroke_color
            && style.reflow == FrameReflow::None
        {
            return false;
        }
        self.push_undo();
        if let Some(node) = self.get_node_mut(id) {
            node.fill_color = fill_color;
            node.stroke_color = stroke_color;
            node.frame_style = style;
        }
        self.reflow_frame(id, None);
        self.sync_boundary_collapse();
        self.sync_component_overrides();
        true
    }

    /// Move a node into or out of a Boundary container. Returns true on change.
    pub fn reparent_node(&mut self, node_id: &str, new_parent: Option<&str>) -> bool {
        if !self.interactive {
            return false;
        }
        let id: NodeId = node_id.into();
        let Some(index) = self.node_index(&id) else {
            return false;
        };
        if self.nodes[index].locked {
            return false;
        }
        if self.nodes[index].parent_id.as_deref() == new_parent {
            return false;
        }
        if let Some(parent_id) = new_parent {
            if parent_id == node_id || self.is_ancestor(node_id, parent_id) {
                return false;
            }
            let Some(parent) = self.get_node(&parent_id.into()) else {
                return false;
            };
            if parent.node_type.as_deref() != Some("Boundary") {
                return false;
            }
            if self.node_parent_depth(parent_id) + 1 > 32 {
                return false;
            }
        }
        let old_parent = self.nodes[index].parent_id.clone();
        let new_parent_id: Option<NodeId> = new_parent.map(Into::into);
        self.push_undo();
        self.nodes[index].parent_id = new_parent_id.clone();
        if let Some(parent_id) = new_parent {
            let parent_index = self
                .node_index(&parent_id.into())
                .expect("validated parent");
            if self.nodes[index].node_type.as_deref() == Some("Boundary")
                && self.nodes[parent_index].node_type.as_deref() == Some("Boundary")
            {
                if self.nodes[index].z_index >= 0 {
                    self.nodes[index].z_index = -1;
                }
                let child_z = self.nodes[index].z_index;
                let mut required = child_z;
                let mut cursor = Some(self.nodes[parent_index].id.clone());
                let mut seen: HashSet<NodeId> = HashSet::new();
                seen.insert(self.nodes[index].id.clone());
                let mut steps = 0;
                while let Some(ancestor_id) = cursor {
                    if steps >= 32 || !seen.insert(ancestor_id.clone()) {
                        break;
                    }
                    steps += 1;
                    let Some(ancestor_index) = self.node_index(&ancestor_id) else {
                        break;
                    };
                    if self.nodes[ancestor_index].z_index >= required {
                        self.nodes[ancestor_index].z_index = required.saturating_sub(1);
                    }
                    required = self.nodes[ancestor_index].z_index;
                    cursor = self.nodes[ancestor_index].parent_id.clone();
                }
            }
        }
        if let Some(parent_id) = &new_parent_id {
            self.reflow_frame(parent_id, None);
        }
        if let Some(old_parent) = old_parent
            && new_parent_id.as_ref() != Some(&old_parent)
            && self.get_node(&old_parent).is_some_and(|node| {
                node.node_type.as_deref() == Some("Boundary")
                    && node.frame_style.reflow != FrameReflow::None
            })
        {
            self.reflow_frame(&old_parent, None);
        }
        self.sync_boundary_collapse();
        true
    }

    /// Isolate a layer root (and its descendants), or clear isolation with `None`.
    pub fn set_isolated_layer(&mut self, node_id: Option<NodeId>) {
        let next = node_id.filter(|id| self.get_node(id).is_some_and(|node| !node.hidden));
        self.isolated_layer = next;
    }

    /// Toggle isolation for a node.
    pub fn toggle_isolated_layer(&mut self, node_id: &str) {
        if self
            .isolated_layer
            .as_ref()
            .is_some_and(|id| id.as_str() == node_id)
        {
            self.isolated_layer = None;
        } else {
            self.set_isolated_layer(Some(node_id.into()));
        }
    }

    /// Clear any active layer isolation.
    pub fn clear_isolated_layer(&mut self) {
        self.isolated_layer = None;
    }

    /// The set of node IDs highlighted by the active isolated layer, if any.
    pub fn isolated_layer_set(&self) -> Option<HashSet<NodeId>> {
        let root = self.isolated_layer.as_ref()?;
        let root_node = self.get_node(root)?;
        if root_node.hidden {
            return None;
        }
        let mut isolated = HashSet::new();
        isolated.insert(root.clone());
        for node in &self.nodes {
            if self.is_ancestor(root.as_str(), node.id.as_str()) {
                isolated.insert(node.id.clone());
            }
        }
        Some(isolated)
    }

    /// Collapse or expand a boundary container, hiding or restoring descendants.
    /// Returns true when the collapse state changed.
    pub fn set_boundary_collapsed(&mut self, id: &str, collapsed: bool) -> bool {
        if !self.is_boundary_container(id) {
            return false;
        }
        let Some(idx) = self.node_index(&id.into()) else {
            return false;
        };
        if self.nodes[idx].hidden {
            return false;
        }
        if self.nodes[idx].collapsed == collapsed {
            self.sync_boundary_collapse();
            return false;
        }
        if collapsed {
            let current = self.nodes[idx].dimensions();
            if self.nodes[idx].expanded_size.is_none() {
                self.nodes[idx].expanded_size = Some(current);
            }
            let node = &mut self.nodes[idx];
            node.collapsed = true;
            node.width = Some(COLLAPSED_BOUNDARY_WIDTH);
            node.height = Some(COLLAPSED_BOUNDARY_HEIGHT);
            node.measured_width = None;
            node.measured_height = None;
        } else {
            let node = &mut self.nodes[idx];
            node.collapsed = false;
            if let Some((expanded_width, expanded_height)) = node.expanded_size.take() {
                node.width = Some(expanded_width);
                node.height = Some(expanded_height);
                node.measured_width = None;
                node.measured_height = None;
            }
        }
        self.sync_boundary_collapse();
        true
    }

    /// Toggle a boundary container's collapsed state as one undoable edit.
    pub fn toggle_boundary_collapse(&mut self, id: &str) -> bool {
        if !self.interactive || !self.is_boundary_container(id) {
            return false;
        }
        let Some(node) = self.get_node(&id.into()) else {
            return false;
        };
        if node.hidden || node.locked {
            return false;
        }
        let want = !node.collapsed;
        self.push_undo();
        self.set_boundary_collapsed(id, want)
    }

    /// Toggle collapse/expand for all downstream descendants of `root_id`.
    /// Returns the new collapsed state (`true` = collapsed, `false` = expanded).
    pub fn toggle_subtree_collapse(&mut self, root_id: &NodeId) -> bool {
        if !self.interactive || self.get_node(root_id).is_none() {
            return self.is_node_collapsed(root_id);
        }
        self.push_undo();
        if self.collapsed_nodes.is_empty() {
            self.collapse_node_visibility = self
                .nodes
                .iter()
                .map(|node| (node.id.clone(), node.hidden))
                .collect();
            self.collapse_edge_visibility = self
                .edges
                .iter()
                .map(|edge| (edge.id.clone(), edge.hidden))
                .collect();
        }
        if let Some(pos) = self.collapsed_nodes.iter().position(|id| id == root_id) {
            self.collapsed_nodes.remove(pos);
        } else {
            self.collapsed_nodes.push(root_id.clone());
        }
        self.recompute_collapsed_visibility();
        self.is_node_collapsed(root_id)
    }

    /// Expand all collapsed subtrees.
    pub fn expand_all_subtrees(&mut self) {
        if !self.interactive || self.collapsed_nodes.is_empty() {
            return;
        }
        self.push_undo();
        self.collapsed_nodes.clear();
        self.recompute_collapsed_visibility();
    }

    fn recompute_collapsed_visibility(&mut self) {
        for node in &self.nodes {
            self.collapse_node_visibility
                .entry(node.id.clone())
                .or_insert(node.hidden);
        }
        for edge in &self.edges {
            self.collapse_edge_visibility
                .entry(edge.id.clone())
                .or_insert(edge.hidden);
        }
        let mut hidden_nodes: Vec<NodeId> = Vec::new();
        for root in &self.collapsed_nodes {
            for desc in self.collect_descendants(root) {
                if !hidden_nodes.contains(&desc) {
                    hidden_nodes.push(desc);
                }
            }
        }
        for node in &mut self.nodes {
            node.hidden = self
                .collapse_node_visibility
                .get(&node.id)
                .copied()
                .unwrap_or(node.hidden)
                || hidden_nodes.contains(&node.id);
            if node.hidden {
                node.selected = false;
            }
        }
        for edge in &mut self.edges {
            edge.hidden = self
                .collapse_edge_visibility
                .get(&edge.id)
                .copied()
                .unwrap_or(edge.hidden)
                || hidden_nodes.contains(&edge.source)
                || hidden_nodes.contains(&edge.target);
            if edge.hidden {
                edge.selected = false;
            }
        }
        if self.collapsed_nodes.is_empty() {
            self.collapse_node_visibility.clear();
            self.collapse_edge_visibility.clear();
        }
    }

    /// Find the closest unconnected visible foreground node within `radius` flow
    /// pixels of `dragged_id` for Proximity Auto-Connect.
    pub fn find_proximity_candidate(
        &self,
        dragged_id: &NodeId,
        radius: f32,
    ) -> Option<(NodeId, NodeId)> {
        let dragged = self.get_node(dragged_id)?;
        let (dw, dh) = dragged.dimensions_or(150.0, 54.0);
        let dcx = dragged.position.x + dw * 0.5;
        let dcy = dragged.position.y + dh * 0.5;

        let mut best: Option<(f32, &FlowNode, f32)> = None;
        for other in &self.nodes {
            if other.hidden || other.z_index < 0 || other.id == *dragged_id {
                continue;
            }
            let already_connected = self.edges.iter().any(|e| {
                (e.source == *dragged_id && e.target == other.id)
                    || (e.source == other.id && e.target == *dragged_id)
            });
            if already_connected {
                continue;
            }
            let (ow, oh) = other.dimensions_or(150.0, 54.0);
            let ocx = other.position.x + ow * 0.5;
            let ocy = other.position.y + oh * 0.5;

            // Edge-to-edge gap distance between AABBs
            let gap_x = (dcx - ocx).abs() - (dw + ow) * 0.5;
            let gap_y = (dcy - ocy).abs() - (dh + oh) * 0.5;
            let dist = gap_x.max(0.0).hypot(gap_y.max(0.0));
            if dist <= radius {
                let is_better = best.is_none_or(|(b_dist, _, _)| dist < b_dist);
                if is_better {
                    best = Some((dist, other, ocx));
                }
            }
        }

        let (_, other, ocx) = best?;
        if ocx <= dcx {
            Some((other.id.clone(), dragged_id.clone()))
        } else {
            Some((dragged_id.clone(), other.id.clone()))
        }
    }

    /// Select a node by id and center the viewport onto it at `target_zoom`.
    pub fn focus_node(
        &mut self,
        node_id: &NodeId,
        container_width: f32,
        container_height: f32,
        target_zoom: f32,
    ) -> bool {
        let Some(node) = self.get_node(node_id) else {
            return false;
        };
        let (w, h) = node.dimensions_or(150.0, 54.0);
        let cx_flow = node.position.x + w * 0.5;
        let cy_flow = node.position.y + h * 0.5;

        self.clear_selection();
        if let Some(node) = self.get_node_mut(node_id) {
            node.selected = true;
        }
        self.viewport_transition = None;
        self.viewport.zoom = target_zoom.clamp(self.min_zoom, self.max_zoom);
        self.set_center(cx_flow, cy_flow, container_width, container_height);
        true
    }

    fn is_alignable(node: &FlowNode) -> bool {
        node.selected && !node.locked && node.draggable && !node.hidden && node.z_index >= 0
    }

    fn move_node_preserving_collapsed(&mut self, index: usize, next: FlowPoint) {
        let old = self.nodes[index].position;
        self.nodes[index].position = next;
        if !self.nodes[index].collapsed {
            return;
        }
        let dx = next.x - old.x;
        let dy = next.y - old.y;
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let id = self.nodes[index].id.clone();
        let descendants = self.collect_frame_descendants(&id);
        for descendant_id in descendants {
            if let Some(descendant) = self.get_node_mut(&descendant_id) {
                descendant.position.x += dx;
                descendant.position.y += dy;
            }
        }
    }

    fn alignable_indices(&self) -> Vec<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| Self::is_alignable(n))
            .map(|(i, _)| i)
            .collect()
    }

    fn align_selected_axis(&mut self, horizontal: bool) -> usize {
        if !self.interactive || !self.nodes_draggable {
            return 0;
        }
        let coord = |n: &FlowNode| {
            if horizontal {
                n.position.x
            } else {
                n.position.y
            }
        };
        let min_val = self
            .nodes
            .iter()
            .filter(|n| Self::is_alignable(n))
            .map(coord)
            .fold(f32::INFINITY, f32::min);
        if !min_val.is_finite()
            || !self
                .nodes
                .iter()
                .any(|n| Self::is_alignable(n) && coord(n) != min_val)
        {
            return 0;
        }
        self.push_undo();
        let mut count = 0;
        for index in 0..self.nodes.len() {
            if !Self::is_alignable(&self.nodes[index]) {
                continue;
            }
            let position = self.nodes[index].position;
            let next = if horizontal {
                FlowPoint::new(min_val, position.y)
            } else {
                FlowPoint::new(position.x, min_val)
            };
            self.move_node_preserving_collapsed(index, next);
            count += 1;
        }
        count
    }

    /// Align all selected draggable foreground nodes to their minimum X coordinate.
    pub fn align_selected_left(&mut self) -> usize {
        self.align_selected_axis(true)
    }

    /// Align all selected draggable foreground nodes to their minimum Y coordinate.
    pub fn align_selected_top(&mut self) -> usize {
        self.align_selected_axis(false)
    }

    /// Center selected draggable foreground nodes on the horizontal midpoint of
    /// their combined bounding box in one undoable edit.
    pub fn align_selected_center_x(&mut self) -> usize {
        if !self.interactive || !self.nodes_draggable {
            return 0;
        }
        let indices = self.alignable_indices();
        if indices.len() < AlignAction::CenterX.min_nodes() {
            return 0;
        }
        let min_x = indices
            .iter()
            .map(|&index| self.nodes[index].position.x)
            .fold(f32::INFINITY, f32::min);
        let max_right = indices
            .iter()
            .map(|&index| {
                let node = &self.nodes[index];
                node.position.x + node.dimensions().0
            })
            .fold(f32::NEG_INFINITY, f32::max);
        let center = (min_x + max_right) * 0.5;
        let mutations: Vec<(usize, FlowPoint)> = indices
            .iter()
            .filter_map(|&index| {
                let node = &self.nodes[index];
                let next =
                    self.clamp_node_position(center - node.dimensions().0 * 0.5, node.position.y);
                ((next.x - node.position.x).abs() > 0.01 || (next.y - node.position.y).abs() > 0.01)
                    .then_some((index, next))
            })
            .collect();
        if mutations.is_empty() {
            return 0;
        }
        self.push_undo();
        for (index, next) in mutations {
            self.move_node_preserving_collapsed(index, next);
        }
        indices.len()
    }

    /// Align selected draggable foreground nodes to the right edge of their
    /// combined bounding box in one undoable edit.
    pub fn align_selected_right(&mut self) -> usize {
        if !self.interactive || !self.nodes_draggable {
            return 0;
        }
        let indices = self.alignable_indices();
        if indices.len() < AlignAction::Right.min_nodes() {
            return 0;
        }
        let max_right = indices
            .iter()
            .map(|&index| {
                let node = &self.nodes[index];
                node.position.x + node.dimensions().0
            })
            .fold(f32::NEG_INFINITY, f32::max);
        let mutations: Vec<(usize, FlowPoint)> = indices
            .iter()
            .filter_map(|&index| {
                let node = &self.nodes[index];
                let next =
                    self.clamp_node_position(max_right - node.dimensions().0, node.position.y);
                ((next.x - node.position.x).abs() > 0.01 || (next.y - node.position.y).abs() > 0.01)
                    .then_some((index, next))
            })
            .collect();
        if mutations.is_empty() {
            return 0;
        }
        self.push_undo();
        for (index, next) in mutations {
            self.move_node_preserving_collapsed(index, next);
        }
        indices.len()
    }

    /// Center selected draggable foreground nodes on the vertical midpoint of
    /// their combined bounding box in one undoable edit.
    pub fn align_selected_middle_y(&mut self) -> usize {
        if !self.interactive || !self.nodes_draggable {
            return 0;
        }
        let indices = self.alignable_indices();
        if indices.len() < AlignAction::MiddleY.min_nodes() {
            return 0;
        }
        let min_y = indices
            .iter()
            .map(|&index| self.nodes[index].position.y)
            .fold(f32::INFINITY, f32::min);
        let max_bottom = indices
            .iter()
            .map(|&index| {
                let node = &self.nodes[index];
                node.position.y + node.dimensions().1
            })
            .fold(f32::NEG_INFINITY, f32::max);
        let middle = (min_y + max_bottom) * 0.5;
        let mutations: Vec<(usize, FlowPoint)> = indices
            .iter()
            .filter_map(|&index| {
                let node = &self.nodes[index];
                let next =
                    self.clamp_node_position(node.position.x, middle - node.dimensions().1 * 0.5);
                ((next.x - node.position.x).abs() > 0.01 || (next.y - node.position.y).abs() > 0.01)
                    .then_some((index, next))
            })
            .collect();
        if mutations.is_empty() {
            return 0;
        }
        self.push_undo();
        for (index, next) in mutations {
            self.move_node_preserving_collapsed(index, next);
        }
        indices.len()
    }

    /// Align selected draggable foreground nodes to the bottom edge of their
    /// combined bounding box in one undoable edit.
    pub fn align_selected_bottom(&mut self) -> usize {
        if !self.interactive || !self.nodes_draggable {
            return 0;
        }
        let indices = self.alignable_indices();
        if indices.len() < AlignAction::Bottom.min_nodes() {
            return 0;
        }
        let max_bottom = indices
            .iter()
            .map(|&index| {
                let node = &self.nodes[index];
                node.position.y + node.dimensions().1
            })
            .fold(f32::NEG_INFINITY, f32::max);
        let mutations: Vec<(usize, FlowPoint)> = indices
            .iter()
            .filter_map(|&index| {
                let node = &self.nodes[index];
                let next =
                    self.clamp_node_position(node.position.x, max_bottom - node.dimensions().1);
                ((next.x - node.position.x).abs() > 0.01 || (next.y - node.position.y).abs() > 0.01)
                    .then_some((index, next))
            })
            .collect();
        if mutations.is_empty() {
            return 0;
        }
        self.push_undo();
        for (index, next) in mutations {
            self.move_node_preserving_collapsed(index, next);
        }
        indices.len()
    }

    /// Align the selection and equalize gaps in one undoable edit. Expand
    /// stacked selections to leave room for handles rather than overlap them.
    pub fn align_selected_row(&mut self) -> usize {
        if !self.interactive || !self.nodes_draggable {
            return 0;
        }
        let mut row: Vec<_> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| Self::is_alignable(n))
            .map(|(i, n)| (i, n.position, n.dimensions().0, n.id.clone()))
            .collect();
        if row.len() < 2 {
            return 0;
        }
        row.sort_by(|a, b| {
            a.1.x
                .total_cmp(&b.1.x)
                .then_with(|| a.1.y.total_cmp(&b.1.y))
                .then_with(|| a.3.as_str().cmp(b.3.as_str()))
        });
        let top = row
            .iter()
            .map(|(_, p, _, _)| p.y)
            .fold(f32::INFINITY, f32::min);
        let mut x = row[0].1.x;
        let last = row.len() - 1;
        let widths = row[..last].iter().map(|(_, _, w, _)| w).sum::<f32>();
        let gap = ((row[last].1.x - x - widths) / last as f32).max(32.);
        let mut moved = 0;
        for (i, position, width, _) in row {
            let next = self.clamp_node_position(x, top);
            if next != position {
                if moved == 0 {
                    self.push_undo();
                }
                self.move_node_preserving_collapsed(i, next);
                moved += 1;
            }
            x += width + gap;
        }
        moved
    }

    /// Evenly space selected draggable foreground nodes horizontally between
    /// the leftmost and rightmost selected nodes (requires 3+ selected nodes).
    pub fn distribute_selected_horizontally(&mut self) -> usize {
        if !self.interactive || !self.nodes_draggable {
            return 0;
        }
        let mut indices: Vec<usize> = self.alignable_indices();
        if indices.len() < 3 {
            return 0;
        }
        indices.sort_by(|&a, &b| {
            self.nodes[a]
                .position
                .x
                .total_cmp(&self.nodes[b].position.x)
                .then_with(|| {
                    self.nodes[a]
                        .position
                        .y
                        .total_cmp(&self.nodes[b].position.y)
                })
                .then_with(|| self.nodes[a].id.as_str().cmp(self.nodes[b].id.as_str()))
        });
        let first_x = self.nodes[indices[0]].position.x;
        let last_x = self.nodes[*indices.last().unwrap()].position.x;
        let step = (last_x - first_x) / ((indices.len() - 1) as f32);
        if !indices.iter().enumerate().any(|(position, &index)| {
            self.nodes[index].position.x != first_x + step * position as f32
        }) {
            return 0;
        }

        self.push_undo();
        for (pos, &idx) in indices.iter().enumerate() {
            let y = self.nodes[idx].position.y;
            self.move_node_preserving_collapsed(
                idx,
                FlowPoint::new(first_x + step * (pos as f32), y),
            );
        }
        indices.len()
    }

    /// Evenly space selected draggable foreground nodes vertically between the
    /// topmost and bottommost selected nodes (requires 3+ selected nodes).
    pub fn distribute_selected_vertically(&mut self) -> usize {
        if !self.interactive || !self.nodes_draggable {
            return 0;
        }
        let mut indices = self.alignable_indices();
        if indices.len() < AlignAction::DistributeV.min_nodes() {
            return 0;
        }
        indices.sort_by(|&a, &b| {
            self.nodes[a]
                .position
                .y
                .total_cmp(&self.nodes[b].position.y)
                .then_with(|| {
                    self.nodes[a]
                        .position
                        .x
                        .total_cmp(&self.nodes[b].position.x)
                })
                .then_with(|| self.nodes[a].id.as_str().cmp(self.nodes[b].id.as_str()))
        });
        let first_y = self.nodes[indices[0]].position.y;
        let last_y = self.nodes[*indices.last().unwrap()].position.y;
        let step = (last_y - first_y) / ((indices.len() - 1) as f32);
        let mutations: Vec<(usize, FlowPoint)> = indices
            .iter()
            .enumerate()
            .filter_map(|(position, &index)| {
                let node = &self.nodes[index];
                let target_y = first_y + step * position as f32;
                let next = self.clamp_node_position(node.position.x, target_y);
                ((next.x - node.position.x).abs() > 0.01 || (next.y - node.position.y).abs() > 0.01)
                    .then_some((index, next))
            })
            .collect();
        if mutations.is_empty() {
            return 0;
        }
        self.push_undo();
        for (index, next) in mutations {
            self.move_node_preserving_collapsed(index, next);
        }
        indices.len()
    }

    /// Apply one of the nine alignment or distribution actions to the selection.
    pub fn apply_alignment(&mut self, action: AlignAction) -> usize {
        match action {
            AlignAction::Left => self.align_selected_left(),
            AlignAction::CenterX => self.align_selected_center_x(),
            AlignAction::Right => self.align_selected_right(),
            AlignAction::Top => self.align_selected_top(),
            AlignAction::MiddleY => self.align_selected_middle_y(),
            AlignAction::Bottom => self.align_selected_bottom(),
            AlignAction::Row => self.align_selected_row(),
            AlignAction::DistributeH => self.distribute_selected_horizontally(),
            AlignAction::DistributeV => self.distribute_selected_vertically(),
        }
    }

    /// Pan and zoom the viewport to frame only the currently selected visible
    /// nodes. Returns `false` if no visible nodes are selected.
    pub fn fit_selection(
        &mut self,
        padding: f32,
        container_width: f32,
        container_height: f32,
    ) -> bool {
        let Some((min_x, min_y, max_x, max_y)) = self.visible_nodes_bounds(true) else {
            return false;
        };
        let bounds_w = (max_x - min_x).max(1.0);
        let bounds_h = (max_y - min_y).max(1.0);
        let avail_w = (container_width - padding * 2.0).max(1.0);
        let avail_h = (container_height - padding * 2.0).max(1.0);
        let zoom = (avail_w / bounds_w)
            .min(avail_h / bounds_h)
            .clamp(self.min_zoom, self.max_zoom.min(1.5));

        let center_x = (min_x + max_x) * 0.5;
        let center_y = (min_y + max_y) * 0.5;
        self.viewport_transition = None;
        self.viewport = Viewport {
            x: container_width * 0.5 - center_x * zoom,
            y: container_height * 0.5 - center_y * zoom,
            zoom,
        };
        true
    }

    /// Delete `node_id` and automatically reconnect every incoming source to
    /// every outgoing target (React Flow's "Delete Middle Node" pattern).
    /// Returns `true` if the node was found and removed.
    pub fn delete_node_reconnect(&mut self, node_id: &NodeId) -> bool {
        let Some(node) = self.get_node(node_id) else {
            return false;
        };
        if !self.interactive || !node.deletable {
            return false;
        }
        let parent_id = node.parent_id.clone();

        self.push_undo();

        let incoming_sources: Vec<(NodeId, Option<SharedString>, Option<u32>)> = self
            .edges
            .iter()
            .filter(|e| e.target == *node_id && e.source != *node_id)
            .map(|e| (e.source.clone(), e.source_handle.clone(), e.color))
            .collect();
        let outgoing_targets: Vec<(NodeId, Option<SharedString>)> = self
            .edges
            .iter()
            .filter(|e| e.source == *node_id && e.target != *node_id)
            .map(|e| (e.target.clone(), e.target_handle.clone()))
            .collect();

        self.remove_node_topology(node_id);
        if let Some(parent_id) = parent_id {
            self.reflow_affected_parents(std::slice::from_ref(&parent_id));
        }
        self.clear_interactions();

        for (src, src_h, color) in &incoming_sources {
            for (dst, dst_h) in &outgoing_targets {
                if src == dst {
                    continue;
                }
                let connection = Connection {
                    source: src.clone(),
                    target: dst.clone(),
                    source_handle: src_h.clone(),
                    target_handle: dst_h.clone(),
                };
                if !self.is_valid_connection(&connection) {
                    continue;
                }
                let mut edge = FlowEdge::new(self.unique_id("bridge"), src.clone(), dst.clone())
                    .stroke_width(2.2)
                    .animated(true);
                edge.source_handle = src_h.clone();
                edge.target_handle = dst_h.clone();
                if let Some(c) = *color {
                    edge.color = Some(c);
                }
                self.edges.push(edge);
            }
        }

        true
    }

    /// Cycle keyboard focus across visible selectable nodes (reading order)
    /// and visible edges (`Tab` / `Shift+Tab`), selecting the newly focused item.
    pub fn focus_next_element(&mut self, reverse: bool) -> Option<FocusedElement> {
        if !self.elements_selectable {
            return None;
        }
        let mut items: Vec<FocusedElement> = Vec::new();
        let mut nodes: Vec<&FlowNode> = self
            .nodes
            .iter()
            .filter(|n| !n.hidden && n.selectable && n.z_index >= 0)
            .collect();
        nodes.sort_by(|a, b| {
            a.position
                .y
                .total_cmp(&b.position.y)
                .then_with(|| a.position.x.total_cmp(&b.position.x))
        });
        for node in nodes {
            items.push(FocusedElement::Node(node.id.clone()));
        }
        for edge in self.edges.iter().filter(|e| !e.hidden && e.selectable) {
            items.push(FocusedElement::Edge(edge.id.clone()));
        }
        if items.is_empty() {
            self.focused_element = None;
            return None;
        }

        let next_idx = match self
            .focused_element
            .as_ref()
            .and_then(|cur| items.iter().position(|item| item == cur))
        {
            Some(idx) => {
                if reverse {
                    if idx == 0 { items.len() - 1 } else { idx - 1 }
                } else {
                    (idx + 1) % items.len()
                }
            }
            None => {
                if reverse {
                    items.len() - 1
                } else {
                    0
                }
            }
        };

        let next = items[next_idx].clone();
        for n in &mut self.nodes {
            n.selected = matches!(&next, FocusedElement::Node(id) if *id == n.id);
        }
        for e in &mut self.edges {
            e.selected = matches!(&next, FocusedElement::Edge(id) if *id == e.id);
        }
        self.focused_element = Some(next.clone());
        Some(next)
    }

    /// Toggle selection on the currently keyboard-focused element (`Enter` / `Space`).
    pub fn toggle_focused_selection(&mut self) -> bool {
        if !self.elements_selectable {
            return false;
        }
        let Some(focused) = self.focused_element.clone() else {
            return false;
        };
        match focused {
            FocusedElement::Node(id) => {
                if let Some(node) = self
                    .get_node_mut(&id)
                    .filter(|node| node.selectable && !node.hidden)
                {
                    node.selected = !node.selected;
                    return true;
                }
            }
            FocusedElement::Edge(id) => {
                if let Some(edge) = self
                    .get_edge_mut(&id)
                    .filter(|edge| edge.selectable && !edge.hidden)
                {
                    edge.selected = !edge.selected;
                    return true;
                }
            }
        }
        false
    }

    /// Clear active keyboard focus ring (`Escape`).
    pub fn clear_focus(&mut self) -> bool {
        self.focused_element.take().is_some()
    }

    /// Jump to a saved bookmark, animating unless reduced motion is requested.
    pub fn jump_to_bookmark(&mut self, index: usize, reduce_motion: bool) -> bool {
        let Some(target) = self.bookmarks.get(index).map(|bookmark| bookmark.viewport) else {
            return false;
        };
        self.animate_viewport_to(
            target,
            if reduce_motion {
                0
            } else {
                CAMERA_TRANSITION_MS
            },
        );
        true
    }

    /// Jump to a saved bookmark by id, animating unless reduced motion is requested.
    pub fn jump_to_bookmark_id(&mut self, id: &str, reduce_motion: bool) -> bool {
        let Some(index) = self.bookmarks.iter().position(|bookmark| bookmark.id == id) else {
            return false;
        };
        self.jump_to_bookmark(index, reduce_motion)
    }

    /// Replace the ephemeral collaborator presence list.
    ///
    /// Invalid entries are dropped, duplicate ids keep the last valid entry in
    /// place, and the list is capped at `MAX_COLLABORATORS`.
    pub fn set_collaborators(&mut self, collaborators: Vec<CollaboratorPresence>) {
        let mut next: Vec<CollaboratorPresence> = Vec::new();
        for collaborator in collaborators {
            if !collaborator.is_valid() {
                continue;
            }
            if let Some(existing) = next
                .iter_mut()
                .find(|existing| existing.id == collaborator.id)
            {
                *existing = collaborator;
            } else {
                next.push(collaborator);
            }
        }
        next.truncate(MAX_COLLABORATORS);
        self.collaborators = next;
    }

    /// Insert or update a collaborator by id. Returns `false` for invalid
    /// presence or when adding a new collaborator beyond `MAX_COLLABORATORS`.
    pub fn upsert_collaborator(&mut self, collaborator: CollaboratorPresence) -> bool {
        if !collaborator.is_valid() {
            return false;
        }
        if let Some(existing) = self
            .collaborators
            .iter_mut()
            .find(|existing| existing.id == collaborator.id)
        {
            *existing = collaborator;
            return true;
        }
        if self.collaborators.len() >= MAX_COLLABORATORS {
            return false;
        }
        self.collaborators.push(collaborator);
        true
    }

    /// Remove a collaborator by id. Returns whether an entry was removed.
    pub fn remove_collaborator(&mut self, id: &str) -> bool {
        let before = self.collaborators.len();
        self.collaborators
            .retain(|collaborator| collaborator.id != id);
        self.collaborators.len() != before
    }

    /// Center the camera on a search result node (or its collapsed proxy).
    pub fn focus_search_node(
        &mut self,
        node_id: &str,
        width: f32,
        height: f32,
        reduce_motion: bool,
    ) -> bool {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return false;
        }
        let Some(visible_id) = self.resolved_endpoint_id(node_id) else {
            return false;
        };
        let Some(node) = self.get_node(&visible_id) else {
            return false;
        };
        let (nw, nh) = node.dimensions();
        let cx = node.position.x + nw * 0.5;
        let cy = node.position.y + nh * 0.5;
        let zoom = if nw > 260.0 || nh > 180.0 {
            ((width / (nw + 112.0)).min(height / (nh + 112.0)))
                .clamp(self.min_zoom, self.max_zoom.min(1.25))
        } else if (0.85..=1.35).contains(&self.viewport.zoom) {
            self.viewport.zoom
        } else {
            1.0_f32.clamp(self.min_zoom, self.max_zoom)
        };
        let target = Viewport {
            x: width * 0.5 - cx * zoom,
            y: height * 0.5 - cy * zoom,
            zoom,
        };
        let duration_ms = if reduce_motion {
            0
        } else {
            CAMERA_TRANSITION_MS
        };
        self.animate_viewport_to(target, duration_ms);
        true
    }

    /// Center the camera on a search result edge, or on the collapsed proxy
    /// boundary for a hidden internal edge.
    pub fn focus_edge_animated(
        &mut self,
        edge_id: &str,
        width: f32,
        height: f32,
        reduce_motion: bool,
    ) -> bool {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return false;
        }
        let Some(edge) = self.edges.iter().find(|edge| edge.id.as_str() == edge_id) else {
            return false;
        };
        if edge.temporary {
            return false;
        }
        if edge.hidden {
            let Some(proxy) = self.resolved_endpoint_id(edge.source.as_str()) else {
                return false;
            };
            return self.focus_search_node(proxy.as_str(), width, height, reduce_motion);
        }
        let Some(bounds) = crate::edges::edge_world_bounds(self, edge) else {
            return false;
        };
        let bw = (bounds.max_x - bounds.min_x).max(40.0);
        let bh = (bounds.max_y - bounds.min_y).max(40.0);
        let cx = (bounds.min_x + bounds.max_x) * 0.5;
        let cy = (bounds.min_y + bounds.max_y) * 0.5;
        let zoom = if (0.8..=1.35).contains(&self.viewport.zoom)
            && bw * self.viewport.zoom <= (width - 120.0).max(40.0)
            && bh * self.viewport.zoom <= (height - 120.0).max(40.0)
        {
            self.viewport.zoom
        } else {
            ((width / (bw + 128.0)).min(height / (bh + 128.0)))
                .clamp(self.min_zoom, self.max_zoom.min(1.25))
        };
        let target = Viewport {
            x: width * 0.5 - cx * zoom,
            y: height * 0.5 - cy * zoom,
            zoom,
        };
        let duration_ms = if reduce_motion {
            0
        } else {
            CAMERA_TRANSITION_MS
        };
        self.animate_viewport_to(target, duration_ms);
        true
    }

    /// Focus a visible named region node, fitting its bounds with padding.
    pub fn focus_region(
        &mut self,
        node_id: &str,
        padding: f32,
        width: f32,
        height: f32,
        reduce_motion: bool,
    ) -> bool {
        if width <= 0.0 || height <= 0.0 || !width.is_finite() || !height.is_finite() {
            return false;
        }
        let Some(node) = self
            .nodes
            .iter()
            .find(|node| !node.hidden && node.id.as_str() == node_id)
        else {
            return false;
        };
        let (node_width, node_height) = node.dimensions();
        if !node_width.is_finite() || !node_height.is_finite() {
            return false;
        }
        let content_width = (node_width + padding * 2.0).max(1.0);
        let content_height = (node_height + padding * 2.0).max(1.0);
        let zoom = (width / content_width)
            .min(height / content_height)
            .clamp(self.min_zoom, self.max_zoom.min(1.5));
        let center_x = node.position.x + node_width * 0.5;
        let center_y = node.position.y + node_height * 0.5;
        let target = Viewport {
            x: width * 0.5 - center_x * zoom,
            y: height * 0.5 - center_y * zoom,
            zoom,
        };
        self.animate_viewport_to(
            target,
            if reduce_motion {
                0
            } else {
                CAMERA_TRANSITION_MS
            },
        );
        true
    }

    /// Start a smooth cubic ease-out viewport transition toward `target`.
    pub fn animate_viewport_to(&mut self, target: Viewport, duration_ms: u64) {
        if duration_ms == 0 {
            self.viewport_transition = None;
            self.set_viewport(target);
            return;
        }
        self.viewport_transition = Some(ViewportTransition {
            from: self.viewport,
            to: Viewport {
                x: target.x,
                y: target.y,
                zoom: target.zoom.clamp(self.min_zoom, self.max_zoom),
            },
            started_at: std::time::Instant::now(),
            duration_ms,
        });
    }

    /// Advance any active viewport transition using cubic ease-out.
    /// Returns `true` while the transition is still in progress.
    pub fn step_viewport_transition(&mut self, now: std::time::Instant) -> bool {
        let Some(tr) = self.viewport_transition else {
            return false;
        };
        let elapsed_ms = now.saturating_duration_since(tr.started_at).as_secs_f32() * 1000.0;
        let t = (elapsed_ms / (tr.duration_ms.max(1) as f32)).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        let vp = Viewport {
            x: tr.from.x + (tr.to.x - tr.from.x) * ease,
            y: tr.from.y + (tr.to.y - tr.from.y) * ease,
            zoom: tr.from.zoom + (tr.to.zoom - tr.from.zoom) * ease,
        };
        self.apply_viewport_raw(vp);
        if t >= 1.0 {
            self.viewport_transition = None;
            false
        } else {
            true
        }
    }

    fn animate_viewport_change(
        &mut self,
        duration_ms: u64,
        apply: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        let start = self.viewport;
        if !apply(self) {
            return false;
        }
        let target = self.viewport;
        self.viewport = start;
        self.animate_viewport_to(target, duration_ms);
        true
    }

    /// Smoothly animate `fit_view` over `duration_ms` milliseconds.
    pub fn fit_view_animated(
        &mut self,
        padding: f32,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) {
        self.animate_viewport_change(duration_ms, |s| {
            s.fit_view(padding, container_width, container_height);
            true
        });
    }

    /// Smoothly animate `fit_selection` over `duration_ms` milliseconds.
    pub fn fit_selection_animated(
        &mut self,
        padding: f32,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) -> bool {
        self.animate_viewport_change(duration_ms, |s| {
            s.fit_selection(padding, container_width, container_height)
        })
    }

    /// Smoothly animate `focus_node` over `duration_ms` milliseconds.
    pub fn focus_node_animated(
        &mut self,
        node_id: &NodeId,
        target_zoom: f32,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) -> bool {
        self.animate_viewport_change(duration_ms, |s| {
            s.focus_node(node_id, container_width, container_height, target_zoom)
        })
    }

    /// Smoothly animate `zoom_in` over `duration_ms` milliseconds.
    pub fn zoom_in_animated(
        &mut self,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) {
        self.animate_viewport_change(duration_ms, |s| {
            s.zoom_in(container_width, container_height);
            true
        });
    }

    /// Smoothly animate `zoom_out` over `duration_ms` milliseconds.
    pub fn zoom_out_animated(
        &mut self,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) {
        self.animate_viewport_change(duration_ms, |s| {
            s.zoom_out(container_width, container_height);
            true
        });
    }

    /// Append an editable bend waypoint (in flow coordinates) to an edge.
    pub fn add_edge_waypoint(&mut self, edge_id: &EdgeId, point: FlowPoint) -> bool {
        if self.get_edge_mut(edge_id).is_none() {
            return false;
        }
        self.push_undo();
        if let Some(edge) = self.get_edge_mut(edge_id) {
            edge.waypoints.push(point);
        }
        true
    }

    /// Remove all editable bend waypoints from an edge.
    pub fn clear_edge_waypoints(&mut self, edge_id: &EdgeId) -> bool {
        let has_wp = self
            .edges
            .iter()
            .any(|e| e.id == *edge_id && !e.waypoints.is_empty());
        if !has_wp {
            return false;
        }
        self.push_undo();
        if let Some(edge) = self.get_edge_mut(edge_id) {
            edge.waypoints.clear();
        }
        true
    }

    /// Remove all edges marked `temporary = true`. Returns the number removed.
    pub fn clear_temporary_edges(&mut self) -> usize {
        let before = self.edges.len();
        self.edges.retain(|e| !e.temporary);
        before - self.edges.len()
    }

    /// Return the IDs of all visible foreground nodes whose flow-space bounding
    /// box overlaps `node_id` (React Flow `getIntersectingNodes`).
    pub fn get_intersecting_nodes(&self, node_id: &NodeId) -> Vec<NodeId> {
        let Some(target) = self.get_node(node_id) else {
            return Vec::new();
        };
        self.nodes
            .iter()
            .filter(|n| !n.hidden && n.z_index >= 0 && n.id != *node_id && target.intersects(n))
            .map(|n| n.id.clone())
            .collect()
    }

    fn presentation_frame_references_exist(&self, frame: &PresentationFrame) -> bool {
        if let Some(target) = &frame.target_node
            && self.get_node(target).is_none()
        {
            return false;
        }
        if frame
            .reveal_nodes
            .iter()
            .any(|id| self.get_node(id).is_none())
        {
            return false;
        }
        if frame
            .journey_edges
            .iter()
            .any(|id| !self.edges.iter().any(|edge| edge.id == *id))
        {
            return false;
        }
        true
    }

    fn validate_presentation_frames(&self, frames: &[PresentationFrame]) -> bool {
        if frames.len() > MAX_PRESENTATION_FRAMES {
            return false;
        }
        let mut ids: HashSet<&str> = HashSet::with_capacity(frames.len());
        frames.iter().all(|frame| {
            frame.is_valid()
                && ids.insert(frame.id.as_str())
                && self.presentation_frame_references_exist(frame)
        })
    }

    fn refresh_active_presentation(&mut self) {
        if !self.presentation.active {
            return;
        }
        if self.presentation_frames.is_empty() {
            self.presentation.clear();
            return;
        }
        let paused = self.presentation.paused;
        let started_at = self.presentation.started_at;
        let index = self
            .presentation
            .frame_index
            .min(self.presentation_frames.len() - 1);
        let Some(mut next) = self.compute_presentation_playback(index) else {
            self.presentation.clear();
            return;
        };
        next.paused = paused;
        next.started_at = started_at;
        self.presentation = next;
    }

    fn prune_presentation_frames(
        &mut self,
        removed_nodes: &HashSet<NodeId>,
        removed_edges: &HashSet<EdgeId>,
    ) {
        if !removed_nodes.is_empty() || !removed_edges.is_empty() {
            for frame in &mut self.presentation_frames {
                frame.reveal_nodes.retain(|id| !removed_nodes.contains(id));
                if frame
                    .target_node
                    .as_ref()
                    .is_some_and(|id| removed_nodes.contains(id))
                {
                    frame.target_node = None;
                }
                frame.journey_edges.retain(|id| !removed_edges.contains(id));
            }
        }
        if self.presentation.active {
            if self.presentation_frames.is_empty() {
                self.presentation.clear();
            } else {
                self.refresh_active_presentation();
            }
        }
    }

    /// Replace all presentation frames in one undoable edit.
    pub fn set_presentation_frames(&mut self, frames: Vec<PresentationFrame>) -> bool {
        if !self.validate_presentation_frames(&frames) || self.presentation_frames == frames {
            return false;
        }
        self.push_undo();
        self.presentation_frames = frames;
        self.refresh_active_presentation();
        true
    }

    /// Return a stable unused identifier for a new presentation frame.
    pub fn unique_presentation_frame_id(&self) -> String {
        let mut index = 1usize;
        loop {
            let candidate = format!("slide-{index}");
            if !self
                .presentation_frames
                .iter()
                .any(|frame| frame.id == candidate)
            {
                return candidate;
            }
            index += 1;
        }
    }

    /// Order an arbitrary selection of edges along their directed flow.
    pub fn order_journey_edges(&self, edge_ids: &[EdgeId]) -> Vec<EdgeId> {
        let wanted: HashSet<&str> = edge_ids.iter().map(|id| id.as_str()).collect();
        let mut remaining: Vec<usize> = self
            .edges
            .iter()
            .enumerate()
            .filter(|(_, edge)| wanted.contains(edge.id.as_str()))
            .map(|(index, _)| index)
            .collect();
        let mut ordered = Vec::with_capacity(remaining.len());
        while !remaining.is_empty() {
            let pos = remaining
                .iter()
                .position(|&index| {
                    let source = &self.edges[index].source;
                    !remaining
                        .iter()
                        .any(|&other| self.edges[other].target == *source)
                })
                .unwrap_or(0);
            let edge_index = remaining.remove(pos);
            ordered.push(self.edges[edge_index].id.clone());
        }
        ordered
    }

    /// Capture the current selection and viewport as a new presentation frame.
    pub fn capture_presentation_frame(
        &mut self,
        title: impl Into<String>,
        notes: impl Into<String>,
        progressive: bool,
    ) -> Option<String> {
        if self.presentation_frames.len() >= MAX_PRESENTATION_FRAMES {
            return None;
        }
        let title = title.into();
        let title = title.trim().to_string();
        let notes = notes.into();
        let mut reveal_nodes: Vec<NodeId> = Vec::new();
        let mut seen_nodes: HashSet<NodeId> = HashSet::new();
        for node in &self.nodes {
            if node.selected
                && !node.hidden
                && !node.user_hidden
                && node.stroke_points.is_empty()
                && seen_nodes.insert(node.id.clone())
            {
                reveal_nodes.push(node.id.clone());
            }
        }
        let selected_edges: Vec<EdgeId> = self
            .edges
            .iter()
            .filter(|edge| edge.selected && !edge.hidden && !edge.temporary)
            .map(|edge| edge.id.clone())
            .collect();
        let journey_edges = self.order_journey_edges(&selected_edges);
        for edge_id in &journey_edges {
            let Some(edge) = self.edges.iter().find(|edge| edge.id == *edge_id) else {
                continue;
            };
            for endpoint in [&edge.source, &edge.target] {
                if self.get_node(endpoint).is_some() && seen_nodes.insert(endpoint.clone()) {
                    reveal_nodes.push(endpoint.clone());
                }
            }
        }
        let progressive = progressive && (!reveal_nodes.is_empty() || !journey_edges.is_empty());
        let id = self.unique_presentation_frame_id();
        let frame = PresentationFrame {
            id: id.clone(),
            title,
            notes,
            viewport: Some(self.viewport),
            target_node: None,
            reveal_nodes,
            progressive,
            journey_edges,
        };
        if !frame.is_valid() || !self.presentation_frame_references_exist(&frame) {
            return None;
        }
        self.push_undo();
        self.presentation_frames.push(frame);
        self.refresh_active_presentation();
        Some(id)
    }

    /// Replace an existing presentation frame in one undoable edit.
    pub fn update_presentation_frame(&mut self, id: &str, updated: PresentationFrame) -> bool {
        let Some(index) = self
            .presentation_frames
            .iter()
            .position(|frame| frame.id == id)
        else {
            return false;
        };
        if !updated.is_valid() || !self.presentation_frame_references_exist(&updated) {
            return false;
        }
        if self
            .presentation_frames
            .iter()
            .enumerate()
            .any(|(other_index, frame)| other_index != index && frame.id == updated.id)
        {
            return false;
        }
        if self.presentation_frames[index] == updated {
            return false;
        }
        self.push_undo();
        self.presentation_frames[index] = updated;
        if self.presentation.active && self.presentation.frame_index == index {
            self.presentation.started_at = std::time::Instant::now();
            self.presentation.paused = false;
        }
        self.refresh_active_presentation();
        true
    }

    /// Remove a presentation frame by id, keeping active playback consistent.
    pub fn remove_presentation_frame(&mut self, id: &str) -> bool {
        let Some(index) = self
            .presentation_frames
            .iter()
            .position(|frame| frame.id == id)
        else {
            return false;
        };
        self.push_undo();
        self.presentation_frames.remove(index);
        if self.presentation.active {
            if self.presentation_frames.is_empty() {
                self.presentation.clear();
            } else {
                let old = self.presentation.frame_index;
                let next = if old > index {
                    old - 1
                } else {
                    old.min(self.presentation_frames.len() - 1)
                };
                if next != old || old == index {
                    self.presentation.started_at = std::time::Instant::now();
                    self.presentation.paused = false;
                }
                self.presentation.frame_index = next;
                self.refresh_active_presentation();
            }
        }
        true
    }

    /// Reorder presentation frames in one undoable edit.
    pub fn move_presentation_frame(&mut self, from: usize, to: usize) -> bool {
        let len = self.presentation_frames.len();
        if from >= len || to >= len || from == to {
            return false;
        }
        let active_id = if self.presentation.active {
            self.presentation_frames
                .get(self.presentation.frame_index)
                .map(|frame| frame.id.clone())
        } else {
            None
        };
        self.push_undo();
        let frame = self.presentation_frames.remove(from);
        self.presentation_frames.insert(to, frame);
        if self.presentation.active {
            if let Some(id) = active_id
                && let Some(index) = self
                    .presentation_frames
                    .iter()
                    .position(|frame| frame.id == id)
                && index != self.presentation.frame_index
            {
                self.presentation.frame_index = index;
                self.presentation.started_at = std::time::Instant::now();
                self.presentation.paused = false;
            }
            self.refresh_active_presentation();
        }
        true
    }

    /// Build a deterministic topology-aware default presentation walkthrough.
    pub fn build_default_presentation_frames(&self) -> Vec<PresentationFrame> {
        let visible: Vec<&FlowNode> = self
            .nodes
            .iter()
            .filter(|node| !node.hidden && !node.user_hidden && node.stroke_points.is_empty())
            .collect();
        if visible.is_empty() {
            return Vec::new();
        }
        let non_boundary: Vec<&FlowNode> = visible
            .iter()
            .copied()
            .filter(|node| !self.is_boundary_container(node.id.as_str()))
            .collect();
        let mut selected_nodes: Vec<&FlowNode> = if non_boundary.is_empty() {
            visible
        } else {
            non_boundary
        };
        selected_nodes.sort_by(|a, b| {
            a.position
                .x
                .total_cmp(&b.position.x)
                .then_with(|| a.position.y.total_cmp(&b.position.y))
                .then_with(|| a.id.as_str().cmp(b.id.as_str()))
        });
        let node_set: HashSet<&str> = selected_nodes.iter().map(|node| node.id.as_str()).collect();
        let visible_edges: Vec<&FlowEdge> = self
            .edges
            .iter()
            .filter(|edge| {
                !edge.hidden
                    && !edge.temporary
                    && node_set.contains(edge.source.as_str())
                    && node_set.contains(edge.target.as_str())
            })
            .collect();

        let mut indegree: HashMap<&str, usize> = selected_nodes
            .iter()
            .map(|node| (node.id.as_str(), 0usize))
            .collect();
        let mut outgoing: HashMap<&str, Vec<&FlowEdge>> = HashMap::new();
        for edge in &visible_edges {
            if let Some(count) = indegree.get_mut(edge.target.as_str()) {
                *count += 1;
            }
            outgoing
                .entry(edge.source.as_str())
                .or_default()
                .push(*edge);
        }

        let mut ranks: HashMap<&str, usize> = HashMap::with_capacity(selected_nodes.len());
        let mut remaining: Vec<usize> = (0..selected_nodes.len()).collect();
        while !remaining.is_empty() {
            let chosen = remaining
                .iter()
                .copied()
                .filter(|&index| {
                    indegree
                        .get(selected_nodes[index].id.as_str())
                        .copied()
                        .unwrap_or(0)
                        == 0
                })
                .min()
                .or_else(|| remaining.iter().copied().min())
                .unwrap_or(0);
            let chosen_id = selected_nodes[chosen].id.as_str();
            let rank = visible_edges
                .iter()
                .filter(|edge| edge.target.as_str() == chosen_id)
                .filter_map(|edge| ranks.get(edge.source.as_str()).map(|rank| rank + 1))
                .max()
                .unwrap_or(0);
            ranks.insert(chosen_id, rank);
            remaining.retain(|&index| index != chosen);
            if let Some(count) = indegree.get_mut(chosen_id) {
                *count = 0;
            }
            if let Some(edges) = outgoing.get(chosen_id) {
                for edge in edges {
                    if edge.target.as_str() != chosen_id
                        && let Some(count) = indegree.get_mut(edge.target.as_str())
                    {
                        *count = count.saturating_sub(1);
                    }
                }
            }
        }

        let max_rank = ranks.values().copied().max().unwrap_or(0);
        let rank_groups: Vec<Vec<usize>> = (0..=max_rank)
            .filter_map(|rank| {
                let group: Vec<usize> = (0..selected_nodes.len())
                    .filter(|&index| ranks.get(selected_nodes[index].id.as_str()) == Some(&rank))
                    .collect();
                (!group.is_empty()).then_some(group)
            })
            .collect();
        if rank_groups.is_empty() {
            return Vec::new();
        }
        let step_count = rank_groups.len().min(6);
        let mut bucket_nodes: Vec<Vec<usize>> = vec![Vec::new(); step_count];
        let mut bucket_rank_min: Vec<usize> = vec![usize::MAX; step_count];
        for (rank_index, group) in rank_groups.iter().enumerate() {
            let bucket = rank_index * step_count / rank_groups.len();
            bucket_nodes[bucket].extend(group.iter().copied());
            bucket_rank_min[bucket] = bucket_rank_min[bucket].min(rank_index);
        }

        let mut frames: Vec<PresentationFrame> = Vec::new();
        frames.push(PresentationFrame {
            id: "overview".into(),
            title: "Overview".into(),
            notes: "Full architecture overview".into(),
            viewport: None,
            target_node: None,
            reveal_nodes: Vec::new(),
            progressive: false,
            journey_edges: Vec::new(),
        });
        let mut revealed_before: HashSet<&str> = HashSet::new();
        for (step, nodes_in_step) in bucket_nodes.iter().enumerate() {
            if nodes_in_step.is_empty() {
                continue;
            }
            let mut sorted_nodes = nodes_in_step.clone();
            sorted_nodes.sort_unstable();
            let reveal_nodes: Vec<NodeId> = sorted_nodes
                .iter()
                .map(|&index| selected_nodes[index].id.clone())
                .collect();
            let current_set: HashSet<&str> = sorted_nodes
                .iter()
                .map(|&index| selected_nodes[index].id.as_str())
                .collect();
            let min_rank = bucket_rank_min[step];
            let journey_candidates: Vec<EdgeId> = visible_edges
                .iter()
                .filter(|edge| {
                    if !current_set.contains(edge.target.as_str()) {
                        return false;
                    }
                    if revealed_before.contains(edge.source.as_str()) {
                        return true;
                    }
                    current_set.contains(edge.source.as_str())
                        && ranks
                            .get(edge.source.as_str())
                            .copied()
                            .unwrap_or(usize::MAX)
                            < ranks
                                .get(edge.target.as_str())
                                .copied()
                                .unwrap_or(usize::MAX)
                        && ranks
                            .get(edge.target.as_str())
                            .copied()
                            .unwrap_or(usize::MAX)
                            >= min_rank
                })
                .map(|edge| edge.id.clone())
                .collect();
            let journey_edges = self.order_journey_edges(&journey_candidates);
            frames.push(PresentationFrame {
                id: format!("step-{}", step + 1),
                title: format!("Step {}", step + 1),
                notes: String::new(),
                viewport: None,
                target_node: None,
                reveal_nodes,
                progressive: true,
                journey_edges,
            });
            for &index in &sorted_nodes {
                revealed_before.insert(selected_nodes[index].id.as_str());
            }
        }

        let incoming: HashSet<&str> = visible_edges
            .iter()
            .map(|edge| edge.target.as_str())
            .collect();
        let sinks: HashSet<&str> = selected_nodes
            .iter()
            .filter(|node| !outgoing.contains_key(node.id.as_str()))
            .map(|node| node.id.as_str())
            .collect();
        let mut starts: Vec<&str> = selected_nodes
            .iter()
            .filter(|node| {
                !incoming.contains(node.id.as_str()) && outgoing.contains_key(node.id.as_str())
            })
            .map(|node| node.id.as_str())
            .collect();
        if starts.is_empty() {
            starts = selected_nodes.iter().map(|node| node.id.as_str()).collect();
        }
        let has_sinks = !sinks.is_empty();
        let journey_path =
            find_longest_presentation_journey(&outgoing, &starts, &sinks, has_sinks, 12);
        if journey_path.len() >= 2 {
            let already_covered = frames.last().is_some_and(|last| {
                last.journey_edges == journey_path
                    || journey_path
                        .iter()
                        .all(|id| last.journey_edges.contains(id))
            });
            if !already_covered {
                let mut reveal_nodes: Vec<NodeId> = Vec::new();
                let mut seen: HashSet<NodeId> = HashSet::new();
                if let Some(first) = self.edges.iter().find(|edge| edge.id == journey_path[0])
                    && seen.insert(first.source.clone())
                {
                    reveal_nodes.push(first.source.clone());
                }
                for edge_id in &journey_path {
                    if let Some(edge) = self.edges.iter().find(|edge| edge.id == *edge_id)
                        && seen.insert(edge.target.clone())
                    {
                        reveal_nodes.push(edge.target.clone());
                    }
                }
                frames.push(PresentationFrame {
                    id: "journey".into(),
                    title: "End-to-end request journey".into(),
                    notes: String::new(),
                    viewport: None,
                    target_node: None,
                    reveal_nodes,
                    progressive: true,
                    journey_edges: journey_path,
                });
            }
        }
        frames
    }

    /// Generate and store the default presentation walkthrough as one undo step.
    pub fn generate_default_presentation(&mut self) -> usize {
        let frames = self.build_default_presentation_frames();
        if frames.is_empty() {
            return 0;
        }
        let count = frames.len();
        self.set_presentation_frames(frames);
        count
    }

    /// Compute the ephemeral playback state for a presentation frame.
    pub fn compute_presentation_playback(
        &self,
        frame_index: usize,
    ) -> Option<PresentationPlayback> {
        let frame = self.presentation_frames.get(frame_index)?;
        let mut focus_nodes: HashSet<NodeId> = HashSet::new();
        for id in &frame.reveal_nodes {
            if self.get_node(id).is_some() {
                focus_nodes.insert(id.clone());
            }
        }
        if let Some(target) = &frame.target_node
            && self.get_node(target).is_some()
        {
            focus_nodes.insert(target.clone());
        }
        let journey_edges: Vec<EdgeId> = frame
            .journey_edges
            .iter()
            .filter(|id| self.edges.iter().any(|edge| edge.id == **id))
            .cloned()
            .collect();
        for edge_id in &journey_edges {
            let Some(edge) = self.edges.iter().find(|edge| edge.id == *edge_id) else {
                continue;
            };
            if self.get_node(&edge.source).is_some() {
                focus_nodes.insert(edge.source.clone());
            }
            if self.get_node(&edge.target).is_some() {
                focus_nodes.insert(edge.target.clone());
            }
        }
        let dim_unrevealed = frame.progressive;
        let revealed_nodes: HashSet<NodeId> = if frame.progressive {
            let mut revealed = HashSet::new();
            for earlier in self.presentation_frames.iter().take(frame_index + 1) {
                if !earlier.progressive {
                    continue;
                }
                for id in &earlier.reveal_nodes {
                    if self.get_node(id).is_some() {
                        revealed.insert(id.clone());
                    }
                }
                if let Some(target) = &earlier.target_node
                    && self.get_node(target).is_some()
                {
                    revealed.insert(target.clone());
                }
                for edge_id in &earlier.journey_edges {
                    let Some(edge) = self.edges.iter().find(|edge| edge.id == *edge_id) else {
                        continue;
                    };
                    if self.get_node(&edge.source).is_some() {
                        revealed.insert(edge.source.clone());
                    }
                    if self.get_node(&edge.target).is_some() {
                        revealed.insert(edge.target.clone());
                    }
                }
            }
            revealed.extend(focus_nodes.iter().cloned());
            let base: Vec<NodeId> = revealed.iter().cloned().collect();
            let mut extra: HashSet<NodeId> = HashSet::new();
            for id in &base {
                if let Some(node) = self.get_node(id) {
                    let mut cursor = node.parent_id.clone();
                    let mut steps = 0;
                    while let Some(parent_id) = cursor {
                        if steps >= 32 {
                            break;
                        }
                        steps += 1;
                        let Some(ancestor) = self.get_node(&parent_id) else {
                            break;
                        };
                        if ancestor.node_type.as_deref() == Some("Boundary")
                            || self.is_boundary_container(ancestor.id.as_str())
                        {
                            extra.insert(ancestor.id.clone());
                        }
                        cursor = ancestor.parent_id.clone();
                    }
                }
                if let Some(proxy) = self.resolved_endpoint_id(id.as_str()) {
                    extra.insert(proxy);
                }
            }
            revealed.extend(extra);
            revealed
        } else {
            focus_nodes.clone()
        };
        let mut revealed_edges: HashSet<EdgeId> = journey_edges.iter().cloned().collect();
        if dim_unrevealed {
            for edge in &self.edges {
                let (Some(source), Some(target)) = (
                    self.resolved_endpoint_id(edge.source.as_str()),
                    self.resolved_endpoint_id(edge.target.as_str()),
                ) else {
                    continue;
                };
                if revealed_nodes.contains(&source) && revealed_nodes.contains(&target) {
                    revealed_edges.insert(edge.id.clone());
                }
            }
        }
        Some(PresentationPlayback {
            active: true,
            frame_index,
            revealed_nodes,
            focus_nodes,
            revealed_edges,
            journey_edges,
            dim_unrevealed,
            started_at: std::time::Instant::now(),
            paused: false,
        })
    }

    /// Start presenting at a frame index.
    pub fn start_presentation(
        &mut self,
        frame_index: usize,
        container_w: f32,
        container_h: f32,
        reduce_motion: bool,
    ) -> bool {
        self.goto_presentation_frame(frame_index, container_w, container_h, reduce_motion)
    }

    /// Jump to a presentation frame, updating playback and framing the camera.
    pub fn goto_presentation_frame(
        &mut self,
        frame_index: usize,
        container_w: f32,
        container_h: f32,
        reduce_motion: bool,
    ) -> bool {
        let Some(playback) = self.compute_presentation_playback(frame_index) else {
            return false;
        };
        let frame = self.presentation_frames[frame_index].clone();
        self.presentation = playback;
        self.clear_selection();
        self.search_highlight.clear();
        self.isolated_layer = None;
        self.focused_element = None;
        self.context_menu = None;
        let duration_ms = if reduce_motion {
            0
        } else {
            CAMERA_TRANSITION_MS
        };
        if let Some(viewport) = frame.viewport {
            self.animate_viewport_to(viewport, duration_ms);
            return true;
        }
        if let Some(target) = frame.target_node.as_ref()
            && self.focus_region(
                target.as_str(),
                56.0,
                container_w,
                container_h,
                reduce_motion,
            )
        {
            return true;
        }
        let focus_ids: Vec<NodeId> = self.presentation.focus_nodes.iter().cloned().collect();
        if !focus_ids.is_empty()
            && self.fit_nodes_animated(&focus_ids, 72.0, container_w, container_h, duration_ms)
        {
            return true;
        }
        self.fit_view_animated(56.0, container_w, container_h, duration_ms);
        true
    }

    fn fit_nodes_animated(
        &mut self,
        node_ids: &[NodeId],
        padding: f32,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) -> bool {
        if !container_width.is_finite()
            || !container_height.is_finite()
            || container_width <= 0.0
            || container_height <= 0.0
        {
            return false;
        }
        let mut resolved_ids: Vec<NodeId> = Vec::new();
        for id in node_ids {
            let Some(visible_id) = self.resolved_endpoint_id(id.as_str()) else {
                continue;
            };
            if !resolved_ids.contains(&visible_id) {
                resolved_ids.push(visible_id);
            }
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut any = false;
        for id in &resolved_ids {
            let Some(node) = self.get_node(id) else {
                continue;
            };
            if node.hidden || node.user_hidden {
                continue;
            }
            let (width, height) = node.dimensions();
            if !width.is_finite()
                || !height.is_finite()
                || !node.position.x.is_finite()
                || !node.position.y.is_finite()
            {
                continue;
            }
            min_x = min_x.min(node.position.x);
            min_y = min_y.min(node.position.y);
            max_x = max_x.max(node.position.x + width);
            max_y = max_y.max(node.position.y + height);
            any = true;
        }
        if !any {
            return false;
        }
        let content_width = (max_x - min_x + padding * 2.0).max(1.0);
        let content_height = (max_y - min_y + padding * 2.0).max(1.0);
        let zoom = (container_width / content_width)
            .min(container_height / content_height)
            .clamp(self.min_zoom, self.max_zoom.min(1.35));
        let target = Viewport {
            x: (container_width - content_width * zoom) / 2.0 - (min_x - padding) * zoom,
            y: (container_height - content_height * zoom) / 2.0 - (min_y - padding) * zoom,
            zoom,
        };
        self.animate_viewport_to(target, duration_ms);
        true
    }

    /// Step forward or backward through presentation frames.
    pub fn step_presentation(
        &mut self,
        delta: isize,
        container_w: f32,
        container_h: f32,
        reduce_motion: bool,
    ) -> bool {
        if !self.presentation.active || self.presentation_frames.is_empty() {
            return false;
        }
        let len = self.presentation_frames.len() as isize;
        let current = self.presentation.frame_index as isize;
        let next = current.saturating_add(delta).clamp(0, len - 1);
        if next == current {
            return false;
        }
        self.goto_presentation_frame(next as usize, container_w, container_h, reduce_motion)
    }

    /// Toggle the presentation journey animation pause state.
    pub fn toggle_presentation_pause(&mut self) -> bool {
        if !self.presentation.active {
            return false;
        }
        self.presentation.paused = !self.presentation.paused;
        if !self.presentation.paused {
            self.presentation.started_at = std::time::Instant::now();
        }
        true
    }

    /// Stop presentation playback and clear its ephemeral state.
    pub fn stop_presentation(&mut self) -> bool {
        let was_active = self.presentation.active;
        self.presentation.clear();
        was_active
    }

    /// Build an immutable snapshot of the current document state.
    pub fn build_version_snapshot(
        &self,
        id: impl Into<String>,
        label: impl Into<String>,
        trigger: SnapshotTrigger,
        created_at: u64,
    ) -> VersionSnapshot {
        let nodes = self
            .nodes
            .iter()
            .map(|node| {
                let mut node = node.clone();
                node.selected = false;
                node.dragging = false;
                if node.width.is_none() {
                    node.width = node.measured_width.map(|value| value.as_f32());
                }
                if node.height.is_none() {
                    node.height = node.measured_height.map(|value| value.as_f32());
                }
                node.measured_width = None;
                node.measured_height = None;
                node
            })
            .collect();
        let edges = self
            .edges
            .iter()
            .map(|edge| {
                let mut edge = edge.clone();
                edge.selected = false;
                edge
            })
            .collect();
        VersionSnapshot {
            id: id.into(),
            label: label.into(),
            created_at,
            trigger,
            nodes,
            edges,
            paper: (!self.paper.is_default()).then_some(self.paper),
            style: self.style,
            design_system: self.design_system.clone(),
            bookmarks: self.bookmarks.clone(),
            expanded_trunks: self.expanded_trunks.clone(),
            layout_constraints: self.layout_constraints.clone(),
            presentation_frames: self.presentation_frames.clone(),
            components: self.components.clone(),
            tool_defaults: self.tool_defaults.clone(),
        }
    }

    fn next_snapshot_index(&self) -> usize {
        self.version_snapshots
            .iter()
            .filter_map(|snapshot| snapshot.id.strip_prefix("snap-"))
            .filter_map(|suffix| suffix.parse::<usize>().ok())
            .filter(|index| *index > 0)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
            .max(1)
    }

    /// Capture and store a new version snapshot, enforcing the snapshot cap.
    pub fn capture_version_snapshot(
        &mut self,
        label: impl Into<String>,
        trigger: SnapshotTrigger,
        created_at: u64,
    ) -> VersionSnapshot {
        let index = self.next_snapshot_index();
        let raw: String = label
            .into()
            .chars()
            .filter(|character| !character.is_control())
            .collect();
        let trimmed = raw.trim();
        let mut label: String = trimmed.chars().take(MAX_SNAPSHOT_LABEL_LEN).collect();
        label = label.trim().to_string();
        if !is_valid_snapshot_label(&label) {
            let fallback = match trigger {
                SnapshotTrigger::Checkpoint => format!("Checkpoint {index}"),
                SnapshotTrigger::Save => "Saved".to_string(),
                SnapshotTrigger::Auto => "Auto snapshot".to_string(),
            };
            label = fallback
                .chars()
                .filter(|character| !character.is_control())
                .take(MAX_SNAPSHOT_LABEL_LEN)
                .collect::<String>()
                .trim()
                .to_string();
        }
        while self.version_snapshots.len() >= MAX_VERSION_SNAPSHOTS {
            let remove_index = self
                .version_snapshots
                .iter()
                .position(|snapshot| snapshot.trigger != SnapshotTrigger::Checkpoint)
                .unwrap_or(0);
            self.version_snapshots.remove(remove_index);
        }
        let id = format!("snap-{index}");
        let snapshot = self.build_version_snapshot(id, label, trigger, created_at);
        self.version_snapshots.push(snapshot.clone());
        snapshot
    }

    /// Record a save snapshot unless the document is empty or unchanged since the last snapshot.
    pub fn record_save_snapshot(
        &mut self,
        label: impl Into<String>,
        created_at: u64,
    ) -> Option<VersionSnapshot> {
        if self.nodes.is_empty() && self.edges.is_empty() {
            return None;
        }
        let label = label.into();
        let candidate =
            self.build_version_snapshot("", label.clone(), SnapshotTrigger::Save, created_at);
        if self
            .version_snapshots
            .last()
            .is_some_and(|last| last.content_matches(&candidate))
        {
            return None;
        }
        Some(self.capture_version_snapshot(label, SnapshotTrigger::Save, created_at))
    }

    /// Rename a stored snapshot, rejecting blank, invalid, or unchanged labels.
    pub fn rename_version_snapshot(&mut self, id: &str, label: &str) -> bool {
        let trimmed = label.trim();
        if !is_valid_snapshot_label(trimmed) {
            return false;
        }
        let Some(snapshot) = self
            .version_snapshots
            .iter_mut()
            .find(|snapshot| snapshot.id == id)
        else {
            return false;
        };
        if snapshot.label == trimmed {
            return false;
        }
        snapshot.label = trimmed.to_string();
        true
    }

    /// Remove a stored snapshot by ID.
    pub fn delete_version_snapshot(&mut self, id: &str) -> bool {
        let Some(index) = self
            .version_snapshots
            .iter()
            .position(|snapshot| snapshot.id == id)
        else {
            return false;
        };
        self.version_snapshots.remove(index);
        true
    }

    /// Replace the document's stored version snapshots.
    pub fn set_version_snapshots(&mut self, snapshots: Vec<VersionSnapshot>) {
        self.version_snapshots = snapshots;
    }

    /// Replace the ephemeral snapshot-diff highlight overlay.
    pub fn set_version_diff(&mut self, overlay: VersionDiffOverlay) {
        self.version_diff = overlay;
    }

    /// Clear the ephemeral snapshot-diff highlight overlay.
    pub fn clear_version_diff(&mut self) {
        self.version_diff.clear();
    }

    /// Compare the live document against a stored snapshot.
    pub fn diff_against_snapshot(&self, snapshot: &VersionSnapshot) -> SnapshotDiff {
        let live_nodes: HashMap<&str, &FlowNode> = self
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node))
            .collect();
        let mut deleted_nodes: Vec<SnapshotNodeDiff> = Vec::new();
        let mut modified_nodes: Vec<SnapshotNodeDiff> = Vec::new();
        let mut added_nodes: Vec<SnapshotNodeDiff> = Vec::new();
        let mut unchanged_nodes = 0usize;
        for snap_node in &snapshot.nodes {
            match live_nodes.get(snap_node.id.as_str()) {
                None => deleted_nodes.push(SnapshotNodeDiff {
                    id: snap_node.id.clone(),
                    label: snapshot_node_label(snap_node),
                    node_type: snap_node
                        .node_type
                        .as_deref()
                        .unwrap_or_default()
                        .to_string(),
                    status: DiffStatus::Deleted,
                    summary: "Deleted since snapshot".to_string(),
                    connected_edges: snapshot
                        .edges
                        .iter()
                        .filter(|edge| edge.source == snap_node.id || edge.target == snap_node.id)
                        .count(),
                }),
                Some(live) => {
                    let reasons = node_diff_reasons(live, snap_node);
                    if reasons.is_empty() {
                        unchanged_nodes += 1;
                    } else {
                        modified_nodes.push(SnapshotNodeDiff {
                            id: live.id.clone(),
                            label: snapshot_node_label(live),
                            node_type: live.node_type.as_deref().unwrap_or_default().to_string(),
                            status: DiffStatus::Modified,
                            summary: join_diff_reasons(reasons),
                            connected_edges: self
                                .edges
                                .iter()
                                .filter(|edge| edge.source == live.id || edge.target == live.id)
                                .count(),
                        });
                    }
                }
            }
        }
        let snapshot_node_ids: HashSet<&str> =
            snapshot.nodes.iter().map(|node| node.id.as_str()).collect();
        for live in &self.nodes {
            if !snapshot_node_ids.contains(live.id.as_str()) {
                added_nodes.push(SnapshotNodeDiff {
                    id: live.id.clone(),
                    label: snapshot_node_label(live),
                    node_type: live.node_type.as_deref().unwrap_or_default().to_string(),
                    status: DiffStatus::Added,
                    summary: "Added since snapshot".to_string(),
                    connected_edges: self
                        .edges
                        .iter()
                        .filter(|edge| edge.source == live.id || edge.target == live.id)
                        .count(),
                });
            }
        }

        let live_edges: HashMap<&str, &FlowEdge> = self
            .edges
            .iter()
            .map(|edge| (edge.id.as_str(), edge))
            .collect();
        let mut deleted_edges: Vec<SnapshotEdgeDiff> = Vec::new();
        let mut modified_edges: Vec<SnapshotEdgeDiff> = Vec::new();
        let mut added_edges: Vec<SnapshotEdgeDiff> = Vec::new();
        for snap_edge in &snapshot.edges {
            match live_edges.get(snap_edge.id.as_str()) {
                None => deleted_edges.push(SnapshotEdgeDiff {
                    id: snap_edge.id.clone(),
                    source: snap_edge.source.clone(),
                    target: snap_edge.target.clone(),
                    label: snapshot_edge_label(snap_edge),
                    status: DiffStatus::Deleted,
                    summary: "Deleted since snapshot".to_string(),
                }),
                Some(live) => {
                    let reasons = edge_diff_reasons(live, snap_edge);
                    if !reasons.is_empty() {
                        modified_edges.push(SnapshotEdgeDiff {
                            id: live.id.clone(),
                            source: live.source.clone(),
                            target: live.target.clone(),
                            label: snapshot_edge_label(live),
                            status: DiffStatus::Modified,
                            summary: join_diff_reasons(reasons),
                        });
                    }
                }
            }
        }
        let snapshot_edge_ids: HashSet<&str> =
            snapshot.edges.iter().map(|edge| edge.id.as_str()).collect();
        for live in &self.edges {
            if !snapshot_edge_ids.contains(live.id.as_str()) {
                added_edges.push(SnapshotEdgeDiff {
                    id: live.id.clone(),
                    source: live.source.clone(),
                    target: live.target.clone(),
                    label: snapshot_edge_label(live),
                    status: DiffStatus::Added,
                    summary: "Added since snapshot".to_string(),
                });
            }
        }

        let mut nodes = deleted_nodes;
        nodes.extend(modified_nodes);
        nodes.extend(added_nodes);
        let mut edges = deleted_edges;
        edges.extend(modified_edges);
        edges.extend(added_edges);
        let deleted_nodes = nodes
            .iter()
            .filter(|node| node.status == DiffStatus::Deleted)
            .count();
        let modified_nodes = nodes
            .iter()
            .filter(|node| node.status == DiffStatus::Modified)
            .count();
        let added_nodes = nodes
            .iter()
            .filter(|node| node.status == DiffStatus::Added)
            .count();
        let deleted_edges = edges
            .iter()
            .filter(|edge| edge.status == DiffStatus::Deleted)
            .count();
        let modified_edges = edges
            .iter()
            .filter(|edge| edge.status == DiffStatus::Modified)
            .count();
        let added_edges = edges
            .iter()
            .filter(|edge| edge.status == DiffStatus::Added)
            .count();
        SnapshotDiff {
            snapshot_id: snapshot.id.clone(),
            nodes,
            edges,
            deleted_nodes,
            modified_nodes,
            added_nodes,
            unchanged_nodes,
            deleted_edges,
            modified_edges,
            added_edges,
            style_changed: self.style != snapshot.style,
            paper_changed: (!self.paper.is_default()).then_some(self.paper) != snapshot.paper,
            design_system_changed: self.design_system != snapshot.design_system,
        }
    }

    /// Compare the live document against a stored snapshot by ID.
    pub fn diff_snapshot(&self, snapshot_id: &str) -> Option<SnapshotDiff> {
        let snapshot = self
            .version_snapshots
            .iter()
            .find(|snapshot| snapshot.id == snapshot_id)?;
        Some(self.diff_against_snapshot(snapshot))
    }

    /// Replace the entire live document with a validated snapshot in one undo step.
    pub fn apply_raw_snapshot(&mut self, snapshot: &VersionSnapshot) -> bool {
        if !self.interactive || !snapshot.is_valid() {
            return false;
        }
        let current = self.build_version_snapshot("", "", SnapshotTrigger::Checkpoint, 0);
        if current.content_matches(snapshot) {
            return false;
        }
        self.push_undo();
        self.nodes = snapshot.nodes.clone();
        self.edges = snapshot.edges.clone();
        self.paper = snapshot.paper.unwrap_or_default();
        self.style = snapshot.style;
        self.design_system = snapshot.design_system.clone();
        self.bookmarks = snapshot.bookmarks.clone();
        self.expanded_trunks = snapshot.expanded_trunks.clone();
        self.layout_constraints = snapshot.layout_constraints.clone();
        self.presentation_frames = snapshot.presentation_frames.clone();
        self.components = snapshot.components.clone();
        self.tool_defaults = snapshot.tool_defaults.clone();
        self.version_diff.clear();
        self.clear_interactions();
        self.rebuild_lookup();
        self.sync_boundary_collapse();
        self.prune_isolated_layer();
        self.refresh_active_presentation();
        true
    }

    /// Restore the live document to a stored snapshot in one undo step.
    pub fn restore_version_snapshot(&mut self, snapshot_id: &str) -> bool {
        let Some(snapshot) = self
            .version_snapshots
            .iter()
            .find(|snapshot| snapshot.id == snapshot_id)
            .cloned()
        else {
            return false;
        };
        self.apply_raw_snapshot(&snapshot)
    }

    fn sanitize_recovered_node(
        &mut self,
        mut node: FlowNode,
        snapshot: &VersionSnapshot,
        selected: bool,
    ) -> FlowNode {
        if let Some(parent_id) = node.parent_id.clone() {
            let valid_parent = self.nodes.iter().any(|existing| {
                existing.id == parent_id && existing.node_type.as_deref() == Some("Boundary")
            });
            if !valid_parent {
                node.parent_id = None;
            }
        }
        if let Some(component_id) = node.component_id.clone() {
            let exists = self
                .components
                .iter()
                .any(|component| component.id == component_id.as_str());
            if !exists {
                let recoverable = snapshot
                    .components
                    .iter()
                    .find(|component| component.id == component_id.as_str() && component.is_valid())
                    .cloned();
                if let Some(definition) = recoverable
                    && self.components.len() < MAX_COMPONENTS
                {
                    self.components.push(definition);
                } else {
                    node.component_id = None;
                    node.component_overrides.clear();
                }
            }
        }
        node.dragging = false;
        node.selected = selected;
        node.hidden = false;
        node
    }

    fn recover_visible_z_index(node: &mut FlowNode) {
        if node.node_type.as_deref() != Some("Boundary") && node.z_index < 0 {
            node.z_index = 0;
        }
    }

    /// Recover one node from a snapshot, reconnecting recoverable edges and dependencies.
    pub fn recover_node_from_snapshot(
        &mut self,
        snapshot_id: &str,
        node_id: &NodeId,
    ) -> Option<RecoveryOutcome> {
        if !self.interactive {
            return None;
        }
        let snapshot = self
            .version_snapshots
            .iter()
            .find(|snapshot| snapshot.id == snapshot_id)?
            .clone();
        if !snapshot.is_valid() {
            return None;
        }
        let snap_node = snapshot
            .nodes
            .iter()
            .find(|node| node.id == *node_id)?
            .clone();
        self.push_undo();
        self.version_diff.clear();
        for node in &mut self.nodes {
            node.selected = false;
        }
        for edge in &mut self.edges {
            edge.selected = false;
        }
        let mut outcome = RecoveryOutcome::default();
        let exists = self.nodes.iter().any(|node| node.id == *node_id);
        if !exists {
            let mut recovered = self.sanitize_recovered_node(snap_node, &snapshot, true);
            Self::recover_visible_z_index(&mut recovered);
            self.nodes.push(recovered);
            outcome.recovered_nodes.push(node_id.clone());
            let live_node_ids: HashSet<NodeId> =
                self.nodes.iter().map(|node| node.id.clone()).collect();
            for snap_edge in &snapshot.edges {
                if snap_edge.source != *node_id && snap_edge.target != *node_id {
                    continue;
                }
                if self.edges.iter().any(|edge| edge.id == snap_edge.id) {
                    continue;
                }
                if !live_node_ids.contains(&snap_edge.source)
                    || !live_node_ids.contains(&snap_edge.target)
                {
                    continue;
                }
                let mut recovered_edge = snap_edge.clone();
                recovered_edge.selected = false;
                sanitize_recovered_edge_handles(&self.nodes, &mut recovered_edge);
                self.edges.push(recovered_edge);
                outcome.recovered_edges.push(snap_edge.id.clone());
            }
        } else {
            let replacement = self.sanitize_recovered_node(snap_node, &snapshot, true);
            if let Some(index) = self.nodes.iter().position(|node| node.id == *node_id) {
                self.nodes[index] = replacement;
            }
            outcome.recovered_nodes.push(node_id.clone());
            for edge in &mut self.edges {
                if edge.source == *node_id || edge.target == *node_id {
                    sanitize_recovered_edge_handles(&self.nodes, edge);
                }
            }
        }
        self.rebuild_lookup();
        self.sync_boundary_collapse();
        self.prune_isolated_layer();
        self.refresh_active_presentation();
        self.sync_component_overrides();
        Some(outcome)
    }

    /// Recover one edge from a snapshot, restoring missing endpoints as needed.
    pub fn recover_edge_from_snapshot(
        &mut self,
        snapshot_id: &str,
        edge_id: &EdgeId,
    ) -> Option<RecoveryOutcome> {
        if !self.interactive {
            return None;
        }
        let snapshot = self
            .version_snapshots
            .iter()
            .find(|snapshot| snapshot.id == snapshot_id)?
            .clone();
        if !snapshot.is_valid() {
            return None;
        }
        let snap_edge = snapshot
            .edges
            .iter()
            .find(|edge| edge.id == *edge_id)?
            .clone();
        for endpoint in [&snap_edge.source, &snap_edge.target] {
            let live = self.nodes.iter().any(|node| node.id == *endpoint);
            let in_snapshot = snapshot.nodes.iter().any(|node| node.id == *endpoint);
            if !live && !in_snapshot {
                return None;
            }
        }
        self.push_undo();
        self.version_diff.clear();
        for node in &mut self.nodes {
            node.selected = false;
        }
        for edge in &mut self.edges {
            edge.selected = false;
        }
        let mut outcome = RecoveryOutcome::default();
        for endpoint in [snap_edge.source.clone(), snap_edge.target.clone()] {
            if self.nodes.iter().any(|node| node.id == endpoint) {
                continue;
            }
            let Some(snap_node) = snapshot
                .nodes
                .iter()
                .find(|node| node.id == endpoint)
                .cloned()
            else {
                continue;
            };
            let mut recovered = self.sanitize_recovered_node(snap_node, &snapshot, false);
            Self::recover_visible_z_index(&mut recovered);
            self.nodes.push(recovered);
            outcome.recovered_nodes.push(endpoint);
        }
        let mut recovered_edge = snap_edge;
        sanitize_recovered_edge_handles(&self.nodes, &mut recovered_edge);
        recovered_edge.selected = true;
        if let Some(index) = self.edges.iter().position(|edge| edge.id == *edge_id) {
            self.edges[index] = recovered_edge;
        } else {
            self.edges.push(recovered_edge);
        }
        outcome.recovered_edges.push(edge_id.clone());
        self.rebuild_lookup();
        self.sync_boundary_collapse();
        self.refresh_active_presentation();
        Some(outcome)
    }
}

fn snapshot_node_label(node: &FlowNode) -> String {
    let stripped = crate::strip_rich_markup(&node.label);
    if let Some(line) = stripped
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
    {
        return line.to_string();
    }
    if let Some(node_type) = node
        .node_type
        .as_deref()
        .map(str::trim)
        .filter(|node_type| !node_type.is_empty())
    {
        return node_type.to_string();
    }
    node.id.to_string()
}

fn snapshot_edge_label(edge: &FlowEdge) -> String {
    if let Some(label) = edge.label.as_deref() {
        let stripped = crate::strip_rich_markup(label);
        if let Some(line) = stripped
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
        {
            return line.to_string();
        }
    }
    format!("{} → {}", edge.source, edge.target)
}

fn push_diff_reason(reasons: &mut Vec<&'static str>, reason: &'static str) {
    if !reasons.contains(&reason) {
        reasons.push(reason);
    }
}

fn join_diff_reasons(reasons: Vec<&'static str>) -> String {
    let mut unique: Vec<&'static str> = Vec::new();
    for reason in reasons {
        if !unique.contains(&reason) {
            unique.push(reason);
            if unique.len() >= 3 {
                break;
            }
        }
    }
    unique.join(", ")
}

fn node_diff_reasons(live: &FlowNode, snap: &FlowNode) -> Vec<&'static str> {
    let mut reasons = Vec::new();
    if live.label != snap.label {
        push_diff_reason(&mut reasons, "Renamed");
    }
    if (live.position.x - snap.position.x).abs() > 0.5
        || (live.position.y - snap.position.y).abs() > 0.5
    {
        push_diff_reason(&mut reasons, "Moved");
    }
    let (live_width, live_height) = live.dimensions();
    let (snap_width, snap_height) = snap.dimensions();
    if (live_width - snap_width).abs() > 0.5 || (live_height - snap_height).abs() > 0.5 {
        push_diff_reason(&mut reasons, "Resized");
    }
    if live.shape != snap.shape
        || live.fill_color != snap.fill_color
        || live.stroke_color != snap.stroke_color
        || live.shape_style != snap.shape_style
        || live.sketch != snap.sketch
        || live.card_style != snap.card_style
        || live.frame_style != snap.frame_style
        || live.text_style != snap.text_style
    {
        push_diff_reason(&mut reasons, "Restyled");
    }
    if live.semantic_role != snap.semantic_role {
        push_diff_reason(&mut reasons, "Role changed");
    }
    if live.handles != snap.handles {
        push_diff_reason(&mut reasons, "Ports changed");
    }
    if live.node_type != snap.node_type
        || live.collapsed != snap.collapsed
        || live.user_hidden != snap.user_hidden
        || live.locked != snap.locked
        || live.pinned != snap.pinned
        || live.parent_id != snap.parent_id
        || live.link_page != snap.link_page
        || live.component_id != snap.component_id
        || live.component_overrides != snap.component_overrides
        || live.stroke_points != snap.stroke_points
    {
        push_diff_reason(&mut reasons, "Changed");
    }
    reasons
}

fn edge_diff_reasons(live: &FlowEdge, snap: &FlowEdge) -> Vec<&'static str> {
    let mut reasons = Vec::new();
    if live.source != snap.source || live.target != snap.target {
        push_diff_reason(&mut reasons, "Reconnected");
    }
    if live.source_handle != snap.source_handle || live.target_handle != snap.target_handle {
        push_diff_reason(&mut reasons, "Ports changed");
    }
    if live.source_cardinality != snap.source_cardinality
        || live.target_cardinality != snap.target_cardinality
    {
        push_diff_reason(&mut reasons, "Cardinality changed");
    }
    if live.edge_type != snap.edge_type
        || live.marker_start != snap.marker_start
        || live.marker_end != snap.marker_end
        || live.waypoints != snap.waypoints
        || live.floating != snap.floating
    {
        push_diff_reason(&mut reasons, "Rerouted");
    }
    if live.label != snap.label
        || live.label_placement != snap.label_placement
        || live.extra_labels != snap.extra_labels
    {
        push_diff_reason(&mut reasons, "Relabeled");
    }
    if live.color != snap.color
        || live.stroke_width != snap.stroke_width
        || live.dashed != snap.dashed
        || live.sketch != snap.sketch
        || live.animated != snap.animated
    {
        push_diff_reason(&mut reasons, "Restyled");
    }
    reasons
}

fn sanitize_recovered_endpoint_handle(
    nodes: &[FlowNode],
    endpoint: &NodeId,
    handle: &mut Option<SharedString>,
) {
    let Some(handle_id) = handle.clone() else {
        return;
    };
    let Some(node) = nodes.iter().find(|node| node.id == *endpoint) else {
        return;
    };
    let has_named_handles = node
        .handles
        .iter()
        .any(|definition| definition.id.is_some());
    if has_named_handles
        && !node
            .handles
            .iter()
            .any(|definition| definition.id.as_ref() == Some(&handle_id))
    {
        *handle = None;
    }
}

fn sanitize_recovered_edge_handles(nodes: &[FlowNode], edge: &mut FlowEdge) {
    let source = edge.source.clone();
    sanitize_recovered_endpoint_handle(nodes, &source, &mut edge.source_handle);
    let target = edge.target.clone();
    sanitize_recovered_endpoint_handle(nodes, &target, &mut edge.target_handle);
}

struct JourneySearch<'a> {
    adjacency: &'a HashMap<&'a str, Vec<&'a FlowEdge>>,
    sinks: &'a HashSet<&'a str>,
    require_sink: bool,
    max_hops: usize,
    best: Vec<EdgeId>,
    budget: usize,
}

impl<'a> JourneySearch<'a> {
    fn walk(&mut self, node: &'a str, visited: &mut HashSet<&'a str>, path: &mut Vec<EdgeId>) {
        if self.budget == 0 {
            return;
        }
        self.budget -= 1;
        let at_end = path.len() >= self.max_hops;
        let is_sink = self.sinks.contains(node);
        if path.len() > self.best.len() && (!self.require_sink || is_sink || at_end) {
            self.best = path.clone();
        }
        if at_end {
            return;
        }
        let Some(edges) = self.adjacency.get(node) else {
            return;
        };
        for &edge in edges {
            let target = edge.target.as_str();
            if target == node || !visited.insert(target) {
                continue;
            }
            path.push(edge.id.clone());
            self.walk(target, visited, path);
            path.pop();
            visited.remove(target);
        }
    }
}

fn find_longest_presentation_journey<'a>(
    adjacency: &'a HashMap<&'a str, Vec<&'a FlowEdge>>,
    starts: &[&'a str],
    sinks: &'a HashSet<&'a str>,
    require_sink: bool,
    max_hops: usize,
) -> Vec<EdgeId> {
    let mut search = JourneySearch {
        adjacency,
        sinks,
        require_sink,
        max_hops,
        best: Vec::new(),
        budget: 8192,
    };
    for &start in starts {
        if search.budget == 0 {
            break;
        }
        let mut visited: HashSet<&'a str> = HashSet::from([start]);
        let mut path = Vec::new();
        search.walk(start, &mut visited, &mut path);
    }
    search.best
}

#[cfg(test)]
mod trunk_state_tests {
    use super::*;

    fn parallel_state() -> FlowState {
        FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(120.0, 80.0),
                FlowNode::new("b", 400.0, 0.0).size(120.0, 80.0),
            ],
            vec![
                FlowEdge::new("e1", "a", "b").edge_type(EdgeType::Straight),
                FlowEdge::new("e2", "a", "b").edge_type(EdgeType::Straight),
            ],
        )
    }

    #[test]
    fn expanded_trunk_toggles_validates_sorts_dedupes_and_caps_without_spurious_undo() {
        let mut state = parallel_state();
        assert!(state.expanded_trunks.is_empty());
        assert!(!state.is_trunk_expanded("missing"));
        assert!(!state.set_trunk_expanded("", true));
        assert!(!state.set_trunk_expanded("bad\nid", true));
        assert!(!state.set_trunk_expanded("x".repeat(MAX_TRUNK_ID_LEN + 1), true));
        assert_eq!(state.undo_depth(), 0);

        assert!(state.toggle_trunk("trunk::b"));
        assert!(state.is_trunk_expanded("trunk::b"));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.toggle_trunk("trunk::b"));
        assert!(!state.is_trunk_expanded("trunk::b"));
        assert_eq!(state.undo_depth(), 2);
        assert!(!state.set_trunk_expanded("trunk::b", false));
        assert_eq!(state.undo_depth(), 2);

        state.set_expanded_trunks(vec![
            "trunk::z".into(),
            "trunk::a".into(),
            "trunk::a".into(),
            "".into(),
            "bad\tid".into(),
        ]);
        assert_eq!(state.expanded_trunks, vec!["trunk::a", "trunk::z"]);
        assert_eq!(state.undo_depth(), 2);

        let many: Vec<String> = (0..300).map(|i| format!("trunk::{i:03}")).collect();
        state.set_expanded_trunks(many);
        assert_eq!(state.expanded_trunks.len(), MAX_EXPANDED_TRUNKS);
        assert!(
            state
                .expanded_trunks
                .windows(2)
                .all(|pair| pair[0] < pair[1])
        );
        assert_eq!(state.undo_depth(), 2);
    }

    #[test]
    fn trunk_expansion_undo_redo_and_open_document_reset() {
        let mut state = parallel_state();
        let trunk = crate::edges::detect_trunks(&state).remove(0);
        assert_eq!(trunk.edge_ids.len(), 2);
        assert!(!trunk.expanded);

        assert!(state.expand_trunk_for_edge(&"e2".into()));
        assert!(state.is_trunk_expanded(&trunk.id));
        assert!(!state.expand_trunk_for_edge(&"e2".into()));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert!(!state.is_trunk_expanded(&trunk.id));
        assert!(state.redo());
        assert!(state.is_trunk_expanded(&trunk.id));
        assert!(!state.expand_trunk_for_edge(&"missing".into()));

        state.open_document(
            parallel_state().nodes,
            parallel_state().edges,
            crate::types::Viewport::default(),
        );
        assert!(state.expanded_trunks.is_empty());
        assert_eq!(state.undo_depth(), 0);
        assert_eq!(state.redo_depth(), 0);
    }
}

#[cfg(test)]
mod visual_style_state_tests {
    use super::*;

    #[test]
    fn set_visual_style_undo_redo_clears_legacy_sketch_and_detects_noops() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).sketch(true),
                FlowNode::new("b", 400.0, 0.0),
            ],
            vec![FlowEdge::new("e", "a", "b").sketch(true)],
        );
        assert_eq!(state.style, VisualStyle::Clean);
        assert_eq!(state.active_visual_style(), VisualStyle::Pencil);
        assert_eq!(state.undo_depth(), 0);

        assert!(state.set_visual_style(VisualStyle::Marker));
        assert_eq!(state.style, VisualStyle::Marker);
        assert_eq!(state.active_visual_style(), VisualStyle::Marker);
        assert!(state.nodes.iter().all(|node| !node.sketch));
        assert!(state.edges.iter().all(|edge| !edge.sketch));
        assert_eq!(state.undo_depth(), 1);

        assert!(!state.set_visual_style(VisualStyle::Marker));
        assert_eq!(state.undo_depth(), 1);

        assert!(state.set_visual_style(VisualStyle::Notebook));
        assert_eq!(state.undo_depth(), 2);

        assert!(state.undo());
        assert_eq!(state.style, VisualStyle::Marker);
        assert!(!state.nodes[0].sketch);
        assert!(!state.edges[0].sketch);
        assert!(state.undo());
        assert_eq!(state.style, VisualStyle::Clean);
        assert!(state.nodes[0].sketch);
        assert!(state.edges[0].sketch);
        assert_eq!(state.active_visual_style(), VisualStyle::Pencil);

        assert!(state.redo());
        assert_eq!(state.style, VisualStyle::Marker);
        assert!(!state.nodes[0].sketch);
        assert!(!state.edges[0].sketch);
        assert!(state.redo());
        assert_eq!(state.style, VisualStyle::Notebook);

        assert!(state.set_visual_style(VisualStyle::Clean));
        assert_eq!(state.style, VisualStyle::Clean);
        assert_eq!(state.active_visual_style(), VisualStyle::Clean);
    }

    #[test]
    fn set_visual_style_clean_clears_legacy_flags_once_and_respects_readonly() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0).sketch(true)], vec![]);
        assert!(state.set_visual_style(VisualStyle::Clean));
        assert_eq!(state.style, VisualStyle::Clean);
        assert!(!state.nodes[0].sketch);
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.set_visual_style(VisualStyle::Clean));
        assert_eq!(state.undo_depth(), 1);

        state.interactive = false;
        assert!(!state.set_visual_style(VisualStyle::Comic));
        assert_eq!(state.style, VisualStyle::Clean);
        assert_eq!(state.undo_depth(), 1);
        state.interactive = true;
        assert!(state.set_visual_style(VisualStyle::Comic));
        assert_eq!(state.style, VisualStyle::Comic);
    }

    #[test]
    fn visual_style_resets_when_opening_a_document() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        assert!(state.set_visual_style(VisualStyle::Blueprint));
        assert_eq!(state.undo_depth(), 1);

        state.open_document(
            vec![FlowNode::new("b", 0.0, 0.0)],
            vec![],
            Viewport::default(),
        );
        assert_eq!(state.style, VisualStyle::Clean);
        assert_eq!(state.active_visual_style(), VisualStyle::Clean);
        assert_eq!(state.undo_depth(), 0);
        assert_eq!(state.redo_depth(), 0);
    }

    #[test]
    fn active_visual_style_uses_first_node_legacy_sketch_fallback() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 400.0, 0.0).sketch(true),
            ],
            vec![FlowEdge::new("e", "a", "b").sketch(true)],
        );
        assert_eq!(state.active_visual_style(), VisualStyle::Clean);
        state.nodes[0].sketch = true;
        assert_eq!(state.active_visual_style(), VisualStyle::Pencil);
        state.style = VisualStyle::Architectural;
        assert_eq!(state.active_visual_style(), VisualStyle::Architectural);
    }
}

#[cfg(test)]
mod layout_constraint_state_tests {
    use super::*;

    fn pinging_state() -> FlowState {
        let locked = FlowNode::new("locked", 900., 0.).locked(true);
        let mut hidden = FlowNode::new("hidden", 1100., 0.);
        hidden.hidden = true;
        let mut ink = FlowNode::new("ink", 1300., 0.);
        ink.stroke_points = vec![FlowPoint::new(0.1, 0.1)];
        FlowState::new(
            vec![
                FlowNode::new("a", 100., 50.),
                FlowNode::new("b", 400., 300.),
                locked,
                hidden,
                ink,
            ],
            vec![],
        )
    }

    #[test]
    fn set_and_toggle_node_pinning_reject_locked_missing_and_readonly_state() {
        let mut state = pinging_state();
        assert!(state.set_node_pinned("a", true));
        assert!(state.get_node(&"a".into()).unwrap().pinned);
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.set_node_pinned("a", true));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.toggle_node_pinned("a"));
        assert!(!state.get_node(&"a".into()).unwrap().pinned);
        assert_eq!(state.undo_depth(), 2);
        assert!(state.undo());
        assert!(state.get_node(&"a".into()).unwrap().pinned);

        assert!(!state.set_node_pinned("missing", true));
        assert!(!state.toggle_node_pinned("missing"));
        assert!(!state.set_node_pinned("locked", true));
        assert!(!state.toggle_node_pinned("locked"));
        assert!(!state.get_node(&"locked".into()).unwrap().pinned);
        assert_eq!(state.undo_depth(), 1);

        state.interactive = false;
        assert!(!state.set_node_pinned("b", true));
        assert!(!state.toggle_node_pinned("b"));
        assert!(!state.toggle_selected_pinned());
        assert_eq!(state.undo_depth(), 1);
    }

    #[test]
    fn toggle_selected_pinned_pins_or_unpins_unlocked_visible_selection_in_one_undo() {
        let mut state = pinging_state();
        state.select_all();
        let depth_before = state.undo_depth();
        assert!(state.toggle_selected_pinned());
        assert_eq!(state.undo_depth(), depth_before + 1);
        for id in ["a", "b"] {
            assert!(state.get_node(&id.into()).unwrap().pinned, "{id} pinned");
        }
        for id in ["locked", "hidden", "ink"] {
            assert!(
                !state.get_node(&id.into()).unwrap().pinned,
                "{id} untouched"
            );
        }

        assert!(state.toggle_selected_pinned());
        assert_eq!(state.undo_depth(), depth_before + 2);
        for id in ["a", "b"] {
            assert!(!state.get_node(&id.into()).unwrap().pinned, "{id} unpinned");
        }

        assert!(state.undo());
        assert!(state.get_node(&"a".into()).unwrap().pinned);
        assert!(state.get_node(&"b".into()).unwrap().pinned);
        assert!(state.undo());
        assert!(!state.get_node(&"a".into()).unwrap().pinned);
        assert!(!state.get_node(&"b".into()).unwrap().pinned);

        let depth = state.undo_depth();
        assert!(state.set_node_pinned("a", true));
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(state.toggle_selected_pinned());
        assert!(state.get_node(&"a".into()).unwrap().pinned);
        assert!(state.get_node(&"b".into()).unwrap().pinned);
        assert_eq!(state.undo_depth(), depth + 2);
        assert!(state.toggle_selected_pinned());
        assert!(!state.get_node(&"a".into()).unwrap().pinned);
        assert!(!state.get_node(&"b".into()).unwrap().pinned);
        assert_eq!(state.undo_depth(), depth + 3);

        state.clear_selection();
        assert!(!state.toggle_selected_pinned());
        assert_eq!(state.undo_depth(), depth + 3);
    }

    #[test]
    fn add_layout_constraint_deduplicates_replaces_opposites_and_uses_single_undo() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 100., 50.),
                FlowNode::new("b", 400., 300.),
                FlowNode::new("c", 700., 100.),
            ],
            vec![],
        );
        let id = state
            .add_layout_constraint("a", "b", ConstraintKind::LeftOf)
            .expect("added");
        assert_eq!(id.as_str(), "lc-1");
        assert_eq!(state.layout_constraints.len(), 1);
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.layout_constraints[0].kind, ConstraintKind::LeftOf);
        assert!(state.layout_constraints[0].offset.is_none());

        assert!(
            state
                .add_layout_constraint("a", "b", ConstraintKind::LeftOf)
                .is_none()
        );
        assert_eq!(state.undo_depth(), 1);

        let replaced = state
            .add_layout_constraint("a", "b", ConstraintKind::RightOf)
            .expect("replaced opposite");
        assert_eq!(replaced.as_str(), "lc-2");
        assert_eq!(state.layout_constraints.len(), 1);
        assert_eq!(state.layout_constraints[0].id, replaced);
        assert_eq!(state.layout_constraints[0].kind, ConstraintKind::RightOf);
        assert_eq!(state.undo_depth(), 2);

        assert!(state.undo());
        assert_eq!(state.layout_constraints.len(), 1);
        assert_eq!(state.layout_constraints[0].id, "lc-1");
        assert_eq!(state.layout_constraints[0].kind, ConstraintKind::LeftOf);
        assert!(state.redo());
        assert_eq!(state.layout_constraints[0].kind, ConstraintKind::RightOf);

        let reversed = state
            .add_layout_constraint("b", "a", ConstraintKind::RightOf)
            .expect("replaced reversed");
        assert_eq!(state.layout_constraints.len(), 1);
        assert_eq!(state.layout_constraints[0].id, reversed);
        assert_eq!(state.layout_constraints[0].subject, "b");
        assert_eq!(state.layout_constraints[0].anchor, "a");
        assert_eq!(state.undo_depth(), 3);

        assert!(state.undo());
        assert_eq!(state.layout_constraints[0].kind, ConstraintKind::RightOf);

        assert!(
            state
                .add_layout_constraint("a", "a", ConstraintKind::LeftOf)
                .is_none()
        );
        assert!(
            state
                .add_layout_constraint("a", "missing", ConstraintKind::LeftOf)
                .is_none()
        );
        state.interactive = false;
        assert!(
            state
                .add_layout_constraint("a", "c", ConstraintKind::Above)
                .is_none()
        );
        state.interactive = true;

        let removed_id = state.layout_constraints[0].id.clone();
        let depth = state.undo_depth();
        assert!(state.remove_layout_constraint(removed_id.as_str()));
        assert!(state.layout_constraints.is_empty());
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(!state.remove_layout_constraint(removed_id.as_str()));
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(state.undo());
        assert_eq!(state.layout_constraints.len(), 1);
    }

    #[test]
    fn relative_offset_constraint_captures_updates_and_ignores_small_moves() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 100., 50.),
                FlowNode::new("b", 400., 300.),
            ],
            vec![],
        );
        let id = state
            .add_layout_constraint("a", "b", ConstraintKind::RelativeOffset)
            .expect("added");
        let constraint = &state.layout_constraints[0];
        assert_eq!(constraint.kind, ConstraintKind::RelativeOffset);
        assert_eq!(constraint.offset, Some(FlowPoint::new(-300., -250.)));
        assert!(constraint.is_valid());
        assert_eq!(state.undo_depth(), 1);

        assert!(
            state
                .add_layout_constraint("a", "b", ConstraintKind::RelativeOffset)
                .is_none()
        );
        assert_eq!(state.undo_depth(), 1);

        state.nodes[0].position = FlowPoint::new(105., 50.);
        let updated = state
            .add_layout_constraint("a", "b", ConstraintKind::RelativeOffset)
            .expect("updated offset");
        assert_eq!(updated, id);
        assert_eq!(state.layout_constraints.len(), 1);
        assert_eq!(
            state.layout_constraints[0].offset,
            Some(FlowPoint::new(-295., -250.))
        );
        assert_eq!(state.undo_depth(), 2);

        state.nodes[0].position = FlowPoint::new(105.2, 50.2);
        assert!(
            state
                .add_layout_constraint("a", "b", ConstraintKind::RelativeOffset)
                .is_none()
        );
        assert_eq!(state.undo_depth(), 2);

        state.nodes[0].position = FlowPoint::new(130., 50.);
        assert!(
            state
                .add_layout_constraint("a", "b", ConstraintKind::RelativeOffset)
                .is_some()
        );
        assert_eq!(state.undo_depth(), 3);
        assert_eq!(
            state.layout_constraints[0].offset,
            Some(FlowPoint::new(-270., -250.))
        );
    }

    #[test]
    fn remove_node_topology_prunes_constraints_and_paste_remaps_copied_pairs() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 100., 50.),
                FlowNode::new("b", 400., 300.),
                FlowNode::new("c", 700., 100.),
            ],
            vec![],
        );
        state
            .add_layout_constraint("a", "b", ConstraintKind::LeftOf)
            .expect("ab");
        state
            .add_layout_constraint("b", "c", ConstraintKind::Above)
            .expect("bc");
        state
            .add_layout_constraint("a", "c", ConstraintKind::Below)
            .expect("ac");
        assert!(state.delete_node(&"b".into()));
        assert_eq!(state.layout_constraints.len(), 1);
        assert_eq!(state.layout_constraints[0].subject, "a");
        assert_eq!(state.layout_constraints[0].anchor, "c");
        assert!(state.undo());
        assert_eq!(state.layout_constraints.len(), 3);

        state.clear_selection();
        state.get_node_mut(&"a".into()).unwrap().selected = true;
        state.get_node_mut(&"b".into()).unwrap().selected = true;
        assert_eq!(state.copy_selected(), 2);
        assert_eq!(state.paste_clipboard(), 2);
        let copied: Vec<&LayoutConstraint> = state
            .layout_constraints
            .iter()
            .filter(|constraint| {
                constraint.id.as_str() != "lc-1"
                    && constraint.id.as_str() != "lc-2"
                    && constraint.id.as_str() != "lc-3"
            })
            .collect();
        assert_eq!(copied.len(), 1);
        assert_eq!(copied[0].subject, "a-copy-1");
        assert_eq!(copied[0].anchor, "b-copy-1");
        assert_eq!(copied[0].kind, ConstraintKind::LeftOf);
        assert!(
            state
                .layout_constraints
                .iter()
                .all(LayoutConstraint::is_valid)
        );
    }

    #[test]
    fn open_document_clears_constraints_and_set_sanitizes_without_undo() {
        let mut state = FlowState::new(
            vec![FlowNode::new("a", 0., 0.), FlowNode::new("b", 200., 0.)],
            vec![],
        );
        state
            .add_layout_constraint("a", "b", ConstraintKind::LeftOf)
            .expect("constraint");
        state.open_document(
            vec![FlowNode::new("a", 0., 0.), FlowNode::new("b", 200., 0.)],
            vec![],
            Viewport::default(),
        );
        assert!(state.layout_constraints.is_empty());
        assert_eq!(state.undo_depth(), 0);

        let valid = LayoutConstraint::new("c1", "a", "b", ConstraintKind::LeftOf);
        let duplicate_id = LayoutConstraint::new("c1", "b", "a", ConstraintKind::Above);
        let duplicate_relation = LayoutConstraint::new("c2", "a", "b", ConstraintKind::LeftOf);
        let non_offset_with_offset = LayoutConstraint::new("c3", "a", "b", ConstraintKind::Below)
            .with_offset(FlowPoint::new(1., 2.));
        let self_constraint = LayoutConstraint::new("c4", "a", "a", ConstraintKind::SameRow);
        let dangling = LayoutConstraint::new("c5", "a", "missing", ConstraintKind::RightOf);
        let relative = LayoutConstraint::new("c6", "a", "b", ConstraintKind::RelativeOffset)
            .with_offset(FlowPoint::new(10., 20.));
        state.set_layout_constraints(vec![
            valid.clone(),
            duplicate_id,
            duplicate_relation,
            non_offset_with_offset,
            self_constraint,
            dangling,
            relative.clone(),
        ]);
        assert_eq!(state.layout_constraints, vec![valid, relative]);
        assert_eq!(state.undo_depth(), 0);

        let nodes: Vec<FlowNode> = (0..25)
            .map(|index| FlowNode::new(format!("n{index}"), index as f32 * 10., 0.))
            .collect();
        let mut many_state = FlowState::new(nodes, vec![]);
        let mut many = Vec::new();
        'outer: for subject in 0..25 {
            for anchor in 0..25 {
                if subject == anchor {
                    continue;
                }
                for kind in ConstraintKind::ALL {
                    if many.len() >= MAX_LAYOUT_CONSTRAINTS + 10 {
                        break 'outer;
                    }
                    let constraint = LayoutConstraint::new(
                        format!("c{}", many.len()),
                        format!("n{subject}"),
                        format!("n{anchor}"),
                        kind,
                    );
                    let constraint = if kind == ConstraintKind::RelativeOffset {
                        constraint.with_offset(FlowPoint::new(1., 2.))
                    } else {
                        constraint
                    };
                    many.push(constraint);
                }
            }
        }
        assert!(many.len() > MAX_LAYOUT_CONSTRAINTS);
        many_state.set_layout_constraints(many);
        assert_eq!(many_state.layout_constraints.len(), MAX_LAYOUT_CONSTRAINTS);
        assert!(
            many_state
                .layout_constraints
                .iter()
                .all(LayoutConstraint::is_valid)
        );
    }
}

#[cfg(test)]
mod cardinality_port_state_tests {
    use super::*;

    fn port_state() -> FlowState {
        let a = FlowNode::new("a", 0.0, 0.0).size(120.0, 80.0).handles(vec![
            HandleDef::source(HandlePosition::Right).id("out"),
            HandleDef::source(HandlePosition::Right).id("aux"),
        ]);
        let b = FlowNode::new("b", 320.0, 0.0)
            .size(120.0, 80.0)
            .handles(vec![HandleDef::target(HandlePosition::Left).id("in")]);
        FlowState::new(
            vec![a, b],
            vec![
                FlowEdge::new("e", "a", "b")
                    .source_handle("out")
                    .target_handle("in"),
            ],
        )
    }

    #[test]
    fn set_edge_cardinality_normalizes_validates_and_records_single_undo() {
        let mut state = port_state();
        assert!(state.set_edge_cardinality(&"e".into(), true, Some(" 1 ".into())));
        assert_eq!(state.edges[0].source_cardinality.as_deref(), Some("1"));
        assert_eq!(state.edges[0].target_cardinality, None);
        assert_eq!(state.undo_depth(), 1);

        assert!(!state.set_edge_cardinality(&"e".into(), true, Some("1".into())));
        assert_eq!(state.undo_depth(), 1);

        assert!(state.set_edge_cardinality(&"e".into(), true, Some("   ".into())));
        assert_eq!(state.edges[0].source_cardinality, None);
        assert_eq!(state.undo_depth(), 2);

        assert!(state.set_edge_cardinality(&"e".into(), false, Some("0..*".into())));
        assert_eq!(state.edges[0].target_cardinality.as_deref(), Some("0..*"));
        assert_eq!(state.undo_depth(), 3);

        assert!(state.undo());
        assert_eq!(state.edges[0].source_cardinality, None);
        assert_eq!(state.edges[0].target_cardinality, None);
        assert!(state.undo());
        assert_eq!(state.edges[0].source_cardinality.as_deref(), Some("1"));
        assert_eq!(state.edges[0].target_cardinality, None);
        assert!(state.redo());
        assert_eq!(state.edges[0].source_cardinality, None);
        assert!(state.redo());
        assert_eq!(state.edges[0].target_cardinality.as_deref(), Some("0..*"));

        let depth = state.undo_depth();
        assert!(!state.set_edge_cardinality(&"e".into(), true, Some("1\u{7}".into())));
        assert!(!state.set_edge_cardinality(
            &"e".into(),
            true,
            Some("x".repeat(MAX_CARDINALITY_LEN + 1).into())
        ));
        assert!(!state.set_edge_cardinality(&"missing".into(), true, Some("1".into())));
        state.edges[0].hidden = true;
        assert!(!state.set_edge_cardinality(&"e".into(), true, Some("1".into())));
        state.edges[0].hidden = false;
        state.edges[0].selectable = false;
        assert!(!state.set_edge_cardinality(&"e".into(), true, Some("1".into())));
        state.edges[0].selectable = true;
        state.interactive = false;
        assert!(!state.set_edge_cardinality(&"e".into(), true, Some("1".into())));
        assert_eq!(state.undo_depth(), depth);
    }

    #[test]
    fn set_edge_handles_validates_handles_floating_and_single_undo() {
        let mut state = port_state();
        assert!(!state.set_edge_handles(&"e".into(), Some("missing".into()), Some("in".into())));
        assert!(!state.set_edge_handles(&"e".into(), Some("aux".into()), Some("out".into())));
        assert_eq!(state.undo_depth(), 0);
        assert!(state.set_edge_handles(&"e".into(), Some("aux".into()), Some("in".into())));
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("aux"));
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.set_edge_handles(&"e".into(), Some("aux".into()), Some("in".into())));
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.set_edge_handles(&"e".into(), None, Some("in".into())));

        state
            .get_node_mut(&"a".into())
            .unwrap()
            .handles
            .push(HandleDef::source(HandlePosition::Bottom));
        state.edges[0].floating = true;
        assert!(state.set_edge_handles(&"e".into(), None, Some("in".into())));
        assert_eq!(state.edges[0].source_handle, None);
        assert_eq!(state.edges[0].target_handle.as_deref(), Some("in"));
        assert!(!state.edges[0].floating);
        assert_eq!(state.undo_depth(), 2);
        assert!(state.undo());
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("aux"));
        assert!(state.edges[0].floating);
        assert_eq!(state.undo_depth(), 1);
        assert!(state.redo());
        assert_eq!(state.edges[0].source_handle, None);
        assert!(!state.edges[0].floating);

        let mut guarded = port_state();
        guarded.interactive = false;
        assert!(!guarded.set_edge_handles(&"e".into(), Some("aux".into()), Some("in".into())));
        guarded.interactive = true;
        guarded.edges[0].hidden = true;
        assert!(!guarded.set_edge_handles(&"e".into(), Some("aux".into()), Some("in".into())));
        guarded.edges[0].hidden = false;
        guarded.edges[0].selectable = false;
        assert!(!guarded.set_edge_handles(&"e".into(), Some("aux".into()), Some("in".into())));
        assert!(!guarded.set_edge_handles(&"missing".into(), None, None));
        assert_eq!(guarded.undo_depth(), 0);
    }

    #[test]
    fn named_ports_add_rename_move_remove_and_cascade_in_one_step() {
        let mut state = port_state();
        assert!(state.add_node_port(
            &"a".into(),
            "added".into(),
            HandleType::Source,
            HandlePosition::Right
        ));
        assert_eq!(state.undo_depth(), 1);
        let a = state.get_node(&"a".into()).unwrap();
        assert_eq!(a.handles.len(), 3);
        assert_eq!(a.handles[2].id.as_deref(), Some("added"));
        assert!(a.handles[2].is_connectable);
        assert_eq!(a.handles[2].max_connections, None);
        assert_eq!(a.handles[2].color, None);
        assert!(!state.add_node_port(
            &"a".into(),
            "added".into(),
            HandleType::Source,
            HandlePosition::Right
        ));
        assert!(!state.add_node_port(
            &"a".into(),
            "".into(),
            HandleType::Source,
            HandlePosition::Right
        ));
        assert!(!state.add_node_port(
            &"a".into(),
            " bad".into(),
            HandleType::Source,
            HandlePosition::Right
        ));
        assert!(!state.add_node_port(
            &"a".into(),
            "in\n".into(),
            HandleType::Source,
            HandlePosition::Right
        ));
        assert!(!state.add_node_port(
            &"a".into(),
            "x".repeat(MAX_HANDLE_ID_LEN + 1).into(),
            HandleType::Source,
            HandlePosition::Right
        ));
        assert_eq!(state.undo_depth(), 1);

        assert!(!state.rename_node_port(&"a".into(), HandleType::Source, "out", "out".into()));
        assert!(!state.rename_node_port(&"a".into(), HandleType::Source, "missing", "new".into()));
        assert!(!state.rename_node_port(&"a".into(), HandleType::Source, "out", "aux".into()));
        assert!(!state.rename_node_port(&"a".into(), HandleType::Source, "out", " bad".into()));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.rename_node_port(&"a".into(), HandleType::Source, "out", "published".into()));
        assert_eq!(
            state.get_node(&"a".into()).unwrap().handles[0]
                .id
                .as_deref(),
            Some("published")
        );
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("published"));
        assert_eq!(state.edges[0].target_handle.as_deref(), Some("in"));
        assert_eq!(state.undo_depth(), 2);
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"a".into()).unwrap().handles[0]
                .id
                .as_deref(),
            Some("out")
        );
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("out"));
        assert!(state.redo());
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("published"));

        assert!(!state.move_node_port(
            &"a".into(),
            HandleType::Source,
            "published",
            HandlePosition::Right
        ));
        assert!(!state.move_node_port(
            &"a".into(),
            HandleType::Source,
            "missing",
            HandlePosition::Top
        ));
        assert!(state.move_node_port(
            &"a".into(),
            HandleType::Source,
            "published",
            HandlePosition::Bottom
        ));
        assert_eq!(
            state.get_node(&"a".into()).unwrap().handles[0].position,
            HandlePosition::Bottom
        );
        assert_eq!(state.undo_depth(), 3);
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"a".into()).unwrap().handles[0].position,
            HandlePosition::Right
        );
        assert!(state.redo());

        assert!(!state.remove_node_port(&"a".into(), HandleType::Source, "missing"));
        assert!(state.remove_node_port(&"a".into(), HandleType::Source, "published"));
        assert_eq!(state.get_node(&"a".into()).unwrap().handles.len(), 2);
        assert_eq!(state.edges[0].source_handle, None);
        assert_eq!(state.edges[0].target_handle.as_deref(), Some("in"));
        assert_eq!(state.undo_depth(), 4);
        assert!(state.undo());
        assert_eq!(state.get_node(&"a".into()).unwrap().handles.len(), 3);
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("published"));
        assert!(state.redo());
        assert_eq!(state.edges[0].source_handle, None);

        assert!(state.remove_node_port(&"b".into(), HandleType::Target, "in"));
        assert_eq!(state.edges[0].target_handle, None);
        assert_eq!(state.get_node(&"b".into()).unwrap().handles.len(), 0);
        assert!(state.undo());
        assert_eq!(state.edges[0].target_handle.as_deref(), Some("in"));
    }

    #[test]
    fn named_port_mutations_reject_restricted_nodes_and_respect_cap() {
        let mut hidden = FlowNode::new("hidden", 0.0, 0.0)
            .handles(vec![HandleDef::source(HandlePosition::Right).id("out")]);
        hidden.hidden = true;
        let mut user_hidden = FlowNode::new("user_hidden", 0.0, 0.0)
            .handles(vec![HandleDef::source(HandlePosition::Right).id("out")]);
        user_hidden.user_hidden = true;
        let mut ink = FlowNode::new("ink", 0.0, 0.0)
            .handles(vec![HandleDef::source(HandlePosition::Right).id("out")]);
        ink.stroke_points = vec![FlowPoint::new(0.1, 0.1)];
        let locked = FlowNode::new("locked", 0.0, 0.0)
            .handles(vec![HandleDef::source(HandlePosition::Right).id("out")])
            .locked(true);
        let boundary = FlowNode::new("frame", 0.0, 0.0)
            .handles(vec![HandleDef::source(HandlePosition::Right).id("out")])
            .node_type("Boundary");
        let mut state = FlowState::new(vec![hidden, user_hidden, ink, locked, boundary], vec![]);
        for id in ["hidden", "user_hidden", "ink", "locked", "frame"] {
            let node_id: NodeId = id.into();
            assert!(!state.add_node_port(
                &node_id,
                "extra".into(),
                HandleType::Source,
                HandlePosition::Right
            ));
            assert!(!state.rename_node_port(&node_id, HandleType::Source, "out", "renamed".into()));
            assert!(!state.move_node_port(
                &node_id,
                HandleType::Source,
                "out",
                HandlePosition::Bottom
            ));
            assert!(!state.remove_node_port(&node_id, HandleType::Source, "out"));
            assert!(!state.set_node_handles(
                &node_id,
                vec![HandleDef::source(HandlePosition::Top).id("out")]
            ));
            assert_eq!(state.get_node(&node_id).unwrap().handles.len(), 1);
        }
        assert!(!state.add_node_port(
            &"missing".into(),
            "extra".into(),
            HandleType::Source,
            HandlePosition::Right
        ));
        assert!(!state.rename_node_port(
            &"missing".into(),
            HandleType::Source,
            "out",
            "renamed".into()
        ));
        assert!(!state.move_node_port(
            &"missing".into(),
            HandleType::Source,
            "out",
            HandlePosition::Bottom
        ));
        assert!(!state.remove_node_port(&"missing".into(), HandleType::Source, "out"));
        assert!(!state.set_node_handles(&"missing".into(), vec![]));
        assert_eq!(state.undo_depth(), 0);

        let mut capped = FlowState::new(vec![FlowNode::new("node", 0.0, 0.0)], vec![]);
        for index in 0..MAX_NODE_HANDLES {
            assert!(capped.add_node_port(
                &"node".into(),
                format!("p{index}").into(),
                HandleType::Source,
                HandlePosition::Right
            ));
        }
        assert_eq!(
            capped.get_node(&"node".into()).unwrap().handles.len(),
            MAX_NODE_HANDLES
        );
        assert!(!capped.add_node_port(
            &"node".into(),
            "overflow".into(),
            HandleType::Source,
            HandlePosition::Right
        ));
        let depth = capped.undo_depth();
        let too_many: Vec<HandleDef> = (0..=MAX_NODE_HANDLES)
            .map(|index| HandleDef::source(HandlePosition::Right).id(format!("h{index}")))
            .collect();
        assert!(!capped.set_node_handles(&"node".into(), too_many));
        assert_eq!(capped.undo_depth(), depth);
        assert!(capped.set_node_handles(&"node".into(), vec![]));
        assert_eq!(capped.get_node(&"node".into()).unwrap().handles.len(), 0);
        assert!(capped.undo());
        assert_eq!(
            capped.get_node(&"node".into()).unwrap().handles.len(),
            MAX_NODE_HANDLES
        );

        capped.interactive = false;
        assert!(!capped.add_node_port(
            &"node".into(),
            "z".into(),
            HandleType::Source,
            HandlePosition::Right
        ));
        assert!(!capped.rename_node_port(
            &"node".into(),
            HandleType::Source,
            "p0",
            "renamed".into()
        ));
        assert!(!capped.move_node_port(
            &"node".into(),
            HandleType::Source,
            "p0",
            HandlePosition::Bottom
        ));
        assert!(!capped.remove_node_port(&"node".into(), HandleType::Source, "p0"));
        assert!(!capped.set_node_handles(&"node".into(), vec![]));
    }

    #[test]
    fn set_node_handles_validates_replaces_and_clears_removed_references() {
        let mut state = port_state();
        assert!(!state.set_node_handles(
            &"a".into(),
            vec![
                HandleDef::source(HandlePosition::Right).id("dup"),
                HandleDef::source(HandlePosition::Bottom).id("dup"),
            ]
        ));
        assert!(!state.set_node_handles(
            &"a".into(),
            vec![HandleDef::source(HandlePosition::Right).id(" bad")]
        ));
        let unchanged = state.get_node(&"a".into()).unwrap().handles.clone();
        assert!(!state.set_node_handles(&"a".into(), unchanged));
        assert_eq!(state.undo_depth(), 0);

        let replacement = vec![
            HandleDef::source(HandlePosition::Bottom).id("published"),
            HandleDef::target(HandlePosition::Left).id("feedback"),
        ];
        assert!(state.set_node_handles(&"a".into(), replacement.clone()));
        assert_eq!(state.get_node(&"a".into()).unwrap().handles, replacement);
        assert_eq!(state.edges[0].source_handle, None);
        assert_eq!(state.edges[0].target_handle.as_deref(), Some("in"));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("out"));
        assert_eq!(
            state.get_node(&"a".into()).unwrap().handles[0]
                .id
                .as_deref(),
            Some("out")
        );
        assert!(state.redo());
        assert_eq!(state.edges[0].source_handle, None);
        assert_eq!(state.get_node(&"a".into()).unwrap().handles.len(), 2);

        let mut kept = port_state();
        assert!(kept.set_node_handles(
            &"a".into(),
            vec![HandleDef::source(HandlePosition::Top).id("out")]
        ));
        assert_eq!(kept.edges[0].source_handle.as_deref(), Some("out"));
    }

    #[test]
    fn complete_connection_persists_named_handles_and_reconnect_undoes_in_one_step() {
        let state_nodes = vec![
            FlowNode::new("a", 0.0, 0.0).handles(vec![
                HandleDef::source(HandlePosition::Right).id("out"),
                HandleDef::source(HandlePosition::Right).id("alt"),
            ]),
            FlowNode::new("b", 300.0, 0.0).handles(vec![
                HandleDef::target(HandlePosition::Left).id("in"),
                HandleDef::target(HandlePosition::Left).id("in2"),
            ]),
        ];
        let mut state = FlowState::new(state_nodes, vec![]);
        let connection = Connection {
            source: "a".into(),
            target: "b".into(),
            source_handle: Some("out".into()),
            target_handle: Some("in".into()),
        };
        assert!(state.complete_connection(&connection, None, None, None));
        assert_eq!(state.edges.len(), 1);
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("out"));
        assert_eq!(state.edges[0].target_handle.as_deref(), Some("in"));
        assert_eq!(state.undo_depth(), 1);
        let edge_id = state.edges[0].id.clone();
        let reconnect = Connection {
            source: "a".into(),
            target: "b".into(),
            source_handle: Some("alt".into()),
            target_handle: Some("in2".into()),
        };
        assert!(state.complete_connection(&reconnect, Some(&edge_id), None, None));
        assert_eq!(state.edges.len(), 1);
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("alt"));
        assert_eq!(state.edges[0].target_handle.as_deref(), Some("in2"));
        assert_eq!(state.undo_depth(), 2);
        assert!(state.undo());
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("out"));
        assert_eq!(state.edges[0].target_handle.as_deref(), Some("in"));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.redo());
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("alt"));
        assert_eq!(state.edges[0].target_handle.as_deref(), Some("in2"));
    }
}

#[cfg(test)]
mod linked_page_tests {
    use super::*;

    fn linked_state() -> FlowState {
        let mut ink = FlowNode::new("ink", 0., 0.);
        ink.stroke_points = vec![FlowPoint::new(0.2, 0.2), FlowPoint::new(0.8, 0.8)];
        let mut hidden = FlowNode::new("hidden", 400., 0.);
        hidden.hidden = true;
        FlowState::new(
            vec![
                FlowNode::new("a", 0., 0.),
                FlowNode::new("b", 100., 0.),
                FlowNode::new("c", 200., 0.),
                FlowNode::new("locked", 300., 0.).locked(true),
                hidden,
                FlowNode::new("user-hidden", 500., 0.).user_hidden(true),
                ink,
            ],
            vec![],
        )
    }

    #[test]
    fn set_node_link_page_validates_guards_and_supports_undo_redo() {
        let mut state = linked_state();
        let a: NodeId = "a".into();
        let b: NodeId = "b".into();

        // Invalid IDs are rejected without history.
        assert!(!state.set_node_link_page(&a, Some("bad/id".into())));
        assert!(!state.set_node_link_page(&a, Some(" bad page ".into())));
        assert_eq!(state.get_node(&a).unwrap().link_page, None);
        assert_eq!(state.undo_depth(), 0);

        // Links are trimmed, and identical values are a no-op.
        assert!(state.set_node_link_page(&a, Some("  page-payments  ".into())));
        assert_eq!(
            state.get_node(&a).unwrap().link_page.as_deref(),
            Some("page-payments")
        );
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.set_node_link_page(&a, Some("page-payments".into())));
        assert_eq!(state.undo_depth(), 1);

        // Clearing, blank normalization, and single-step undo/redo.
        assert!(state.set_node_link_page(&a, None));
        assert_eq!(state.get_node(&a).unwrap().link_page, None);
        assert_eq!(state.undo_depth(), 2);
        assert!(!state.set_node_link_page(&b, Some("   ".into())));
        assert_eq!(state.undo_depth(), 2);
        assert!(state.set_node_link_page(&b, Some("p".into())));
        assert!(state.set_node_link_page(&b, Some("  ".into())));
        assert_eq!(state.get_node(&b).unwrap().link_page, None);
        assert_eq!(state.undo_depth(), 4);

        assert!(state.undo());
        assert_eq!(state.get_node(&b).unwrap().link_page.as_deref(), Some("p"));
        assert!(state.undo());
        assert_eq!(state.get_node(&b).unwrap().link_page, None);
        assert!(state.redo());
        assert_eq!(state.get_node(&b).unwrap().link_page.as_deref(), Some("p"));

        // Node guards: missing, locked, hidden, user-hidden, and ink nodes.
        assert!(!state.set_node_link_page(&"missing".into(), Some("p".into())));
        assert!(!state.set_node_link_page(&"locked".into(), Some("p".into())));
        assert!(!state.set_node_link_page(&"hidden".into(), Some("p".into())));
        assert!(!state.set_node_link_page(&"user-hidden".into(), Some("p".into())));
        assert!(!state.set_node_link_page(&"ink".into(), Some("p".into())));

        // Interactive guard.
        state.interactive = false;
        assert!(!state.set_node_link_page(&"c".into(), Some("p".into())));
        state.interactive = true;
        assert!(state.set_node_link_page(&"c".into(), Some("p".into())));
    }

    #[test]
    fn clear_links_to_page_only_clears_matching_links() {
        let mut state = linked_state();
        assert!(state.set_node_link_page(&"a".into(), Some("payments".into())));
        assert!(state.set_node_link_page(&"b".into(), Some("payments".into())));
        assert!(state.set_node_link_page(&"c".into(), Some("billing".into())));
        let undo_before = state.undo_depth();

        assert_eq!(state.clear_links_to_page("payments"), 2);
        assert_eq!(state.get_node(&"a".into()).unwrap().link_page, None);
        assert_eq!(state.get_node(&"b".into()).unwrap().link_page, None);
        assert_eq!(
            state.get_node(&"c".into()).unwrap().link_page.as_deref(),
            Some("billing")
        );
        assert_eq!(state.undo_depth(), undo_before);
        assert_eq!(state.clear_links_to_page("missing"), 0);
    }

    #[test]
    fn page_history_preserves_independent_undo_redo_across_page_switches() {
        let mut state = linked_state();
        let initial_viewport = state.viewport;
        assert!(state.set_node_link_page(&"a".into(), Some("overview".into())));
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.can_redo());

        let page_one_nodes = state.nodes.clone();
        let page_one_edges = state.edges.clone();

        // Save page-one history before opening a different page.
        let page_one_history = state.take_page_history();
        assert!(!state.can_undo());
        assert!(!state.can_redo());

        // Page two opens with fresh history and records its own edit.
        state.open_document(
            vec![FlowNode::new("b1", 0., 0.), FlowNode::new("b2", 50., 50.)],
            vec![FlowEdge::new("e1", "b1", "b2")],
            initial_viewport,
        );
        assert!(!state.can_undo());
        assert!(!state.can_redo());
        assert!(state.set_node_link_page(&"b1".into(), Some("billing".into())));
        assert!(state.undo());
        assert!(state.can_redo());
        let page_two_nodes = state.nodes.clone();
        let page_two_edges = state.edges.clone();
        let page_two_history = state.take_page_history();
        assert!(!state.can_undo());
        assert!(!state.can_redo());

        // Page one's undo/redo history is restored intact.
        state.open_document(
            page_one_nodes.clone(),
            page_one_edges.clone(),
            initial_viewport,
        );
        state.restore_page_history(page_one_history);
        assert!(state.can_undo());
        assert!(!state.can_redo());
        assert!(state.undo());
        assert_eq!(state.get_node(&"a".into()).unwrap().link_page, None);
        assert!(state.can_redo());
        assert!(state.redo());
        assert_eq!(
            state.get_node(&"a".into()).unwrap().link_page.as_deref(),
            Some("overview")
        );
        let page_one_history = state.take_page_history();

        // Page two's redo entry remains independently restorable.
        state.open_document(page_two_nodes, page_two_edges, initial_viewport);
        state.restore_page_history(page_two_history);
        assert!(!state.can_undo());
        assert!(state.can_redo());
        assert!(state.redo());
        assert_eq!(
            state.get_node(&"b1".into()).unwrap().link_page.as_deref(),
            Some("billing")
        );

        // Original page remains usable again.
        state.open_document(page_one_nodes, page_one_edges, initial_viewport);
        state.restore_page_history(page_one_history);
        assert!(state.can_undo());
    }
}
#[cfg(test)]
mod presentation_state_tests {
    use super::*;

    fn frame(
        id: &str,
        title: &str,
        reveal: &[&str],
        progressive: bool,
        journey: &[&str],
    ) -> PresentationFrame {
        PresentationFrame {
            id: id.into(),
            title: title.into(),
            notes: String::new(),
            viewport: None,
            target_node: None,
            reveal_nodes: reveal.iter().map(|id| (*id).into()).collect(),
            progressive,
            journey_edges: journey.iter().map(|id| (*id).into()).collect(),
        }
    }

    fn linear_state() -> FlowState {
        FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(120.0, 60.0),
                FlowNode::new("b", 300.0, 0.0).size(120.0, 60.0),
                FlowNode::new("c", 600.0, 0.0).size(120.0, 60.0),
            ],
            vec![
                FlowEdge::new("e1", "a", "b").edge_type(EdgeType::Straight),
                FlowEdge::new("e2", "b", "c").edge_type(EdgeType::Straight),
            ],
        )
    }

    #[test]
    fn frames_undo_redo_while_playback_is_ephemeral_and_open_document_resets() {
        let mut state = linear_state();
        let frames = vec![
            frame("f1", "First", &["a"], false, &[]),
            frame("f2", "Second", &["b"], true, &["e1"]),
        ];
        assert!(state.set_presentation_frames(frames.clone()));
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.set_presentation_frames(frames.clone()));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.presentation_frames, frames);

        assert!(state.start_presentation(1, 800.0, 600.0, true));
        assert!(state.presentation.active);
        assert_eq!(state.presentation.frame_index, 1);
        assert!(state.undo());
        assert!(state.presentation_frames.is_empty());
        assert!(!state.presentation.active);
        assert!(state.redo());
        assert_eq!(state.presentation_frames, frames);
        assert!(!state.presentation.active);

        assert!(state.start_presentation(0, 800.0, 600.0, true));
        state.open_document(
            vec![FlowNode::new("x", 0.0, 0.0)],
            vec![],
            Viewport {
                x: 5.0,
                y: 6.0,
                zoom: 1.0,
            },
        );
        assert!(state.presentation_frames.is_empty());
        assert!(!state.presentation.active);
        assert!(!state.undo());
    }

    #[test]
    fn set_presentation_frames_validates_limits_ids_references_and_noops() {
        let mut state = linear_state();
        assert!(!state.set_presentation_frames(vec![frame("a", "A", &["missing"], false, &[])]));
        assert!(!state.set_presentation_frames(vec![frame("a", "A", &["a"], false, &["missing"])]));
        assert!(
            !state.set_presentation_frames(
                vec![frame("a", "A", &[], false, &[])]
                    .into_iter()
                    .chain(std::iter::once(PresentationFrame {
                        target_node: Some("missing".into()),
                        ..frame("b", "B", &[], false, &[])
                    }))
                    .collect()
            )
        );
        assert!(!state.set_presentation_frames(vec![
            frame("a", "A", &[], false, &[]),
            frame("a", "Duplicate", &[], false, &[]),
        ]));
        assert!(!state.set_presentation_frames(vec![frame("a", "", &[], false, &[])]));
        let too_many: Vec<PresentationFrame> = (0..=MAX_PRESENTATION_FRAMES)
            .map(|index| frame(&format!("f{index}"), "Frame", &[], false, &[]))
            .collect();
        assert!(!state.set_presentation_frames(too_many));
        assert_eq!(state.undo_depth(), 0);

        assert!(state.set_presentation_frames(vec![
            frame("slide-1", "One", &[], false, &[]),
            frame("slide-3", "Three", &[], false, &[]),
        ]));
        assert_eq!(state.unique_presentation_frame_id(), "slide-2");
        assert_eq!(state.undo_depth(), 1);
        let current = state.presentation_frames.clone();
        assert!(!state.set_presentation_frames(current));
        assert_eq!(state.undo_depth(), 1);
    }

    #[test]
    fn update_move_remove_frames_are_single_undo_and_track_active_playback() {
        let mut state = linear_state();
        let frames = vec![
            frame("f1", "One", &["a"], false, &[]),
            frame("f2", "Two", &["b"], true, &["e1"]),
            frame("f3", "Three", &["c"], false, &["e2"]),
        ];
        assert!(state.set_presentation_frames(frames));
        assert_eq!(state.undo_depth(), 1);

        let current = state.presentation_frames[1].clone();
        assert!(!state.update_presentation_frame("f2", current.clone()));
        let mut duplicate = current.clone();
        duplicate.id = "f1".into();
        assert!(!state.update_presentation_frame("f2", duplicate));
        let mut missing_target = current.clone();
        missing_target.target_node = Some("missing".into());
        assert!(!state.update_presentation_frame("f2", missing_target));
        assert!(!state.update_presentation_frame("missing", current.clone()));

        let mut updated = current.clone();
        updated.title = "Updated".into();
        updated.notes = "More detail".into();
        assert!(state.update_presentation_frame("f2", updated.clone()));
        assert_eq!(state.undo_depth(), 2);
        assert_eq!(state.presentation_frames[1], updated);
        assert!(state.undo());
        assert_eq!(state.presentation_frames[1], current);
        assert!(state.redo());

        assert!(!state.move_presentation_frame(0, 0));
        assert!(!state.move_presentation_frame(0, 3));
        assert!(state.move_presentation_frame(0, 2));
        assert_eq!(state.undo_depth(), 3);
        let ids: Vec<&str> = state
            .presentation_frames
            .iter()
            .map(|frame| frame.id.as_str())
            .collect();
        assert_eq!(ids, ["f2", "f3", "f1"]);

        assert!(state.start_presentation(1, 800.0, 600.0, true));
        assert_eq!(state.presentation_frames[1].id, "f3");
        assert!(state.move_presentation_frame(1, 0));
        assert_eq!(state.presentation.frame_index, 0);
        assert_eq!(state.presentation_frames[0].id, "f3");

        assert!(state.remove_presentation_frame("f3"));
        assert!(state.presentation.active);
        assert_eq!(state.presentation.frame_index, 0);
        assert_eq!(state.presentation_frames[0].id, "f2");
        assert!(!state.remove_presentation_frame("missing"));
        let undo_depth = state.undo_depth();
        state.remove_presentation_frame("f2");
        assert_eq!(state.undo_depth(), undo_depth + 1);
        assert!(state.presentation.active);
        assert_eq!(state.presentation_frames.len(), 1);
        state.remove_presentation_frame("f1");
        assert!(!state.presentation.active);
        assert!(state.presentation_frames.is_empty());
    }

    #[test]
    fn deleting_nodes_and_edges_prunes_frame_references_and_refreshes_playback() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 200.0, 0.0),
                FlowNode::new("c", 400.0, 0.0),
                FlowNode::new("d", 600.0, 0.0),
            ],
            vec![
                FlowEdge::new("e1", "a", "b"),
                FlowEdge::new("e2", "b", "c"),
                FlowEdge::new("e3", "c", "d"),
                FlowEdge::new("e4", "a", "d"),
            ],
        );
        let mut first = frame("f1", "Flow", &["a", "b", "c"], true, &["e1", "e2"]);
        first.target_node = Some("b".into());
        assert!(state.set_presentation_frames(vec![first]));
        assert!(state.start_presentation(0, 800.0, 600.0, true));
        assert!(state.presentation.focus_nodes.contains(&NodeId::from("b")));

        assert!(state.delete_node(&"b".into()));
        let saved = &state.presentation_frames[0];
        assert_eq!(saved.target_node, None);
        assert_eq!(
            saved.reveal_nodes,
            vec![NodeId::from("a"), NodeId::from("c")]
        );
        assert!(saved.journey_edges.is_empty());
        assert!(saved.is_valid());
        assert!(state.presentation.active);
        assert!(!state.presentation.focus_nodes.contains(&NodeId::from("b")));
        assert!(state.presentation.journey_edges.is_empty());
        assert!(
            state
                .presentation
                .revealed_nodes
                .contains(&NodeId::from("a"))
        );
        assert!(
            state
                .presentation
                .revealed_nodes
                .contains(&NodeId::from("c"))
        );

        let mut second_state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 200.0, 0.0),
                FlowNode::new("c", 400.0, 0.0),
                FlowNode::new("d", 600.0, 0.0),
            ],
            vec![
                FlowEdge::new("e1", "a", "b"),
                FlowEdge::new("e2", "b", "c"),
                FlowEdge::new("e3", "c", "d"),
                FlowEdge::new("e4", "a", "d"),
            ],
        );
        let mut selected_frame = frame(
            "f1",
            "Flow",
            &["a", "b", "c", "d"],
            true,
            &["e2", "e3", "e4"],
        );
        selected_frame.target_node = Some("c".into());
        assert!(second_state.set_presentation_frames(vec![selected_frame]));
        second_state.get_node_mut(&"c".into()).unwrap().selected = true;
        let edge = second_state
            .edges
            .iter_mut()
            .find(|edge| edge.id == "e4")
            .unwrap();
        edge.selected = true;
        assert!(second_state.delete_selected());
        let saved = &second_state.presentation_frames[0];
        assert_eq!(saved.target_node, None);
        assert_eq!(
            saved.reveal_nodes,
            vec![NodeId::from("a"), NodeId::from("b"), NodeId::from("d")]
        );
        assert!(saved.journey_edges.is_empty());
        assert!(saved.is_valid());

        let mut edge_state = linear_state();
        assert!(edge_state.set_presentation_frames(vec![frame(
            "f1",
            "Flow",
            &["a", "b", "c"],
            false,
            &["e2"]
        )]));
        assert!(edge_state.delete_edge(&"e2".into()));
        assert!(edge_state.presentation_frames[0].journey_edges.is_empty());
    }

    #[test]
    fn capture_frame_orders_selected_chain_captures_viewport_and_skips_ink_and_hidden() {
        let mut nodes = vec![
            FlowNode::new("a", 0.0, 0.0),
            FlowNode::new("b", 200.0, 0.0),
            FlowNode::new("c", 400.0, 0.0),
            FlowNode::new("ink", 600.0, 0.0),
            FlowNode::new("hidden", 800.0, 0.0),
        ];
        nodes[3].stroke_points = vec![FlowPoint::new(0.2, 0.2)];
        nodes[3].selected = true;
        nodes[4].selected = true;
        nodes[4].hidden = true;
        nodes[1].selected = true;
        let mut state = FlowState::new(
            nodes,
            vec![
                FlowEdge::new("e-bc", "b", "c").edge_type(EdgeType::Straight),
                FlowEdge::new("e-ab", "a", "b").edge_type(EdgeType::Straight),
                FlowEdge::new("e-unselected", "a", "c").edge_type(EdgeType::Straight),
            ],
        );
        state.edges[0].selected = true;
        state.edges[1].selected = true;
        state.viewport = Viewport {
            x: 12.5,
            y: -7.25,
            zoom: 1.4,
        };

        let id = state
            .capture_presentation_frame("  Captured chain  ", "notes text", true)
            .expect("frame captured");
        assert_eq!(id, "slide-1");
        assert_eq!(state.undo_depth(), 1);
        let frame = state.presentation_frames.last().unwrap();
        assert_eq!(frame.id, "slide-1");
        assert_eq!(frame.title, "Captured chain");
        assert_eq!(frame.notes, "notes text");
        assert_eq!(frame.viewport, Some(state.viewport));
        assert_eq!(frame.target_node, None);
        assert_eq!(
            frame.journey_edges,
            vec![EdgeId::from("e-ab"), EdgeId::from("e-bc")]
        );
        assert_eq!(
            frame.reveal_nodes,
            vec![NodeId::from("b"), NodeId::from("a"), NodeId::from("c")]
        );
        assert!(frame.progressive);
        assert!(frame.is_valid());

        assert!(state.undo());
        assert!(state.presentation_frames.is_empty());

        state.clear_selection();
        assert_eq!(state.capture_presentation_frame("   ", "", true), None);
        assert_eq!(
            state.capture_presentation_frame(
                "Bad notes",
                "x".repeat(MAX_PRESENTATION_NOTES_LEN + 1),
                true
            ),
            None
        );
        let id = state
            .capture_presentation_frame("Empty selection", "", true)
            .expect("empty frame captured");
        assert_eq!(id, "slide-1");
        let frame = state.presentation_frames.last().unwrap();
        assert!(!frame.progressive);
        assert!(frame.reveal_nodes.is_empty());
        assert!(frame.journey_edges.is_empty());
    }

    #[test]
    fn order_journey_edges_follows_chains_and_appends_cycles_deterministically() {
        let state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 100.0, 0.0),
                FlowNode::new("c", 200.0, 0.0),
                FlowNode::new("x", 0.0, 200.0),
                FlowNode::new("y", 100.0, 200.0),
            ],
            vec![
                FlowEdge::new("e-bc", "b", "c"),
                FlowEdge::new("e-ab", "a", "b"),
                FlowEdge::new("e-xy", "x", "y"),
                FlowEdge::new("e-yx", "y", "x"),
            ],
        );
        let ordered = state.order_journey_edges(&[
            "e-bc".into(),
            "e-yx".into(),
            "e-ab".into(),
            "e-xy".into(),
            "e-ab".into(),
        ]);
        assert_eq!(
            ordered,
            vec![
                EdgeId::from("e-ab"),
                EdgeId::from("e-bc"),
                EdgeId::from("e-xy"),
                EdgeId::from("e-yx")
            ]
        );
    }

    #[test]
    fn build_default_frames_covers_linear_branching_deep_and_cyclic_graphs() {
        let linear = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 200.0, 0.0),
                FlowNode::new("c", 400.0, 0.0),
                FlowNode::new("d", 600.0, 0.0),
            ],
            vec![
                FlowEdge::new("e-ab", "a", "b"),
                FlowEdge::new("e-bc", "b", "c"),
                FlowEdge::new("e-cd", "c", "d"),
            ],
        );
        let frames = linear.build_default_presentation_frames();
        assert_eq!(frames.len(), 6);
        assert_eq!(frames[0].id, "overview");
        assert_eq!(frames[0].title, "Overview");
        assert_eq!(frames[0].notes, "Full architecture overview");
        assert!(!frames[0].progressive);
        assert!(frames[0].viewport.is_none());
        assert!(frames[0].reveal_nodes.is_empty());
        assert!(frames[0].journey_edges.is_empty());
        assert_eq!(frames[1].reveal_nodes, vec![NodeId::from("a")]);
        assert!(frames[1].journey_edges.is_empty());
        assert_eq!(frames[2].journey_edges, vec![EdgeId::from("e-ab")]);
        assert_eq!(frames[3].journey_edges, vec![EdgeId::from("e-bc")]);
        assert_eq!(frames[4].journey_edges, vec![EdgeId::from("e-cd")]);
        let journey = frames.last().unwrap();
        assert_eq!(journey.id, "journey");
        assert_eq!(journey.title, "End-to-end request journey");
        assert!(journey.progressive);
        assert_eq!(
            journey.journey_edges,
            vec![
                EdgeId::from("e-ab"),
                EdgeId::from("e-bc"),
                EdgeId::from("e-cd")
            ]
        );
        assert_eq!(
            journey.reveal_nodes,
            vec![
                NodeId::from("a"),
                NodeId::from("b"),
                NodeId::from("c"),
                NodeId::from("d")
            ]
        );
        assert_eq!(frames, linear.build_default_presentation_frames());

        let mut generated = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 200.0, 0.0),
                FlowNode::new("c", 400.0, 0.0),
                FlowNode::new("d", 600.0, 0.0),
            ],
            vec![
                FlowEdge::new("e-ab", "a", "b"),
                FlowEdge::new("e-bc", "b", "c"),
                FlowEdge::new("e-cd", "c", "d"),
            ],
        );
        let count = generated.generate_default_presentation();
        assert_eq!(count, frames.len());
        assert_eq!(generated.undo_depth(), 1);
        assert_eq!(generated.presentation_frames, frames);
        assert_eq!(generated.generate_default_presentation(), frames.len());
        assert_eq!(generated.undo_depth(), 1);

        for frame in &frames {
            assert!(frame.is_valid());
            assert!(
                frame
                    .reveal_nodes
                    .iter()
                    .all(|id| linear.get_node(id).is_some())
            );
            assert!(
                frame
                    .journey_edges
                    .iter()
                    .all(|id| linear.edges.iter().any(|edge| edge.id == *id))
            );
        }

        let branching = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 100.0),
                FlowNode::new("b", 200.0, 0.0),
                FlowNode::new("c", 200.0, 200.0),
                FlowNode::new("d", 400.0, 100.0),
            ],
            vec![
                FlowEdge::new("e-ab", "a", "b"),
                FlowEdge::new("e-bd", "b", "d"),
                FlowEdge::new("e-ac", "a", "c"),
                FlowEdge::new("e-cd", "c", "d"),
            ],
        );
        let frames = branching.build_default_presentation_frames();
        assert_eq!(frames.len(), 5);
        assert_eq!(
            frames[2].reveal_nodes,
            vec![NodeId::from("b"), NodeId::from("c")]
        );
        assert_eq!(
            frames[2].journey_edges,
            vec![EdgeId::from("e-ab"), EdgeId::from("e-ac")]
        );
        assert_eq!(
            frames[3].journey_edges,
            vec![EdgeId::from("e-bd"), EdgeId::from("e-cd")]
        );
        let journey = frames.last().unwrap();
        assert_eq!(journey.journey_edges.len(), 2);
        assert_eq!(journey.reveal_nodes.len(), 3);
        for frame in &frames {
            assert!(frame.is_valid());
        }

        let mut deep_nodes = Vec::new();
        let mut deep_edges = Vec::new();
        for index in 0..10 {
            deep_nodes.push(FlowNode::new(
                format!("n{index}"),
                index as f32 * 150.0,
                0.0,
            ));
            if index > 0 {
                deep_edges.push(FlowEdge::new(
                    format!("e{index}"),
                    format!("n{}", index - 1),
                    format!("n{index}"),
                ));
            }
        }
        let deep = FlowState::new(deep_nodes, deep_edges);
        let frames = deep.build_default_presentation_frames();
        assert_eq!(
            frames
                .iter()
                .filter(|frame| frame.id.starts_with("step-"))
                .count(),
            6
        );
        assert_eq!(frames.len(), 8);
        let revealed: HashSet<NodeId> = frames
            .iter()
            .filter(|frame| frame.progressive)
            .flat_map(|frame| frame.reveal_nodes.iter().cloned())
            .collect();
        assert_eq!(revealed.len(), 10);
        let journey = frames.last().unwrap();
        assert_eq!(journey.journey_edges.len(), 9);
        for frame in &frames {
            assert!(frame.is_valid());
        }

        let cyclic = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 200.0, 0.0),
                FlowNode::new("c", 400.0, 0.0),
            ],
            vec![
                FlowEdge::new("e-ab", "a", "b"),
                FlowEdge::new("e-bc", "b", "c"),
                FlowEdge::new("e-ca", "c", "a"),
            ],
        );
        let frames = cyclic.build_default_presentation_frames();
        assert!(frames.len() >= 4);
        assert_eq!(frames[0].id, "overview");
        for frame in &frames {
            assert!(frame.is_valid());
            assert!(
                frame
                    .reveal_nodes
                    .iter()
                    .all(|id| cyclic.get_node(id).is_some())
            );
            assert!(
                frame
                    .journey_edges
                    .iter()
                    .all(|id| cyclic.edges.iter().any(|edge| edge.id == *id))
            );
        }
        assert!(frames.len() <= 8);

        let mut ink = FlowNode::new("ink", 500.0, 0.0);
        ink.stroke_points = vec![FlowPoint::new(0.2, 0.3)];
        let boundary_only = FlowState::new(
            vec![
                FlowNode::new("frame", 0.0, 0.0)
                    .size(300.0, 200.0)
                    .node_type("Boundary"),
                ink,
            ],
            vec![],
        );
        let frames = boundary_only.build_default_presentation_frames();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1].reveal_nodes, vec![NodeId::from("frame")]);

        let empty = FlowState::new(vec![], vec![]);
        assert!(empty.build_default_presentation_frames().is_empty());
        assert_eq!(
            FlowState::new(vec![], vec![]).generate_default_presentation(),
            0
        );
    }

    #[test]
    fn goto_presentation_cumulative_reveals_proxies_camera_pause_step_and_stop() {
        let outer = FlowNode::new("outer", 0.0, 0.0)
            .size(400.0, 300.0)
            .node_type("Boundary");
        let mut inner = FlowNode::new("inner", 60.0, 60.0).size(120.0, 60.0);
        inner.parent_id = Some("outer".into());
        let outside = FlowNode::new("outside", 800.0, 0.0).size(160.0, 56.0);
        let mut state = FlowState::new(
            vec![outer, inner, outside],
            vec![FlowEdge::new("e-out", "inner", "outside")],
        );
        assert!(state.set_boundary_collapsed("outer", true));
        assert!(state.get_node(&"inner".into()).unwrap().hidden);

        let first = frame("f0", "Reveal inner", &["inner"], true, &[]);
        let second = frame("f1", "Reveal outside", &["outside"], true, &["e-out"]);
        let third = frame("f2", "Journey only", &[], false, &["e-out"]);
        let mut fourth = frame("f3", "Saved view", &[], false, &[]);
        fourth.viewport = Some(Viewport {
            x: 50.0,
            y: 60.0,
            zoom: 1.25,
        });
        let mut fifth = frame("f4", "Target outside", &[], false, &[]);
        fifth.target_node = Some("outside".into());
        let frames = vec![first, second, third, fourth, fifth];
        assert!(state.set_presentation_frames(frames));
        assert!(state.undo_depth() >= 1);
        let undelete_depth = state.undo_depth();

        state.nodes[2].selected = true;
        state.set_search_highlight(SearchHighlight {
            active: true,
            nodes: HashSet::from([NodeId::from("outer")]),
            edges: HashSet::new(),
            active_node: Some("outer".into()),
            active_edge: None,
        });
        state.isolated_layer = Some("outer".into());

        assert!(!state.goto_presentation_frame(9, 800.0, 600.0, true));
        assert!(state.start_presentation(0, 800.0, 600.0, true));
        assert_eq!(state.undo_depth(), undelete_depth);
        assert!(state.presentation.active);
        assert_eq!(state.presentation.frame_index, 0);
        assert!(!state.nodes.iter().any(|node| node.selected));
        assert!(!state.search_highlight.is_active());
        assert!(state.isolated_layer.is_none());
        assert!(state.viewport_transition.is_none());
        assert!(state.presentation.dim_unrevealed);
        assert!(
            state
                .presentation
                .revealed_nodes
                .contains(&NodeId::from("inner"))
        );
        assert!(
            state
                .presentation
                .revealed_nodes
                .contains(&NodeId::from("outer"))
        );
        assert!(
            state
                .presentation
                .focus_nodes
                .contains(&NodeId::from("inner"))
        );
        assert!(state.presentation.revealed_edges.is_empty());
        assert!((state.viewport.zoom - 1.35).abs() < 1e-3);

        assert!(state.goto_presentation_frame(1, 800.0, 600.0, false));
        assert!(state.viewport_transition.is_some());
        let transition = state.viewport_transition.unwrap();
        assert_eq!(transition.duration_ms, CAMERA_TRANSITION_MS);
        assert!(state.presentation.dim_unrevealed);
        assert!(
            state
                .presentation
                .revealed_nodes
                .contains(&NodeId::from("outer"))
        );
        assert!(
            state
                .presentation
                .revealed_nodes
                .contains(&NodeId::from("outside"))
        );
        assert!(
            state
                .presentation
                .revealed_nodes
                .contains(&NodeId::from("inner"))
        );
        assert!(
            state
                .presentation
                .revealed_edges
                .contains(&EdgeId::from("e-out"))
        );
        assert!(
            state
                .presentation
                .focus_nodes
                .contains(&NodeId::from("outside"))
        );
        assert_eq!(
            state.presentation.journey_edges,
            vec![EdgeId::from("e-out")]
        );
        state.step_viewport_transition(
            transition.started_at + std::time::Duration::from_millis(CAMERA_TRANSITION_MS),
        );
        assert!(state.viewport_transition.is_none());

        assert!(state.goto_presentation_frame(2, 800.0, 600.0, true));
        assert!(!state.presentation.dim_unrevealed);
        assert!(state.presentation.is_node_revealed("not-a-real-node"));
        assert!(state.presentation.is_edge_revealed("anything"));
        assert_eq!(
            state.presentation.journey_edges,
            vec![EdgeId::from("e-out")]
        );
        assert!(
            state
                .presentation
                .revealed_edges
                .contains(&EdgeId::from("e-out"))
        );
        assert!(
            state
                .presentation
                .focus_nodes
                .contains(&NodeId::from("inner"))
        );
        assert!(
            state
                .presentation
                .focus_nodes
                .contains(&NodeId::from("outside"))
        );
        assert!(state.viewport_transition.is_none());

        assert!(state.goto_presentation_frame(3, 800.0, 600.0, true));
        assert_eq!(
            state.viewport,
            Viewport {
                x: 50.0,
                y: 60.0,
                zoom: 1.25
            }
        );
        assert!(state.viewport_transition.is_none());

        assert!(state.goto_presentation_frame(4, 800.0, 600.0, true));
        assert!(state.viewport_transition.is_none());
        let outside_node = state.get_node(&"outside".into()).unwrap().clone();
        let (ow, oh) = outside_node.dimensions();
        let expected_zoom = (800.0 / (ow + 112.0))
            .min(600.0 / (oh + 112.0))
            .clamp(state.min_zoom, state.max_zoom.min(1.5));
        assert!((state.viewport.zoom - expected_zoom).abs() < 1e-4);
        let center_x = outside_node.position.x + ow * 0.5;
        let center_y = outside_node.position.y + oh * 0.5;
        assert!(((center_x * state.viewport.zoom + state.viewport.x) - 400.0).abs() < 1e-2);
        assert!(((center_y * state.viewport.zoom + state.viewport.y) - 300.0).abs() < 1e-2);

        assert!(state.toggle_presentation_pause());
        assert!(state.presentation.paused);
        let paused_start = state.presentation.started_at;
        assert!(state.toggle_presentation_pause());
        assert!(!state.presentation.paused);
        assert!(state.presentation.started_at >= paused_start);

        assert!(state.goto_presentation_frame(0, 800.0, 600.0, true));
        assert!(state.step_presentation(1, 800.0, 600.0, true));
        assert_eq!(state.presentation.frame_index, 1);
        assert!(state.step_presentation(-1, 800.0, 600.0, true));
        assert_eq!(state.presentation.frame_index, 0);
        assert!(!state.step_presentation(-1, 800.0, 600.0, true));
        assert!(state.goto_presentation_frame(4, 800.0, 600.0, true));
        assert!(!state.step_presentation(1, 800.0, 600.0, true));
        assert!(state.goto_presentation_frame(0, 800.0, 600.0, true));
        assert!(state.step_presentation(99, 800.0, 600.0, true));
        assert_eq!(state.presentation.frame_index, 4);

        assert!(state.stop_presentation());
        assert!(!state.presentation.active);
        assert!(!state.stop_presentation());
        assert!(!state.step_presentation(1, 800.0, 600.0, true));
        assert!(!state.toggle_presentation_pause());
    }

    #[test]
    fn text_style_guards_noops_and_single_undo() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("plain", 0.0, 0.0),
                FlowNode::new("locked", 100.0, 0.0),
                FlowNode::new("hidden", 200.0, 0.0).user_hidden(true),
                FlowNode::new("ink", 300.0, 0.0),
            ],
            vec![],
        );
        state.get_node_mut(&"locked".into()).unwrap().locked = true;
        state.get_node_mut(&"hidden".into()).unwrap().hidden = true;
        state.get_node_mut(&"ink".into()).unwrap().stroke_points = vec![FlowPoint::new(0.5, 0.5)];

        let bold = TextStyle {
            bold: true,
            ..TextStyle::default()
        };

        assert!(!state.set_node_text_style("missing", bold));
        assert!(!state.set_node_text_style("locked", bold));
        assert!(!state.set_node_text_style("hidden", bold));
        assert!(!state.set_node_text_style("ink", bold));
        assert!(!state.set_node_text_style("plain", TextStyle::default()));
        assert_eq!(state.undo_depth(), 0);

        state.interactive = false;
        assert!(!state.set_node_text_style("plain", bold));
        state.interactive = true;

        assert!(state.set_node_text_style("plain", bold));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.get_node(&"plain".into()).unwrap().text_style, bold);
        assert!(!state.set_node_text_style("plain", bold));
        assert_eq!(state.undo_depth(), 1);

        assert!(state.undo());
        assert_eq!(
            state.get_node(&"plain".into()).unwrap().text_style,
            TextStyle::default()
        );
        assert_eq!(state.undo_depth(), 0);
        assert!(state.redo());
        assert_eq!(state.get_node(&"plain".into()).unwrap().text_style, bold);
    }

    #[test]
    fn set_nodes_text_style_updates_eligible_nodes_in_one_undo_step() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).text_style(TextStyle {
                    bold: true,
                    ..TextStyle::default()
                }),
                FlowNode::new("b", 100.0, 0.0),
                FlowNode::new("locked", 200.0, 0.0),
                FlowNode::new("hidden", 300.0, 0.0),
                FlowNode::new("ink", 400.0, 0.0),
            ],
            vec![],
        );
        state.get_node_mut(&"locked".into()).unwrap().locked = true;
        state.get_node_mut(&"hidden".into()).unwrap().hidden = true;
        state.get_node_mut(&"ink".into()).unwrap().stroke_points = vec![FlowPoint::new(0.2, 0.2)];

        let mono = TextStyle {
            font: TextFont::Mono,
            size: TextSize::Large,
            align: TextAlign::Left,
            bold: true,
            italic: true,
        };
        let ids: Vec<NodeId> = ["a", "b", "locked", "hidden", "ink", "missing"]
            .into_iter()
            .map(NodeId::from)
            .collect();

        assert!(state.set_nodes_text_style(&ids, mono));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.get_node(&"a".into()).unwrap().text_style, mono);
        assert_eq!(state.get_node(&"b".into()).unwrap().text_style, mono);
        assert_eq!(
            state.get_node(&"locked".into()).unwrap().text_style,
            TextStyle::default()
        );
        assert_eq!(
            state.get_node(&"hidden".into()).unwrap().text_style,
            TextStyle::default()
        );
        assert_eq!(
            state.get_node(&"ink".into()).unwrap().text_style,
            TextStyle::default()
        );

        assert!(!state.set_nodes_text_style(&ids, mono));
        assert!(
            !state.set_nodes_text_style(&["locked".into(), "ink".into()], TextStyle::default())
        );
        assert_eq!(state.undo_depth(), 1);

        assert!(state.undo());
        assert_eq!(
            state.get_node(&"a".into()).unwrap().text_style,
            TextStyle {
                bold: true,
                ..TextStyle::default()
            }
        );
        assert_eq!(
            state.get_node(&"b".into()).unwrap().text_style,
            TextStyle::default()
        );
        assert!(state.redo());
        assert_eq!(state.get_node(&"b".into()).unwrap().text_style, mono);
    }

    #[test]
    fn toggle_selected_text_emphasis_uses_word_processor_semantics() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(100.0, 50.0),
                FlowNode::new("b", 200.0, 0.0).size(100.0, 50.0),
                FlowNode::new("off", 400.0, 0.0).size(100.0, 50.0),
                FlowNode::new("locked", 600.0, 0.0).size(100.0, 50.0),
                FlowNode::new("ink", 800.0, 0.0).size(100.0, 50.0),
            ],
            vec![],
        );
        state.get_node_mut(&"a".into()).unwrap().selected = true;
        state.get_node_mut(&"b".into()).unwrap().selected = true;
        state.get_node_mut(&"locked".into()).unwrap().selected = true;
        state.get_node_mut(&"locked".into()).unwrap().locked = true;
        state.get_node_mut(&"ink".into()).unwrap().selected = true;
        state.get_node_mut(&"ink".into()).unwrap().stroke_points = vec![FlowPoint::new(0.1, 0.1)];

        assert!(!state.toggle_selected_text_emphasis(false, false));
        assert_eq!(state.undo_depth(), 0);

        state.get_node_mut(&"a".into()).unwrap().text_style.bold = true;
        assert!(state.toggle_selected_text_emphasis(true, false));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.get_node(&"a".into()).unwrap().text_style.bold);
        assert!(state.get_node(&"b".into()).unwrap().text_style.bold);
        assert!(!state.get_node(&"off".into()).unwrap().text_style.bold);
        assert!(!state.get_node(&"locked".into()).unwrap().text_style.bold);
        assert!(!state.get_node(&"ink".into()).unwrap().text_style.bold);

        assert!(state.toggle_selected_text_emphasis(true, false));
        assert_eq!(state.undo_depth(), 2);
        assert!(!state.get_node(&"a".into()).unwrap().text_style.bold);
        assert!(!state.get_node(&"b".into()).unwrap().text_style.bold);

        assert!(state.toggle_selected_text_emphasis(true, true));
        assert_eq!(state.undo_depth(), 3);
        assert!(state.get_node(&"a".into()).unwrap().text_style.bold);
        assert!(state.get_node(&"b".into()).unwrap().text_style.bold);
        assert!(state.get_node(&"a".into()).unwrap().text_style.italic);
        assert!(state.get_node(&"b".into()).unwrap().text_style.italic);
        assert!(!state.get_node(&"off".into()).unwrap().text_style.italic);

        assert!(state.undo());
        assert!(!state.get_node(&"a".into()).unwrap().text_style.italic);
        assert!(!state.get_node(&"b".into()).unwrap().text_style.bold);
        assert!(state.redo());
        assert!(state.get_node(&"b".into()).unwrap().text_style.italic);

        for id in ["a", "b", "locked", "ink"] {
            state.get_node_mut(&id.into()).unwrap().selected = false;
        }
        assert!(!state.toggle_selected_text_emphasis(true, true));
    }
}

#[cfg(test)]
mod component_state_tests {
    use super::*;

    fn sample_component_node() -> FlowNode {
        let mut node = FlowNode::new("source", 100., 100.)
            .node_type("service")
            .label("Orders")
            .fill_color(0x112233)
            .stroke_color(0x445566)
            .shape(NodeShape::RoundedRect)
            .size(200., 100.)
            .text_style(TextStyle {
                bold: true,
                ..TextStyle::default()
            })
            .frame_style(FrameStyle {
                padding: 16,
                ..FrameStyle::default()
            })
            .handles(vec![HandleDef::target(HandlePosition::Left).id("in")]);
        node.width = Some(200.);
        node.height = Some(100.);
        node
    }

    fn custom_text_style() -> TextStyle {
        TextStyle {
            bold: true,
            italic: true,
            ..TextStyle::default()
        }
    }

    #[test]
    fn component_lifecycle_sync_push_reset_and_undo() {
        let mut state = FlowState::new(vec![sample_component_node()], vec![]);
        let source: NodeId = "source".into();

        let comp_id = state
            .create_component_from_node(&source, Some("  Service Card  "))
            .unwrap();
        assert_eq!(comp_id, "comp-1");
        assert_eq!(state.components.len(), 1);
        let def = state.component("comp-1").unwrap();
        assert_eq!(def.name, "Service Card");
        assert_eq!(def.width, 200.0);
        assert_eq!(def.height, 100.0);
        assert_eq!(def.handles.len(), 1);
        assert_eq!(
            state.get_node(&source).unwrap().component_id.as_deref(),
            Some("comp-1")
        );
        assert!(
            state
                .get_node(&source)
                .unwrap()
                .component_overrides
                .is_empty()
        );
        assert_eq!(state.component_instance_count("comp-1"), 1);
        assert_eq!(state.undo_depth(), 1);

        assert!(
            state
                .create_component_from_node(&source, Some("Again"))
                .is_none()
        );
        assert_eq!(state.undo_depth(), 1);

        let inst2 = state
            .instantiate_component("comp-1", FlowPoint::new(300., 100.))
            .unwrap();
        let inst3 = state
            .instantiate_component("comp-1", FlowPoint::new(500., 100.))
            .unwrap();
        assert_eq!(inst2.as_ref(), "comp-1-inst-1");
        assert_eq!(inst3.as_ref(), "comp-1-inst-2");
        assert_eq!(state.component_instance_count("comp-1"), 3);
        assert!(!state.get_node(&inst2).unwrap().selected);
        assert!(state.get_node(&inst3).unwrap().selected);
        assert_eq!(state.get_node(&inst2).unwrap().z_index, 1);
        assert_eq!(state.get_node(&inst3).unwrap().z_index, 2);
        assert_eq!(state.get_node(&inst2).unwrap().width, Some(200.));
        assert_eq!(state.get_node(&inst2).unwrap().height, Some(100.));
        assert_eq!(state.get_node(&inst2).unwrap().label.as_ref(), "Orders");
        assert_eq!(
            state.get_node(&inst2).unwrap().component_id.as_deref(),
            Some("comp-1")
        );
        assert_eq!(state.undo_depth(), 3);
        assert!(
            state
                .instantiate_component("missing", FlowPoint::new(0., 0.))
                .is_none()
        );

        // Instance 2 overrides only its label; instance 3 overrides only its fill.
        assert!(state.set_node_label(&inst2, "Custom A"));
        assert_eq!(
            state.get_node(&inst2).unwrap().component_overrides,
            ComponentOverrides {
                label: true,
                ..ComponentOverrides::default()
            }
        );
        state.get_node_mut(&inst3).unwrap().fill_color = Some(0xabcdef);
        state.sync_component_overrides();
        assert_eq!(
            state.get_node(&inst2).unwrap().component_overrides,
            ComponentOverrides {
                label: true,
                ..ComponentOverrides::default()
            }
        );
        assert_eq!(
            state.get_node(&inst3).unwrap().component_overrides,
            ComponentOverrides {
                fill: true,
                ..ComponentOverrides::default()
            }
        );
        assert!(
            state
                .get_node(&source)
                .unwrap()
                .component_overrides
                .is_empty()
        );

        // Instance 1 (the source node) changes fill and typography, then pushes
        // its appearance to the component master.
        {
            let node = state.get_node_mut(&source).unwrap();
            node.fill_color = Some(0x00ff00);
            node.text_style = custom_text_style();
        }
        let synced = state.push_instance_to_component(&source);
        assert_eq!(synced, 3);
        assert_eq!(state.undo_depth(), 4);
        let def = state.component("comp-1").unwrap();
        assert_eq!(def.name, "Service Card");
        assert_eq!(def.label.as_ref(), "Orders");
        assert_eq!(def.fill_color, Some(0x00ff00));
        assert_eq!(def.text_style, custom_text_style());
        assert!(
            state
                .get_node(&source)
                .unwrap()
                .component_overrides
                .is_empty()
        );

        let inst2_node = state.get_node(&inst2).unwrap();
        assert_eq!(inst2_node.label.as_ref(), "Custom A");
        assert_eq!(inst2_node.fill_color, Some(0x00ff00));
        assert_eq!(inst2_node.stroke_color, Some(0x445566));
        assert_eq!(inst2_node.text_style, custom_text_style());
        assert_eq!(
            inst2_node.component_overrides,
            ComponentOverrides {
                label: true,
                ..ComponentOverrides::default()
            }
        );
        let inst3_node = state.get_node(&inst3).unwrap();
        assert_eq!(inst3_node.label.as_ref(), "Orders");
        assert_eq!(inst3_node.fill_color, Some(0xabcdef));
        assert_eq!(inst3_node.stroke_color, Some(0x445566));
        assert_eq!(inst3_node.text_style, custom_text_style());
        assert_eq!(
            inst3_node.component_overrides,
            ComponentOverrides {
                fill: true,
                ..ComponentOverrides::default()
            }
        );

        // Pushing again without any difference is a no-op.
        assert_eq!(state.push_instance_to_component(&source), 0);
        assert_eq!(state.undo_depth(), 4);

        // Undo/redo of the master push.
        assert!(state.undo());
        let reverted = state.component("comp-1").unwrap();
        assert_eq!(reverted.fill_color, Some(0x112233));
        assert_eq!(
            reverted.text_style,
            TextStyle {
                bold: true,
                ..TextStyle::default()
            }
        );
        assert_eq!(state.get_node(&inst2).unwrap().fill_color, Some(0x112233));
        assert_eq!(state.get_node(&inst2).unwrap().label.as_ref(), "Custom A");
        assert_eq!(
            state.get_node(&inst2).unwrap().component_overrides,
            ComponentOverrides {
                label: true,
                ..ComponentOverrides::default()
            }
        );
        assert!(state.get_node(&inst3).unwrap().text_style.bold);
        assert!(!state.get_node(&inst3).unwrap().text_style.italic);
        assert_eq!(state.get_node(&inst3).unwrap().fill_color, Some(0xabcdef));
        assert!(state.redo());
        assert_eq!(
            state.component("comp-1").unwrap().fill_color,
            Some(0x00ff00)
        );
        assert_eq!(state.get_node(&inst2).unwrap().label.as_ref(), "Custom A");
        assert_eq!(state.get_node(&inst2).unwrap().fill_color, Some(0x00ff00));
        assert_eq!(
            state.get_node(&inst3).unwrap().component_overrides,
            ComponentOverrides {
                fill: true,
                ..ComponentOverrides::default()
            }
        );

        // Resetting instance 2 restores master label in one undo step.
        let depth = state.undo_depth();
        assert!(state.reset_instance_overrides(&inst2));
        assert_eq!(state.undo_depth(), depth + 1);
        let reset = state.get_node(&inst2).unwrap();
        assert_eq!(reset.label.as_ref(), "Orders");
        assert_eq!(reset.fill_color, Some(0x00ff00));
        assert_eq!(reset.text_style, custom_text_style());
        assert!(reset.component_overrides.is_empty());
        assert!(!state.reset_instance_overrides(&inst2));
        assert!(state.undo());
        assert_eq!(state.get_node(&inst2).unwrap().label.as_ref(), "Custom A");
        assert_eq!(
            state.get_node(&inst2).unwrap().component_overrides,
            ComponentOverrides {
                label: true,
                ..ComponentOverrides::default()
            }
        );
        assert!(state.redo());
        assert_eq!(state.get_node(&inst2).unwrap().label.as_ref(), "Orders");

        // Size overrides are recorded on sync and reset to the master size.
        state.get_node_mut(&inst3).unwrap().width = Some(280.0);
        state.sync_component_overrides();
        assert_eq!(
            state.get_node(&inst3).unwrap().component_overrides,
            ComponentOverrides {
                fill: true,
                size: true,
                ..ComponentOverrides::default()
            }
        );
        assert!(state.reset_instance_overrides(&inst3));
        let reset = state.get_node(&inst3).unwrap();
        assert_eq!(reset.dimensions(), (200.0, 100.0));
        assert_eq!(reset.fill_color, Some(0x00ff00));
        assert_eq!(reset.label.as_ref(), "Orders");
        assert!(reset.component_overrides.is_empty());
        assert!(state.undo());
        let restored = state.get_node(&inst3).unwrap();
        assert_eq!(restored.width, Some(280.0));
        assert_eq!(restored.fill_color, Some(0xabcdef));
        assert_eq!(
            restored.component_overrides,
            ComponentOverrides {
                fill: true,
                size: true,
                ..ComponentOverrides::default()
            }
        );
        assert!(state.redo());
        assert_eq!(state.get_node(&inst3).unwrap().width, Some(200.0));
    }

    #[test]
    fn component_detach_rename_delete_and_open_document() {
        let mut state = FlowState::new(vec![sample_component_node()], vec![]);
        let source: NodeId = "source".into();
        let comp_id = state
            .create_component_from_node(&source, Some("Card"))
            .unwrap();
        let inst = state
            .instantiate_component(&comp_id, FlowPoint::new(300., 100.))
            .unwrap();
        assert!(state.set_node_label(&inst, "Special"));
        state.get_node_mut(&inst).unwrap().fill_color = Some(0xabcdef);
        state.sync_component_overrides();
        assert_eq!(
            state.get_node(&inst).unwrap().component_overrides.count(),
            2
        );

        let depth = state.undo_depth();
        assert!(state.rename_component(&comp_id, "  Renamed  "));
        assert_eq!(state.undo_depth(), depth + 1);
        assert_eq!(state.component(&comp_id).unwrap().name, "Renamed");
        assert!(!state.rename_component(&comp_id, "Renamed"));
        assert!(!state.rename_component(&comp_id, "bad\nname"));
        assert!(!state.rename_component(&comp_id, "   "));
        assert!(!state.rename_component("missing", "Nope"));
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(state.undo());
        assert_eq!(state.component(&comp_id).unwrap().name, "Card");
        assert!(state.redo());
        assert_eq!(state.component(&comp_id).unwrap().name, "Renamed");
    }

    #[test]
    fn component_detach_and_delete_restore_cleanly_through_history() {
        let mut state = FlowState::new(vec![sample_component_node()], vec![]);
        let source: NodeId = "source".into();
        let comp_id = state
            .create_component_from_node(&source, Some("Card"))
            .unwrap();
        let inst = state
            .instantiate_component(&comp_id, FlowPoint::new(300., 100.))
            .unwrap();
        assert!(state.set_node_label(&inst, "Special"));
        state.get_node_mut(&inst).unwrap().fill_color = Some(0xabcdef);
        state.sync_component_overrides();

        // Detach keeps current appearance and clears component linkage.
        let depth = state.undo_depth();
        assert!(state.detach_component_instance(&inst));
        assert_eq!(state.undo_depth(), depth + 1);
        let detached = state.get_node(&inst).unwrap();
        assert_eq!(detached.component_id, None);
        assert!(detached.component_overrides.is_empty());
        assert_eq!(detached.label.as_ref(), "Special");
        assert_eq!(detached.fill_color, Some(0xabcdef));
        assert!(!state.detach_component_instance(&inst));
        assert!(!state.reset_instance_overrides(&inst));
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(state.undo());
        assert_eq!(
            state.get_node(&inst).unwrap().component_id.as_deref(),
            Some("comp-1")
        );
        assert_eq!(
            state.get_node(&inst).unwrap().component_overrides.count(),
            2
        );
        assert!(state.redo());
        assert_eq!(state.get_node(&inst).unwrap().component_id, None);
        assert!(state.undo());

        // Delete removes the master and detaches every surviving instance.
        let depth = state.undo_depth();
        assert!(state.delete_component(&comp_id));
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(state.components.is_empty());
        assert!(state.component("comp-1").is_none());
        for id in [&source, &inst] {
            let node = state.get_node(id).unwrap();
            assert_eq!(node.component_id, None);
            assert!(node.component_overrides.is_empty());
        }
        assert_eq!(state.get_node(&inst).unwrap().label.as_ref(), "Special");
        assert_eq!(state.get_node(&inst).unwrap().fill_color, Some(0xabcdef));
        assert_eq!(state.get_node(&source).unwrap().label.as_ref(), "Orders");
        assert_eq!(state.get_node(&source).unwrap().fill_color, Some(0x112233));
        assert!(!state.delete_component("comp-1"));
        assert!(!state.rename_component("comp-1", "Gone"));
        assert_eq!(state.undo_depth(), depth + 1);

        assert!(state.undo());
        assert_eq!(state.components.len(), 1);
        assert_eq!(state.component("comp-1").unwrap().name, "Card");
        assert_eq!(
            state.get_node(&inst).unwrap().component_id.as_deref(),
            Some("comp-1")
        );
        assert_eq!(
            state.get_node(&inst).unwrap().component_overrides.count(),
            2
        );
        assert_eq!(
            state.get_node(&source).unwrap().component_id.as_deref(),
            Some("comp-1")
        );
        assert!(state.redo());
        assert!(state.components.is_empty());
        assert_eq!(state.get_node(&inst).unwrap().component_id, None);

        assert!(state.undo());
        assert_eq!(state.components.len(), 1);
        state.open_document(
            vec![FlowNode::new("fresh", 0., 0.)],
            vec![],
            Viewport::default(),
        );
        assert!(state.components.is_empty());
        assert_eq!(state.undo_depth(), 0);
        assert_eq!(state.nodes.len(), 1);
        assert_eq!(state.nodes[0].id.as_ref(), "fresh");
    }

    #[test]
    fn component_names_limits_and_guards_are_enforced() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("rich", 0., 0.).label("**Order** card\nSecond line"),
                FlowNode::new("long", 0., 0.).label("x".repeat(MAX_COMPONENT_NAME_LEN + 10)),
                FlowNode::new("empty", 0., 0.),
                FlowNode::new("fallback", 0., 0.).label("Fallback label"),
                FlowNode::new("locked-source", 0., 0.).locked(true),
                FlowNode::new("hidden-source", 0., 0.).user_hidden(true),
            ],
            vec![],
        );
        let rich = state
            .create_component_from_node(&"rich".into(), Some("   "))
            .unwrap();
        assert_eq!(state.component(&rich).unwrap().name, "Order card");
        let long = state
            .create_component_from_node(&"long".into(), None)
            .unwrap();
        assert_eq!(
            state.component(&long).unwrap().name.chars().count(),
            MAX_COMPONENT_NAME_LEN
        );
        let empty = state
            .create_component_from_node(&"empty".into(), None)
            .unwrap();
        assert_eq!(state.component(&empty).unwrap().name, "Component");
        // Invalid explicit names fall back to the node label.
        let fallback = state
            .create_component_from_node(&"fallback".into(), Some("bad\tname"))
            .unwrap();
        assert_eq!(fallback, "comp-4");
        assert_eq!(state.component(&fallback).unwrap().name, "Fallback label");

        state.set_components(vec![]);
        assert!(state.components.is_empty());
        assert!(
            state
                .create_component_from_node(&"locked-source".into(), None)
                .is_none()
        );
        assert!(
            state
                .create_component_from_node(&"hidden-source".into(), None)
                .is_none()
        );
        let mut ink = FlowNode::new("ink", 0., 0.);
        ink.stroke_points.push(FlowPoint::new(0.5, 0.5));
        state.nodes.push(ink);
        state.rebuild_lookup();
        assert!(
            state
                .create_component_from_node(&"ink".into(), None)
                .is_none()
        );

        // Component count limit.
        let template = sample_component_node();
        let mut defs: Vec<ComponentDef> = (1..=MAX_COMPONENTS)
            .map(|i| ComponentDef::from_node(format!("comp-{i}"), format!("Card {i}"), &template))
            .collect();
        assert!(defs.iter().all(ComponentDef::is_valid));
        state.set_components(defs.clone());
        assert_eq!(state.components.len(), MAX_COMPONENTS);
        assert!(
            state
                .create_component_from_node(&"empty".into(), None)
                .is_none()
        );
        defs.pop();
        state.set_components(defs);

        // Non-interactive state rejects every component authoring mutation.
        let mut locked_state = FlowState::new(vec![sample_component_node()], vec![]);
        let source: NodeId = "source".into();
        let comp = locked_state
            .create_component_from_node(&source, Some("Card"))
            .unwrap();
        let inst = locked_state
            .instantiate_component(&comp, FlowPoint::new(300., 0.))
            .unwrap();
        let depth = locked_state.undo_depth();
        locked_state.interactive = false;
        assert!(
            locked_state
                .create_component_from_node(&"fresh".into(), None)
                .is_none()
        );
        assert!(
            locked_state
                .instantiate_component(&comp, FlowPoint::new(0., 0.))
                .is_none()
        );
        assert_eq!(locked_state.push_instance_to_component(&inst), 0);
        assert!(!locked_state.reset_instance_overrides(&inst));
        assert!(!locked_state.detach_component_instance(&inst));
        assert!(!locked_state.rename_component(&comp, "Nope"));
        assert!(!locked_state.delete_component(&comp));
        assert_eq!(locked_state.undo_depth(), depth);
        assert_eq!(locked_state.components.len(), 1);
        assert_eq!(
            locked_state
                .get_node(&inst)
                .unwrap()
                .component_id
                .as_deref(),
            Some("comp-1")
        );
    }

    #[test]
    fn locked_instances_block_authoring_and_skips_master_propagation() {
        let mut state = FlowState::new(vec![sample_component_node()], vec![]);
        let source: NodeId = "source".into();
        let comp = state
            .create_component_from_node(&source, Some("Card"))
            .unwrap();
        let locked_inst = state
            .instantiate_component(&comp, FlowPoint::new(300., 0.))
            .unwrap();
        let unlocked_inst = state
            .instantiate_component(&comp, FlowPoint::new(500., 0.))
            .unwrap();
        state.get_node_mut(&locked_inst).unwrap().locked = true;

        let depth = state.undo_depth();
        assert!(
            state
                .create_component_from_node(&locked_inst, None)
                .is_none()
        );
        assert_eq!(state.push_instance_to_component(&locked_inst), 0);
        assert!(!state.reset_instance_overrides(&locked_inst));
        assert!(!state.detach_component_instance(&locked_inst));
        assert_eq!(state.undo_depth(), depth);

        // A locked node cannot seed a component in the first place.
        let mut locked_state =
            FlowState::new(vec![FlowNode::new("locked", 0., 0.).locked(true)], vec![]);
        assert!(
            locked_state
                .create_component_from_node(&"locked".into(), None)
                .is_none()
        );
        assert_eq!(locked_state.undo_depth(), 0);

        // Pushing from an unlocked instance propagates the new master to other
        // unlocked instances but leaves the locked sibling untouched.
        state.get_node_mut(&source).unwrap().fill_color = Some(0x00ff00);
        let synced = state.push_instance_to_component(&source);
        assert_eq!(synced, 2);
        assert_eq!(state.get_node(&source).unwrap().fill_color, Some(0x00ff00));
        assert_eq!(
            state.get_node(&unlocked_inst).unwrap().fill_color,
            Some(0x00ff00)
        );
        assert_eq!(
            state.get_node(&locked_inst).unwrap().fill_color,
            Some(0x112233)
        );
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(state.undo());
        assert_eq!(state.component(&comp).unwrap().fill_color, Some(0x112233));
        assert_eq!(
            state.get_node(&unlocked_inst).unwrap().fill_color,
            Some(0x112233)
        );
    }

    #[test]
    fn component_instantiation_sets_connectability_and_layering() {
        let mut boundary = FlowNode::new("frame", 0., 0.)
            .node_type("Boundary")
            .label("Frame");
        boundary.width = Some(400.);
        boundary.height = Some(300.);
        let mut text = FlowNode::new("caption", 100., 100.)
            .node_type("text")
            .label("Caption");
        text.width = Some(200.);
        text.height = Some(40.);
        let mut state = FlowState::new(
            vec![
                boundary,
                text,
                FlowNode::new("front", 500., 100.).z_index(4),
            ],
            vec![],
        );
        let frame_comp = state
            .create_component_from_node(&"frame".into(), Some("Frame"))
            .unwrap();
        let text_comp = state
            .create_component_from_node(&"caption".into(), Some("Caption"))
            .unwrap();
        let frame_instance = state
            .instantiate_component(&frame_comp, FlowPoint::new(0., 400.))
            .unwrap();
        let text_instance = state
            .instantiate_component(&text_comp, FlowPoint::new(500., 400.))
            .unwrap();
        let frame_node = state.get_node(&frame_instance).unwrap();
        assert!(!frame_node.connectable);
        assert_eq!(frame_node.z_index, -1);
        let text_node = state.get_node(&text_instance).unwrap();
        assert!(!text_node.connectable);
        assert_eq!(text_node.z_index, 5);
    }

    #[test]
    fn component_paste_preserves_or_clears_linkage_cleanly() {
        let mut state = FlowState::new(vec![sample_component_node()], vec![]);
        let source: NodeId = "source".into();
        let comp = state
            .create_component_from_node(&source, Some("Card"))
            .unwrap();
        let inst = state
            .instantiate_component(&comp, FlowPoint::new(300., 0.))
            .unwrap();
        assert!(state.set_node_label(&inst, "Custom"));
        state.get_node_mut(&inst).unwrap().selected = true;
        assert_eq!(state.copy_selected(), 1);
        assert_eq!(state.paste_clipboard(), 1);
        let pasted = state.nodes.last().unwrap();
        assert_eq!(pasted.component_id.as_deref(), Some("comp-1"));
        assert_eq!(
            pasted.component_overrides,
            ComponentOverrides {
                label: true,
                ..ComponentOverrides::default()
            }
        );
        assert_eq!(pasted.label.as_ref(), "Custom");

        state.components.clear();
        assert_eq!(state.paste_clipboard(), 1);
        let detached_paste = state.nodes.last().unwrap();
        assert_eq!(detached_paste.component_id, None);
        assert!(detached_paste.component_overrides.is_empty());
        assert_eq!(detached_paste.label.as_ref(), "Custom");
    }
}

#[cfg(test)]
mod design_system_state_tests {
    use super::*;

    fn custom_token() -> RoleToken {
        RoleToken {
            fill: 0x112233,
            stroke: 0x445566,
            font: TextFont::Hand,
            radius: Some(10),
            stroke_width: Some(3),
        }
    }

    #[test]
    fn design_system_preset_switch_uses_single_undo_step() {
        let mut state = FlowState::new(
            vec![FlowNode::new("db", 0., 0.).node_type("database")],
            vec![],
        );
        assert!(state.design_system.is_default());
        assert!(state.set_design_system_preset(DesignSystemPreset::CloudNeon));
        assert_eq!(state.design_system.preset, DesignSystemPreset::CloudNeon);
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.set_design_system_preset(DesignSystemPreset::CloudNeon));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert!(state.design_system.is_default());
        assert!(state.redo());
        assert_eq!(state.design_system.preset, DesignSystemPreset::CloudNeon);
        assert_eq!(state.redo_depth(), 0);
    }

    #[test]
    fn design_system_role_override_prunes_matches_and_resets() {
        let mut state = FlowState::new(vec![], vec![]);
        assert!(state.set_design_system_preset(DesignSystemPreset::HighContrast));
        assert!(!state.reset_design_system_overrides());
        let token = custom_token();
        assert!(state.set_design_system_role_token(SemanticRole::Service, token));
        assert_eq!(state.design_system.overrides.len(), 1);
        assert_eq!(state.design_system.token(SemanticRole::Service), token);
        assert_eq!(state.undo_depth(), 2);
        assert!(!state.set_design_system_role_token(SemanticRole::Service, token));
        assert_eq!(state.undo_depth(), 2);

        assert!(!state.set_design_system_role_token(
            SemanticRole::Service,
            RoleToken {
                fill: 0x1000000,
                ..token
            }
        ));
        assert!(!state.set_design_system_role_token(
            SemanticRole::Service,
            RoleToken {
                radius: Some(33),
                ..token
            }
        ));
        assert!(!state.set_design_system_role_token(
            SemanticRole::Service,
            RoleToken {
                stroke_width: Some(9),
                ..token
            }
        ));
        assert_eq!(state.undo_depth(), 2);

        assert!(state.set_design_system_role_token(
            SemanticRole::Service,
            DesignSystemPreset::HighContrast.token(SemanticRole::Service)
        ));
        assert!(state.design_system.overrides.is_empty());
        assert_eq!(state.undo_depth(), 3);
        assert!(state.undo());
        assert_eq!(
            state.design_system.overrides.get(&SemanticRole::Service),
            Some(&token)
        );
        assert!(state.redo());
        assert!(state.design_system.overrides.is_empty());

        assert!(state.set_design_system_role_token(SemanticRole::Queue, token));
        assert!(state.set_design_system_role_token(SemanticRole::Risk, token));
        assert_eq!(state.design_system.overrides.len(), 2);
        let depth = state.undo_depth();
        assert!(state.reset_design_system_overrides());
        assert!(state.design_system.overrides.is_empty());
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(state.undo());
        assert_eq!(state.design_system.overrides.len(), 2);
        assert!(state.redo());
        assert!(state.design_system.overrides.is_empty());
    }

    #[test]
    fn design_system_rejects_invalid_and_locked_state() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0., 0.)], vec![]);
        let invalid = DesignSystem {
            name: "bad\nname".to_string(),
            ..DesignSystem::default()
        };
        assert!(!state.set_design_system(invalid));
        assert!(state.design_system.is_default());
        assert_eq!(state.undo_depth(), 0);

        let token = custom_token();
        assert!(state.set_design_system_role_token(SemanticRole::Risk, token));
        state.interactive = false;
        assert!(!state.set_design_system(DesignSystem::from_preset(DesignSystemPreset::CloudNeon)));
        assert!(!state.set_design_system_preset(DesignSystemPreset::CloudNeon));
        assert!(!state.set_design_system_role_token(SemanticRole::Queue, custom_token()));
        assert!(!state.reset_design_system_overrides());
        assert!(!state.set_node_semantic_role(&"a".into(), Some(SemanticRole::Risk)));
        assert!(!state.set_nodes_semantic_role(&["a".into()], Some(SemanticRole::Risk)));
        assert_eq!(state.design_system.overrides.len(), 1);
        state.interactive = true;
        assert!(state.reset_design_system_overrides());
    }

    #[test]
    fn node_semantic_role_single_update_guards_ineligible_and_undoes() {
        let mut ink = FlowNode::new("ink", 200., 0.);
        ink.stroke_points = vec![FlowPoint::new(0.1, 0.2)];
        let mut hidden = FlowNode::new("hidden", 300., 0.);
        hidden.hidden = true;
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0., 0.),
                FlowNode::new("locked", 100., 0.).locked(true),
                hidden,
                ink,
            ],
            vec![],
        );
        let a: NodeId = "a".into();
        let missing: NodeId = "missing".into();
        assert!(!state.set_node_semantic_role(&missing, Some(SemanticRole::Risk)));
        assert!(!state.set_node_semantic_role(&"locked".into(), Some(SemanticRole::Risk)));
        assert!(!state.set_node_semantic_role(&"hidden".into(), Some(SemanticRole::Risk)));
        assert!(!state.set_node_semantic_role(&"ink".into(), Some(SemanticRole::Risk)));
        assert_eq!(state.undo_depth(), 0);

        assert!(state.set_node_semantic_role(&a, Some(SemanticRole::Risk)));
        assert_eq!(
            state.get_node(&a).unwrap().semantic_role,
            Some(SemanticRole::Risk)
        );
        assert_eq!(state.undo_depth(), 1);
        assert!(!state.set_node_semantic_role(&a, Some(SemanticRole::Risk)));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert_eq!(state.get_node(&a).unwrap().semantic_role, None);
        assert!(state.redo());
        assert_eq!(
            state.get_node(&a).unwrap().semantic_role,
            Some(SemanticRole::Risk)
        );

        assert!(state.set_node_semantic_role(&a, None));
        assert_eq!(state.get_node(&a).unwrap().semantic_role, None);
        assert!(state.undo());
        assert_eq!(
            state.get_node(&a).unwrap().semantic_role,
            Some(SemanticRole::Risk)
        );
    }

    #[test]
    fn nodes_semantic_role_batches_eligible_nodes_in_one_undo_step() {
        let mut ink = FlowNode::new("ink", 300., 0.);
        ink.stroke_points = vec![FlowPoint::new(0.1, 0.2)];
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0., 0.),
                FlowNode::new("b", 100., 0.),
                FlowNode::new("locked", 200., 0.).locked(true),
                ink,
            ],
            vec![],
        );
        let ids: Vec<NodeId> = vec![
            "a".into(),
            "b".into(),
            "locked".into(),
            "ink".into(),
            "missing".into(),
        ];
        assert!(state.set_nodes_semantic_role(&ids, Some(SemanticRole::Store)));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(
            state.get_node(&"a".into()).unwrap().semantic_role,
            Some(SemanticRole::Store)
        );
        assert_eq!(
            state.get_node(&"b".into()).unwrap().semantic_role,
            Some(SemanticRole::Store)
        );
        assert_eq!(
            state.get_node(&"locked".into()).unwrap().semantic_role,
            None
        );
        assert_eq!(state.get_node(&"ink".into()).unwrap().semantic_role, None);
        assert!(!state.set_nodes_semantic_role(&ids, Some(SemanticRole::Store)));
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert_eq!(state.get_node(&"a".into()).unwrap().semantic_role, None);
        assert_eq!(state.get_node(&"b".into()).unwrap().semantic_role, None);
        assert!(state.redo());
        assert!(state.set_nodes_semantic_role(&ids, None));
        assert_eq!(state.undo_depth(), 2);
        assert_eq!(state.get_node(&"a".into()).unwrap().semantic_role, None);
        assert_eq!(state.get_node(&"b".into()).unwrap().semantic_role, None);
    }

    #[test]
    fn open_document_resets_design_system_and_history() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0., 0.)], vec![]);
        assert!(state.set_design_system_preset(DesignSystemPreset::CloudNeon));
        assert!(state.set_design_system_role_token(SemanticRole::Service, custom_token()));
        assert!(!state.design_system.is_default());
        state.open_document(vec![], vec![], Viewport::default());
        assert!(state.design_system.is_default());
        assert!(state.design_system.overrides.is_empty());
        assert!(!state.can_undo());
        assert_eq!(state.undo_depth(), 0);
    }

    #[test]
    fn components_capture_instantiate_and_sync_semantic_role() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("source", 100., 100.)
                    .semantic_role(SemanticRole::Risk)
                    .size(200., 100.),
            ],
            vec![],
        );
        let source: NodeId = "source".into();
        let comp = state
            .create_component_from_node(&source, Some("Risk Card"))
            .unwrap();
        assert_eq!(
            state.component(&comp).unwrap().semantic_role,
            Some(SemanticRole::Risk)
        );
        let inst = state
            .instantiate_component(&comp, FlowPoint::new(400., 100.))
            .unwrap();
        assert_eq!(
            state.get_node(&inst).unwrap().semantic_role,
            Some(SemanticRole::Risk)
        );

        assert!(state.set_node_semantic_role(&inst, Some(SemanticRole::Store)));
        assert_eq!(state.push_instance_to_component(&inst), 2);
        assert_eq!(
            state.component(&comp).unwrap().semantic_role,
            Some(SemanticRole::Store)
        );
        assert_eq!(
            state.get_node(&source).unwrap().semantic_role,
            Some(SemanticRole::Store)
        );
        assert_eq!(
            state.get_node(&inst).unwrap().semantic_role,
            Some(SemanticRole::Store)
        );
    }
}

#[cfg(test)]
mod version_history_tests {
    use super::*;

    fn bookmark(id: &str, name: &str) -> ViewportBookmark {
        ViewportBookmark {
            id: id.to_string(),
            name: name.to_string(),
            viewport: Viewport {
                x: 1.0,
                y: 2.0,
                zoom: 1.5,
            },
        }
    }

    fn frame(id: &str, title: &str) -> PresentationFrame {
        PresentationFrame {
            id: id.to_string(),
            title: title.to_string(),
            notes: String::new(),
            viewport: Some(Viewport::default()),
            target_node: Some("a".into()),
            reveal_nodes: vec!["a".into()],
            progressive: false,
            journey_edges: vec!["e1".into()],
        }
    }

    #[test]
    fn capture_version_snapshot_sanitizes_labels_builds_canonical_content_and_caps() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 10.0, 20.0).label("Alpha"),
                FlowNode::new("b", 120.0, 20.0).label("Beta"),
            ],
            vec![FlowEdge::new("e1", "a", "b").label("link")],
        );
        state.nodes[0].selected = true;
        state.nodes[0].dragging = true;
        state.nodes[0].measured_width = Some(gpui::px(200.0));
        state.nodes[0].measured_height = Some(gpui::px(100.0));
        state.nodes[1].measured_width = Some(gpui::px(160.0));
        state.nodes[1].measured_height = Some(gpui::px(60.0));
        state.edges[0].selected = true;
        state.paper = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        };
        state.style = VisualStyle::Pencil;
        state.design_system = DesignSystem {
            name: "Named".to_string(),
            ..DesignSystem::default()
        };
        state.bookmarks.push(bookmark("bm-1", "Overview"));
        state
            .expanded_trunks
            .push("trunk::a::right::left".to_string());
        state.layout_constraints.push(LayoutConstraint::new(
            "lc-1",
            "a",
            "b",
            ConstraintKind::LeftOf,
        ));
        state.presentation_frames.push(frame("slide-1", "Intro"));
        state.components.push(ComponentDef::from_node(
            "comp-1".to_string(),
            "Card".to_string(),
            &FlowNode::new("c", 0.0, 0.0),
        ));

        let built = state.build_version_snapshot("raw-id", "Raw Label", SnapshotTrigger::Auto, 42);
        assert_eq!(built.id, "raw-id");
        assert_eq!(built.label, "Raw Label");
        assert_eq!(built.trigger, SnapshotTrigger::Auto);
        assert_eq!(built.created_at, 42);
        assert_eq!(built.paper, Some(state.paper));
        assert_eq!(built.style, VisualStyle::Pencil);
        assert_eq!(built.design_system, state.design_system);
        assert_eq!(built.bookmarks, state.bookmarks);
        assert_eq!(built.expanded_trunks, state.expanded_trunks);
        assert_eq!(built.layout_constraints, state.layout_constraints);
        assert_eq!(built.presentation_frames, state.presentation_frames);
        assert_eq!(built.components, state.components);
        let node_a = built.nodes.iter().find(|node| node.id == "a").unwrap();
        assert!(!node_a.selected && !node_a.dragging);
        assert_eq!(node_a.width, Some(200.0));
        assert_eq!(node_a.height, Some(100.0));
        assert!(node_a.measured_width.is_none());
        assert!(node_a.measured_height.is_none());
        assert!(!built.edges[0].selected);

        let mut default_state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        let default_built =
            default_state.build_version_snapshot("snap-x", "Label", SnapshotTrigger::Checkpoint, 0);
        assert!(default_built.paper.is_none());

        let first = default_state.capture_version_snapshot("   ", SnapshotTrigger::Checkpoint, 1);
        assert_eq!(first.id, "snap-1");
        assert_eq!(first.label, "Checkpoint 1");
        let second = default_state.capture_version_snapshot(
            "bad
label	",
            SnapshotTrigger::Save,
            2,
        );
        assert_eq!(second.id, "snap-2");
        assert_eq!(second.label, "badlabel");
        let long = "x".repeat(MAX_SNAPSHOT_LABEL_LEN + 20);
        let third = default_state.capture_version_snapshot(long, SnapshotTrigger::Auto, 3);
        assert_eq!(third.id, "snap-3");
        assert_eq!(third.label.chars().count(), MAX_SNAPSHOT_LABEL_LEN);
        assert!(is_valid_snapshot_label(&third.label));
        let auto = default_state.capture_version_snapshot("   \n ", SnapshotTrigger::Auto, 4);
        assert_eq!(auto.label, "Auto snapshot");
        let save = default_state.capture_version_snapshot("", SnapshotTrigger::Save, 5);
        assert_eq!(save.label, "Saved");
        assert_eq!(default_state.version_snapshots.len(), 5);
        assert!(
            default_state
                .version_snapshots
                .iter()
                .all(|snapshot| snapshot.is_valid())
        );
    }

    #[test]
    fn capture_prunes_oldest_non_checkpoint_before_checkpoints_and_caps_at_40() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        let mut created = Vec::new();
        for index in 0..MAX_VERSION_SNAPSHOTS {
            let trigger = if index == 1 {
                SnapshotTrigger::Save
            } else {
                SnapshotTrigger::Checkpoint
            };
            created.push(
                state
                    .capture_version_snapshot(format!("Snap {index}"), trigger, index as u64)
                    .id,
            );
        }
        assert_eq!(state.version_snapshots.len(), MAX_VERSION_SNAPSHOTS);
        let overflow = state.capture_version_snapshot("Overflow", SnapshotTrigger::Auto, 100);
        assert_eq!(state.version_snapshots.len(), MAX_VERSION_SNAPSHOTS);
        assert!(
            !state
                .version_snapshots
                .iter()
                .any(|snapshot| snapshot.id == created[1]),
            "oldest non-checkpoint should be pruned first"
        );
        assert!(
            state
                .version_snapshots
                .iter()
                .any(|snapshot| snapshot.id == created[0]),
            "oldest checkpoint should survive while a non-checkpoint exists"
        );
        assert_eq!(state.version_snapshots.last().unwrap().id, overflow.id);
        assert_eq!(state.version_snapshots.last().unwrap().label, "Overflow");

        let mut all_checkpoints = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        let mut ids = Vec::new();
        for index in 0..MAX_VERSION_SNAPSHOTS {
            ids.push(
                all_checkpoints
                    .capture_version_snapshot(
                        format!("Cp {index}"),
                        SnapshotTrigger::Checkpoint,
                        index as u64,
                    )
                    .id,
            );
        }
        let overflow =
            all_checkpoints.capture_version_snapshot("One more", SnapshotTrigger::Checkpoint, 999);
        assert_eq!(
            all_checkpoints.version_snapshots.len(),
            MAX_VERSION_SNAPSHOTS
        );
        assert!(
            !all_checkpoints
                .version_snapshots
                .iter()
                .any(|snapshot| snapshot.id == ids[0])
        );
        assert_eq!(
            all_checkpoints.version_snapshots.last().unwrap().id,
            overflow.id
        );
    }

    #[test]
    fn record_save_snapshot_skips_empty_and_deduplicates_last_content() {
        let mut empty = FlowState::new(vec![], vec![]);
        assert!(empty.record_save_snapshot("Saved", 1).is_none());
        assert!(empty.version_snapshots.is_empty());

        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        let first = state.record_save_snapshot("First save", 10).unwrap();
        assert_eq!(first.id, "snap-1");
        assert_eq!(first.trigger, SnapshotTrigger::Save);
        assert_eq!(state.version_snapshots.len(), 1);
        state.nodes[0].selected = true;
        state.nodes[0].dragging = true;
        assert!(state.record_save_snapshot("Ignored", 11).is_none());
        state.nodes[0].label = "Changed".into();
        let second = state.record_save_snapshot("Second save", 12).unwrap();
        assert_ne!(second.id, first.id);
        assert_eq!(state.version_snapshots.len(), 2);
        state.paper = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        };
        let third = state.record_save_snapshot("Paper", 13).unwrap();
        assert_eq!(third.paper, Some(state.paper));
        state.style = VisualStyle::Pencil;
        assert!(state.record_save_snapshot("Style", 14).is_some());
        state.design_system = DesignSystem {
            name: "Named".to_string(),
            ..DesignSystem::default()
        };
        assert!(state.record_save_snapshot("Design", 15).is_some());

        let mut checkpoint_state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        let checkpoint =
            checkpoint_state.capture_version_snapshot("CP", SnapshotTrigger::Checkpoint, 1);
        assert!(checkpoint_state.record_save_snapshot("Skip", 2).is_none());
        assert_eq!(checkpoint_state.version_snapshots.len(), 1);
        assert!(checkpoint_state.version_snapshots[0].content_matches(&checkpoint));
    }

    #[test]
    fn rename_delete_and_set_version_snapshots() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        let first = state.capture_version_snapshot("One", SnapshotTrigger::Checkpoint, 1);
        let second = state.capture_version_snapshot("Two", SnapshotTrigger::Save, 2);
        assert!(state.rename_version_snapshot(&first.id, "  Renamed  "));
        assert_eq!(state.version_snapshots[0].label, "Renamed");
        assert!(!state.rename_version_snapshot(&first.id, "Renamed"));
        assert!(!state.rename_version_snapshot("missing", "Valid"));
        assert!(!state.rename_version_snapshot(&first.id, "   "));
        assert!(!state.rename_version_snapshot(
            &first.id,
            "bad
label"
        ));
        assert!(!state.rename_version_snapshot(&first.id, &"x".repeat(MAX_SNAPSHOT_LABEL_LEN + 1)));
        assert!(state.delete_version_snapshot(&first.id));
        assert_eq!(state.version_snapshots.len(), 1);
        assert!(!state.delete_version_snapshot(&first.id));
        let replacement = vec![second];
        state.set_version_snapshots(replacement.clone());
        assert_eq!(state.version_snapshots, replacement);
    }

    #[test]
    fn diff_against_snapshot_reports_deleted_modified_added_and_style_changes() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0)
                    .label(
                        "**Alpha**
Details",
                    )
                    .node_type("service")
                    .size(160.0, 60.0),
                FlowNode::new("b", 200.0, 0.0)
                    .label("**Beta**")
                    .size(160.0, 60.0),
                FlowNode::new("c", 400.0, 0.0)
                    .label("Gamma")
                    .size(160.0, 60.0),
            ],
            vec![
                FlowEdge::new("e1", "a", "b").edge_type(EdgeType::Straight),
                FlowEdge::new("e2", "b", "c")
                    .edge_type(EdgeType::Straight)
                    .label("old"),
                FlowEdge::new("e4", "c", "b").edge_type(EdgeType::Straight),
            ],
        );
        let snapshot = state.capture_version_snapshot("Baseline", SnapshotTrigger::Checkpoint, 10);
        assert!(snapshot.is_valid());
        let clean = state.diff_snapshot(&snapshot.id).unwrap();
        assert!(!clean.has_changes());
        assert_eq!(clean.unchanged_nodes, 3);
        assert!(clean.nodes.is_empty());
        assert!(clean.edges.is_empty());
        assert!(state.diff_snapshot("missing").is_none());

        state.nodes.retain(|node| node.id != "a");
        let b = state.nodes.iter_mut().find(|node| node.id == "b").unwrap();
        b.label = "**Beta 2**".into();
        b.position.x += 50.0;
        b.semantic_role = Some(SemanticRole::Risk);
        state
            .nodes
            .push(FlowNode::new("d", 600.0, 100.0).label("Delta"));
        state.edges.retain(|edge| edge.id != "e1");
        let e2 = state.edges.iter_mut().find(|edge| edge.id == "e2").unwrap();
        e2.label = Some("new".into());
        e2.color = Some(0x123456);
        state
            .edges
            .push(FlowEdge::new("e3", "c", "d").label("Added link"));
        state.style = VisualStyle::Pencil;
        state.paper = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        };
        state.design_system = DesignSystem {
            name: "Named".to_string(),
            ..DesignSystem::default()
        };

        let diff = state.diff_against_snapshot(&snapshot);
        assert!(diff.has_changes());
        assert_eq!(diff.snapshot_id, snapshot.id);
        assert_eq!(diff.deleted_nodes, 1);
        assert_eq!(diff.modified_nodes, 1);
        assert_eq!(diff.added_nodes, 1);
        assert_eq!(diff.unchanged_nodes, 1);
        assert_eq!(diff.deleted_edges, 1);
        assert_eq!(diff.modified_edges, 1);
        assert_eq!(diff.added_edges, 1);
        assert!(diff.style_changed);
        assert!(diff.paper_changed);
        assert!(diff.design_system_changed);

        let node_order: Vec<(&str, DiffStatus)> = diff
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node.status))
            .collect();
        assert_eq!(
            node_order,
            vec![
                ("a", DiffStatus::Deleted),
                ("b", DiffStatus::Modified),
                ("d", DiffStatus::Added),
            ]
        );
        let deleted = &diff.nodes[0];
        assert_eq!(deleted.label, "Alpha");
        assert_eq!(deleted.node_type, "service");
        assert_eq!(deleted.summary, "Deleted since snapshot");
        assert_eq!(deleted.connected_edges, 1);
        let modified = &diff.nodes[1];
        assert_eq!(modified.label, "Beta 2");
        assert_eq!(modified.summary, "Renamed, Moved, Role changed");
        let added = &diff.nodes[2];
        assert_eq!(added.label, "Delta");
        assert_eq!(added.summary, "Added since snapshot");

        let edge_order: Vec<(&str, DiffStatus)> = diff
            .edges
            .iter()
            .map(|edge| (edge.id.as_str(), edge.status))
            .collect();
        assert_eq!(
            edge_order,
            vec![
                ("e1", DiffStatus::Deleted),
                ("e2", DiffStatus::Modified),
                ("e3", DiffStatus::Added),
            ]
        );
        assert_eq!(diff.edges[0].summary, "Deleted since snapshot");
        assert_eq!(diff.edges[0].label, "a → b");
        assert_eq!(diff.edges[1].summary, "Relabeled, Restyled");
        assert_eq!(diff.edges[1].source, "b");
        assert_eq!(diff.edges[1].target, "c");
        assert_eq!(diff.edges[1].label, "new");
        assert_eq!(diff.edges[2].summary, "Added since snapshot");
        assert_eq!(diff.edges[2].label, "Added link");
    }

    #[test]
    fn restore_version_snapshot_restores_document_with_single_undo_and_preserves_snapshots() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 10.0, 20.0)
                    .label("Alpha")
                    .semantic_role(SemanticRole::Service)
                    .size(160.0, 60.0),
                FlowNode::new("b", 200.0, 20.0)
                    .label("Beta")
                    .size(160.0, 60.0),
            ],
            vec![FlowEdge::new("e1", "a", "b").label("link")],
        );
        state.paper = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        };
        state.style = VisualStyle::Pencil;
        state.design_system = DesignSystem {
            name: "House".to_string(),
            ..DesignSystem::default()
        };
        state.bookmarks.push(bookmark("bm-1", "Overview"));
        state.expanded_trunks.push("trunk::x".to_string());
        state.layout_constraints.push(LayoutConstraint::new(
            "lc-1",
            "a",
            "b",
            ConstraintKind::LeftOf,
        ));
        state.presentation_frames.push(frame("slide-1", "Intro"));
        state.components.push(ComponentDef::from_node(
            "comp-1".to_string(),
            "Card".to_string(),
            &FlowNode::new("c", 0.0, 0.0),
        ));
        let original =
            state.capture_version_snapshot("Checkpoint", SnapshotTrigger::Checkpoint, 100);
        assert!(original.is_valid());

        let mut invalid = original.clone();
        invalid.id = "bad id".to_string();
        assert!(!state.apply_raw_snapshot(&invalid));
        assert_eq!(state.undo_depth(), 0);

        state.set_version_diff(VersionDiffOverlay {
            active: true,
            snapshot_id: Some(original.id.clone()),
            ..VersionDiffOverlay::default()
        });
        state.nodes.retain(|node| node.id != "a");
        state.nodes[0].label = "Beta changed".into();
        state
            .nodes
            .push(FlowNode::new("c-live", 500.0, 0.0).label("Live only"));
        state.edges[0].label = Some("changed".into());
        state.paper = Paper::default();
        state.style = VisualStyle::Clean;
        state.design_system = DesignSystem::default();
        state.bookmarks.clear();
        state.expanded_trunks.clear();
        state.layout_constraints.clear();
        state.presentation_frames.clear();
        state.components.clear();

        assert!(state.restore_version_snapshot(&original.id));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.version_diff, VersionDiffOverlay::default());
        assert_eq!(
            state.paper,
            Paper {
                pattern: PaperPattern::Dots,
                tone: PaperTone::Warm
            }
        );
        assert_eq!(state.style, VisualStyle::Pencil);
        assert_eq!(state.design_system.name, "House");
        assert_eq!(state.bookmarks.len(), 1);
        assert_eq!(state.expanded_trunks, vec!["trunk::x".to_string()]);
        assert_eq!(state.layout_constraints.len(), 1);
        assert_eq!(state.presentation_frames.len(), 1);
        assert_eq!(state.components.len(), 1);
        assert_eq!(state.nodes.len(), 2);
        assert_eq!(state.edges.len(), 1);
        let current = state.build_version_snapshot("", "", SnapshotTrigger::Checkpoint, 0);
        assert!(current.content_matches(&original));
        assert!(!state.restore_version_snapshot(&original.id));
        assert!(!state.restore_version_snapshot("missing"));
        assert_eq!(state.undo_depth(), 1);

        assert!(state.undo());
        assert_eq!(state.nodes.len(), 2);
        assert!(state.nodes.iter().any(|node| node.id == "c-live"));
        assert_eq!(
            state
                .nodes
                .iter()
                .find(|node| node.id == "b")
                .unwrap()
                .label,
            "Beta changed"
        );
        assert_eq!(state.edges[0].label.as_deref(), Some("changed"));
        assert!(
            state
                .version_snapshots
                .iter()
                .any(|snapshot| snapshot.id == original.id)
        );
        assert_eq!(state.version_diff, VersionDiffOverlay::default());

        assert!(state.redo());
        let current = state.build_version_snapshot("", "", SnapshotTrigger::Checkpoint, 0);
        assert!(current.content_matches(&original));
        assert!(
            state
                .version_snapshots
                .iter()
                .any(|snapshot| snapshot.id == original.id)
        );

        let extra = state.capture_version_snapshot("Extra", SnapshotTrigger::Save, 101);
        assert!(
            state
                .version_snapshots
                .iter()
                .any(|snapshot| snapshot.id == extra.id)
        );
        state.set_version_diff(VersionDiffOverlay {
            active: true,
            snapshot_id: Some(extra.id.clone()),
            ..VersionDiffOverlay::default()
        });
        state.open_document(
            vec![FlowNode::new("x", 0.0, 0.0)],
            vec![],
            Viewport::default(),
        );
        assert!(state.version_snapshots.is_empty());
        assert_eq!(state.version_diff, VersionDiffOverlay::default());
        assert_eq!(state.undo_depth(), 0);
    }

    #[test]
    fn recover_deleted_node_restores_edges_parents_components_and_undoes_once() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("frame", 0.0, 0.0)
                    .node_type("Boundary")
                    .z_index(-1),
                FlowNode::new("keepframe", 0.0, 400.0)
                    .node_type("Boundary")
                    .z_index(-1),
                FlowNode::new("a", 100.0, 100.0)
                    .label("Alpha")
                    .parent("frame")
                    .handles(vec![HandleDef::source(HandlePosition::Right).id("out")])
                    .size(160.0, 60.0),
                FlowNode::new("b", 400.0, 100.0)
                    .label("Beta")
                    .handles(vec![HandleDef::target(HandlePosition::Left).id("in")])
                    .size(160.0, 60.0),
                FlowNode::new("child", 700.0, 100.0)
                    .label("Child")
                    .parent("keepframe"),
                FlowNode::new("gone", 700.0, 300.0).label("Gone"),
                FlowNode::new("u", 900.0, 100.0)
                    .label("Unresolved")
                    .component_id("missing-comp"),
            ],
            vec![
                FlowEdge::new("e1", "a", "b")
                    .source_handle("out")
                    .target_handle("in"),
                FlowEdge::new("e2", "b", "a").target_handle("out"),
                FlowEdge::new("e3", "a", "gone").source_handle("out"),
            ],
        );
        let component = state
            .create_component_from_node(&"a".into(), Some("Alpha Card"))
            .unwrap();
        assert_eq!(component, "comp-1");
        let snapshot = state.capture_version_snapshot("Before", SnapshotTrigger::Checkpoint, 1);
        assert!(snapshot.is_valid());
        assert_eq!(state.components.len(), 1);
        let baseline = state.undo_depth();

        state
            .nodes
            .retain(|node| !matches!(node.id.as_str(), "frame" | "a" | "gone" | "u" | "child"));
        state.edges.retain(|edge| edge.id == "e2");
        state.components.clear();
        state.nodes[0].selected = true;
        state.set_version_diff(VersionDiffOverlay {
            active: true,
            snapshot_id: Some(snapshot.id.clone()),
            ..VersionDiffOverlay::default()
        });

        let outcome = state
            .recover_node_from_snapshot(&snapshot.id, &"a".into())
            .expect("deleted node should recover");
        assert_eq!(outcome.recovered_nodes, vec![NodeId::from("a")]);
        assert_eq!(outcome.recovered_edges, vec![EdgeId::from("e1")]);
        assert_eq!(state.version_diff, VersionDiffOverlay::default());
        assert_eq!(state.components.len(), 1);
        assert!(state.components[0].is_valid());
        assert_eq!(state.components[0].id, "comp-1");
        let recovered_a = state.get_node(&"a".into()).unwrap();
        assert_eq!(recovered_a.label, "Alpha");
        assert!(recovered_a.selected);
        assert!(!recovered_a.dragging);
        assert!(!recovered_a.hidden);
        assert_eq!(
            recovered_a.parent_id, None,
            "missing boundary parent cleared"
        );
        assert_eq!(recovered_a.component_id.as_deref(), Some("comp-1"));
        assert!(!state.get_node(&"b".into()).unwrap().selected);
        assert!(state.edges.iter().any(|edge| edge.id == "e2"));
        let e1 = state.edges.iter().find(|edge| edge.id == "e1").unwrap();
        assert!(!e1.selected);
        assert_eq!(e1.source_handle.as_deref(), Some("out"));
        assert_eq!(e1.target_handle.as_deref(), Some("in"));
        assert!(!state.edges.iter().any(|edge| edge.id == "e3"));
        assert_eq!(state.edges.len(), 2);
        assert_eq!(state.undo_depth(), baseline + 1);

        assert!(state.undo());
        assert!(state.get_node(&"a".into()).is_none());
        assert!(state.components.is_empty());
        assert!(!state.edges.iter().any(|edge| edge.id == "e1"));
        assert!(state.edges.iter().any(|edge| edge.id == "e2"));
        assert_eq!(state.undo_depth(), baseline);
        assert!(state.version_snapshots.iter().any(|s| s.id == snapshot.id));

        let child = state
            .recover_node_from_snapshot(&snapshot.id, &"child".into())
            .expect("child should recover");
        assert_eq!(child.recovered_nodes, vec![NodeId::from("child")]);
        let recovered_child = state.get_node(&"child".into()).unwrap();
        assert_eq!(recovered_child.parent_id.as_deref(), Some("keepframe"));
        assert!(recovered_child.selected);
        assert!(state.undo());

        let unresolved = state
            .recover_node_from_snapshot(&snapshot.id, &"u".into())
            .expect("unresolved component node should still recover");
        assert_eq!(unresolved.recovered_nodes, vec![NodeId::from("u")]);
        let recovered_u = state.get_node(&"u".into()).unwrap();
        assert_eq!(recovered_u.component_id, None);
        assert!(recovered_u.component_overrides.is_empty());
        assert!(state.undo());

        let boundary = state
            .recover_node_from_snapshot(&snapshot.id, &"frame".into())
            .expect("boundary should recover");
        assert_eq!(boundary.recovered_nodes, vec![NodeId::from("frame")]);
        let recovered_frame = state.get_node(&"frame".into()).unwrap();
        assert_eq!(recovered_frame.z_index, -1);
        assert_eq!(recovered_frame.parent_id, None);
    }

    #[test]
    fn recover_modified_node_reverts_only_that_node_and_undoes_once() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 10.0, 10.0)
                    .label("Alpha")
                    .fill_color(0x112233)
                    .handles(vec![HandleDef::source(HandlePosition::Right).id("out")])
                    .size(160.0, 60.0),
                FlowNode::new("b", 300.0, 10.0).label("Beta"),
            ],
            vec![FlowEdge::new("e1", "a", "b").source_handle("out")],
        );
        let snapshot = state.capture_version_snapshot("Baseline", SnapshotTrigger::Checkpoint, 1);
        assert!(snapshot.is_valid());
        let baseline = state.undo_depth();

        {
            let a = state.nodes.iter_mut().find(|node| node.id == "a").unwrap();
            a.label = "Alpha changed".into();
            a.position = FlowPoint::new(90.0, 120.0);
            a.fill_color = Some(0xabcdef);
            a.handles = vec![HandleDef::source(HandlePosition::Top).id("other")];
        }
        state.edges[0].source_handle = Some("missing".into());
        {
            let b = state.nodes.iter_mut().find(|node| node.id == "b").unwrap();
            b.label = "Beta live edit".into();
            b.position = FlowPoint::new(555.0, 66.0);
        }
        state
            .nodes
            .push(FlowNode::new("c", 800.0, 10.0).label("Live only"));
        state.set_version_diff(VersionDiffOverlay::from_diff(
            &state.diff_against_snapshot(&snapshot),
        ));
        assert!(state.version_diff.active);

        let outcome = state
            .recover_node_from_snapshot(&snapshot.id, &"a".into())
            .expect("modified node should recover");
        assert_eq!(outcome.recovered_nodes, vec![NodeId::from("a")]);
        assert!(outcome.recovered_edges.is_empty());
        assert_eq!(state.version_diff, VersionDiffOverlay::default());
        let a = state.get_node(&"a".into()).unwrap();
        assert_eq!(a.label, "Alpha");
        assert_eq!(a.position, FlowPoint::new(10.0, 10.0));
        assert_eq!(a.fill_color, Some(0x112233));
        assert!(a.selected);
        assert!(!a.dragging);
        assert!(!a.hidden);
        assert_eq!(a.handles, snapshot.nodes[0].handles);
        let b = state.get_node(&"b".into()).unwrap();
        assert_eq!(b.label, "Beta live edit");
        assert_eq!(b.position, FlowPoint::new(555.0, 66.0));
        assert!(state.get_node(&"c".into()).is_some());
        assert_eq!(state.edges.len(), 1);
        assert_eq!(state.edges[0].source_handle, None);
        assert!(!state.edges[0].selected);
        assert_eq!(state.undo_depth(), baseline + 1);

        assert!(state.undo());
        let a = state.get_node(&"a".into()).unwrap();
        assert_eq!(a.label, "Alpha changed");
        assert_eq!(a.fill_color, Some(0xabcdef));
        assert_eq!(state.edges[0].source_handle.as_deref(), Some("missing"));
        assert_eq!(state.get_node(&"b".into()).unwrap().label, "Beta live edit");
        assert!(state.get_node(&"c".into()).is_some());
    }

    #[test]
    fn recover_deleted_edge_restores_missing_endpoint_sanitizes_handles_and_undoes_once() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0)
                    .label("Alpha")
                    .handles(vec![HandleDef::source(HandlePosition::Right).id("out")])
                    .size(160.0, 60.0),
                FlowNode::new("b", 300.0, 0.0)
                    .label("Beta")
                    .handles(vec![HandleDef::target(HandlePosition::Left).id("in")])
                    .size(160.0, 60.0),
            ],
            vec![
                FlowEdge::new("e1", "a", "b")
                    .source_handle("out")
                    .target_handle("in")
                    .label("link"),
            ],
        );
        let snapshot = state.capture_version_snapshot("Before", SnapshotTrigger::Checkpoint, 1);
        assert!(snapshot.is_valid());
        let baseline = state.undo_depth();

        state.edges.clear();
        state.nodes.retain(|node| node.id != "a");
        let b = state.nodes.iter_mut().find(|node| node.id == "b").unwrap();
        b.handles = vec![HandleDef::target(HandlePosition::Top).id("renamed")];
        b.label = "Beta live edit".into();
        state.set_version_diff(VersionDiffOverlay {
            active: true,
            snapshot_id: Some(snapshot.id.clone()),
            ..VersionDiffOverlay::default()
        });

        let outcome = state
            .recover_edge_from_snapshot(&snapshot.id, &"e1".into())
            .expect("deleted edge should recover");
        assert_eq!(outcome.recovered_edges, vec![EdgeId::from("e1")]);
        assert_eq!(outcome.recovered_nodes, vec![NodeId::from("a")]);
        assert_eq!(state.version_diff, VersionDiffOverlay::default());
        let recovered_a = state.get_node(&"a".into()).unwrap();
        assert_eq!(recovered_a.label, "Alpha");
        assert!(!recovered_a.selected);
        assert!(!recovered_a.dragging);
        assert!(!recovered_a.hidden);
        assert_eq!(state.edges.len(), 1);
        let edge = &state.edges[0];
        assert_eq!(edge.id, "e1");
        assert!(edge.selected);
        assert_eq!(edge.source_handle.as_deref(), Some("out"));
        assert_eq!(edge.target_handle, None);
        assert_eq!(edge.label.as_deref(), Some("link"));
        let b = state.get_node(&"b".into()).unwrap();
        assert_eq!(b.label, "Beta live edit");
        assert_eq!(b.handles.len(), 1);
        assert!(!b.selected);
        assert_eq!(state.undo_depth(), baseline + 1);

        assert!(state.undo());
        assert!(state.edges.is_empty());
        assert!(state.get_node(&"a".into()).is_none());
        assert_eq!(state.get_node(&"b".into()).unwrap().label, "Beta live edit");
        assert!(state.redo());
        assert_eq!(state.edges.len(), 1);
        assert!(state.get_node(&"a".into()).is_some());
        assert!(state.edges[0].selected);
    }

    #[test]
    fn non_interactive_state_rejects_restore_apply_and_recover() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).label("Alpha"),
                FlowNode::new("b", 200.0, 0.0).label("Beta"),
            ],
            vec![FlowEdge::new("e1", "a", "b")],
        );
        let snapshot = state.capture_version_snapshot("Before", SnapshotTrigger::Checkpoint, 1);
        assert!(snapshot.is_valid());
        state.interactive = false;
        state.nodes[0].label = "Changed".into();
        let depth = state.undo_depth();
        assert!(!state.apply_raw_snapshot(&snapshot));
        assert!(!state.restore_version_snapshot(&snapshot.id));
        assert!(
            state
                .recover_node_from_snapshot(&snapshot.id, &"b".into())
                .is_none()
        );
        assert!(
            state
                .recover_node_from_snapshot(&snapshot.id, &"missing".into())
                .is_none()
        );
        assert!(
            state
                .recover_edge_from_snapshot(&snapshot.id, &"e1".into())
                .is_none()
        );
        assert_eq!(state.undo_depth(), depth);
        assert_eq!(state.nodes[0].label, "Changed");
        assert_eq!(state.nodes.len(), 2);
        assert_eq!(state.edges.len(), 1);
    }
}

#[cfg(test)]
mod radial_action_state_tests {
    use super::*;

    #[test]
    fn duplicate_selected_clones_nodes_edges_constraints_and_preserves_clipboard() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 10.0, 20.0).label("A"),
                FlowNode::new("b", 210.0, 20.0).label("B"),
                FlowNode::new("c", 410.0, 20.0).label("C"),
            ],
            vec![
                FlowEdge::new("e1", "a", "b").waypoints(vec![FlowPoint::new(100.0, 50.0)]),
                FlowEdge::new("e2", "a", "c"),
            ],
        );
        state.layout_constraints.push(LayoutConstraint::new(
            "lc-1",
            "a",
            "b",
            ConstraintKind::RightOf,
        ));

        // Put an unrelated node in the clipboard and verify duplication leaves it alone.
        state.nodes[2].selected = true;
        assert_eq!(state.copy_selected(), 1);
        let clipboard_nodes = state.clipboard_nodes.clone();
        let clipboard_edges = state.clipboard_edges.clone();
        let paste_count = state.paste_count;
        assert_eq!(clipboard_nodes.len(), 1);
        assert_eq!(clipboard_nodes[0].id.as_str(), "c");

        for node in &mut state.nodes {
            node.selected = node.id == "a" || node.id == "b";
        }
        let undo_before = state.undo_depth();

        let duplicated = state.duplicate_selected();
        assert_eq!(
            duplicated,
            vec![NodeId::from("a-copy-1"), NodeId::from("b-copy-1")]
        );
        assert_eq!(state.undo_depth(), undo_before + 1);
        assert_eq!(state.nodes.len(), 5);
        assert_eq!(state.edges.len(), 3);
        assert_eq!(state.layout_constraints.len(), 2);

        // Clipboard state is untouched.
        assert_eq!(state.clipboard_nodes, clipboard_nodes);
        assert_eq!(state.clipboard_edges, clipboard_edges);
        assert_eq!(state.paste_count, paste_count);

        // Originals are deselected; clones are selected and offset by (+36, +36).
        let a = state.get_node(&NodeId::from("a")).unwrap();
        let b = state.get_node(&NodeId::from("b")).unwrap();
        let c = state.get_node(&NodeId::from("c")).unwrap();
        assert!(!a.selected);
        assert!(!b.selected);
        assert!(!c.selected);
        let a_copy = state.get_node(&NodeId::from("a-copy-1")).unwrap();
        let b_copy = state.get_node(&NodeId::from("b-copy-1")).unwrap();
        assert!(a_copy.selected);
        assert!(b_copy.selected);
        assert_eq!(a_copy.label.as_ref(), "A");
        assert_eq!(b_copy.label.as_ref(), "B");
        assert_eq!(a_copy.position, FlowPoint::new(46.0, 56.0));
        assert_eq!(b_copy.position, FlowPoint::new(246.0, 56.0));

        // Only the internal edge is cloned, remapped, and waypoint-offset.
        let cloned_edge = state
            .edges
            .iter()
            .find(|edge| edge.id.as_str() != "e1" && edge.id.as_str() != "e2")
            .expect("internal edge should be cloned");
        assert_ne!(cloned_edge.id.as_str(), "e1");
        assert_eq!(cloned_edge.source.as_str(), "a-copy-1");
        assert_eq!(cloned_edge.target.as_str(), "b-copy-1");
        assert_eq!(cloned_edge.waypoints, vec![FlowPoint::new(136.0, 86.0)]);
        // External edge a -> c is not duplicated.
        assert!(
            !state
                .edges
                .iter()
                .any(|edge| edge.source.as_str() == "a-copy-1" && edge.target.as_str() == "c")
        );

        // Internal layout constraint is remapped with a fresh unique id.
        let cloned_constraint = state
            .layout_constraints
            .iter()
            .find(|constraint| constraint.id.as_str() != "lc-1")
            .expect("internal constraint should be cloned");
        assert_ne!(cloned_constraint.id.as_str(), "lc-1");
        assert_eq!(cloned_constraint.subject.as_str(), "a-copy-1");
        assert_eq!(cloned_constraint.anchor.as_str(), "b-copy-1");
        assert_eq!(cloned_constraint.kind, ConstraintKind::RightOf);

        // Single undo removes clones and restores original selection.
        assert!(state.undo());
        assert_eq!(state.undo_depth(), undo_before);
        assert_eq!(state.nodes.len(), 3);
        assert_eq!(state.edges.len(), 2);
        assert_eq!(state.layout_constraints.len(), 1);
        assert!(state.get_node(&NodeId::from("a-copy-1")).is_none());
        assert!(state.get_node(&NodeId::from("a")).unwrap().selected);
        assert!(state.get_node(&NodeId::from("b")).unwrap().selected);
        assert!(!state.get_node(&NodeId::from("c")).unwrap().selected);

        // Single redo restores all clones.
        assert!(state.redo());
        assert_eq!(state.nodes.len(), 5);
        assert_eq!(state.edges.len(), 3);
        assert_eq!(state.layout_constraints.len(), 2);
        assert!(state.get_node(&NodeId::from("a-copy-1")).unwrap().selected);
        assert!(state.get_node(&NodeId::from("b-copy-1")).unwrap().selected);

        // A second duplicate skips already-taken copy ids and allocates fresh ones.
        for node in &mut state.nodes {
            node.selected = node.id == "a" || node.id == "b";
        }
        let again = state.duplicate_selected();
        assert_eq!(
            again,
            vec![NodeId::from("a-copy-2"), NodeId::from("b-copy-2")]
        );
        assert_eq!(state.nodes.len(), 7);
        assert_eq!(state.edges.len(), 4);
    }

    #[test]
    fn duplicate_selected_skips_locked_hidden_and_non_interactive_nodes() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0),
                FlowNode::new("b", 100.0, 0.0),
                FlowNode::new("c", 200.0, 0.0),
                FlowNode::new("d", 300.0, 0.0),
            ],
            vec![FlowEdge::new("ab", "a", "b")],
        );
        state.nodes[0].selected = true;
        state.nodes[1].selected = true;
        state.nodes[1].locked = true;
        state.nodes[2].selected = true;
        state.nodes[2].hidden = true;
        state.nodes[3].selected = false;

        let duplicated = state.duplicate_selected();
        assert_eq!(duplicated, vec![NodeId::from("a-copy-1")]);
        assert_eq!(state.nodes.len(), 5);
        // Edge a -> b has a locked endpoint that was skipped, so it is not duplicated.
        assert_eq!(state.edges.len(), 1);
        assert!(state.get_node(&NodeId::from("b-copy-1")).is_none());
        assert!(state.get_node(&NodeId::from("c-copy-1")).is_none());

        let undo_before = state.undo_depth();
        state.interactive = false;
        assert!(state.duplicate_selected().is_empty());
        assert_eq!(state.undo_depth(), undo_before);
        assert_eq!(state.nodes.len(), 5);

        state.interactive = true;
        for node in &mut state.nodes {
            node.selected = false;
        }
        assert!(state.duplicate_selected().is_empty());
        assert_eq!(state.undo_depth(), undo_before);
    }

    #[test]
    fn duplicate_selected_expands_hidden_descendants_of_collapsed_boundaries() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("box", 0.0, 0.0)
                    .label("Box")
                    .node_type("Boundary"),
                FlowNode::new("child1", 10.0, 20.0).label("Child 1"),
                FlowNode::new("child2", 30.0, 40.0).label("Child 2"),
                FlowNode::new("locked_child", 50.0, 60.0).label("Locked"),
            ],
            vec![FlowEdge::new("inner", "child1", "child2")],
        );
        state.nodes[0].collapsed = true;
        state.nodes[1].parent_id = Some(NodeId::from("box"));
        state.nodes[2].parent_id = Some(NodeId::from("child1"));
        state.nodes[3].parent_id = Some(NodeId::from("box"));
        state.nodes[3].locked = true;
        state.nodes[0].selected = true;
        state.sync_boundary_collapse();
        assert!(state.nodes[1].hidden);
        assert!(state.nodes[2].hidden);
        assert!(state.nodes[3].hidden);

        let duplicated = state.duplicate_selected();
        assert_eq!(
            duplicated,
            vec![
                NodeId::from("box-copy-1"),
                NodeId::from("child1-copy-1"),
                NodeId::from("child2-copy-1"),
            ]
        );
        assert_eq!(state.nodes.len(), 7);
        assert!(
            state
                .get_node(&NodeId::from("locked_child-copy-1"))
                .is_none()
        );
        assert_eq!(state.edges.len(), 2);

        let box_copy = state.get_node(&NodeId::from("box-copy-1")).unwrap();
        assert!(box_copy.collapsed);
        assert!(box_copy.selected);
        assert_eq!(box_copy.position, FlowPoint::new(36.0, 36.0));
        let child1_copy = state.get_node(&NodeId::from("child1-copy-1")).unwrap();
        assert_eq!(
            child1_copy.parent_id.as_ref().map(|id| id.as_str()),
            Some("box-copy-1")
        );
        assert!(child1_copy.hidden);
        assert!(!child1_copy.selected);
        assert_eq!(child1_copy.position, FlowPoint::new(46.0, 56.0));
        let child2_copy = state.get_node(&NodeId::from("child2-copy-1")).unwrap();
        assert_eq!(
            child2_copy.parent_id.as_ref().map(|id| id.as_str()),
            Some("child1-copy-1")
        );
        assert!(child2_copy.hidden);
        assert!(!child2_copy.selected);
        assert_eq!(child2_copy.position, FlowPoint::new(66.0, 76.0));

        let cloned_edge = state
            .edges
            .iter()
            .find(|edge| edge.id.as_str() != "inner")
            .expect("internal edge should be duplicated");
        assert_eq!(cloned_edge.source.as_str(), "child1-copy-1");
        assert_eq!(cloned_edge.target.as_str(), "child2-copy-1");

        // Duplicating deselects the original collapsed boundary.
        assert!(!state.get_node(&NodeId::from("box")).unwrap().selected);

        assert!(state.undo());
        assert_eq!(state.nodes.len(), 4);
        assert_eq!(state.edges.len(), 1);
        assert!(state.get_node(&NodeId::from("box")).unwrap().selected);
        assert!(state.redo());
        assert_eq!(state.nodes.len(), 7);
        assert!(
            state
                .get_node(&NodeId::from("box-copy-1"))
                .unwrap()
                .selected
        );
    }

    #[test]
    fn set_edge_type_and_toggle_dashed_are_single_step_and_guarded() {
        let mut state = FlowState::new(
            vec![FlowNode::new("a", 0.0, 0.0), FlowNode::new("b", 200.0, 0.0)],
            vec![FlowEdge::new("e", "a", "b").waypoints(vec![FlowPoint::new(100.0, 40.0)])],
        );
        let edge_id = EdgeId::from("e");
        let original_type = state.edges[0].edge_type;
        let waypoints = state.edges[0].waypoints.clone();

        assert!(state.set_edge_type_for(&edge_id, EdgeType::Straight));
        assert_eq!(state.edges[0].edge_type, EdgeType::Straight);
        assert_eq!(state.edges[0].waypoints, waypoints);
        assert_eq!(state.undo_depth(), 1);

        // Same type is a no-op without pushing undo.
        assert!(!state.set_edge_type_for(&edge_id, EdgeType::Straight));
        assert_eq!(state.undo_depth(), 1);
        // Missing edge is rejected.
        assert!(
            !state.set_edge_type_for(&EdgeId::from("missing"), EdgeType::Step { offset: 12.0 })
        );
        assert_eq!(state.undo_depth(), 1);

        // Changing again records exactly one more undo step and preserves waypoints.
        assert!(state.set_edge_type_for(&edge_id, EdgeType::Step { offset: 12.0 }));
        assert_eq!(state.edges[0].edge_type, EdgeType::Step { offset: 12.0 });
        assert_eq!(state.edges[0].waypoints, waypoints);
        assert_eq!(state.undo_depth(), 2);

        assert!(state.undo());
        assert_eq!(state.edges[0].edge_type, EdgeType::Straight);
        assert_eq!(state.edges[0].waypoints, waypoints);
        assert!(state.undo());
        assert_eq!(state.edges[0].edge_type, original_type);
        assert!(state.redo());
        assert_eq!(state.edges[0].edge_type, EdgeType::Straight);
        assert!(state.redo());
        assert_eq!(state.edges[0].edge_type, EdgeType::Step { offset: 12.0 });

        // Toggle dashed (currently false) in one undo step.
        let depth = state.undo_depth();
        assert!(!state.toggle_edge_dashed(&EdgeId::from("missing")));
        assert_eq!(state.undo_depth(), depth);
        assert!(state.toggle_edge_dashed(&edge_id));
        assert!(state.edges[0].dashed);
        assert_eq!(state.undo_depth(), depth + 1);
        assert!(state.undo());
        assert!(!state.edges[0].dashed);
        assert!(state.redo());
        assert!(state.edges[0].dashed);
        assert!(state.toggle_edge_dashed(&edge_id));
        assert!(!state.edges[0].dashed);
        assert_eq!(state.undo_depth(), depth + 2);

        // Non-interactive states reject both actions without touching history.
        let depth = state.undo_depth();
        state.interactive = false;
        assert!(!state.set_edge_type_for(&edge_id, EdgeType::SimpleBezier));
        assert!(!state.toggle_edge_dashed(&edge_id));
        assert_eq!(state.edges[0].edge_type, EdgeType::Step { offset: 12.0 });
        assert!(!state.edges[0].dashed);
        assert_eq!(state.undo_depth(), depth);
    }

    #[test]
    fn reverse_edge_swaps_endpoints_cardinalities_waypoints_and_labels() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).handles(vec![
                    HandleDef::source(HandlePosition::Right).id("out"),
                    HandleDef::target(HandlePosition::Left).id("out"),
                ]),
                FlowNode::new("b", 200.0, 0.0).handles(vec![
                    HandleDef::target(HandlePosition::Left).id("in"),
                    HandleDef::source(HandlePosition::Right).id("in"),
                ]),
            ],
            vec![
                FlowEdge::new("e", "a", "b")
                    .source_handle("out")
                    .target_handle("in")
                    .source_cardinality("1")
                    .target_cardinality("0..*")
                    .waypoints(vec![
                        FlowPoint::new(50.0, 10.0),
                        FlowPoint::new(100.0, 20.0),
                    ])
                    .label_placement(EdgeLabelPlacement {
                        t: 0.2,
                        offset_x: 4.0,
                        offset_y: -3.0,
                    })
                    .extra_labels(vec![
                        EdgeLabel::new("x", "X", 0.3),
                        EdgeLabel::new("y", "Y", 0.7),
                    ]),
            ],
        );
        let edge_id = EdgeId::from("e");

        assert!(state.reverse_edge(&edge_id));
        assert_eq!(state.undo_depth(), 1);
        let edge = &state.edges[0];
        assert_eq!(edge.source.as_str(), "b");
        assert_eq!(edge.target.as_str(), "a");
        assert_eq!(edge.source_handle.as_deref(), Some("in"));
        assert_eq!(edge.target_handle.as_deref(), Some("out"));
        assert_eq!(edge.source_cardinality.as_deref(), Some("0..*"));
        assert_eq!(edge.target_cardinality.as_deref(), Some("1"));
        assert_eq!(
            edge.waypoints,
            vec![FlowPoint::new(100.0, 20.0), FlowPoint::new(50.0, 10.0)]
        );
        let placement = edge.label_placement.unwrap();
        assert!((placement.t - 0.8).abs() < 1e-5);
        assert_eq!(placement.offset_x, 4.0);
        assert_eq!(placement.offset_y, -3.0);
        assert!((edge.extra_labels[0].t - 0.7).abs() < 1e-5);
        assert!((edge.extra_labels[1].t - 0.3).abs() < 1e-5);

        // Single undo restores every field.
        assert!(state.undo());
        let edge = &state.edges[0];
        assert_eq!(edge.source.as_str(), "a");
        assert_eq!(edge.target.as_str(), "b");
        assert_eq!(edge.source_handle.as_deref(), Some("out"));
        assert_eq!(edge.target_handle.as_deref(), Some("in"));
        assert_eq!(edge.source_cardinality.as_deref(), Some("1"));
        assert_eq!(edge.target_cardinality.as_deref(), Some("0..*"));
        assert_eq!(
            edge.waypoints,
            vec![FlowPoint::new(50.0, 10.0), FlowPoint::new(100.0, 20.0)]
        );
        let placement = edge.label_placement.unwrap();
        assert!((placement.t - 0.2).abs() < 1e-5);
        assert!((edge.extra_labels[0].t - 0.3).abs() < 1e-5);
        assert!((edge.extra_labels[1].t - 0.7).abs() < 1e-5);

        assert!(state.redo());
        let edge = &state.edges[0];
        assert_eq!(edge.source.as_str(), "b");
        assert_eq!(edge.target.as_str(), "a");
        assert_eq!(edge.source_handle.as_deref(), Some("in"));
        assert_eq!(edge.target_handle.as_deref(), Some("out"));

        // Missing edge and non-interactive state are rejected.
        let depth = state.undo_depth();
        assert!(!state.reverse_edge(&EdgeId::from("missing")));
        assert_eq!(state.undo_depth(), depth);
        state.interactive = false;
        assert!(!state.reverse_edge(&edge_id));
        assert_eq!(state.undo_depth(), depth);
    }

    #[test]
    fn reverse_edge_clears_incompatible_handle_references() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0)
                    .handles(vec![HandleDef::source(HandlePosition::Right).id("out")]),
                FlowNode::new("b", 200.0, 0.0)
                    .handles(vec![HandleDef::target(HandlePosition::Left).id("in")]),
            ],
            vec![
                FlowEdge::new("e", "a", "b")
                    .source_handle("out")
                    .target_handle("in"),
            ],
        );
        assert!(state.reverse_edge(&EdgeId::from("e")));
        let edge = &state.edges[0];
        assert_eq!(edge.source.as_str(), "b");
        assert_eq!(edge.target.as_str(), "a");
        // b's "in" handle is a Target handle and cannot serve as a source handle;
        // a's "out" handle is a Source handle and cannot serve as a target handle.
        assert_eq!(edge.source_handle, None);
        assert_eq!(edge.target_handle, None);

        // One valid side and one invalid side: only the valid handle swaps.
        let mut partial = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).handles(vec![
                    HandleDef::source(HandlePosition::Right).id("out"),
                    HandleDef::target(HandlePosition::Left).id("out"),
                ]),
                FlowNode::new("b", 200.0, 0.0)
                    .handles(vec![HandleDef::target(HandlePosition::Left).id("in")]),
            ],
            vec![
                FlowEdge::new("e", "a", "b")
                    .source_handle("out")
                    .target_handle("in"),
            ],
        );
        assert!(partial.reverse_edge(&EdgeId::from("e")));
        let edge = &partial.edges[0];
        assert_eq!(edge.source.as_str(), "b");
        assert_eq!(edge.target.as_str(), "a");
        // b lacks a Source handle named "in", so the new source handle is cleared.
        assert_eq!(edge.source_handle, None);
        // a has a Target handle named "out", so the new target handle survives.
        assert_eq!(edge.target_handle.as_deref(), Some("out"));
        assert!(partial.undo());
        assert_eq!(partial.edges[0].source_handle.as_deref(), Some("out"));
        assert_eq!(partial.edges[0].target_handle.as_deref(), Some("in"));
    }
}

#[cfg(test)]
mod alignment_engine_tests {
    use super::*;

    fn alignment_sample() -> FlowState {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 50.0, 40.0).size(100.0, 50.0),
                FlowNode::new("b", 120.0, 100.0).size(80.0, 40.0),
                FlowNode::new("c", 300.0, 220.0).size(60.0, 30.0),
            ],
            vec![],
        );
        state.select_all();
        state
    }

    fn assert_positions(state: &FlowState, expected: [(&str, f32, f32); 3]) {
        for (id, x, y) in expected {
            let node_id: NodeId = id.into();
            assert_eq!(
                state.get_node(&node_id).expect("node").position,
                FlowPoint::new(x, y),
                "node {id}"
            );
        }
    }

    #[test]
    fn center_right_middle_and_bottom_align_exact_with_single_step_undo() {
        let mut state = alignment_sample();
        assert_eq!(state.align_selected_center_x(), 3);
        assert_eq!(state.undo_depth(), 1);
        assert_positions(
            &state,
            [("a", 155.0, 40.0), ("b", 165.0, 100.0), ("c", 175.0, 220.0)],
        );
        assert_eq!(state.align_selected_center_x(), 0);
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert_positions(
            &state,
            [("a", 50.0, 40.0), ("b", 120.0, 100.0), ("c", 300.0, 220.0)],
        );
        assert!(state.redo());
        assert_positions(
            &state,
            [("a", 155.0, 40.0), ("b", 165.0, 100.0), ("c", 175.0, 220.0)],
        );

        let mut state = alignment_sample();
        assert_eq!(state.align_selected_right(), 3);
        assert_eq!(state.undo_depth(), 1);
        assert_positions(
            &state,
            [("a", 260.0, 40.0), ("b", 280.0, 100.0), ("c", 300.0, 220.0)],
        );
        assert!(state.undo());
        assert_positions(
            &state,
            [("a", 50.0, 40.0), ("b", 120.0, 100.0), ("c", 300.0, 220.0)],
        );
        assert!(state.redo());
        assert_positions(
            &state,
            [("a", 260.0, 40.0), ("b", 280.0, 100.0), ("c", 300.0, 220.0)],
        );

        let mut state = alignment_sample();
        assert_eq!(state.align_selected_middle_y(), 3);
        assert_eq!(state.undo_depth(), 1);
        assert_positions(
            &state,
            [("a", 50.0, 120.0), ("b", 120.0, 125.0), ("c", 300.0, 130.0)],
        );
        assert!(state.undo());
        assert_positions(
            &state,
            [("a", 50.0, 40.0), ("b", 120.0, 100.0), ("c", 300.0, 220.0)],
        );
        assert!(state.redo());
        assert_positions(
            &state,
            [("a", 50.0, 120.0), ("b", 120.0, 125.0), ("c", 300.0, 130.0)],
        );

        let mut state = alignment_sample();
        assert_eq!(state.align_selected_bottom(), 3);
        assert_eq!(state.undo_depth(), 1);
        assert_positions(
            &state,
            [("a", 50.0, 200.0), ("b", 120.0, 210.0), ("c", 300.0, 220.0)],
        );
        assert!(state.undo());
        assert_positions(
            &state,
            [("a", 50.0, 40.0), ("b", 120.0, 100.0), ("c", 300.0, 220.0)],
        );
        assert!(state.redo());
        assert_positions(
            &state,
            [("a", 50.0, 200.0), ("b", 120.0, 210.0), ("c", 300.0, 220.0)],
        );
    }

    #[test]
    fn distribute_vertically_spaces_between_extremes_in_one_undo_step() {
        let mut state = alignment_sample();
        assert_eq!(state.distribute_selected_vertically(), 3);
        assert_eq!(state.undo_depth(), 1);
        assert_positions(
            &state,
            [("a", 50.0, 40.0), ("b", 120.0, 130.0), ("c", 300.0, 220.0)],
        );
        assert_eq!(state.distribute_selected_vertically(), 0);
        assert_eq!(state.undo_depth(), 1);
        assert!(state.undo());
        assert_positions(
            &state,
            [("a", 50.0, 40.0), ("b", 120.0, 100.0), ("c", 300.0, 220.0)],
        );
        assert!(state.redo());
        assert_positions(
            &state,
            [("a", 50.0, 40.0), ("b", 120.0, 130.0), ("c", 300.0, 220.0)],
        );

        let mut only_two = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(50.0, 50.0),
                FlowNode::new("b", 100.0, 100.0).size(50.0, 50.0),
            ],
            vec![],
        );
        only_two.select_all();
        assert_eq!(only_two.distribute_selected_vertically(), 0);
        assert_eq!(only_two.undo_depth(), 0);
    }

    #[test]
    fn distribute_vertically_tie_breaks_on_x_then_id() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("z", 0.0, 0.0).size(50.0, 50.0),
                FlowNode::new("y", 0.0, 0.0).size(50.0, 50.0),
                FlowNode::new("x", 0.0, 300.0).size(50.0, 50.0),
            ],
            vec![],
        );
        state.select_all();
        assert_eq!(state.distribute_selected_vertically(), 3);
        assert_eq!(
            state.get_node(&"x".into()).unwrap().position,
            FlowPoint::new(0.0, 300.0)
        );
        assert_eq!(
            state.get_node(&"y".into()).unwrap().position,
            FlowPoint::new(0.0, 0.0)
        );
        assert_eq!(
            state.get_node(&"z".into()).unwrap().position,
            FlowPoint::new(0.0, 150.0)
        );

        let mut by_x = FlowState::new(
            vec![
                FlowNode::new("a", 10.0, 0.0).size(50.0, 50.0),
                FlowNode::new("b", 0.0, 0.0).size(50.0, 50.0),
                FlowNode::new("c", 100.0, 300.0).size(50.0, 50.0),
            ],
            vec![],
        );
        by_x.select_all();
        assert_eq!(by_x.distribute_selected_vertically(), 3);
        assert_eq!(
            by_x.get_node(&"a".into()).unwrap().position,
            FlowPoint::new(10.0, 150.0)
        );
        assert_eq!(
            by_x.get_node(&"b".into()).unwrap().position,
            FlowPoint::new(0.0, 0.0)
        );
        assert_eq!(
            by_x.get_node(&"c".into()).unwrap().position,
            FlowPoint::new(100.0, 300.0)
        );
    }

    #[test]
    fn apply_alignment_dispatches_all_actions() {
        let cases = [
            (
                AlignAction::Left,
                3,
                [("a", 50.0, 40.0), ("b", 50.0, 100.0), ("c", 50.0, 220.0)],
            ),
            (
                AlignAction::CenterX,
                3,
                [("a", 155.0, 40.0), ("b", 165.0, 100.0), ("c", 175.0, 220.0)],
            ),
            (
                AlignAction::Right,
                3,
                [("a", 260.0, 40.0), ("b", 280.0, 100.0), ("c", 300.0, 220.0)],
            ),
            (
                AlignAction::Top,
                3,
                [("a", 50.0, 40.0), ("b", 120.0, 40.0), ("c", 300.0, 40.0)],
            ),
            (
                AlignAction::MiddleY,
                3,
                [("a", 50.0, 120.0), ("b", 120.0, 125.0), ("c", 300.0, 130.0)],
            ),
            (
                AlignAction::Bottom,
                3,
                [("a", 50.0, 200.0), ("b", 120.0, 210.0), ("c", 300.0, 220.0)],
            ),
            (
                AlignAction::Row,
                2,
                [("a", 50.0, 40.0), ("b", 185.0, 40.0), ("c", 300.0, 40.0)],
            ),
            (
                AlignAction::DistributeH,
                3,
                [("a", 50.0, 40.0), ("b", 175.0, 100.0), ("c", 300.0, 220.0)],
            ),
            (
                AlignAction::DistributeV,
                3,
                [("a", 50.0, 40.0), ("b", 120.0, 130.0), ("c", 300.0, 220.0)],
            ),
        ];
        for (action, expected_count, expected_positions) in cases {
            let mut state = alignment_sample();
            assert_eq!(state.apply_alignment(action), expected_count, "{action:?}");
            assert_eq!(state.undo_depth(), 1, "{action:?}");
            assert_positions(&state, expected_positions);
        }
    }

    #[test]
    fn float_noise_is_a_noop_and_skips_undo() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 100.0, 0.0).size(100.0, 50.0),
                FlowNode::new("b", 100.004, 0.004).size(100.0, 50.0),
            ],
            vec![],
        );
        state.select_all();
        assert_eq!(state.align_selected_center_x(), 0);
        assert_eq!(state.align_selected_right(), 0);
        assert_eq!(state.align_selected_middle_y(), 0);
        assert_eq!(state.align_selected_bottom(), 0);
        assert_eq!(state.undo_depth(), 0);

        state.nodes[1].position = FlowPoint::new(100.004, 100.004);
        state.nodes[0].position = FlowPoint::new(100.0, 0.0);
        state
            .nodes
            .push(FlowNode::new("c", 100.0, 200.0).size(100.0, 50.0));
        state.nodes[2].selected = true;
        state.rebuild_lookup();
        assert_eq!(state.distribute_selected_vertically(), 0);
        assert_eq!(state.undo_depth(), 0);
    }

    #[test]
    fn non_alignable_selected_nodes_are_skipped() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 100.0, 0.0).size(100.0, 50.0),
                FlowNode::new("b", 200.0, 50.0).size(100.0, 50.0),
                FlowNode::new("locked", 1000.0, 0.0)
                    .size(500.0, 500.0)
                    .locked(true),
                FlowNode::new("hidden", 2000.0, 0.0)
                    .size(500.0, 500.0)
                    .user_hidden(true),
                FlowNode::new("ink", 3000.0, 0.0)
                    .size(500.0, 500.0)
                    .z_index(-1),
            ],
            vec![],
        );
        state.sync_boundary_collapse();
        state.select_all();
        state.nodes[3].selected = true;
        assert_eq!(state.align_selected_middle_y(), 2);
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(
            state.get_node(&"locked".into()).unwrap().position,
            FlowPoint::new(1000.0, 0.0)
        );
        assert_eq!(
            state.get_node(&"hidden".into()).unwrap().position,
            FlowPoint::new(2000.0, 0.0)
        );
        assert_eq!(
            state.get_node(&"ink".into()).unwrap().position,
            FlowPoint::new(3000.0, 0.0)
        );
        assert_eq!(
            state.get_node(&"a".into()).unwrap().position,
            FlowPoint::new(100.0, 25.0)
        );
        assert_eq!(
            state.get_node(&"b".into()).unwrap().position,
            FlowPoint::new(200.0, 25.0)
        );

        state.nodes_draggable = false;
        state.nodes[0].position = FlowPoint::new(0.0, 0.0);
        assert_eq!(state.align_selected_right(), 0);
        state.nodes_draggable = true;
        state.interactive = false;
        assert_eq!(state.align_selected_center_x(), 0);
        assert_eq!(state.distribute_selected_vertically(), 0);
    }

    #[test]
    fn alignment_moves_hidden_descendants_of_collapsed_boundaries() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("box", 100.0, 100.0)
                    .node_type("Boundary")
                    .size(400.0, 300.0),
                FlowNode::new("child", 140.0, 160.0)
                    .parent("box")
                    .size(100.0, 50.0),
                FlowNode::new("peer", 500.0, 400.0).size(100.0, 50.0),
            ],
            vec![],
        );
        assert!(state.set_boundary_collapsed("box", true));
        state.get_node_mut(&"box".into()).unwrap().selected = true;
        state.get_node_mut(&"peer".into()).unwrap().selected = true;
        let child_before = state.get_node(&"child".into()).unwrap().position;
        assert!(state.get_node(&"child".into()).unwrap().hidden);

        assert_eq!(state.align_selected_center_x(), 2);
        assert_eq!(state.undo_depth(), 1);
        let box_after = state.get_node(&"box".into()).unwrap().position;
        assert_eq!(box_after, FlowPoint::new(238.0, 100.0));
        let child_after = state.get_node(&"child".into()).unwrap().position;
        let dx = box_after.x - 100.0;
        let dy = box_after.y - 100.0;
        assert_eq!(
            child_after,
            FlowPoint::new(child_before.x + dx, child_before.y + dy)
        );
        assert!(state.get_node(&"child".into()).unwrap().hidden);
        assert_eq!(
            state.get_node(&"peer".into()).unwrap().position,
            FlowPoint::new(300.0, 400.0)
        );
        assert!(state.undo());
        assert_eq!(
            state.get_node(&"child".into()).unwrap().position,
            child_before
        );

        let mut state = FlowState::new(
            vec![
                FlowNode::new("box", 100.0, 100.0)
                    .node_type("Boundary")
                    .size(400.0, 300.0),
                FlowNode::new("child", 140.0, 160.0)
                    .parent("box")
                    .size(100.0, 50.0),
                FlowNode::new("top", 500.0, 0.0).size(100.0, 50.0),
                FlowNode::new("bottom", 500.0, 400.0).size(100.0, 50.0),
            ],
            vec![],
        );
        assert!(state.set_boundary_collapsed("box", true));
        for id in ["box", "top", "bottom"] {
            state.get_node_mut(&id.into()).unwrap().selected = true;
        }
        let child_before = state.get_node(&"child".into()).unwrap().position;
        assert_eq!(state.distribute_selected_vertically(), 3);
        assert_eq!(state.undo_depth(), 1);
        let box_after = state.get_node(&"box".into()).unwrap().position;
        assert_eq!(box_after, FlowPoint::new(100.0, 200.0));
        let child_after = state.get_node(&"child".into()).unwrap().position;
        assert_eq!(
            child_after,
            FlowPoint::new(child_before.x, child_before.y + 100.0)
        );
        assert!(state.get_node(&"child".into()).unwrap().hidden);
    }

    #[test]
    fn set_edge_markers_is_single_step_guarded_and_undoable() {
        let mut state = FlowState::new(
            vec![FlowNode::new("a", 0.0, 0.0), FlowNode::new("b", 200.0, 0.0)],
            vec![FlowEdge::new("e", "a", "b")],
        );
        let edge_id: EdgeId = "e".into();
        assert_eq!(state.edges[0].marker_start, MarkerType::None);
        assert_eq!(state.edges[0].marker_end, MarkerType::ArrowClosed);

        state.interactive = false;
        assert!(!state.set_edge_markers(&edge_id, MarkerType::ArrowOpen, MarkerType::Diamond));
        assert_eq!(state.undo_depth(), 0);

        state.interactive = true;
        assert!(state.set_edge_markers(&edge_id, MarkerType::ArrowOpen, MarkerType::Diamond));
        assert_eq!(state.undo_depth(), 1);
        assert_eq!(state.edges[0].marker_start, MarkerType::ArrowOpen);
        assert_eq!(state.edges[0].marker_end, MarkerType::Diamond);

        assert!(!state.set_edge_markers(&edge_id, MarkerType::ArrowOpen, MarkerType::Diamond));
        assert_eq!(state.undo_depth(), 1);

        assert!(state.undo());
        assert_eq!(state.edges[0].marker_start, MarkerType::None);
        assert_eq!(state.edges[0].marker_end, MarkerType::ArrowClosed);
        assert!(state.redo());
        assert_eq!(state.edges[0].marker_start, MarkerType::ArrowOpen);
        assert_eq!(state.edges[0].marker_end, MarkerType::Diamond);

        assert!(!state.set_edge_markers(&"missing".into(), MarkerType::None, MarkerType::None));
        assert_eq!(state.undo_depth(), 1);
    }
}
#[cfg(test)]
mod tool_defaults_state_tests {
    use super::*;

    fn rect_defaults(fill: u32) -> ToolDefaults {
        ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(fill),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn set_tool_defaults_is_guarded_and_single_step_undoable() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        let first = rect_defaults(0x112233);
        let second = ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(0x445566),
                stroke_width: Some(3),
                ..Default::default()
            },
            arrow: ConnectorToolDefaults {
                route: Some(ConnectorRoute::Curve),
                dashed: Some(true),
                ..Default::default()
            },
            ..Default::default()
        };

        assert_eq!(state.tool_defaults, ToolDefaults::default());
        assert!(state.set_tool_defaults(first.clone()));
        assert_eq!(state.tool_defaults, first);
        assert_eq!(state.undo_depth(), 1);

        // No-op guard does not add history.
        assert!(!state.set_tool_defaults(first.clone()));
        assert_eq!(state.undo_depth(), 1);

        // Invalid defaults are rejected without history.
        let invalid = ToolDefaults {
            pencil: PencilToolDefaults {
                width: Some(MAX_TOOL_STROKE_WIDTH + 1),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!invalid.is_valid());
        assert!(!state.set_tool_defaults(invalid));
        assert_eq!(state.tool_defaults, first);
        assert_eq!(state.undo_depth(), 1);

        // Non-interactive state rejects changes.
        state.interactive = false;
        assert!(!state.set_tool_defaults(second.clone()));
        assert_eq!(state.tool_defaults, first);
        assert_eq!(state.undo_depth(), 1);
        state.interactive = true;

        assert!(state.set_tool_defaults(second.clone()));
        assert_eq!(state.tool_defaults, second);
        assert_eq!(state.undo_depth(), 2);

        assert!(state.undo());
        assert_eq!(state.tool_defaults, first);
        assert_eq!(state.undo_depth(), 1);
        assert!(state.redo());
        assert_eq!(state.tool_defaults, second);
    }

    #[test]
    fn clear_tool_defaults_for_is_guarded_and_single_step_undoable() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        let defaults = ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(0x112233),
                stroke_width: Some(2),
                ..Default::default()
            },
            diamond: ShapeToolDefaults {
                stroke: Some(0x445566),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(state.set_tool_defaults(defaults.clone()));
        assert_eq!(state.undo_depth(), 1);

        // Unknown or absent tools are no-ops.
        assert!(!state.clear_tool_defaults_for("bogus"));
        assert!(!state.clear_tool_defaults_for("ellipse"));
        assert_eq!(state.undo_depth(), 1);

        // Non-interactive state rejects clearing.
        state.interactive = false;
        assert!(!state.clear_tool_defaults_for("rectangle"));
        assert_eq!(state.undo_depth(), 1);
        state.interactive = true;

        assert!(state.clear_tool_defaults_for("rectangle"));
        assert!(!state.tool_defaults.has_tool("rectangle"));
        assert!(state.tool_defaults.has_tool("diamond"));
        assert_eq!(state.undo_depth(), 2);

        assert!(!state.clear_tool_defaults_for("rectangle"));
        assert_eq!(state.undo_depth(), 2);

        assert!(state.undo());
        assert_eq!(state.tool_defaults, defaults);
        assert!(state.redo());
        assert!(!state.tool_defaults.has_tool("rectangle"));
        assert!(state.tool_defaults.has_tool("diamond"));
    }

    #[test]
    fn open_document_resets_tool_defaults() {
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        assert!(state.set_tool_defaults(rect_defaults(0x112233)));
        assert!(!state.tool_defaults.is_empty());

        state.open_document(
            vec![FlowNode::new("b", 40.0, 40.0)],
            vec![],
            Viewport::default(),
        );
        assert_eq!(state.tool_defaults, ToolDefaults::default());
        assert_eq!(state.undo_depth(), 0);
    }

    #[test]
    fn version_snapshot_round_trips_and_dedups_tool_defaults() {
        let defaults_a = ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(0x112233),
                ..Default::default()
            },
            arrow: ConnectorToolDefaults {
                route: Some(ConnectorRoute::Curve),
                dashed: Some(true),
                ..Default::default()
            },
            ..Default::default()
        };
        let defaults_b = ToolDefaults {
            pencil: PencilToolDefaults {
                color: Some(0x445566),
                width: Some(3),
                recognize: Some(false),
                taper: Some(false),
                smoothing: Some(false),
                gestures: Some(true),
            },
            ..Default::default()
        };
        let mut state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        assert!(state.set_tool_defaults(defaults_a.clone()));
        let captured =
            state.capture_version_snapshot("Checkpoint 1", SnapshotTrigger::Checkpoint, 10);
        assert_eq!(captured.id, "snap-1");
        assert_eq!(captured.tool_defaults, defaults_a);
        assert!(captured.is_valid());

        let encoded = serde_json::to_string(&captured).unwrap();
        let decoded: VersionSnapshot = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, captured);
        assert!(decoded.content_matches(&captured));

        // Identical content including tool defaults dedups.
        assert!(state.record_save_snapshot("Saved", 11).is_none());

        // Changing only tool defaults makes the document content differ.
        assert!(state.set_tool_defaults(defaults_b.clone()));
        let saved = state
            .record_save_snapshot("Saved", 12)
            .expect("changed tool defaults should record a new snapshot");
        assert_eq!(saved.id, "snap-2");
        assert_eq!(saved.tool_defaults, defaults_b);

        let mut mismatched = captured.clone();
        mismatched.tool_defaults = ToolDefaults::default();
        assert!(!mismatched.content_matches(&captured));

        // Restoring a snapshot restores document tool defaults in one undo step.
        assert!(state.apply_raw_snapshot(&captured));
        assert_eq!(state.tool_defaults, defaults_a);
        assert!(state.undo());
        assert_eq!(state.tool_defaults, defaults_b);

        // Invalid tool defaults invalidate the snapshot and are rejected.
        let mut invalid = captured.clone();
        invalid.tool_defaults = ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(0x0100_0000),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!invalid.is_valid());
        assert!(!state.apply_raw_snapshot(&invalid));

        // Empty defaults are omitted from serialized snapshots.
        let plain_state = FlowState::new(vec![FlowNode::new("a", 0.0, 0.0)], vec![]);
        let plain = plain_state.build_version_snapshot(
            "snap-plain",
            "Plain",
            SnapshotTrigger::Checkpoint,
            1,
        );
        assert_eq!(plain.tool_defaults, ToolDefaults::default());
        assert!(plain.is_valid());
        let plain_json = serde_json::to_string(&plain).unwrap();
        assert!(!plain_json.contains("tool_defaults"));
        let plain_decoded: VersionSnapshot = serde_json::from_str(&plain_json).unwrap();
        assert_eq!(plain_decoded, plain);
    }
}

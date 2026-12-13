use super::*;

#[test]
fn step_edges_hit_the_drawn_path_instead_of_the_endpoint_diagonal() {
    let source = FlowNode::new("source", 0.0, 0.0).size(100.0, 40.0);
    let target = FlowNode::new("target", 300.0, 200.0).size(100.0, 40.0);
    let edge = FlowEdge::new("edge", "source", "target").edge_type(EdgeType::Step { offset: 20.0 });
    let state = FlowState::new(vec![source, target], vec![edge]);
    assert_eq!(hit_test_edges(&state, 150.0, 20.0, 2.0), Some("edge".into()));
    assert_eq!(hit_test_edges(&state, 150.0, 70.0, 2.0), None);
}

#[test]
fn edge_bounds_include_a_waypoint_beyond_both_endpoints() {
    let edge = FlowEdge::new("edge", "source", "target").waypoints(vec![FlowPoint::new(80.0, 60.0)]);
    let route = edge_route(
        &edge,
        (
            (-200.0, 20.0), HandlePosition::Right,
            (-160.0, 100.0), HandlePosition::Left,
        ),
        |p| (p.x, p.y),
    );
    assert_eq!(route.bounds().max_x, 80.0);
}

#[test]
fn segment_clipping_bounds_dash_work_for_distant_waypoints() {
    let viewport = [(0.0, 1024.0), (0.0, 768.0)];
    let (first, last) = clip_segment((0.0, 24.0), (1.0e12, 0.0), viewport)
        .expect("the segment crosses the viewport");
    assert_eq!(first, 0.0);
    assert!((last * 1.0e12 - 1024.0).abs() < 0.001);
    assert!(clip_segment((0.0, -24.0), (1.0e12, 0.0), viewport).is_none());
}

#[test]
fn multiple_ports_and_export_routes_share_zoomed_anchors() {
    let source = FlowNode::new("source", 0.0, 0.0)
        .size(100.0, 100.0)
        .handles(vec![
            HandleDef::source(HandlePosition::Right).id("first"),
            HandleDef::source(HandlePosition::Right).id("second"),
        ]);
    let target = FlowNode::new("target", 300.0, 0.0).size(100.0, 100.0);
    let first = FlowEdge::new("first", "source", "target").source_handle("first");
    let second = FlowEdge::new("second", "source", "target").source_handle("second");
    let mut state = FlowState::new(vec![source, target], vec![]);
    assert_eq!(edge_endpoints(&state, &first).unwrap().0, (100.0, 14.0));
    assert_eq!(edge_endpoints(&state, &second).unwrap().0, (100.0, 86.0));
    state.min_zoom = 0.25;
    state.set_viewport(Viewport { x: 30.0, y: 20.0, zoom: 0.5 });
    assert_eq!(edge_endpoints(&state, &first).unwrap().0, (80.0, 27.0));
    let [(start, _), _] = world_route(&state, &first).unwrap().marker_anchors();
    assert_eq!(start, (100.0, 14.0));
}

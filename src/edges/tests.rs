use super::*;

#[test]
fn diagonal_floating_links_meet_primitive_outlines_at_any_zoom() {
    let mut edge = FlowEdge::new("link", "a", "b").edge_type(EdgeType::Straight);
    edge.floating = true;
    let mut state = FlowState::new(
        vec![
            FlowNode::new("a", 0., 0.)
                .size(200., 100.)
                .node_type("diamond"),
            FlowNode::new("b", 400., 200.)
                .size(200., 100.)
                .shape(NodeShape::Ellipse),
        ],
        vec![edge.clone()],
    );
    for zoom in [0.5, 2.] {
        state.viewport.zoom = zoom;
        state.viewport.x = 37.;
        let (a, _, b, _) = edge_endpoints(&state, &edge).unwrap();
        assert_eq!(a, state.viewport.flow_to_screen(FlowPoint::new(150., 75.)));
        let p = state.viewport.screen_to_flow(b.0, b.1);
        assert!((((p.x - 500.) / 100.).hypot((p.y - 250.) / 50.) - 1.).abs() < 0.001);
    }
    state.nodes[1].node_type = Some("triangle".into());
    state.nodes[1].shape = None;
    let (_, _, b, _) = edge_endpoints(&state, &edge).unwrap();
    let p = state.viewport.screen_to_flow(b.0, b.1);
    assert!((p.x - 466.66666).abs() < 0.001 && (p.y - 233.33333).abs() < 0.001);
}

#[test]
fn nearest_parallel_wire_wins_and_paint_order_breaks_exact_ties() {
    let nodes = vec![
        FlowNode::new("a", 0.0, 0.0).size(100.0, 40.0),
        FlowNode::new("b", 300.0, 0.0).size(100.0, 40.0),
        FlowNode::new("c", 0.0, 4.0).size(100.0, 40.0),
        FlowNode::new("d", 300.0, 4.0).size(100.0, 40.0),
    ];
    let edges = vec![
        FlowEdge::new("first", "a", "b").edge_type(EdgeType::Straight),
        FlowEdge::new("last", "c", "d").edge_type(EdgeType::Straight),
    ];
    let state = FlowState::new(nodes, edges);
    assert_eq!(
        hit_test_edges(&state, 200.0, 20.5, 9.0),
        Some("first".into())
    );
    assert_eq!(
        hit_test_edges(&state, 200.0, 23.5, 9.0),
        Some("last".into())
    );
    assert_eq!(
        hit_test_edges(&state, 200.0, 22.0, 9.0),
        Some("last".into())
    );
}

#[test]
fn backward_edges_between_rows_follow_the_clear_gap() {
    let state = FlowState::new(
        vec![
            FlowNode::new("a", 100., 100.).size(150., 60.),
            FlowNode::new("b", 110., 0.).size(150., 60.),
        ],
        vec![FlowEdge::new("up", "a", "b")],
    );
    assert_eq!(hit_test_edges(&state, 175., 80., 2.), Some("up".into()));
    assert!(hit_test_edges(&state, 175., -24., 2.).is_none());
}

#[test]
fn back_facing_curve_uses_outside_lane_for_paint_and_picking() {
    let nodes = vec![
        FlowNode::new("a", 300.0, 0.0).size(100.0, 60.0),
        FlowNode::new("b", 0.0, 0.0).size(100.0, 60.0),
    ];
    let state = FlowState::new(nodes, vec![FlowEdge::new("back", "a", "b")]);
    let route = world_route(&state, &state.edges[0]).unwrap();
    for segment in route.samples().windows(2) {
        for step in 1..20 {
            let t = step as f32 / 20.0;
            let (x, y) = (
                segment[0].0 + (segment[1].0 - segment[0].0) * t,
                segment[0].1 + (segment[1].1 - segment[0].1) * t,
            );
            for node in &state.nodes {
                let (w, h) = node.dimensions();
                assert!(
                    !(x > node.position.x
                        && x < node.position.x + w
                        && y > node.position.y
                        && y < node.position.y + h)
                );
            }
        }
    }
    assert_eq!(
        hit_test_edges(&state, 200.0, -24.0, 2.0),
        Some("back".into())
    );
    assert_eq!(hit_test_edges(&state, 200.0, 30.0, 2.0), None);
}

#[test]
fn centered_labels_avoid_nodes_and_marker_tips_or_defer() {
    let mut state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(100.0, 60.0),
            FlowNode::new("b", 400.0, 0.0).size(100.0, 60.0),
        ],
        vec![FlowEdge::new("edge", "a", "b").edge_type(EdgeType::Straight)],
    );
    let rect = label_rect(&state, &state.edges[0], (180.0, 24.0), &[]).unwrap();
    assert_eq!(rect.x, 160.0);
    assert_eq!(rect.y, 18.0);
    state.nodes[1].position.x = 140.0;
    assert!(label_rect(&state, &state.edges[0], (180.0, 24.0), &[]).is_none());
}

#[test]
fn label_tries_open_route_segments_when_the_midpoint_is_blocked() {
    let state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(100.0, 60.0),
            FlowNode::new("b", 700.0, 0.0).size(100.0, 60.0),
            FlowNode::new("obstacle", 350.0, 0.0).size(100.0, 60.0),
        ],
        vec![FlowEdge::new("edge", "a", "b").edge_type(EdgeType::Straight)],
    );
    let mut obstacles: Vec<_> = state
        .nodes
        .iter()
        .map(|n| crate::overlay::node_rect(n, &state.viewport, 10.))
        .collect();
    let rect = label_rect(&state, &state.edges[0], (100.0, 24.0), &obstacles).unwrap();
    obstacles.push(rect);
    let next = label_rect(&state, &state.edges[0], (100.0, 24.0), &obstacles).unwrap();
    assert!(!rect.intersects(next));
    for node in &state.nodes {
        assert!(!rect.intersects(crate::overlay::node_rect(node, &state.viewport, 10.0)));
    }
}

#[test]
fn step_edges_hit_the_drawn_path_instead_of_the_endpoint_diagonal() {
    let source = FlowNode::new("source", 0.0, 0.0).size(100.0, 40.0);
    let target = FlowNode::new("target", 300.0, 200.0).size(100.0, 40.0);
    let edge = FlowEdge::new("edge", "source", "target").edge_type(EdgeType::Step { offset: 20.0 });
    let state = FlowState::new(vec![source, target], vec![edge]);
    assert_eq!(
        hit_test_edges(&state, 150.0, 20.0, 2.0),
        Some("edge".into())
    );
    assert_eq!(hit_test_edges(&state, 150.0, 70.0, 2.0), None);
}

#[test]
fn edge_bounds_include_a_waypoint_beyond_both_endpoints() {
    let edge =
        FlowEdge::new("edge", "source", "target").waypoints(vec![FlowPoint::new(80.0, 60.0)]);
    let route = edge_route(
        &edge,
        (
            (-200.0, 20.0),
            HandlePosition::Right,
            (-160.0, 100.0),
            HandlePosition::Left,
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
    state.set_viewport(Viewport {
        x: 30.0,
        y: 20.0,
        zoom: 0.5,
    });
    assert_eq!(edge_endpoints(&state, &first).unwrap().0, (80.0, 27.0));
    let [(start, _), _] = world_route(&state, &first).unwrap().marker_anchors();
    assert_eq!(start, (100.0, 14.0));
}

#[test]
fn sketch_strokes_are_deterministic_distinct_smooth_bounded_and_fix_endpoints() {
    let line = [(0.0, 0.0), (300.0, 0.0)];
    let first = sketch_strokes(&line);
    assert_eq!(first, sketch_strokes(&line));
    assert_ne!(first[0], first[1]);

    for stroke in &first {
        assert!(stroke.len() > 4);
        assert_eq!(stroke[0], line[0]);
        assert_eq!(stroke[stroke.len() - 1], line[1]);
        assert!(stroke.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
        assert!(stroke.iter().map(|(_, y)| y.abs()).fold(0.0_f32, f32::max) > 1.5);
        assert!(stroke.windows(2).all(|p| (p[1].1 - p[0].1).abs() < 3.0));
    }
    let mid = first[0].len() / 2;
    assert!((first[0][mid].1 - first[1][mid].1).abs() > 1.0);

    let rect = [
        (10.0, 20.0),
        (170.0, 20.0),
        (170.0, 100.0),
        (10.0, 100.0),
        (10.0, 20.0),
    ];
    let rect_strokes = sketch_strokes(&rect);
    assert_ne!(rect_strokes[0], rect_strokes[1]);
    for stroke in &rect_strokes {
        assert_eq!((stroke[0], stroke[stroke.len() - 1]), (rect[0], rect[4]));
        assert!(stroke.len() > rect.len());
    }

    assert!(sketch_strokes(&[(0.0, 0.0), (1.0e9, 0.0)])[0].len() <= 25);
    let many_long: Vec<(f32, f32)> = (0..60).map(|i| (i as f32 * 500.0, 0.0)).collect();
    assert!(sketch_strokes(&many_long)[0].len() <= many_long.len() + 256);
    assert_eq!(sketch_strokes(&[]), [Vec::new(), Vec::new()]);
    assert_eq!(
        sketch_strokes(&[(5.0, 6.0)]),
        [vec![(5.0, 6.0)], vec![(5.0, 6.0)]]
    );
}

#[test]
fn sketch_edge_routes_are_zoom_stable_and_support_picking_markers_and_labels() {
    let nodes = vec![
        FlowNode::new("a", 0.0, 0.0).size(100.0, 60.0),
        FlowNode::new("b", 400.0, 0.0).size(100.0, 60.0),
    ];
    let edges = vec![
        FlowEdge::new("sketch", "a", "b")
            .edge_type(EdgeType::Straight)
            .sketch(true),
        FlowEdge::new("plain", "a", "b").edge_type(EdgeType::Straight),
    ];
    let mut state = FlowState::new(nodes, edges);
    state.min_zoom = 0.1;

    match world_route(&state, &state.edges[1]).unwrap() {
        EdgeRoute::Polyline(points) => assert_eq!(points.len(), 2),
        EdgeRoute::Cubic(_) | EdgeRoute::Sketch { .. } => panic!("expected plain polyline"),
    }

    let EdgeRoute::Sketch {
        strokes, markers, ..
    } = world_route(&state, &state.edges[0]).unwrap()
    else {
        panic!("expected sketch route");
    };

    for stroke in &strokes {
        assert_eq!(stroke[0], markers[0].0);
        assert_eq!(stroke[stroke.len() - 1], markers[1].0);
        let mid = stroke[stroke.len() / 2];
        assert_eq!(
            hit_test_edges(&state, mid.0, mid.1, 1.5),
            Some("sketch".into())
        );
    }

    assert_eq!(
        compute_edge_label_position(&state, &state.edges[0]),
        Some((250.0, 30.0))
    );
    let rect = label_rect(&state, &state.edges[0], (100.0, 24.0), &[]).unwrap();
    assert_eq!((rect.x, rect.y), (200.0, 18.0));

    for viewport in [
        Viewport {
            x: 137.5,
            y: -42.25,
            zoom: 0.37,
        },
        Viewport {
            x: -240.0,
            y: 88.0,
            zoom: 2.25,
        },
    ] {
        state.set_viewport(viewport);
        let EdgeRoute::Sketch {
            strokes: zoomed, ..
        } = world_route(&state, &state.edges[0]).unwrap()
        else {
            panic!("expected sketch route");
        };
        for pass in 0..2 {
            assert_eq!(strokes[pass].len(), zoomed[pass].len());
            assert!(
                strokes[pass]
                    .iter()
                    .zip(&zoomed[pass])
                    .all(|(a, b)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3)
            );
        }
    }
}

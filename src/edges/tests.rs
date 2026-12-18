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

fn polyline_points(route: EdgeRoute) -> Vec<RoutePoint> {
    match route {
        EdgeRoute::Polyline(points) => points,
        EdgeRoute::Cubic(_) | EdgeRoute::Sketch { .. } => panic!("expected polyline route"),
    }
}

fn assert_route_avoids_nodes(state: &FlowState, route: &EdgeRoute, skip: &[&str]) {
    for point in route.samples().iter() {
        for node in &state.nodes {
            if skip.contains(&node.id.as_ref()) {
                continue;
            }
            let (w, h) = node.dimensions();
            let (x, y) = (node.position.x, node.position.y);
            let inside = point.0 > x && point.0 < x + w && point.1 > y && point.1 < y + h;
            assert!(
                !inside,
                "route point {point:?} is inside node {} at ({x}, {y}) size ({w}, {h})",
                node.id
            );
        }
    }
}

#[test]
fn smooth_step_routes_cleanly_around_single_intermediate_obstacle() {
    let state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 100.0).size(160.0, 56.0),
            FlowNode::new("b", 240.0, 90.0).size(160.0, 56.0),
            FlowNode::new("c", 520.0, 100.0).size(160.0, 56.0),
        ],
        vec![
            FlowEdge::new("route", "a", "c").edge_type(EdgeType::SmoothStep {
                border_radius: 8.0,
                offset: 20.0,
            }),
        ],
    );
    let route = world_route(&state, &state.edges[0]).unwrap();
    assert_route_avoids_nodes(&state, &route, &[]);
    assert_eq!(hit_test_edges(&state, 320.0, 118.0, 3.0), None);
    let samples = route.samples();
    let hit_point = samples[samples.len() / 2];
    assert_eq!(
        hit_test_edges(&state, hit_point.0, hit_point.1, 2.0),
        Some("route".into())
    );
    let detour_vertex = samples
        .iter()
        .copied()
        .max_by(|a, b| (a.1 - 128.0).abs().total_cmp(&(b.1 - 128.0).abs()))
        .unwrap();
    assert!(
        detour_vertex.1 < 90.0 - 3.0 || detour_vertex.1 > 146.0 + 3.0,
        "expected detour outside B, got {detour_vertex:?}"
    );
    let svg = state.export_svg(false);
    assert!(svg.contains("data-edge-id=\"route\""));
    assert!(
        svg.contains(&format!(" L {} {}", detour_vertex.0, detour_vertex.1)),
        "expected detoured vertex {detour_vertex:?} in SVG"
    );
}

#[test]
fn step_and_smooth_step_detour_around_multiple_staggered_obstacles_and_tight_gaps() {
    let nodes = vec![
        FlowNode::new("a", 0.0, 100.0).size(160.0, 56.0),
        FlowNode::new("b1", 200.0, 70.0).size(100.0, 96.0),
        FlowNode::new("b2", 324.0, 120.0).size(100.0, 96.0),
        FlowNode::new("b3", 448.0, 50.0).size(100.0, 110.0),
        FlowNode::new("c", 720.0, 100.0).size(160.0, 56.0),
    ];
    for edge_type in [
        EdgeType::SmoothStep {
            border_radius: 8.0,
            offset: 20.0,
        },
        EdgeType::Step { offset: 20.0 },
    ] {
        let state = FlowState::new(
            nodes.clone(),
            vec![FlowEdge::new("route", "a", "c").edge_type(edge_type)],
        );
        let route = world_route(&state, &state.edges[0]).unwrap();
        assert_route_avoids_nodes(&state, &route, &[]);
        let points = match &route {
            EdgeRoute::Polyline(points) => points.clone(),
            EdgeRoute::Cubic(_) | EdgeRoute::Sketch { .. } => panic!("expected polyline"),
        };
        for segment in points.windows(2) {
            for node in &state.nodes {
                let rect = obstacle::Rect::from_node(node);
                assert!(
                    !rect.segment_intersects_interior(segment[0], segment[1], 0.0),
                    "segment {segment:?} intersects node {}",
                    node.id
                );
            }
        }
        let again = world_route(&state, &state.edges[0]).unwrap();
        assert_eq!(points, polyline_points_borrowed(&again));
    }
}

fn polyline_points_borrowed(route: &EdgeRoute) -> Vec<RoutePoint> {
    match route {
        EdgeRoute::Polyline(points) => points.clone(),
        EdgeRoute::Cubic(_) | EdgeRoute::Sketch { .. } => panic!("expected polyline route"),
    }
}

#[test]
fn back_facing_smooth_step_dodges_obstacle_in_outside_lane() {
    let state = FlowState::new(
        vec![
            FlowNode::new("a", 300.0, 100.0).size(160.0, 56.0),
            FlowNode::new("b", 0.0, 100.0).size(160.0, 56.0),
            FlowNode::new("blocker", 150.0, 50.0).size(100.0, 60.0),
        ],
        vec![
            FlowEdge::new("back", "a", "b").edge_type(EdgeType::SmoothStep {
                border_radius: 8.0,
                offset: 20.0,
            }),
        ],
    );
    let route = world_route(&state, &state.edges[0]).unwrap();
    assert_route_avoids_nodes(&state, &route, &[]);
    let samples = route.samples();
    assert!(
        samples
            .iter()
            .any(|point| point.1 < 50.0 - 3.0 || point.1 > 110.0 + 3.0)
    );
    assert_eq!(hit_test_edges(&state, 200.0, 80.0, 3.0), None);
}

#[test]
fn obstacle_routing_ignores_hidden_boundaries_and_ink_but_avoids_collapsed_boundaries() {
    let mut state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 100.0).size(160.0, 56.0),
            FlowNode::new("b", 240.0, 90.0).size(160.0, 56.0),
            FlowNode::new("c", 520.0, 100.0).size(160.0, 56.0),
        ],
        vec![
            FlowEdge::new("route", "a", "c").edge_type(EdgeType::SmoothStep {
                border_radius: 8.0,
                offset: 20.0,
            }),
        ],
    );
    state.nodes[1].hidden = true;
    let default_route = polyline_points_borrowed(&world_route(&state, &state.edges[0]).unwrap());
    assert!(
        default_route
            .iter()
            .any(|p| p.0 > 240.0 && p.0 < 400.0 && p.1 > 90.0 && p.1 < 146.0)
    );

    let reset = |node: &mut FlowNode| {
        node.hidden = false;
        node.user_hidden = false;
        node.z_index = 0;
        node.node_type = None;
        node.collapsed = false;
        node.stroke_points.clear();
    };

    reset(&mut state.nodes[1]);
    state.nodes[1].user_hidden = true;
    assert_eq!(
        polyline_points_borrowed(&world_route(&state, &state.edges[0]).unwrap()),
        default_route
    );

    reset(&mut state.nodes[1]);
    state.nodes[1].z_index = -1;
    state.nodes[1].node_type = Some("Boundary".into());
    state.nodes[1].collapsed = false;
    assert_eq!(
        polyline_points_borrowed(&world_route(&state, &state.edges[0]).unwrap()),
        default_route
    );

    reset(&mut state.nodes[1]);
    state.nodes[1].stroke_points = vec![FlowPoint::new(0.1, 0.1), FlowPoint::new(0.9, 0.9)];
    assert_eq!(
        polyline_points_borrowed(&world_route(&state, &state.edges[0]).unwrap()),
        default_route
    );

    reset(&mut state.nodes[1]);
    state.nodes[1].z_index = -1;
    state.nodes[1].node_type = Some("Boundary".into());
    state.nodes[1].collapsed = true;
    let collapsed_route = world_route(&state, &state.edges[0]).unwrap();
    assert_ne!(polyline_points_borrowed(&collapsed_route), default_route);
    assert_route_avoids_nodes(&state, &collapsed_route, &[]);
    assert_eq!(hit_test_edges(&state, 320.0, 118.0, 3.0), None);
}

#[test]
fn manual_bends_are_respected_verbatim_and_clearing_restores_obstacle_avoidance() {
    let mut edge = FlowEdge::new("route", "a", "c")
        .edge_type(EdgeType::SmoothStep {
            border_radius: 8.0,
            offset: 20.0,
        })
        .waypoints(vec![FlowPoint::new(320.0, 118.0)]);
    let state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 100.0).size(160.0, 56.0),
            FlowNode::new("b", 240.0, 90.0).size(160.0, 56.0),
            FlowNode::new("c", 520.0, 100.0).size(160.0, 56.0),
        ],
        vec![edge.clone()],
    );
    let manual = world_route(&state, &state.edges[0]).unwrap();
    assert_eq!(
        polyline_points_borrowed(&manual),
        vec![(160.0, 128.0), (320.0, 118.0), (520.0, 128.0)]
    );

    edge.waypoints.clear();
    let mut state = state;
    state.edges[0] = edge;
    let auto = world_route(&state, &state.edges[0]).unwrap();
    assert_route_avoids_nodes(&state, &auto, &[]);
    assert_ne!(
        polyline_points_borrowed(&auto),
        vec![(160.0, 128.0), (320.0, 118.0), (520.0, 128.0)]
    );
}

#[test]
fn hit_test_edges_ignoring_sees_through_dragged_shape_for_insertion() {
    let state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 100.0).size(160.0, 56.0),
            FlowNode::new("b", 240.0, 100.0).size(160.0, 56.0),
            FlowNode::new("c", 520.0, 100.0).size(160.0, 56.0),
        ],
        vec![
            FlowEdge::new("route", "a", "c").edge_type(EdgeType::SmoothStep {
                border_radius: 8.0,
                offset: 20.0,
            }),
        ],
    );
    assert_eq!(hit_test_edges(&state, 320.0, 128.0, 2.0), None);
    let obstacle_id = state.nodes[1].id.clone();
    assert_eq!(
        hit_test_edges_ignoring(&state, 320.0, 128.0, 2.0, Some(&obstacle_id)),
        Some("route".into())
    );
}

#[test]
fn straight_edges_and_unobstructed_smooth_step_keep_direct_paths() {
    let state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 100.0).size(160.0, 56.0),
            FlowNode::new("b", 240.0, 90.0).size(160.0, 56.0),
            FlowNode::new("c", 520.0, 100.0).size(160.0, 56.0),
        ],
        vec![FlowEdge::new("straight", "a", "c").edge_type(EdgeType::Straight)],
    );
    assert_eq!(
        polyline_points(world_route(&state, &state.edges[0]).unwrap()),
        vec![(160.0, 128.0), (520.0, 128.0)]
    );

    let unobstructed = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 100.0).size(160.0, 56.0),
            FlowNode::new("c", 520.0, 100.0).size(160.0, 56.0),
        ],
        vec![
            FlowEdge::new("smooth", "a", "c").edge_type(EdgeType::SmoothStep {
                border_radius: 8.0,
                offset: 20.0,
            }),
        ],
    );
    let expected = round_polyline(
        &smooth_step::get_smooth_step_path(
            160.0,
            128.0,
            HandlePosition::Right,
            520.0,
            128.0,
            HandlePosition::Left,
            20.0,
        )
        .points,
        8.0,
    );
    assert_eq!(
        polyline_points(world_route(&unobstructed, &unobstructed.edges[0]).unwrap()),
        expected
    );
}

fn distance_to_polyline(samples: &[(f32, f32)], point: FlowPoint) -> f32 {
    samples
        .windows(2)
        .map(|segment| {
            point_to_segment_distance(
                point.x,
                point.y,
                segment[0].0,
                segment[0].1,
                segment[1].0,
                segment[1].1,
            )
        })
        .fold(f32::INFINITY, f32::min)
}

fn placed_label_rect(label: &PlacedEdgeLabel) -> (f32, f32, f32, f32) {
    (
        label.center.x - label.size.0 * 0.5,
        label.center.y - label.size.1 * 0.5,
        label.center.x + label.size.0 * 0.5,
        label.center.y + label.size.1 * 0.5,
    )
}

fn rects_overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    a.0 < b.2 && a.2 > b.0 && a.1 < b.3 && a.3 > b.1
}

fn assert_labels_clear_of_each_other_and_nodes(placed: &[PlacedEdgeLabel], state: &FlowState) {
    for (index, label) in placed.iter().enumerate() {
        let rect = placed_label_rect(label);
        for other in &placed[index + 1..] {
            assert!(
                !rects_overlap(rect, placed_label_rect(other)),
                "labels {:?} and {:?} overlap",
                label.target,
                other.target
            );
        }
        for node in &state.nodes {
            if node.hidden {
                continue;
            }
            let (w, h) = node.dimensions();
            let node_rect = (
                node.position.x,
                node.position.y,
                node.position.x + w,
                node.position.y + h,
            );
            assert!(
                !rects_overlap(rect, node_rect),
                "label {:?} overlaps node {}",
                label.target,
                node.id
            );
        }
    }
}

#[test]
fn project_point_to_edge_snaps_and_preserves_offsets_across_route_types() {
    let straight = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(100.0, 60.0),
            FlowNode::new("b", 400.0, 0.0).size(100.0, 60.0),
        ],
        vec![FlowEdge::new("edge", "a", "b").edge_type(EdgeType::Straight)],
    );
    let snapped =
        project_point_to_edge(&straight, &straight.edges[0], FlowPoint::new(250.0, 36.0)).unwrap();
    assert!((snapped.t - 0.5).abs() < 1e-4);
    assert_eq!((snapped.offset_x, snapped.offset_y), (0.0, 0.0));
    let offset =
        project_point_to_edge(&straight, &straight.edges[0], FlowPoint::new(250.0, 90.0)).unwrap();
    assert!((offset.t - 0.5).abs() < 1e-4);
    assert!((offset.offset_x).abs() < 1e-4);
    assert!((offset.offset_y - 60.0).abs() < 1e-4);
    assert!(offset.is_valid());
    let clamped =
        project_point_to_edge(&straight, &straight.edges[0], FlowPoint::new(250.0, 400.0)).unwrap();
    assert!(clamped.offset_x.hypot(clamped.offset_y) <= 120.0 + 1e-3);
    assert!(clamped.offset_y <= 120.0 + 1e-3);

    for edge_type in [
        EdgeType::Straight,
        EdgeType::SmoothStep {
            border_radius: 8.0,
            offset: 20.0,
        },
        EdgeType::Bezier { curvature: 0.25 },
    ] {
        let state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(100.0, 60.0),
                FlowNode::new("b", 600.0, 140.0).size(100.0, 60.0),
            ],
            vec![FlowEdge::new("edge", "a", "b").edge_type(edge_type)],
        );
        let edge = &state.edges[0];
        let route = world_route(&state, edge).unwrap();
        let samples = route.samples();
        let segment = samples
            .windows(2)
            .find(|s| (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1) > 1.0)
            .unwrap();
        let dx = segment[1].0 - segment[0].0;
        let dy = segment[1].1 - segment[0].1;
        let len = dx.hypot(dy);
        let midpoint = FlowPoint::new(
            (segment[0].0 + segment[1].0) * 0.5,
            (segment[0].1 + segment[1].1) * 0.5,
        );
        let normal = (-dy / len, dx / len);
        let near = FlowPoint::new(midpoint.x + normal.0 * 5.0, midpoint.y + normal.1 * 5.0);
        let near_placement = project_point_to_edge(&state, edge, near).unwrap();
        assert_eq!(
            (near_placement.offset_x, near_placement.offset_y),
            (0.0, 0.0),
            "expected magnetic snap for {edge_type:?}"
        );
        assert!((0.05..=0.95).contains(&near_placement.t));

        let off_wire = FlowPoint::new(midpoint.x + normal.0 * 60.0, midpoint.y + normal.1 * 60.0);
        let expected_distance = distance_to_polyline(&samples, off_wire);
        assert!(expected_distance > 10.0);
        let off_placement = project_point_to_edge(&state, edge, off_wire).unwrap();
        let expected = expected_distance.min(120.0);
        assert!(
            (off_placement.offset_x.hypot(off_placement.offset_y) - expected).abs() < 0.05,
            "expected residual {expected} for {edge_type:?}, got {:?}",
            off_placement
        );
        assert!(off_placement.offset_x.abs() <= 120.0);
        assert!(off_placement.offset_y.abs() <= 120.0);
        assert!((0.05..=0.95).contains(&off_placement.t));
        assert!(off_placement.is_valid());

        let far = FlowPoint::new(midpoint.x + normal.0 * 500.0, midpoint.y + normal.1 * 500.0);
        let far_placement = project_point_to_edge(&state, edge, far).unwrap();
        assert!(far_placement.offset_x.hypot(far_placement.offset_y) <= 120.0 + 1e-3);
        assert!(far_placement.is_valid());
    }
}

#[test]
fn layout_edge_labels_separates_siblings_and_neighboring_or_crossing_edges() {
    let sibling_state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(100.0, 60.0),
            FlowNode::new("b", 800.0, 0.0).size(100.0, 60.0),
        ],
        vec![
            FlowEdge::new("edge", "a", "b")
                .edge_type(EdgeType::Straight)
                .label("Primary")
                .extra_labels(vec![
                    EdgeLabel::new("lbl-1", "One", 0.5),
                    EdgeLabel::new("lbl-2", "Two", 0.5),
                    EdgeLabel::new("lbl-3", "Three", 0.5),
                ]),
        ],
    );
    let placed = layout_edge_labels(&sibling_state);
    assert_eq!(placed.len(), 4);
    assert_eq!(placed[0].target, EdgeLabelTarget::Primary);
    let route = world_route(&sibling_state, &sibling_state.edges[0]).unwrap();
    let midpoint = route.label_position();
    assert_eq!(
        placed[0].center,
        FlowPoint::new(midpoint.0, midpoint.1),
        "unobstructed primary label should keep the exact route midpoint"
    );
    assert_labels_clear_of_each_other_and_nodes(&placed, &sibling_state);

    let parallel_state = FlowState::new(
        vec![
            FlowNode::new("a1", 0.0, 0.0).size(60.0, 40.0),
            FlowNode::new("b1", 300.0, 0.0).size(60.0, 40.0),
            FlowNode::new("a2", 0.0, 12.0).size(60.0, 40.0),
            FlowNode::new("b2", 300.0, 12.0).size(60.0, 40.0),
        ],
        vec![
            FlowEdge::new("upper", "a1", "b1")
                .edge_type(EdgeType::Straight)
                .label("Alpha"),
            FlowEdge::new("lower", "a2", "b2")
                .edge_type(EdgeType::Straight)
                .label("Beta"),
        ],
    );
    let parallel = layout_edge_labels(&parallel_state);
    assert_eq!(parallel.len(), 2);
    assert_labels_clear_of_each_other_and_nodes(&parallel, &parallel_state);

    let crossing_state = FlowState::new(
        vec![
            FlowNode::new("c1", 0.0, 0.0).size(60.0, 40.0),
            FlowNode::new("c2", 300.0, 300.0).size(60.0, 40.0),
            FlowNode::new("c3", 0.0, 300.0).size(60.0, 40.0),
            FlowNode::new("c4", 300.0, 0.0).size(60.0, 40.0),
        ],
        vec![
            FlowEdge::new("diag-a", "c1", "c2")
                .edge_type(EdgeType::Straight)
                .label("Cross A"),
            FlowEdge::new("diag-b", "c3", "c4")
                .edge_type(EdgeType::Straight)
                .label("Cross B"),
        ],
    );
    let crossing = layout_edge_labels(&crossing_state);
    assert_eq!(crossing.len(), 2);
    assert_labels_clear_of_each_other_and_nodes(&crossing, &crossing_state);
}
#[test]
fn horizontal_edge_bridges_over_vertical_crossing_and_keeps_endpoints_intact() {
    let state = FlowState::new(
        vec![
            FlowNode::new("h1", 0.0, 100.0).size(60.0, 40.0),
            FlowNode::new("h2", 300.0, 100.0).size(60.0, 40.0),
            FlowNode::new("v1", 150.0, 0.0).size(60.0, 60.0),
            FlowNode::new("v2", 150.0, 300.0).size(60.0, 60.0),
        ],
        vec![
            FlowEdge::new("horizontal", "h1", "h2").edge_type(EdgeType::Straight),
            FlowEdge::new("vertical", "v1", "v2").floating(true),
        ],
    );
    let scene = resolve_edges(&state, None);
    let horizontal = scene
        .edges
        .iter()
        .find(|edge| edge.edge_id == "horizontal")
        .unwrap();
    let vertical = scene
        .edges
        .iter()
        .find(|edge| edge.edge_id == "vertical")
        .unwrap();
    assert_eq!(horizontal.bridge_count, 1);
    assert_eq!(vertical.bridge_count, 0);
    assert!(matches!(vertical.route, EdgeRoute::Cubic(_)));
    assert_eq!(scene.crossing_points.len(), 1);
    assert!((scene.crossing_points[0].0 - 180.0).abs() < 0.01);
    assert!((scene.crossing_points[0].1 - 120.0).abs() < 0.01);

    let EdgeRoute::Polyline(points) = &horizontal.route else {
        panic!("bridged horizontal edge should be a polyline");
    };
    assert_eq!(points[0], (60.0, 120.0));
    assert_eq!(points[points.len() - 1], (300.0, 120.0));
    let min_y = points
        .iter()
        .map(|point| point.1)
        .fold(f32::INFINITY, f32::min);
    assert!(
        min_y < 120.0 - BRIDGE_RADIUS + 0.5,
        "horizontal edge should arch upward, min y {min_y}"
    );
    let [start, end] = horizontal.route.marker_anchors();
    assert_eq!(start.0, (60.0, 120.0));
    assert_eq!(end.0, (300.0, 120.0));
    let [vertical_start, vertical_end] = vertical.route.marker_anchors();
    assert_eq!(vertical_start.0, (180.0, 60.0));
    assert_eq!(vertical_end.0, (180.0, 300.0));
}

#[test]
fn shared_endpoint_junctions_do_not_get_false_bridges() {
    let junction = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(100.0, 100.0),
            FlowNode::new("b", 300.0, 0.0).size(100.0, 100.0),
            FlowNode::new("c", 300.0, 200.0).size(100.0, 100.0),
        ],
        vec![
            FlowEdge::new("e1", "a", "b").edge_type(EdgeType::Straight),
            FlowEdge::new("e2", "a", "c").edge_type(EdgeType::Straight),
        ],
    );
    let scene = resolve_edges(&junction, None);
    assert!(scene.edges.iter().all(|edge| edge.bridge_count == 0));
    assert!(scene.crossing_points.is_empty());

    let mut node_a = FlowNode::new("a", 0.0, 0.0).size(100.0, 100.0);
    node_a.handles = vec![
        HandleDef::source(HandlePosition::Right),
        HandleDef::source(HandlePosition::Top).id("top"),
    ];
    let near_junction = FlowState::new(
        vec![
            node_a,
            FlowNode::new("b", 300.0, 0.0).size(100.0, 100.0),
            FlowNode::new("c", 300.0, 200.0).size(100.0, 100.0),
        ],
        vec![
            FlowEdge::new("e1", "a", "b").edge_type(EdgeType::Straight),
            FlowEdge::new("e2", "a", "c")
                .edge_type(EdgeType::Straight)
                .source_handle("top")
                .waypoints(vec![FlowPoint::new(190.0, 100.0)]),
        ],
    );
    let scene = resolve_edges(&near_junction, None);
    assert_eq!(scene.edges.len(), 2);
    assert!(
        scene.edges.iter().all(|edge| edge.bridge_count == 0),
        "crossing within 24 units of a shared endpoint node must not bridge"
    );
    assert!(scene.crossing_points.is_empty());
}

#[test]
fn shallow_near_parallel_crossings_do_not_get_bridges() {
    let state = FlowState::new(
        vec![
            FlowNode::new("a1", 0.0, 100.0).size(60.0, 40.0),
            FlowNode::new("b1", 600.0, 100.0).size(60.0, 40.0),
            FlowNode::new("a2", 0.0, 30.0).size(60.0, 40.0),
            FlowNode::new("b2", 600.0, 180.0).size(60.0, 40.0),
        ],
        vec![
            FlowEdge::new("one", "a1", "b1").edge_type(EdgeType::Straight),
            FlowEdge::new("two", "a2", "b2").edge_type(EdgeType::Straight),
        ],
    );
    let scene = resolve_edges(&state, None);
    assert_eq!(scene.edges.len(), 2);
    assert!(scene.edges.iter().all(|edge| edge.bridge_count == 0));
    assert!(scene.crossing_points.is_empty());
}

#[test]
fn parallel_edges_form_one_bidirectional_trunk_with_fanned_out_lanes_and_clean_labels() {
    let mut state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(140.0, 100.0),
            FlowNode::new("b", 500.0, 0.0).size(140.0, 100.0),
        ],
        vec![
            FlowEdge::new("e1", "a", "b")
                .edge_type(EdgeType::Straight)
                .floating(true)
                .label("Alpha"),
            FlowEdge::new("e2", "a", "b")
                .edge_type(EdgeType::Straight)
                .floating(true)
                .stroke_width(3.5)
                .dashed(true)
                .label("Beta"),
            FlowEdge::new("e3", "b", "a")
                .edge_type(EdgeType::Straight)
                .floating(true)
                .label("Gamma"),
        ],
    );
    let trunks = detect_trunks(&state);
    assert_eq!(trunks.len(), 1);
    let trunk = &trunks[0];
    assert_eq!(trunk.edge_ids, vec!["e1", "e2", "e3"]);
    assert!(!trunk.expanded);
    assert!(trunk.bidirectional);
    assert!(trunk.id.starts_with("trunk::a::b::"));

    let collapsed = resolve_edges(&state, None);
    assert_eq!(collapsed.edges.len(), 1);
    let bundled = &collapsed.edges[0];
    assert!(bundled.is_collapsed_trunk);
    assert_eq!(bundled.edge_id, "e1");
    assert_eq!(bundled.member_ids, vec!["e1", "e2", "e3"]);
    assert_eq!(bundled.trunk_id.as_deref(), Some(trunk.id.as_str()));
    assert!((bundled.stroke_width - 4.0).abs() < 0.001);
    assert!(!bundled.dashed);
    assert_eq!(bundled.marker_end, MarkerType::ArrowClosed);
    assert_eq!(bundled.marker_start, MarkerType::ArrowClosed);
    assert!(layout_edge_labels(&state).is_empty());
    assert_eq!(hit_test_edges(&state, 320.0, 50.0, 6.0), Some("e1".into()));

    assert!(state.toggle_trunk(trunk.id.clone()));
    let expanded = resolve_edges(&state, None);
    assert_eq!(expanded.trunks.len(), 1);
    assert!(expanded.trunks[0].expanded);
    assert_eq!(expanded.edges.len(), 3);
    let mut lane_midpoints = Vec::new();
    let mut lane_ids = Vec::new();
    for resolved in &expanded.edges {
        assert!(!resolved.is_collapsed_trunk);
        assert_eq!(resolved.trunk_id.as_deref(), Some(trunk.id.as_str()));
        let midpoint = resolved.route.label_position();
        assert_eq!(
            hit_test_edges(&state, midpoint.0, midpoint.1, 4.0),
            Some(resolved.edge_id.clone())
        );
        lane_midpoints.push(midpoint);
        lane_ids.push(resolved.edge_id.clone());
    }
    lane_ids.sort();
    assert_eq!(lane_ids, vec!["e1", "e2", "e3"]);
    let mut ys: Vec<f32> = lane_midpoints.iter().map(|point| point.1).collect();
    ys.sort_by(f32::total_cmp);
    assert!((ys[1] - ys[0] - TRUNK_LANE_GAP).abs() < 0.5);
    assert!((ys[2] - ys[1] - TRUNK_LANE_GAP).abs() < 0.5);

    let placed = layout_edge_labels(&state);
    assert_eq!(placed.len(), 3);
    assert_labels_clear_of_each_other_and_nodes(&placed, &state);
    let badge = expanded.trunks[0].badge_center;
    let badge_rect = (
        badge.x - 37.0,
        badge.y - 12.0,
        badge.x + 37.0,
        badge.y + 12.0,
    );
    for label in &placed {
        assert!(
            !rects_overlap(placed_label_rect(label), badge_rect),
            "expanded trunk label {:?} overlaps trunk badge",
            label.edge_id
        );
    }
}

#[test]
fn crossing_connector_bridges_once_over_collapsed_trunk_and_three_times_when_expanded() {
    let mut state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(140.0, 100.0),
            FlowNode::new("b", 500.0, 0.0).size(140.0, 100.0),
            FlowNode::new("c1", 290.0, -200.0).size(60.0, 60.0),
            FlowNode::new("c2", 290.0, 250.0).size(60.0, 60.0),
        ],
        vec![
            FlowEdge::new("t1", "a", "b")
                .edge_type(EdgeType::Straight)
                .floating(true),
            FlowEdge::new("t2", "a", "b")
                .edge_type(EdgeType::Straight)
                .floating(true),
            FlowEdge::new("t3", "a", "b")
                .edge_type(EdgeType::Straight)
                .floating(true),
            FlowEdge::new("cross", "c1", "c2")
                .edge_type(EdgeType::Straight)
                .floating(true),
        ],
    );
    let trunk = detect_trunks(&state).remove(0);
    assert_eq!(trunk.edge_ids.len(), 3);

    let collapsed = resolve_edges(&state, None);
    assert_eq!(collapsed.edges.len(), 2);
    assert_eq!(collapsed.crossing_points.len(), 1);
    assert_eq!(
        collapsed
            .edges
            .iter()
            .find(|edge| edge.edge_id == "t1")
            .unwrap()
            .bridge_count,
        1
    );
    assert_eq!(
        collapsed
            .edges
            .iter()
            .find(|edge| edge.edge_id == "cross")
            .unwrap()
            .bridge_count,
        0
    );

    assert!(state.toggle_trunk(trunk.id.clone()));
    let expanded = resolve_edges(&state, None);
    assert_eq!(expanded.edges.len(), 4);
    assert_eq!(expanded.crossing_points.len(), 3);
    for edge_id in ["t1", "t2", "t3"] {
        let lane = expanded
            .edges
            .iter()
            .find(|edge| edge.edge_id == edge_id)
            .unwrap();
        assert_eq!(lane.bridge_count, 1);
    }
    assert_eq!(
        expanded
            .edges
            .iter()
            .find(|edge| edge.edge_id == "cross")
            .unwrap()
            .bridge_count,
        0
    );
    let mut points: Vec<(i32, i32)> = expanded
        .crossing_points
        .iter()
        .map(|point| (point.0.round() as i32, point.1.round() as i32))
        .collect();
    points.sort();
    points.dedup();
    assert_eq!(points.len(), 3);
    assert!(points.iter().all(|point| point.0 == 320));
}

#[test]
fn manual_waypoints_and_named_port_edges_stay_out_of_shared_trunks() {
    let mut node_a = FlowNode::new("a", 0.0, 0.0).size(120.0, 80.0);
    node_a.handles = vec![HandleDef::source(HandlePosition::Right).id("out")];
    let mut node_b = FlowNode::new("b", 400.0, 0.0).size(120.0, 80.0);
    node_b.handles = vec![HandleDef::target(HandlePosition::Left).id("in")];
    let state = FlowState::new(
        vec![node_a, node_b],
        vec![
            FlowEdge::new("p1", "a", "b").edge_type(EdgeType::Straight),
            FlowEdge::new("p2", "a", "b").edge_type(EdgeType::Straight),
            FlowEdge::new("w1", "a", "b")
                .edge_type(EdgeType::Straight)
                .waypoints(vec![FlowPoint::new(250.0, 100.0)]),
            FlowEdge::new("h1", "a", "b")
                .edge_type(EdgeType::Straight)
                .source_handle("out"),
        ],
    );
    let trunks = detect_trunks(&state);
    assert_eq!(trunks.len(), 1);
    assert_eq!(trunks[0].edge_ids, vec!["p1", "p2"]);
    assert!(!trunks[0].edge_ids.contains(&"w1".into()));
    assert!(!trunks[0].edge_ids.contains(&"h1".into()));

    let only_excluded = FlowState::new(
        state.nodes.clone(),
        vec![
            FlowEdge::new("w1", "a", "b")
                .edge_type(EdgeType::Straight)
                .waypoints(vec![FlowPoint::new(250.0, 100.0)]),
            FlowEdge::new("w2", "a", "b")
                .edge_type(EdgeType::Straight)
                .waypoints(vec![FlowPoint::new(250.0, 140.0)]),
            FlowEdge::new("h1", "a", "b")
                .edge_type(EdgeType::Straight)
                .source_handle("out"),
            FlowEdge::new("h2", "a", "b")
                .edge_type(EdgeType::Straight)
                .target_handle("in"),
        ],
    );
    assert!(detect_trunks(&only_excluded).is_empty());
}

#[test]
fn sketch_edge_hops_bridges_before_sketch_strokes_are_generated() {
    let state = FlowState::new(
        vec![
            FlowNode::new("h1", 0.0, 100.0).size(60.0, 40.0),
            FlowNode::new("h2", 300.0, 100.0).size(60.0, 40.0),
            FlowNode::new("v1", 150.0, 0.0).size(60.0, 60.0),
            FlowNode::new("v2", 150.0, 300.0).size(60.0, 60.0),
        ],
        vec![
            FlowEdge::new("horizontal", "h1", "h2")
                .edge_type(EdgeType::Straight)
                .sketch(true),
            FlowEdge::new("vertical", "v1", "v2")
                .edge_type(EdgeType::Straight)
                .floating(true),
        ],
    );
    let scene = resolve_edges(&state, None);
    let horizontal = scene
        .edges
        .iter()
        .find(|edge| edge.edge_id == "horizontal")
        .unwrap();
    assert_eq!(horizontal.bridge_count, 1);
    let EdgeRoute::Sketch { markers, .. } = &horizontal.route else {
        panic!("sketch edge should resolve to sketch strokes after bridge injection");
    };
    assert_eq!(markers[0].0, (60.0, 120.0));
    assert_eq!(markers[1].0, (300.0, 120.0));
}

#[test]
fn floating_edges_pin_named_ports_and_aim_unnamed_ends_at_named_ports() {
    let source = FlowNode::new("s", 0.0, 0.0)
        .size(100.0, 100.0)
        .handles(vec![
            HandleDef::source(HandlePosition::Right).id("out"),
            HandleDef::source(HandlePosition::Bottom).id("lower"),
        ]);
    let target = FlowNode::new("t", 400.0, 0.0)
        .size(100.0, 100.0)
        .handles(vec![
            HandleDef::target(HandlePosition::Left).id("in"),
            HandleDef::target(HandlePosition::Top).id("top"),
        ]);
    let pinned = FlowEdge::new("pin", "s", "t")
        .floating(true)
        .source_handle("lower")
        .target_handle("top");
    let half_named = FlowEdge::new("half", "s", "t")
        .floating(true)
        .target_handle("top");
    let plain = FlowEdge::new("plain", "s", "t").floating(true);
    let state = FlowState::new(
        vec![source, target],
        vec![pinned.clone(), half_named.clone(), plain.clone()],
    );

    let (src, src_side, dst, dst_side) = edge_endpoints(&state, &pinned).unwrap();
    assert_eq!((src, src_side), ((50.0, 100.0), HandlePosition::Bottom));
    assert_eq!((dst, dst_side), ((450.0, 0.0), HandlePosition::Top));

    let (src, src_side, dst, dst_side) = edge_endpoints(&state, &half_named).unwrap();
    assert_eq!(src_side, HandlePosition::Right);
    assert!((src.0 - 100.0).abs() < 0.001);
    assert!((src.1 - 43.75).abs() < 0.001, "got {src:?}");
    assert_eq!((dst, dst_side), ((450.0, 0.0), HandlePosition::Top));

    let (src, src_side, dst, dst_side) = edge_endpoints(&state, &plain).unwrap();
    assert_eq!((src, src_side), ((100.0, 50.0), HandlePosition::Right));
    assert_eq!((dst, dst_side), ((400.0, 50.0), HandlePosition::Left));

    let multi_source = FlowNode::new("m", 0.0, 0.0)
        .size(100.0, 100.0)
        .handles(vec![
            HandleDef::source(HandlePosition::Right).id("first"),
            HandleDef::source(HandlePosition::Right).id("second"),
        ]);
    let multi_target = FlowNode::new("n", 300.0, 0.0).size(100.0, 100.0);
    let first = FlowEdge::new("first", "m", "n")
        .floating(true)
        .source_handle("first");
    let second = FlowEdge::new("second", "m", "n")
        .floating(true)
        .source_handle("second");
    let multi = FlowState::new(
        vec![multi_source, multi_target],
        vec![first.clone(), second.clone()],
    );
    assert_eq!(edge_endpoints(&multi, &first).unwrap().0, (100.0, 14.0));
    assert_eq!(edge_endpoints(&multi, &second).unwrap().0, (100.0, 86.0));
}

#[test]
fn cardinality_edges_are_excluded_from_shared_trunks() {
    let nodes = vec![
        FlowNode::new("a", 0.0, 0.0).size(120.0, 80.0),
        FlowNode::new("b", 500.0, 0.0).size(120.0, 80.0),
    ];
    let source_card = FlowState::new(
        nodes.clone(),
        vec![
            FlowEdge::new("c", "a", "b")
                .edge_type(EdgeType::Straight)
                .source_cardinality("1"),
            FlowEdge::new("p", "a", "b").edge_type(EdgeType::Straight),
        ],
    );
    assert!(detect_trunks(&source_card).is_empty());

    let mixed = FlowState::new(
        nodes,
        vec![
            FlowEdge::new("s", "a", "b")
                .edge_type(EdgeType::Straight)
                .source_cardinality("1"),
            FlowEdge::new("t", "a", "b")
                .edge_type(EdgeType::Straight)
                .target_cardinality("0..*"),
            FlowEdge::new("p1", "a", "b").edge_type(EdgeType::Straight),
            FlowEdge::new("p2", "a", "b").edge_type(EdgeType::Straight),
        ],
    );
    let trunks = detect_trunks(&mixed);
    assert_eq!(trunks.len(), 1);
    assert_eq!(trunks[0].edge_ids, vec!["p1", "p2"]);
}

fn cardinality_rect(placed: &PlacedCardinality) -> (f32, f32, f32, f32) {
    (
        placed.center.0 - placed.size.0 * 0.5,
        placed.center.1 - placed.size.1 * 0.5,
        placed.center.0 + placed.size.0 * 0.5,
        placed.center.1 + placed.size.1 * 0.5,
    )
}

#[test]
fn cardinality_layout_places_tags_clear_of_cards_arrows_and_siblings() {
    let state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(100.0, 50.0),
            FlowNode::new("b", 500.0, 0.0).size(100.0, 50.0),
        ],
        vec![
            FlowEdge::new("e1", "a", "b")
                .edge_type(EdgeType::Straight)
                .source_cardinality("1")
                .target_cardinality("0..*"),
            FlowEdge::new("e2", "a", "b")
                .edge_type(EdgeType::Straight)
                .source_cardinality("0..1")
                .target_cardinality("*"),
        ],
    );
    let placed = layout_edge_cardinalities(&state);
    assert_eq!(placed.len(), 4);
    assert_eq!(placed, layout_edge_cardinalities(&state));
    let e1_source = placed
        .iter()
        .find(|p| p.edge_id == "e1" && p.is_source)
        .unwrap();
    let e1_target = placed
        .iter()
        .find(|p| p.edge_id == "e1" && !p.is_source)
        .unwrap();
    let e2_source = placed
        .iter()
        .find(|p| p.edge_id == "e2" && p.is_source)
        .unwrap();
    let e2_target = placed
        .iter()
        .find(|p| p.edge_id == "e2" && !p.is_source)
        .unwrap();
    assert_eq!(e1_source.text.as_ref(), "1");
    assert_eq!(e1_target.text.as_ref(), "0..*");
    assert_eq!(e1_source.size, (18.0, 16.0));
    assert!((e1_target.size.0 - (4.0 * 6.8 + 10.0)).abs() < 0.01);
    assert!(e1_source.center.1 < e2_source.center.1);
    assert!(e1_target.center.1 < e2_target.center.1);

    let node_rects: Vec<(f32, f32, f32, f32)> = state
        .nodes
        .iter()
        .map(|node| {
            let (w, h) = node.dimensions();
            (
                node.position.x - 4.0,
                node.position.y - 4.0,
                node.position.x + w + 4.0,
                node.position.y + h + 4.0,
            )
        })
        .collect();
    for (index, item) in placed.iter().enumerate() {
        let rect = cardinality_rect(item);
        for obstacle in &node_rects {
            assert!(
                !rects_overlap(rect, *obstacle),
                "cardinality {:?} overlaps a card: {rect:?} vs {obstacle:?}",
                item.edge_id
            );
        }
        for other in &placed[index + 1..] {
            assert!(
                !rects_overlap(rect, cardinality_rect(other)),
                "cardinality tags overlap: {:?} and {:?}",
                item.edge_id,
                other.edge_id
            );
        }
        let edge = state
            .edges
            .iter()
            .find(|edge| edge.id == item.edge_id)
            .unwrap();
        let route = world_route(&state, edge).unwrap();
        let [start, end] = route.marker_anchors();
        let tip = if item.is_source { start.0 } else { end.0 };
        let distance = (item.center.0 - tip.0).hypot(item.center.1 - tip.1);
        assert!(
            distance > 15.0,
            "cardinality tag should clear the arrow tip, got distance {distance}"
        );
        if item.is_source {
            assert!(item.center.0 > tip.0);
        } else {
            assert!(item.center.0 < tip.0);
        }
    }
}

#[test]
fn connector_labels_avoid_endpoint_cardinality_tags() {
    let state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(100.0, 50.0),
            FlowNode::new("b", 500.0, 0.0).size(100.0, 50.0),
        ],
        vec![
            FlowEdge::new("e", "a", "b")
                .edge_type(EdgeType::Straight)
                .source_cardinality("1")
                .extra_labels(vec![EdgeLabel::new("near", "Near", 0.05)]),
        ],
    );
    let cardinalities = layout_edge_cardinalities(&state);
    assert_eq!(cardinalities.len(), 1);
    let labels = layout_edge_labels(&state);
    assert_eq!(labels.len(), 1);
    let card_rect = cardinality_rect(&cardinalities[0]);
    let label_rect = placed_label_rect(&labels[0]);
    assert!(
        !rects_overlap(card_rect, label_rect),
        "label {label_rect:?} overlaps cardinality {card_rect:?}"
    );
}

#[test]
fn sketch_strokes_scaled_scales_amplitude_clamps_and_keeps_endpoints() {
    let line = [(0.0, 0.0), (300.0, 0.0)];
    let full = sketch_strokes_scaled(&line, 1.0);
    assert_eq!(full, sketch_strokes(&line));
    assert_eq!(full, sketch_strokes_scaled(&line, 1.0));

    let half = sketch_strokes_scaled(&line, 0.5);
    let double = sketch_strokes_scaled(&line, 2.0);
    for pass in 0..2 {
        assert_eq!(half[pass].len(), full[pass].len());
        assert_eq!(half[pass][0], line[0]);
        assert_eq!(half[pass][half[pass].len() - 1], line[line.len() - 1]);
        assert_eq!(double[pass][0], line[0]);
        assert_eq!(double[pass][double[pass].len() - 1], line[1]);
        for (index, point) in half[pass]
            .iter()
            .enumerate()
            .skip(1)
            .take(full[pass].len() - 2)
        {
            let expected = full[pass][index].1 * 0.5;
            assert!(
                (point.1 - expected).abs() < 1e-5,
                "half amplitude should scale lateral offset on pass {pass} index {index}"
            );
            let expected_double = full[pass][index].1 * 2.0;
            assert!(
                (double[pass][index].1 - expected_double).abs() < 1e-4,
                "double amplitude should scale lateral offset on pass {pass} index {index}"
            );
        }
    }

    // Out-of-range amplitudes clamp to [0.15, 2.0].
    assert_eq!(
        sketch_strokes_scaled(&line, 0.0),
        sketch_strokes_scaled(&line, 0.15)
    );
    assert_eq!(
        sketch_strokes_scaled(&line, -4.0),
        sketch_strokes_scaled(&line, 0.15)
    );
    assert_eq!(
        sketch_strokes_scaled(&line, 100.0),
        sketch_strokes_scaled(&line, 2.0)
    );
    assert_eq!(sketch_strokes_scaled(&[], 0.5), [Vec::new(), Vec::new()]);
    let single = [(5.0, 6.0)];
    assert_eq!(
        sketch_strokes_scaled(&single, 0.5),
        [vec![(5.0, 6.0)], vec![(5.0, 6.0)]]
    );
}

#[test]
fn sketch_stroke_widths_scaled_custom_secondary_ratio_and_floor() {
    assert_eq!(sketch_stroke_widths(2.0), [2.0, 1.24]);
    assert_eq!(sketch_stroke_widths_scaled(2.0, 0.62), [2.0, 1.24]);
    let marker = sketch_stroke_widths_scaled(2.0, 0.78);
    assert_eq!(marker[0], 2.0);
    assert!((marker[1] - 1.56).abs() < 1e-6);
    let notebook = sketch_stroke_widths_scaled(2.0, 0.35);
    assert!((notebook[1] - 0.7).abs() < 1e-6);
    let floored = sketch_stroke_widths_scaled(0.5, 0.35);
    assert_eq!(floored, [0.5, 0.5]);
}

#[test]
fn visual_styles_control_edge_stroke_scale_and_sketch_roughness() {
    let make_state = || {
        FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(100.0, 60.0),
                FlowNode::new("b", 400.0, 0.0).size(100.0, 60.0),
            ],
            vec![FlowEdge::new("e", "a", "b").edge_type(EdgeType::Straight)],
        )
    };
    let cases = [
        (VisualStyle::Clean, 1.0, None),
        (VisualStyle::Pencil, 1.0, Some(0.62)),
        (VisualStyle::Marker, 1.65, Some(0.78)),
        (VisualStyle::Notebook, 0.95, Some(0.35)),
        (VisualStyle::Blueprint, 0.95, None),
        (VisualStyle::Architectural, 0.9, None),
        (VisualStyle::Comic, 1.45, None),
    ];
    let mut pencil_deviation = 0.0_f32;
    let mut marker_deviation = 0.0_f32;
    for (style, expected_scale, expected_ratio) in cases {
        let mut state = make_state();
        state.style = style;
        let scene = resolve_edges(&state, None);
        assert_eq!(scene.edges.len(), 1);
        let resolved = &scene.edges[0];
        assert!(
            (resolved.stroke_scale - expected_scale).abs() < 1e-6,
            "{style:?} stroke scale"
        );
        assert_eq!(
            resolved.sketch,
            expected_ratio.is_some(),
            "{style:?} sketch flag"
        );
        match &resolved.route {
            EdgeRoute::Sketch {
                strokes,
                second_ratio,
                ..
            } => {
                assert_eq!(Some(*second_ratio), expected_ratio, "{style:?} ratio");
                let deviation = strokes[0]
                    .iter()
                    .map(|(_, y)| y.abs())
                    .fold(0.0_f32, f32::max);
                if style == VisualStyle::Pencil {
                    pencil_deviation = deviation;
                } else if style == VisualStyle::Marker {
                    marker_deviation = deviation;
                }
            }
            EdgeRoute::Polyline(_) => assert_eq!(expected_ratio, None, "{style:?} polyline"),
            EdgeRoute::Cubic(_) => panic!("straight edge should not be cubic"),
        }
        let world = world_route(&state, &state.edges[0]).expect("world route");
        assert_eq!(
            matches!(world, EdgeRoute::Sketch { .. }),
            expected_ratio.is_some(),
            "{style:?} world route"
        );
    }
    assert!(
        marker_deviation > 0.0 && pencil_deviation > 0.0,
        "sketched styles should bow strokes"
    );
    assert!(
        marker_deviation < pencil_deviation,
        "marker should have tighter sketch amplitude than pencil: {marker_deviation} vs {pencil_deviation}"
    );
}

#[test]
fn legacy_sketch_flags_resolve_as_pencil_and_clear_when_style_overrides() {
    let mut state = FlowState::new(
        vec![
            FlowNode::new("a", 0.0, 0.0).size(100.0, 60.0),
            FlowNode::new("b", 400.0, 0.0).size(100.0, 60.0),
        ],
        vec![
            FlowEdge::new("legacy", "a", "b")
                .edge_type(EdgeType::Straight)
                .sketch(true),
        ],
    );
    let scene = resolve_edges(&state, None);
    assert!(scene.edges[0].sketch);
    assert!((scene.edges[0].stroke_scale - 1.0).abs() < 1e-6);
    let EdgeRoute::Sketch { second_ratio, .. } = &scene.edges[0].route else {
        panic!("legacy sketch edge should resolve to sketch route");
    };
    assert_eq!(*second_ratio, 0.62);

    state.style = VisualStyle::Blueprint;
    let scene = resolve_edges(&state, None);
    assert!(!scene.edges[0].sketch);
    assert!(matches!(scene.edges[0].route, EdgeRoute::Polyline(_)));
    assert!((scene.edges[0].stroke_scale - 0.95).abs() < 1e-6);
}

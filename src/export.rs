use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

use resvg::{tiny_skia, usvg};

use crate::edges::{EdgeRoute, RouteBounds, sketch_stroke_widths};
use crate::{EdgeLabelTarget, FlowPoint, FlowState, MarkerType, NodeShape};

impl FlowState {
    /// Export a standalone SVG of the document. Custom GPUI widgets are represented by
    /// their document shape and label. Animation is represented by a static dashed path.
    pub fn export_svg(&self, dark_theme: bool) -> String {
        self.export_svg_with_nodes(dark_theme, |_| None)
    }

    /// Supply trusted SVG fragments in world coordinates for custom nodes.
    /// Returning `None` uses the standard shape and label.
    pub fn export_svg_with_nodes(
        &self,
        dark_theme: bool,
        render: impl Fn(&crate::FlowNode) -> Option<String>,
    ) -> String {
        self.export_svg_inner(dark_theme, true, render)
    }

    /// Export an SVG without a background rectangle, while keeping the resolved
    /// paper color behind edge label halos.
    pub fn export_svg_transparent(
        &self,
        dark_theme: bool,
        render: impl Fn(&crate::FlowNode) -> Option<String>,
    ) -> String {
        self.export_svg_inner(dark_theme, false, render)
    }

    fn export_svg_inner(
        &self,
        dark_theme: bool,
        include_background: bool,
        render: impl Fn(&crate::FlowNode) -> Option<String>,
    ) -> String {
        let (default_bg, default_grid, fill, border, text, edge_color) = if dark_theme {
            (0x16181d, 0x334155, 0x22262f, 0x475569, 0xf8fafc, 0x94a3b8)
        } else {
            (0xf8fafc, 0xcbd5e1, 0xffffff, 0xcbd5e1, 0x0f172a, 0x64748b)
        };
        let (background, _, _) = self.paper.resolve_colors(default_bg, default_grid);
        let scene = crate::edges::resolve_edges(self, None);
        let placed_labels = crate::edges::layout_edge_labels(self);
        let mut bounds: Option<RouteBounds> = None;
        let mut paths = String::new();
        let mut badges = String::new();
        let mut labels = String::new();
        for resolved in &scene.edges {
            if resolved.temporary {
                continue;
            }
            let route = &resolved.route;
            include_bounds(&mut bounds, route.bounds());
            let color = resolved.color.unwrap_or(edge_color);
            let stroke = resolved.stroke_width;
            let dash = if resolved.dashed {
                r#" stroke-dasharray="7 5""#
            } else {
                ""
            };
            let edge_attr = escape(resolved.edge_id.as_ref());
            let mut edge_paths = String::new();
            match route {
                EdgeRoute::Cubic(path) => {
                    let (x, y) = path.source;
                    let (a, b) = path.source_control;
                    let (c, d) = path.target_control;
                    let (end_x, end_y) = path.target;
                    let _ = writeln!(
                        edge_paths,
                        r##"<path fill="none" stroke="#{color:06x}" stroke-width="{stroke}"{dash} d="M {x} {y} C {a} {b} {c} {d} {end_x} {end_y}"/>"##
                    );
                }
                EdgeRoute::Polyline(points) => {
                    let _ = write!(
                        edge_paths,
                        r##"<path fill="none" stroke="#{color:06x}" stroke-width="{stroke}"{dash} d=""##
                    );
                    write_polyline_d(&mut edge_paths, points);
                    edge_paths.push_str("\"/>\n");
                }
                EdgeRoute::Sketch { strokes, .. } => {
                    let widths = sketch_stroke_widths(stroke);
                    for (points, width) in strokes.iter().zip(widths) {
                        if points.is_empty() {
                            continue;
                        }
                        let _ = write!(
                            edge_paths,
                            r##"<path fill="none" stroke="#{color:06x}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"{dash} d=""##
                        );
                        write_polyline_d(&mut edge_paths, points);
                        edge_paths.push_str("\"/>\n");
                    }
                }
            }
            let [start, end] = route.marker_anchors();
            write_marker(&mut edge_paths, resolved.marker_start, start, color);
            write_marker(&mut edge_paths, resolved.marker_end, end, color);
            let mut group_attrs = format!(r##"data-edge-id="{edge_attr}""##);
            if resolved.bridge_count > 0 {
                let _ = write!(
                    group_attrs,
                    r##" data-bridges="{}""##,
                    resolved.bridge_count
                );
            }
            if resolved.is_collapsed_trunk
                && let Some(trunk_id) = &resolved.trunk_id
            {
                let _ = write!(
                    group_attrs,
                    r##" data-trunk-id="{}" data-trunk-count="{}" data-trunk-expanded="0""##,
                    escape(trunk_id),
                    resolved.member_ids.len()
                );
            }
            let _ = writeln!(paths, "<g {group_attrs}>{edge_paths}</g>");
        }
        for trunk in scene.trunks.iter().filter(|trunk| !trunk.expanded) {
            let cx = trunk.badge_center.x;
            let cy = trunk.badge_center.y;
            let x = cx - 37.0;
            let y = cy - 12.0;
            include_bounds(
                &mut bounds,
                RouteBounds {
                    min_x: x,
                    min_y: y,
                    max_x: x + 74.0,
                    max_y: y + 24.0,
                },
            );
            let badge_id = escape(&trunk.id);
            let count = trunk.edge_ids.len();
            let ink = crate::readable_ink(background);
            let _ = write!(
                badges,
                r##"<g data-trunk-badge="{badge_id}" data-trunk-count="{count}" data-trunk-expanded="0"><rect x="{x}" y="{y}" width="74" height="24" rx="10" fill="#{background:06x}" stroke="#{border:06x}"/><text x="{cx}" y="{}" fill="#{ink:06x}" data-detail="service">{count} links</text></g>"##,
                cy + 4.0
            );
        }
        for placed in &placed_labels {
            let (w, h) = placed.size;
            let cx = placed.center.x;
            let cy = placed.center.y;
            include_bounds(
                &mut bounds,
                RouteBounds {
                    min_x: cx - w * 0.5,
                    min_y: cy - h * 0.5,
                    max_x: cx + w * 0.5,
                    max_y: cy + h * 0.5,
                },
            );
            let edge_attr = escape(placed.edge_id.as_ref());
            let label_attr = match &placed.target {
                EdgeLabelTarget::Primary => "primary".to_string(),
                EdgeLabelTarget::Extra(id) => escape(id.as_ref()),
            };
            let label_text = escape(&placed.text);
            let _ = write!(
                labels,
                r##"<g data-edge-id="{edge_attr}" data-edge-label="1" data-label-id="{label_attr}"><text x="{cx}" y="{cy}" fill="#{text:06x}" stroke="#{background:06x}" stroke-width="3" data-detail="service">{label_text}</text><text x="{cx}" y="{cy}" fill="#{text:06x}" data-detail="service">{label_text}</text></g>"##
            );
        }
        let mut nodes: Vec<_> = self.nodes.iter().filter(|node| !node.hidden).collect();
        nodes.sort_by_key(|node| node.z_index);
        let mut shapes = String::new();
        let mut frames = String::new();
        for node in nodes {
            let FlowPoint { x, y } = node.position;
            let (width, height) = node.dimensions();
            let cx = x + width * 0.5;
            let cy = y + height * 0.5;
            include_bounds(
                &mut bounds,
                RouteBounds {
                    min_x: x,
                    min_y: y,
                    max_x: x + width,
                    max_y: y + height,
                },
            );
            if let Some(fragment) = render(node) {
                if node.z_index < 0 {
                    frames.push_str(&fragment);
                } else {
                    shapes.push_str(&fragment);
                }
                continue;
            }
            let fill = node.fill_color.unwrap_or(fill);
            let border = node.stroke_color.unwrap_or(border);
            let stroke = node.shape_style.width(1.5);
            let opacity = node.shape_style.alpha();
            let style = format!(
                r##"fill="#{fill:06x}" stroke="#{border:06x}" stroke-width="{stroke}" opacity="{opacity}""##
            );
            match node.shape.unwrap_or(NodeShape::RoundedRect) {
                NodeShape::Rectangle | NodeShape::RoundedRect => {
                    let radius = node.shape_style.radius.unwrap_or(
                        if node.shape == Some(NodeShape::Rectangle) {
                            0
                        } else {
                            8
                        },
                    );
                    let _ = write!(
                        shapes,
                        r#"<rect x="{x}" y="{y}" width="{width}" height="{height}" rx="{radius}" {style}/>"#
                    );
                }
                NodeShape::Ellipse => {
                    let _ = write!(
                        shapes,
                        r#"<ellipse cx="{cx}" cy="{cy}" rx="{}" ry="{}" {style}/>"#,
                        width * 0.5,
                        height * 0.5
                    );
                }
                NodeShape::Diamond => {
                    let _ = write!(
                        shapes,
                        r#"<polygon points="{cx},{y} {},{cy} {cx},{} {x},{cy}" {style}/>"#,
                        x + width,
                        y + height
                    );
                }
                NodeShape::Text => {}
            }
            let _ = write!(
                shapes,
                r##"<text x="{cx}" y="{}" fill="#{text:06x}">{}</text>"##,
                cy + 4.0,
                escape(&node.label)
            );
        }
        let RouteBounds {
            min_x,
            min_y,
            max_x,
            max_y,
        } = bounds.unwrap_or(RouteBounds {
            min_x: 0.0,
            min_y: 0.0,
            max_x: 328.0,
            max_y: 168.0,
        });
        let x = min_x - 36.0;
        let y = min_y - 36.0;
        let width = (max_x - min_x + 72.0).max(1.0);
        let height = (max_y - min_y + 72.0).max(1.0);
        let background_rect = if include_background {
            format!(
                "<rect x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" fill=\"#{background:06x}\"/>\n"
            )
        } else {
            String::new()
        };
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="{x} {y} {width} {height}">
{background_rect}<g font-family="sans-serif" font-size="13" text-anchor="middle">{frames}{paths}{badges}{shapes}{labels}</g>
</svg>"##
        )
    }

    /// Rasterize the same document representation as SVG, capped at 1600 × 1200.
    /// Returns an empty vector when the document cannot be rendered.
    pub fn export_png(&self, dark_theme: bool) -> Vec<u8> {
        static SYSTEM_FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
        let options = usvg::Options {
            fontdb: SYSTEM_FONTS
                .get_or_init(|| {
                    let mut fonts = usvg::fontdb::Database::new();
                    fonts.load_system_fonts();
                    Arc::new(fonts)
                })
                .clone(),
            ..usvg::Options::default()
        };
        let svg = self.export_svg(dark_theme);
        let Ok(tree) = usvg::Tree::from_str(&svg, &options) else {
            return Vec::new();
        };
        let width = tree.size().width();
        let height = tree.size().height();
        let scale = (1600.0 / width).min(1200.0 / height).min(1.0);
        let Some(mut pixmap) = tiny_skia::Pixmap::new(
            (width * scale).ceil() as u32,
            (height * scale).ceil() as u32,
        ) else {
            return Vec::new();
        };
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        pixmap.encode_png().unwrap_or_default()
    }
}

fn write_polyline_d(svg: &mut String, points: &[(f32, f32)]) {
    let Some(&(x, y)) = points.first() else {
        return;
    };
    let _ = write!(svg, "M {x} {y}");
    for &(x, y) in &points[1..] {
        let _ = write!(svg, " L {x} {y}");
    }
}

fn include_bounds(bounds: &mut Option<RouteBounds>, other: RouteBounds) {
    let Some(bounds) = bounds else {
        *bounds = Some(other);
        return;
    };
    bounds.min_x = bounds.min_x.min(other.min_x);
    bounds.min_y = bounds.min_y.min(other.min_y);
    bounds.max_x = bounds.max_x.max(other.max_x);
    bounds.max_y = bounds.max_y.max(other.max_y);
}

fn write_marker(
    svg: &mut String,
    marker: MarkerType,
    ((x, y), (inner_x, inner_y)): ((f32, f32), (f32, f32)),
    color: u32,
) {
    let (path, fill) = match marker {
        MarkerType::None => return,
        MarkerType::ArrowClosed => ("M 0 0 L -9 -4 L -9 4 Z", format!("#{color:06x}")),
        MarkerType::ArrowOpen => ("M -9 -4 L 0 0 L -9 4", "none".to_string()),
        MarkerType::Diamond => ("M 0 0 L -6 -4 L -12 0 L -6 4 Z", format!("#{color:06x}")),
    };
    let angle = (y - inner_y).atan2(x - inner_x).to_degrees();
    let _ = write!(
        svg,
        r##"<path transform="translate({x} {y}) rotate({angle})" fill="{fill}" stroke="#{color:06x}" d="{path}"/>"##
    );
}

fn escape(text: &str) -> String {
    text.replace(
        |c: char| {
            (c.is_control() && !['\t', '\n', '\r'].contains(&c))
                || ['\u{fffe}', '\u{ffff}'].contains(&c)
        },
        "\u{fffd}",
    )
    .replace('&', "&amp;")
    .replace('<', "&lt;")
    .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edges::world_route;
    use crate::{EdgeLabel, EdgeType, FlowEdge, FlowNode, Paper, PaperPattern, PaperTone};

    #[test]
    fn vector_and_raster_export_preserve_shape_labels_and_route() {
        let make_state = |label| {
            let source = FlowNode::new("source", 0.0, 0.0)
                .size(120.0, 40.0)
                .shape(NodeShape::Ellipse)
                .label(label);
            let target = FlowNode::new("target", 300.0, 100.0).size(120.0, 40.0);
            let edge = FlowEdge::new("edge", "source", "target")
                .edge_type(EdgeType::Straight)
                .marker_end(MarkerType::None)
                .waypoints(vec![FlowPoint::new(200.0, 130.0)]);
            FlowState::new(vec![source, target], vec![edge])
        };
        let state = make_state("Build & test");
        let svg = state.export_svg(false);
        assert!(svg.contains("<ellipse"));
        assert!(svg.contains("Build &amp; test"));
        assert!(svg.contains("L 200 130"));
        assert!(!svg.contains("rotate("));
        let rendered = tiny_skia::Pixmap::decode_png(&state.export_png(false)).expect("decode PNG");
        let unlabeled =
            tiny_skia::Pixmap::decode_png(&make_state("").export_png(false)).expect("decode PNG");
        assert_ne!(rendered.data(), unlabeled.data());
    }

    #[test]
    fn sketch_edge_svg_export_emits_two_shared_strokes_with_dashes_markers_and_label() {
        let make_state = |sketch| {
            let source = FlowNode::new("source", 0.0, 0.0).size(120.0, 40.0);
            let target = FlowNode::new("target", 320.0, 80.0).size(120.0, 40.0);
            let edge = FlowEdge::new("edge", "source", "target")
                .edge_type(EdgeType::Straight)
                .dashed(true)
                .sketch(sketch)
                .marker_start(MarkerType::Diamond)
                .marker_end(MarkerType::ArrowClosed)
                .label("Rough");
            FlowState::new(vec![source, target], vec![edge])
        };

        let plain_state = make_state(false);
        let plain_svg = plain_state.export_svg(false);
        assert_eq!(plain_svg.matches(r#"<path fill="none""#).count(), 1);

        let sketch_state = make_state(true);
        let sketch_svg = sketch_state.export_svg(false);
        assert_eq!(sketch_svg.matches(r#"<path fill="none""#).count(), 2);
        assert_eq!(sketch_svg.matches(r#"stroke-dasharray="7 5""#).count(), 2);
        assert_eq!(sketch_svg.matches("rotate(").count(), 2);
        assert!(sketch_svg.contains("Rough"));

        let EdgeRoute::Sketch { strokes, .. } =
            world_route(&sketch_state, &sketch_state.edges[0]).expect("sketch route")
        else {
            panic!("expected sketch route");
        };
        for stroke in &strokes {
            let mut expected_d = String::new();
            write_polyline_d(&mut expected_d, stroke);
            assert!(
                sketch_svg.contains(&expected_d),
                "SVG should contain shared world-space sketch stroke"
            );
        }

        let plain_png =
            tiny_skia::Pixmap::decode_png(&plain_state.export_png(false)).expect("plain PNG");
        let sketch_png =
            tiny_skia::Pixmap::decode_png(&sketch_state.export_png(false)).expect("sketch PNG");
        assert_ne!(plain_png.data(), sketch_png.data());
    }

    #[test]
    fn export_svg_uses_paper_tone_background_and_transparent_export_keeps_halo() {
        let source = FlowNode::new("source", 0.0, 0.0)
            .size(120.0, 40.0)
            .shape(NodeShape::Ellipse);
        let target = FlowNode::new("target", 300.0, 100.0)
            .size(120.0, 40.0)
            .shape(NodeShape::Ellipse);
        let edge = FlowEdge::new("edge", "source", "target")
            .edge_type(EdgeType::Straight)
            .label("Paper");
        let mut state = FlowState::new(vec![source, target], vec![edge]);

        let default_light = state.export_svg(false);
        assert!(default_light.contains(r##"fill="#f8fafc"/>"##));
        let default_dark = state.export_svg(true);
        assert!(default_dark.contains(r##"fill="#16181d"/>"##));

        state.paper = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        };
        let warm_light = state.export_svg(false);
        assert!(warm_light.contains(r##"fill="#f6ecd8"/>"##));
        assert!(!warm_light.contains(r##"fill="#f8fafc"/>"##));
        let warm_dark = state.export_svg(true);
        assert!(warm_dark.contains(r##"fill="#231d16"/>"##));

        state.paper = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Cool,
        };
        let cool_light = state.export_svg(false);
        assert!(cool_light.contains(r##"fill="#ecf3fb"/>"##));
        let cool_dark = state.export_svg(true);
        assert!(cool_dark.contains(r##"fill="#131b26"/>"##));

        state.paper = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        };
        let transparent = state.export_svg_transparent(false, |_| None);
        assert!(!transparent.contains("<rect"));
        assert!(!transparent.contains(r##"fill="#f6ecd8""##));
        assert!(transparent.contains(r##"stroke="#f6ecd8" stroke-width="3""##));
        let opaque = state.export_svg_with_nodes(false, |_| None);
        assert_eq!(opaque.matches("<rect").count(), 1);
        assert!(opaque.contains(r##"fill="#f6ecd8"/>"##));
        assert!(opaque.contains(r##"stroke="#f6ecd8" stroke-width="3""##));
    }

    #[test]
    fn svg_export_renders_proxied_external_edges_and_omits_hidden_internal_edges() {
        let boundary = FlowNode::new("boundary", 0.0, 0.0)
            .size(600.0, 400.0)
            .node_type("Boundary");
        let mut child = FlowNode::new("child", 400.0, 300.0)
            .size(120.0, 60.0)
            .label("HiddenChild");
        child.parent_id = Some("boundary".into());
        let mut other_child = FlowNode::new("other", 40.0, 60.0)
            .size(120.0, 60.0)
            .label("HiddenOther");
        other_child.parent_id = Some("boundary".into());
        let outside = FlowNode::new("out", 900.0, 0.0)
            .size(120.0, 60.0)
            .label("Outside");
        let external = FlowEdge::new("external", "child", "out")
            .edge_type(EdgeType::Straight)
            .label("External RPC");
        let internal = FlowEdge::new("internal", "child", "other")
            .edge_type(EdgeType::Straight)
            .label("Internal RPC");
        let mut state = FlowState::new(
            vec![boundary, child, other_child, outside],
            vec![external, internal],
        );
        assert!(state.set_boundary_collapsed("boundary", true));

        let svg = state.export_svg_with_nodes(false, |_| None);
        assert!(svg.contains("External RPC"));
        assert!(!svg.contains("Internal RPC"));
        assert!(!svg.contains("HiddenChild"));
        assert!(!svg.contains("HiddenOther"));
        assert!(svg.contains("Outside"));

        let (source_point, _, target_point, _) =
            crate::edges::edge_endpoints(&state, &state.edges[0]).expect("proxied endpoints");
        assert!(
            source_point.0 > 223.0
                && source_point.0 <= 224.001
                && (0.0..=84.0).contains(&source_point.1),
            "proxied source should attach to collapsed boundary perimeter, got {source_point:?}"
        );
        assert!((source_point.0 - 400.0).abs() > 1.0);
        assert_eq!(target_point, (900.0, 30.0));
    }

    #[test]
    fn edge_label_text_elements_carry_service_detail_marker() {
        let source = FlowNode::new("source", 0.0, 0.0).size(120.0, 40.0);
        let target = FlowNode::new("target", 300.0, 100.0).size(120.0, 40.0);
        let edge = FlowEdge::new("edge", "source", "target")
            .edge_type(EdgeType::Straight)
            .label("RPC");
        let state = FlowState::new(vec![source, target], vec![edge]);
        let svg = state.export_svg(false);
        assert_eq!(svg.matches(r#"data-detail="service""#).count(), 2);
        assert_eq!(
            svg.matches(r#"stroke-width="3" data-detail="service">RPC</text>"#)
                .count(),
            1
        );
        assert_eq!(
            svg.matches(r##"fill="#0f172a" data-detail="service">RPC</text>"##)
                .count(),
            1
        );
    }

    #[test]
    fn svg_export_wraps_edges_and_labels_with_edge_ids() {
        let source = FlowNode::new("source", 0.0, 0.0).size(120.0, 40.0);
        let target = FlowNode::new("target", 300.0, 100.0).size(120.0, 40.0);
        let edge = FlowEdge::new("edge & <id>", "source", "target")
            .edge_type(EdgeType::Straight)
            .label("RPC <call>");
        let state = FlowState::new(vec![source, target], vec![edge]);
        let svgs = [
            state.export_svg(false),
            state.export_svg_transparent(false, |_| None),
        ];
        for svg in svgs {
            assert_eq!(
                svg.matches(r##"<g data-edge-id="edge &amp; &lt;id&gt;">"##)
                    .count(),
                1,
                "route group should carry escaped data-edge-id"
            );
            assert_eq!(
                svg.matches(
                    r##"<g data-edge-id="edge &amp; &lt;id&gt;" data-edge-label="1" data-label-id="primary">"##,
                )
                .count(),
                1,
                "label group should carry escaped data-edge-id and data-edge-label"
            );
            assert_eq!(svg.matches(r#"data-detail="service""#).count(), 2);
            assert!(svg.contains("RPC &lt;call&gt;"));
        }
    }

    #[test]
    fn export_svg_emits_all_connector_labels_without_overlap() {
        let source = FlowNode::new("source", 0.0, 0.0).size(100.0, 50.0);
        let target = FlowNode::new("target", 700.0, 0.0).size(100.0, 50.0);
        let edge = FlowEdge::new("edge", "source", "target")
            .edge_type(EdgeType::Straight)
            .label("Primary")
            .extra_labels(vec![
                EdgeLabel::new("lbl-1", "1:N", 0.5),
                EdgeLabel::new("lbl-2", "proto <x>", 0.5),
            ]);
        let state = FlowState::new(vec![source, target], vec![edge]);
        let placed = crate::edges::layout_edge_labels(&state);
        assert_eq!(placed.len(), 3);
        let svg = state.export_svg(false);
        assert_eq!(svg.matches(r#"data-edge-label="1""#).count(), 3);
        assert_eq!(svg.matches(r#"data-label-id="primary""#).count(), 1);
        assert_eq!(svg.matches(r#"data-label-id="lbl-1""#).count(), 1);
        assert_eq!(svg.matches(r#"data-label-id="lbl-2""#).count(), 1);
        assert_eq!(svg.matches(r#"data-detail="service""#).count(), 6);
        assert!(svg.contains("Primary"));
        assert!(svg.contains("proto &lt;x&gt;"));

        let groups: Vec<&str> = svg
            .split("<g ")
            .skip(1)
            .filter_map(|chunk| chunk.split("</g>").next())
            .filter(|group| group.contains(r#"data-edge-label="1""#))
            .collect();
        assert_eq!(groups.len(), 3);
        fn attr(text: &str, name: &str) -> f32 {
            let needle = format!(r#"{name}=""#);
            let start = text.find(&needle).unwrap() + needle.len();
            let rest = &text[start..];
            let end = rest.find('"').unwrap();
            rest[..end].parse().unwrap()
        }
        let mut rects = Vec::new();
        for (group, placed) in groups.iter().zip(&placed) {
            let text_start = group.find("<text ").unwrap();
            let first_text = &group[text_start..];
            let x = attr(first_text, "x");
            let y = attr(first_text, "y");
            assert_eq!(x, placed.center.x);
            assert_eq!(y, placed.center.y);
            rects.push((
                x - placed.size.0 * 0.5,
                y - placed.size.1 * 0.5,
                x + placed.size.0 * 0.5,
                y + placed.size.1 * 0.5,
            ));
        }
        for (index, rect) in rects.iter().enumerate() {
            for other in &rects[index + 1..] {
                let overlaps =
                    rect.0 < other.2 && rect.2 > other.0 && rect.1 < other.3 && rect.3 > other.1;
                assert!(
                    !overlaps,
                    "exported label rects overlap: {rect:?} {other:?}"
                );
            }
        }
    }
}
#[cfg(test)]
mod trunk_export_tests {
    use super::*;
    use crate::{EdgeType, FlowEdge, FlowNode};

    #[test]
    fn svg_export_emits_collapsed_trunk_attrs_badge_and_distinct_expanded_lanes() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).size(120.0, 80.0),
                FlowNode::new("b", 400.0, 0.0).size(120.0, 80.0),
            ],
            vec![
                FlowEdge::new("e1", "a", "b").edge_type(EdgeType::Straight),
                FlowEdge::new("e2", "a", "b").edge_type(EdgeType::Straight),
            ],
        );
        let svg = state.export_svg(false);
        assert_eq!(svg.matches(r#"<g data-edge-id=""#).count(), 1);
        assert!(svg.contains(r#"data-trunk-id="trunk::a::b::right::left""#));
        assert!(svg.contains(r#"data-trunk-count="2""#));
        assert!(svg.contains(r#"data-trunk-expanded="0""#));
        assert!(svg.contains("rx=\"10\""));
        assert!(svg.contains(
            r#"<g data-trunk-badge="trunk::a::b::right::left" data-trunk-count="2" data-trunk-expanded="0">"#
        ));
        assert!(svg.contains(">2 links</text>"));

        assert!(state.toggle_trunk("trunk::a::b::right::left"));
        let expanded = state.export_svg(false);
        assert!(expanded.contains(r#"<g data-edge-id="e1">"#));
        assert!(expanded.contains(r#"<g data-edge-id="e2">"#));
        assert!(!expanded.contains("data-trunk-badge"));
        assert!(!expanded.contains("data-trunk-expanded"));
        assert!(!expanded.contains("data-trunk-id"));
        assert!(!expanded.contains("2 links"));
    }

    #[test]
    fn svg_export_emits_data_bridges_for_collapsed_and_expanded_trunks() {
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
                FlowEdge::new("cross", "c1", "c2")
                    .edge_type(EdgeType::Straight)
                    .floating(true),
            ],
        );
        let svg = state.export_svg(false);
        assert!(svg.contains(
            r#"<g data-edge-id="t1" data-bridges="1" data-trunk-id="trunk::a::b::right::left" data-trunk-count="2" data-trunk-expanded="0">"#
        ));
        assert!(svg.contains(r#"<g data-edge-id="cross">"#));
        assert!(svg.contains("data-trunk-badge"));

        assert!(state.toggle_trunk("trunk::a::b::right::left"));
        let expanded = state.export_svg(false);
        assert!(expanded.contains(r#"<g data-edge-id="t1" data-bridges="1">"#));
        assert!(expanded.contains(r#"<g data-edge-id="t2" data-bridges="1">"#));
        assert!(expanded.contains(r#"<g data-edge-id="cross">"#));
        assert!(!expanded.contains("data-trunk-badge"));
        assert!(!expanded.contains("data-trunk-expanded"));
    }
}

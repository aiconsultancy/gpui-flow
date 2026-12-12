use std::cell::Cell;
use std::rc::Rc;

use gpui::*;

use crate::store::FlowState;

const MINIMAP_WIDTH: f32 = 200.0;
const MINIMAP_HEIGHT: f32 = 140.0;
const MINIMAP_PADDING: f32 = 10.0;

/// A minimap component that shows a bird's-eye view of the flow graph.
///
/// Renders a scaled-down view of all nodes and edges, with a rectangle
/// indicating the current viewport. Click or drag on the minimap to pan.
pub struct Minimap {
    state: Entity<FlowState>,
    /// Container bounds captured during rendering (for viewport calculations).
    container_bounds: Option<(f32, f32)>,
    bg_color: u32,
    border_color: u32,
    origin: Rc<Cell<(f32, f32)>>,
}

impl Minimap {
    pub fn new(state: Entity<FlowState>) -> Self {
        Self {
            state,
            container_bounds: None,
            bg_color: 0x1a1a1a,
            border_color: 0x3f3f46,
            origin: Rc::new(Cell::new((0.0, 0.0))),
        }
    }

    /// Set the container bounds (the main flow graph's size).
    pub fn container_bounds(mut self, width: f32, height: f32) -> Self {
        self.container_bounds = Some((width, height));
        self
    }

    /// Update theme colors at runtime to match the host application's theme.
    pub fn set_theme_colors(&mut self, bg: u32, border: u32) {
        self.bg_color = bg;
        self.border_color = border;
    }
}

impl Render for Minimap {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state_for_canvas = self.state.clone();
        let state_for_mouse = self.state.clone();
        let entity_id = cx.entity_id();
        let container = self.container_bounds.unwrap_or((900.0, 600.0));
        let origin_for_canvas = self.origin.clone();
        let origin_for_down = self.origin.clone();
        let origin_for_move = self.origin.clone();

        div()
            .id("flow-minimap")
            .w(px(MINIMAP_WIDTH))
            .h(px(MINIMAP_HEIGHT))
            .bg(gpui::rgb(self.bg_color))
            .rounded_md()
            .border_1()
            .border_color(gpui::rgb(self.border_color))
            .shadow_sm()
            .overflow_hidden()
            .child(
                canvas(
                    |_bounds, _window, _cx| {},
                    move |bounds, _: (), window, cx| {
                        origin_for_canvas.set((bounds.origin.x.as_f32(), bounds.origin.y.as_f32()));
                        let state = state_for_canvas.read(cx);
                        paint_minimap(&bounds, state, container, window);
                    },
                )
                .size_full(),
            )
            .on_mouse_down(MouseButton::Left, {
                let state = state_for_mouse.clone();
                let entity_id = entity_id;
                move |event, _window, cx| {
                    let (ox, oy) = origin_for_down.get();
                    let mx = event.position.x.as_f32() - ox;
                    let my = event.position.y.as_f32() - oy;
                    pan_to_minimap_point(&state, mx, my, container, cx);
                    cx.notify(entity_id);
                    cx.stop_propagation();
                }
            })
            .on_mouse_move({
                let state = state_for_mouse.clone();
                let entity_id = entity_id;
                move |event, _window, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        let (ox, oy) = origin_for_move.get();
                        let mx = event.position.x.as_f32() - ox;
                        let my = event.position.y.as_f32() - oy;
                        pan_to_minimap_point(&state, mx, my, container, cx);
                        cx.notify(entity_id);
                    }
                }
            })
            .on_scroll({
                let state = state_for_mouse.clone();
                let entity_id = entity_id;
                move |event, _window, cx| {
                    let delta = event.delta.pixel_delta(px(20.0));
                    let zoom_delta = -delta.y.as_f32() * 0.01;
                    state.update(cx, |state, cx| {
                        let old_zoom = state.viewport.zoom;
                        let new_zoom =
                            (old_zoom + zoom_delta).clamp(state.min_zoom, state.max_zoom);
                        let cx_pos = container.0 / 2.0;
                        let cy_pos = container.1 / 2.0;
                        state.viewport.x =
                            cx_pos - (cx_pos - state.viewport.x) * (new_zoom / old_zoom);
                        state.viewport.y =
                            cy_pos - (cy_pos - state.viewport.y) * (new_zoom / old_zoom);
                        state.viewport.zoom = new_zoom;
                        cx.notify();
                    });
                    cx.notify(entity_id);
                    cx.stop_propagation();
                }
            })
    }
}

/// Pan the viewport so the center of the visible area aligns with the clicked minimap point.
fn pan_to_minimap_point(
    state: &Entity<FlowState>,
    mx: f32,
    my: f32,
    container: (f32, f32),
    cx: &mut App,
) {
    state.update(cx, |state, cx| {
        let (graph_bounds, _) = compute_graph_bounds(state);
        if graph_bounds.2 <= 0.0 || graph_bounds.3 <= 0.0 {
            return;
        }

        let inner_w = MINIMAP_WIDTH - MINIMAP_PADDING * 2.0;
        let inner_h = MINIMAP_HEIGHT - MINIMAP_PADDING * 2.0;
        let scale_x = inner_w / graph_bounds.2;
        let scale_y = inner_h / graph_bounds.3;
        let scale = scale_x.min(scale_y);

        let offset_x = (inner_w - graph_bounds.2 * scale) / 2.0 + MINIMAP_PADDING;
        let offset_y = (inner_h - graph_bounds.3 * scale) / 2.0 + MINIMAP_PADDING;

        let flow_x = (mx - offset_x) / scale + graph_bounds.0;
        let flow_y = (my - offset_y) / scale + graph_bounds.1;

        state.viewport.x = container.0 / 2.0 - flow_x * state.viewport.zoom;
        state.viewport.y = container.1 / 2.0 - flow_y * state.viewport.zoom;
        cx.notify();
    });
}

/// Paint the minimap contents.
fn paint_minimap(
    bounds: &Bounds<Pixels>,
    state: &FlowState,
    container: (f32, f32),
    window: &mut Window,
) {
    let (graph_bounds, has_nodes) = compute_graph_bounds(state);
    if !has_nodes {
        return;
    }

    let bx = bounds.origin.x.as_f32();
    let by = bounds.origin.y.as_f32();

    // Scale graph to fit minimap with padding
    let inner_w = MINIMAP_WIDTH - MINIMAP_PADDING * 2.0;
    let inner_h = MINIMAP_HEIGHT - MINIMAP_PADDING * 2.0;
    let scale_x = inner_w / graph_bounds.2;
    let scale_y = inner_h / graph_bounds.3;
    let scale = scale_x.min(scale_y);

    let offset_x = bx + (inner_w - graph_bounds.2 * scale) / 2.0 + MINIMAP_PADDING;
    let offset_y = by + (inner_h - graph_bounds.3 * scale) / 2.0 + MINIMAP_PADDING;

    // Paint nodes as small rectangles
    let node_color = gpui::rgba(0xffffff88);
    for node in &state.nodes {
        if node.hidden {
            continue;
        }
        let w = node.measured_width.map(|p| p.as_f32()).unwrap_or(120.0);
        let h = node.measured_height.map(|p| p.as_f32()).unwrap_or(40.0);
        let nx = offset_x + (node.position.x - graph_bounds.0) * scale;
        let ny = offset_y + (node.position.y - graph_bounds.1) * scale;
        let nw = w * scale;
        let nh = h * scale;

        let node_bounds = Bounds::new(
            Point::new(px(nx), px(ny)),
            Size { width: px(nw), height: px(nh) },
        );

        let color = if node.selected {
            gpui::rgba(0x3b82f6aa)
        } else {
            node_color
        };
        window.paint_quad(fill(node_bounds, color));
    }

    // Paint edges as thin lines
    let edge_color: Background = gpui::rgba(0xffffff44).into();
    for edge in &state.edges {
        if edge.hidden {
            continue;
        }
        let source = state.get_node(&edge.source);
        let target = state.get_node(&edge.target);
        if let (Some(src), Some(tgt)) = (source, target) {
            let sw = src.measured_width.map(|p| p.as_f32()).unwrap_or(120.0);
            let sh = src.measured_height.map(|p| p.as_f32()).unwrap_or(40.0);
            let tw = tgt.measured_width.map(|p| p.as_f32()).unwrap_or(120.0);
            let th = tgt.measured_height.map(|p| p.as_f32()).unwrap_or(40.0);

            let sx = offset_x + (src.position.x + sw / 2.0 - graph_bounds.0) * scale;
            let sy = offset_y + (src.position.y + sh / 2.0 - graph_bounds.1) * scale;
            let tx = offset_x + (tgt.position.x + tw / 2.0 - graph_bounds.0) * scale;
            let ty = offset_y + (tgt.position.y + th / 2.0 - graph_bounds.1) * scale;

            let mut builder = PathBuilder::stroke(px(1.0));
            builder.move_to(Point::new(px(sx), px(sy)));
            builder.line_to(Point::new(px(tx), px(ty)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, edge_color.clone());
            }
        }
    }

    // Paint viewport indicator
    let viewport = &state.viewport;
    // Convert viewport screen bounds to flow coordinates
    let vp_left = -viewport.x / viewport.zoom;
    let vp_top = -viewport.y / viewport.zoom;
    let vp_width = container.0 / viewport.zoom;
    let vp_height = container.1 / viewport.zoom;

    let vx = offset_x + (vp_left - graph_bounds.0) * scale;
    let vy = offset_y + (vp_top - graph_bounds.1) * scale;
    let vw = vp_width * scale;
    let vh = vp_height * scale;

    let vp_bounds = Bounds::new(
        Point::new(px(vx), px(vy)),
        Size { width: px(vw), height: px(vh) },
    );
    window.paint_quad(fill(vp_bounds, gpui::rgba(0x3b82f620)));

    // Viewport border
    let border_color: Background = gpui::rgba(0x3b82f6aa).into();
    let top = Bounds::new(Point::new(px(vx), px(vy)), Size { width: px(vw), height: px(1.0) });
    window.paint_quad(fill(top, border_color.clone()));
    let bottom = Bounds::new(Point::new(px(vx), px(vy + vh)), Size { width: px(vw), height: px(1.0) });
    window.paint_quad(fill(bottom, border_color.clone()));
    let left = Bounds::new(Point::new(px(vx), px(vy)), Size { width: px(1.0), height: px(vh) });
    window.paint_quad(fill(left, border_color.clone()));
    let right = Bounds::new(Point::new(px(vx + vw), px(vy)), Size { width: px(1.0), height: px(vh) });
    window.paint_quad(fill(right, border_color));
}

/// Compute the bounding box of all nodes in flow coordinates.
/// Returns ((min_x, min_y, width, height), has_nodes).
fn compute_graph_bounds(state: &FlowState) -> ((f32, f32, f32, f32), bool) {
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    let mut count = 0;

    for node in &state.nodes {
        if node.hidden {
            continue;
        }
        let w = node.measured_width.map(|p| p.as_f32()).unwrap_or(120.0);
        let h = node.measured_height.map(|p| p.as_f32()).unwrap_or(40.0);
        min_x = min_x.min(node.position.x);
        min_y = min_y.min(node.position.y);
        max_x = max_x.max(node.position.x + w);
        max_y = max_y.max(node.position.y + h);
        count += 1;
    }

    if count == 0 {
        return ((0.0, 0.0, 0.0, 0.0), false);
    }

    // Add some padding
    let padding = 50.0;
    min_x -= padding;
    min_y -= padding;
    max_x += padding;
    max_y += padding;

    ((min_x, min_y, max_x - min_x, max_y - min_y), true)
}

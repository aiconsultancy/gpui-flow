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
    expanded: Option<bool>,
    subscription: Option<Subscription>,
}

impl Minimap {
    pub fn new(state: Entity<FlowState>) -> Self {
        Self {
            state,
            container_bounds: None,
            bg_color: 0x1a1a1a,
            border_color: 0x3f3f46,
            origin: Rc::new(Cell::new((0.0, 0.0))),
            expanded: None,
            subscription: None,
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
        if self.subscription.is_none() {
            self.subscription = Some(cx.observe(&self.state, |_, _, cx| cx.notify()));
        }
        let state_for_canvas = self.state.clone();
        let state_for_mouse = self.state.clone();
        let entity_id = cx.entity_id();
        let container = self.container_bounds.unwrap_or((900.0, 600.0));
        let origin_for_canvas = self.origin.clone();
        let origin_for_down = self.origin.clone();
        let origin_for_move = self.origin.clone();
        let state = self.state.read(cx);
        let container = state.canvas_size.unwrap_or(container);
        let fits = graph_fits_view(state, container);
        let expanded = self.expanded.unwrap_or(!fits);
        let (width, height) = if expanded {
            (MINIMAP_WIDTH, MINIMAP_HEIGHT)
        } else {
            (60.0, 28.0)
        };
        // Keep the selected shape and its resize grips reachable in this corner.
        let obscures_selection = state
            .nodes
            .iter()
            .filter(|node| node.selected && !node.hidden)
            .any(|node| {
                let (x, y) = state.viewport.flow_to_screen(node.position);
                let (w, h) = node.dimensions();
                x + w * state.viewport.zoom + 8.0 > container.0 - width - 16.0
                    && y + h * state.viewport.zoom + 8.0 > container.1 - height - 16.0
                    && x - 8.0 < container.0 - 16.0
                    && y - 8.0 < container.1 - 16.0
            });
        if obscures_selection {
            return div().into_any_element();
        }
        if !expanded {
            return div()
                .id("flow-minimap-expand")
                .role(Role::Button)
                .aria_label("Show graph minimap")
                .focusable()
                .tab_stop(true)
                .w(px(width))
                .h(px(height))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .bg(gpui::rgb(self.bg_color))
                .border_1()
                .border_color(gpui::rgb(self.border_color))
                .text_xs()
                .text_color(gpui::rgb(minimap_ink(self.bg_color)))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.expanded = Some(true);
                    cx.notify();
                }))
                .child("Map")
                .into_any_element();
        }
        let bg = self.bg_color;
        let ink = minimap_ink(bg);

        div()
            .id("flow-minimap")
            .relative()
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
                        paint_minimap(
                            &bounds,
                            state,
                            state.canvas_size.unwrap_or(container),
                            ink,
                            window,
                        );
                    },
                )
                .size_full(),
            )
            .child(
                div()
                    .id("flow-minimap-collapse")
                    .absolute()
                    .top(px(3.0))
                    .right(px(3.0))
                    .role(Role::Button)
                    .aria_label("Collapse minimap")
                    .focusable()
                    .tab_stop(true)
                    .px_1()
                    .text_xs()
                    .text_color(gpui::rgb(ink))
                    .bg(gpui::rgb(bg))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expanded = Some(false);
                        cx.notify();
                        cx.stop_propagation();
                    }))
                    .child("−"),
            )
            .on_mouse_down(MouseButton::Left, {
                let state = state_for_mouse.clone();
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
                move |event, _window, cx| {
                    let delta = event.delta.pixel_delta(px(20.0));
                    let zoom_delta = -delta.y.as_f32() * 0.01;
                    state.update(cx, |state, cx| {
                        let container = state.canvas_size.unwrap_or(container);
                        let old_zoom = state.viewport.zoom;
                        let new_zoom =
                            (old_zoom + zoom_delta).clamp(state.min_zoom, state.max_zoom);
                        let cx_pos = container.0 / 2.0;
                        let cy_pos = container.1 / 2.0;
                        state.set_viewport(crate::Viewport {
                            x: cx_pos - (cx_pos - state.viewport.x) * (new_zoom / old_zoom),
                            y: cy_pos - (cy_pos - state.viewport.y) * (new_zoom / old_zoom),
                            zoom: new_zoom,
                        });
                        cx.notify();
                    });
                    cx.notify(entity_id);
                    cx.stop_propagation();
                }
            })
            .into_any_element()
    }
}

fn minimap_ink(background: u32) -> u32 {
    let red = ((background >> 16) & 0xff) as f32;
    let green = ((background >> 8) & 0xff) as f32;
    let blue = (background & 0xff) as f32;
    if red * 0.2126 + green * 0.7152 + blue * 0.0722 > 128.0 {
        0x343434
    } else {
        0xd4d4d8
    }
}

fn graph_fits_view(state: &FlowState, container: (f32, f32)) -> bool {
    state.nodes.iter().filter(|node| !node.hidden).all(|node| {
        let (x, y) = state.viewport.flow_to_screen(node.position);
        let (width, height) = node.dimensions();
        x >= 8.0
            && y >= 8.0
            && x + width * state.viewport.zoom <= container.0 - 8.0
            && y + height * state.viewport.zoom <= container.1 - 8.0
    })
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
        let container = state.canvas_size.unwrap_or(container);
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

        state.set_center(flow_x, flow_y, container.0, container.1);
        state.clamp_viewport_extent();
        cx.notify();
    });
}

/// Paint the minimap contents.
fn paint_minimap(
    bounds: &Bounds<Pixels>,
    state: &FlowState,
    container: (f32, f32),
    ink: u32,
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
    let node_color = gpui::rgba((ink << 8) | 0x88);
    for node in &state.nodes {
        if node.hidden {
            continue;
        }
        let (w, h) = node.dimensions();
        let nx = offset_x + (node.position.x - graph_bounds.0) * scale;
        let ny = offset_y + (node.position.y - graph_bounds.1) * scale;
        let nw = w * scale;
        let nh = h * scale;

        let node_bounds = Bounds::new(
            Point::new(px(nx), px(ny)),
            Size {
                width: px(nw),
                height: px(nh),
            },
        );

        let color = if node.selected {
            gpui::rgba(0x3b82f6aa)
        } else {
            node_color
        };
        window.paint_quad(fill(node_bounds, color));
    }

    // Paint edges as thin lines
    let edge_color: Background = gpui::rgba((ink << 8) | 0x44).into();
    for edge in &state.edges {
        if edge.hidden {
            continue;
        }
        let source = state.get_node(&edge.source);
        let target = state.get_node(&edge.target);
        if let (Some(src), Some(tgt)) = (source, target)
            && !src.hidden
            && !tgt.hidden
        {
            let (sw, sh) = src.dimensions();
            let (tw, th) = tgt.dimensions();

            let sx = offset_x + (src.position.x + sw / 2.0 - graph_bounds.0) * scale;
            let sy = offset_y + (src.position.y + sh / 2.0 - graph_bounds.1) * scale;
            let tx = offset_x + (tgt.position.x + tw / 2.0 - graph_bounds.0) * scale;
            let ty = offset_y + (tgt.position.y + th / 2.0 - graph_bounds.1) * scale;

            let mut builder = PathBuilder::stroke(px(1.0));
            builder.move_to(Point::new(px(sx), px(sy)));
            builder.line_to(Point::new(px(tx), px(ty)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, edge_color);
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
        Size {
            width: px(vw),
            height: px(vh),
        },
    );
    window.paint_quad(fill(vp_bounds, gpui::rgba(0x3b82f620)));

    // Viewport border
    let border_color: Background = gpui::rgba(0x3b82f6aa).into();
    let top = Bounds::new(
        Point::new(px(vx), px(vy)),
        Size {
            width: px(vw),
            height: px(1.0),
        },
    );
    window.paint_quad(fill(top, border_color));
    let bottom = Bounds::new(
        Point::new(px(vx), px(vy + vh)),
        Size {
            width: px(vw),
            height: px(1.0),
        },
    );
    window.paint_quad(fill(bottom, border_color));
    let left = Bounds::new(
        Point::new(px(vx), px(vy)),
        Size {
            width: px(1.0),
            height: px(vh),
        },
    );
    window.paint_quad(fill(left, border_color));
    let right = Bounds::new(
        Point::new(px(vx + vw), px(vy)),
        Size {
            width: px(1.0),
            height: px(vh),
        },
    );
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
        let (w, h) = node.dimensions();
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

#[cfg(test)]
mod tests {
    use super::{graph_fits_view, minimap_ink};
    use crate::{FlowNode, FlowState, Viewport};

    #[test]
    fn compact_map_follows_visible_geometry_and_zoom() {
        let mut state = FlowState::new(
            vec![FlowNode::new("visible", 20.0, 20.0).size(160.0, 60.0)],
            vec![],
        );
        assert!(graph_fits_view(&state, (300.0, 200.0)));
        state.viewport = Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 2.0,
        };
        assert!(!graph_fits_view(&state, (300.0, 200.0)));
        state.nodes[0].hidden = true;
        assert!(graph_fits_view(&state, (300.0, 200.0)));
    }

    #[test]
    fn minimap_ink_changes_with_surface_luminance() {
        assert_eq!(minimap_ink(0xfbf8ed), 0x343434);
        assert_eq!(minimap_ink(0x18181b), 0xd4d4d8);
    }
}

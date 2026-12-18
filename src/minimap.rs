use std::cell::Cell;
use std::rc::Rc;

use gpui::*;

use crate::store::FlowState;
use crate::types::{CAMERA_TRANSITION_MS, FlowNode, FrameBackground, Viewport, VisualStyle};

const MINIMAP_WIDTH: f32 = 224.0;
const MINIMAP_HEIGHT: f32 = 154.0;
const MINIMAP_PADDING: f32 = 10.0;
const MINIMAP_PIN_MARGIN: f32 = 12.0;
const MINIMAP_MAX_LABELS: usize = 6;
const MINIMAP_LABEL_HEIGHT: f32 = 14.0;
const MINIMAP_LABEL_MAX_WIDTH: f32 = 88.0;
const PIN_COLLISION_DISTANCE: f32 = 14.0;
const PIN_NUDGE_STEP: f32 = 14.5;
const COLLAPSE_BUTTON: (f32, f32, f32, f32) = (MINIMAP_WIDTH - 24.0, 0.0, 24.0, 22.0);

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

    fn fallback_container(&self) -> (f32, f32) {
        self.container_bounds.unwrap_or((900.0, 600.0))
    }

    /// Toggle the explicitly-requested expanded state, resolving the auto
    /// default against whether the graph currently fits the viewport.
    pub fn toggle_expanded(&mut self, cx: &mut Context<Self>) {
        let fallback = self.fallback_container();
        let expanded = match self.expanded {
            Some(expanded) => expanded,
            None => {
                let state = self.state.read(cx);
                let container = state.canvas_size.unwrap_or(fallback);
                !graph_fits_view(state, container)
            }
        };
        self.expanded = Some(!expanded);
        cx.notify();
    }

    /// Explicitly expand or collapse the minimap.
    pub fn set_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.expanded = Some(expanded);
        cx.notify();
    }

    /// Effective expanded state, including the automatic default.
    pub fn is_expanded(&self, cx: &App) -> bool {
        self.expanded.unwrap_or_else(|| {
            let fallback = self.fallback_container();
            let state = self.state.read(cx);
            let container = state.canvas_size.unwrap_or(fallback);
            !graph_fits_view(state, container)
        })
    }
}

impl Render for Minimap {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.subscription.is_none() {
            self.subscription = Some(cx.observe(&self.state, |_, _, cx| cx.notify()));
        }
        let state_for_canvas = self.state.clone();
        let state_for_mouse = self.state.clone();
        let state_for_controls = self.state.clone();
        let entity_id = cx.entity_id();
        let fallback_container = self.fallback_container();
        let origin_for_canvas = self.origin.clone();
        let origin_for_down = self.origin.clone();
        let origin_for_move = self.origin.clone();
        let bg = {
            let state = self.state.read(cx);
            if state.style != VisualStyle::Clean {
                state
                    .style
                    .resolve_canvas(state.paper, self.bg_color, self.bg_color)
                    .bg
            } else {
                self.bg_color
            }
        };
        let border = self.border_color;
        let ink = minimap_ink(bg);
        let light_surface = surface_is_light(bg);

        let (
            expanded,
            obscures_selection,
            has_indicator,
            container,
            regions,
            bookmark_pins,
            collaborator_pins,
        ) = {
            let state = self.state.read(cx);
            let container = state.canvas_size.unwrap_or(fallback_container);
            let fits = graph_fits_view(state, container);
            let expanded = self.expanded.unwrap_or(!fits);
            let (layout_width, layout_height) = if expanded {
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
                    x + w * state.viewport.zoom + 8.0 > container.0 - layout_width - 16.0
                        && y + h * state.viewport.zoom + 8.0 > container.1 - layout_height - 16.0
                        && x - 8.0 < container.0 - 16.0
                        && y - 8.0 < container.1 - 16.0
                });
            let has_indicator = !state.bookmarks.is_empty() || !state.collaborators.is_empty();
            let (regions, bookmark_pins, collaborator_pins) = if expanded {
                let (bounds, has_any) = compute_minimap_bounds(state, container);
                if has_any {
                    let regions = project_regions(state, bounds, container);
                    let bookmarks = project_bookmarks(state, bounds, container);
                    let occupied: Vec<(f32, f32)> =
                        bookmarks.iter().map(|pin| (pin.mx, pin.my)).collect();
                    let collaborators = project_collaborators_avoiding(state, bounds, &occupied);
                    (regions, bookmarks, collaborators)
                } else {
                    (Vec::new(), Vec::new(), Vec::new())
                }
            } else {
                (Vec::new(), Vec::new(), Vec::new())
            };
            (
                expanded,
                obscures_selection,
                has_indicator,
                container,
                regions,
                bookmark_pins,
                collaborator_pins,
            )
        };

        if self.expanded.is_none() && obscures_selection {
            return div().into_any_element();
        }
        if !expanded {
            let mut pill = div()
                .id("flow-minimap-expand")
                .role(Role::Button)
                .aria_label("Show graph minimap · M")
                .focusable()
                .tab_stop(true)
                .h(px(28.0))
                .px_2()
                .min_w(px(56.0))
                .flex()
                .items_center()
                .justify_center()
                .gap_1()
                .rounded_md()
                .bg(gpui::rgb(bg))
                .border_1()
                .border_color(gpui::rgb(border))
                .text_xs()
                .text_color(gpui::rgb(ink))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_expanded(true, cx);
                }))
                .child("Map");
            if has_indicator {
                pill = pill.child(
                    div()
                        .size(px(6.0))
                        .flex_none()
                        .rounded_full()
                        .bg(gpui::rgb(0x14b8a6)),
                );
            }
            return pill.into_any_element();
        }

        let mut minimap = div()
            .id("flow-minimap")
            .relative()
            .w(px(MINIMAP_WIDTH))
            .h(px(MINIMAP_HEIGHT))
            .bg(gpui::rgb(bg))
            .rounded_md()
            .border_1()
            .border_color(gpui::rgb(border))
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
                            bg,
                            window,
                        );
                    },
                )
                .size_full(),
            );

        // 1. Named region chips.
        let (chip_bg, chip_border, chip_text) = if light_surface {
            (
                gpui::rgba(0xffffffe6),
                gpui::rgba(0x00000033),
                gpui::rgb(0x18181b),
            )
        } else {
            (
                gpui::rgba(0x000000b3),
                gpui::rgba(0xffffff33),
                gpui::rgb(0xe4e4e7),
            )
        };
        for (index, region) in regions.into_iter().enumerate() {
            if !region.show_label {
                continue;
            }
            let state = state_for_controls.clone();
            let region_id = region.id;
            let label = region.label;
            let left = region.x + 2.0;
            let top = region.label_y;
            let max_width = (region.w - 4.0).clamp(28.0, 88.0);
            minimap = minimap.child(
                div()
                    .id(SharedString::from(format!(
                        "flow-minimap-region-{index}-{region_id}"
                    )))
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .max_w(px(max_width))
                    .rounded_sm()
                    .px(px(3.0))
                    .bg(chip_bg)
                    .border_1()
                    .border_color(chip_border)
                    .text_size(px(8.5))
                    .line_height(px(11.0))
                    .text_color(chip_text)
                    .truncate()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        let reduce = cx.reduce_motion();
                        state.update(cx, |state, cx| {
                            state.focus_region(&region_id, 44.0, container.0, container.1, reduce);
                            cx.notify();
                        });
                        cx.notify(entity_id);
                        cx.stop_propagation();
                    })
                    .child(label),
            );
        }

        // 2. Bookmark pins.
        let (bookmark_bg, bookmark_text, bookmark_border, bookmark_active_border) = if light_surface
        {
            (0x0f766e, 0xffffff, 0x115e59ff, 0x5eead4ff)
        } else {
            (0x14b8a6, 0x042f2e, 0x0f766eff, 0xccfbf1ff)
        };
        for pin in bookmark_pins {
            let state = state_for_controls.clone();
            let index = pin.index;
            let marker = if index < 9 {
                (index + 1).to_string()
            } else {
                "•".to_string()
            };
            let border_color = if pin.active {
                bookmark_active_border
            } else {
                bookmark_border
            };
            let mut pin_element = div()
                .id(SharedString::from(format!("flow-minimap-bookmark-{index}")))
                .absolute()
                .left(px(pin.mx - 8.0))
                .top(px(pin.my - 8.0))
                .size(px(16.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::rgb(bookmark_bg))
                .border_1()
                .border_color(gpui::rgba(border_color))
                .text_size(px(8.5))
                .line_height(px(10.0))
                .text_color(gpui::rgb(bookmark_text))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(format!("Jump to bookmark {}: {}", index + 1, pin.name))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    let reduce = cx.reduce_motion();
                    state.update(cx, |state, cx| {
                        state.jump_to_bookmark(index, reduce);
                        cx.notify();
                    });
                    cx.notify(entity_id);
                    cx.stop_propagation();
                })
                .child(marker);
            if pin.active {
                pin_element = pin_element.shadow_sm();
            }
            if !light_surface {
                pin_element = pin_element.font_weight(FontWeight::BOLD);
            }
            minimap = minimap.child(pin_element);
        }

        // 3. Collaborator cursor badges.
        for pin in collaborator_pins {
            let state = state_for_controls.clone();
            let collaborator_id = pin.id;
            let luminance = color_luminance(pin.color);
            let text_color = if luminance > 150.0 {
                0x111827
            } else {
                0xffffff
            };
            let border_color = if luminance > 150.0 {
                0x111827
            } else {
                0xffffff
            };
            minimap = minimap.child(
                div()
                    .id(SharedString::from(format!(
                        "flow-minimap-collab-{collaborator_id}"
                    )))
                    .absolute()
                    .left(px(pin.mx - 10.0))
                    .top(px(pin.my - 7.5))
                    .w(px(20.0))
                    .h(px(15.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(gpui::rgb(pin.color))
                    .border_1()
                    .border_color(gpui::rgb(border_color))
                    .text_size(px(8.5))
                    .line_height(px(11.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(gpui::rgb(text_color))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(format!("Collaborator {}", pin.name))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        let reduce = cx.reduce_motion();
                        state.update(cx, |state, cx| {
                            let container = state.canvas_size.unwrap_or(container);
                            let Some(cursor) = state
                                .collaborators
                                .iter()
                                .find(|collaborator| collaborator.id == collaborator_id)
                                .and_then(|collaborator| collaborator.cursor)
                            else {
                                return;
                            };
                            let target = Viewport {
                                x: container.0 * 0.5 - cursor.x * state.viewport.zoom,
                                y: container.1 * 0.5 - cursor.y * state.viewport.zoom,
                                zoom: state.viewport.zoom,
                            };
                            state.animate_viewport_to(
                                target,
                                if reduce { 0 } else { CAMERA_TRANSITION_MS },
                            );
                            cx.notify();
                        });
                        cx.notify(entity_id);
                        cx.stop_propagation();
                    })
                    .child(pin.initials),
            );
        }

        minimap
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
                        this.set_expanded(false, cx);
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
                        state.zoom_at(
                            state.viewport.zoom + zoom_delta,
                            (container.0 * 0.5, container.1 * 0.5),
                        );
                        state.clamp_viewport_extent();
                        cx.notify();
                    });
                    cx.notify(entity_id);
                    cx.stop_propagation();
                }
            })
            .into_any_element()
    }
}

fn surface_is_light(background: u32) -> bool {
    color_luminance(background) > 128.0
}

fn color_luminance(color: u32) -> f32 {
    let red = ((color >> 16) & 0xff) as f32;
    let green = ((color >> 8) & 0xff) as f32;
    let blue = (color & 0xff) as f32;
    red * 0.2126 + green * 0.7152 + blue * 0.0722
}

fn minimap_ink(background: u32) -> u32 {
    if surface_is_light(background) {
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

/// Projected named region in minimap-local coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct MinimapRegion {
    pub id: String,
    pub label: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub selected: bool,
    pub z_index: i32,
    pub show_label: bool,
    pub label_y: f32,
}

/// Projected bookmark pin in minimap-local coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct MinimapBookmarkPin {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub mx: f32,
    pub my: f32,
    pub active: bool,
}

/// Projected collaborator cursor badge in minimap-local coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct MinimapCollaboratorPin {
    pub id: String,
    pub name: String,
    pub initials: String,
    pub color: u32,
    pub mx: f32,
    pub my: f32,
}

/// Whether a node represents a named region: a Boundary or a visible parent
/// with at least one visible child.
pub fn is_region_node(state: &FlowState, node: &FlowNode) -> bool {
    !node.hidden
        && (node.node_type.as_deref() == Some("Boundary")
            || state
                .nodes
                .iter()
                .any(|child| !child.hidden && child.parent_id.as_deref() == Some(node.id.as_str())))
}

/// First non-empty trimmed line of a region node's label.
pub fn region_label(node: &FlowNode) -> Option<String> {
    node.label
        .as_str()
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// Flow-space point at the center of a saved viewport.
pub fn bookmark_world_center(vp: Viewport, container: (f32, f32)) -> (f32, f32) {
    (
        (-vp.x + container.0 * 0.5) / vp.zoom,
        (-vp.y + container.1 * 0.5) / vp.zoom,
    )
}

/// Whether the current viewport is close enough to a bookmark to mark it active.
pub fn viewport_matches_bookmark(current: Viewport, bm: Viewport) -> bool {
    ((current.zoom - bm.zoom).abs() / bm.zoom.max(0.01)) < 0.06
        && (current.x - bm.x).abs() < 12.0
        && (current.y - bm.y).abs() < 12.0
}

/// Union bounds of all visible nodes, bookmark centers and collaborator cursors,
/// padded in flow space. Returns `((min_x, min_y, width, height), has_any)`.
pub fn compute_minimap_bounds(
    state: &FlowState,
    container: (f32, f32),
) -> ((f32, f32, f32, f32), bool) {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut any = false;

    let mut include = |x0: f32, y0: f32, x1: f32, y1: f32| {
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            return;
        }
        min_x = min_x.min(x0);
        min_y = min_y.min(y0);
        max_x = max_x.max(x1);
        max_y = max_y.max(y1);
        any = true;
    };

    for node in &state.nodes {
        if node.hidden {
            continue;
        }
        let (w, h) = node.dimensions();
        let x0 = node.position.x.min(node.position.x + w);
        let y0 = node.position.y.min(node.position.y + h);
        let x1 = node.position.x.max(node.position.x + w);
        let y1 = node.position.y.max(node.position.y + h);
        include(x0, y0, x1, y1);
    }
    for bookmark in &state.bookmarks {
        let (cx, cy) = bookmark_world_center(bookmark.viewport, container);
        include(cx, cy, cx, cy);
    }
    for collaborator in &state.collaborators {
        let Some(cursor) = collaborator.cursor else {
            continue;
        };
        include(cursor.x, cursor.y, cursor.x, cursor.y);
    }

    if !any {
        return ((0.0, 0.0, 0.0, 0.0), false);
    }

    let padding = 50.0;
    min_x -= padding;
    min_y -= padding;
    max_x += padding;
    max_y += padding;
    let width = (max_x - min_x).max(100.0);
    let height = (max_y - min_y).max(100.0);
    ((min_x, min_y, width, height), true)
}

fn minimap_transform(graph_bounds: (f32, f32, f32, f32)) -> (f32, f32, f32) {
    let inner_w = MINIMAP_WIDTH - MINIMAP_PADDING * 2.0;
    let inner_h = MINIMAP_HEIGHT - MINIMAP_PADDING * 2.0;
    let scale = (inner_w / graph_bounds.2).min(inner_h / graph_bounds.3);
    let offset_x = (inner_w - graph_bounds.2 * scale) / 2.0 + MINIMAP_PADDING;
    let offset_y = (inner_h - graph_bounds.3 * scale) / 2.0 + MINIMAP_PADDING;
    (scale, offset_x, offset_y)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RegionPaintState {
    Normal,
    SearchUnmatched,
    SearchMatched,
    SearchActive,
    IsolatedDim,
    PresentationFocus,
    PresentationUnmatched,
}

fn region_colors(
    node: &FlowNode,
    ink: u32,
    state: RegionPaintState,
    active_ring: u32,
) -> (u32, u32, f32) {
    let background = node.frame_style.background;
    let tint = node.fill_color.or(node.stroke_color).unwrap_or(ink) & 0x00ff_ffff;
    let fill_alpha: u32 = match background {
        FrameBackground::Tinted => 0x1c,
        FrameBackground::Solid => 0x2e,
        FrameBackground::None if node.selected => 0x1c,
        FrameBackground::None => 0x00,
    };
    let muted_alpha: u32 = match background {
        FrameBackground::Tinted => 0x28,
        FrameBackground::Solid => 0x2e,
        FrameBackground::None => 0x00,
    };
    let fill_rgba = |alpha: u32| {
        if alpha == 0 { 0 } else { (tint << 8) | alpha }
    };
    match state {
        RegionPaintState::SearchActive => (0x2563ebff, active_ring, 1.5),
        RegionPaintState::SearchMatched => (0xf59e0bdd, 0xd97706ff, 1.0),
        RegionPaintState::SearchUnmatched => (fill_rgba(muted_alpha), (ink << 8) | 0x36, 1.0),
        RegionPaintState::IsolatedDim => (fill_rgba(muted_alpha), (ink << 8) | 0x24, 1.0),
        RegionPaintState::PresentationFocus => (0x0d9488dd, 0x0d9488ff, 1.5),
        RegionPaintState::PresentationUnmatched => (fill_rgba(muted_alpha), (ink << 8) | 0x24, 1.0),
        RegionPaintState::Normal => {
            let border_rgba = if node.selected {
                0x3b82f6dd
            } else if let Some(stroke) = node.stroke_color {
                ((stroke & 0x00ff_ffff) << 8) | 0x99
            } else {
                (ink << 8) | 0x66
            };
            (fill_rgba(fill_alpha), border_rgba, 1.0)
        }
    }
}

fn visible_region_nodes(state: &FlowState) -> Vec<&FlowNode> {
    let mut nodes: Vec<&FlowNode> = state
        .nodes
        .iter()
        .filter(|node| is_region_node(state, node))
        .collect();
    nodes.sort_by_key(|node| node.z_index);
    nodes
}

fn rects_overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    a.0 < b.0 + b.2 && a.0 + a.2 > b.0 && a.1 < b.1 + b.3 && a.1 + a.3 > b.1
}

/// Project visible region nodes into minimap coordinates, assigning label
/// chips where they fit without colliding with each other or the collapse button.
pub fn project_regions(
    state: &FlowState,
    bounds: (f32, f32, f32, f32),
    _container: (f32, f32),
) -> Vec<MinimapRegion> {
    if bounds.2 <= 0.0 || bounds.3 <= 0.0 {
        return Vec::new();
    }
    let (scale, ox, oy) = minimap_transform(bounds);
    let mut placed_labels: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut projected = Vec::new();

    let regions = visible_region_nodes(state);
    let rects: Vec<(f32, f32, f32, f32)> = regions
        .iter()
        .map(|node| {
            let (node_w, node_h) = node.dimensions();
            (
                ox + (node.position.x - bounds.0) * scale,
                oy + (node.position.y - bounds.1) * scale,
                node_w * scale,
                node_h * scale,
            )
        })
        .collect();

    for (index, node) in regions.into_iter().enumerate() {
        let (x, y, w, h) = rects[index];
        let label = region_label(node).unwrap_or_default();
        let mut show_label = false;
        let mut label_y = y + 2.0;

        if !label.is_empty() && w >= 34.0 && h >= 16.0 && placed_labels.len() < MINIMAP_MAX_LABELS {
            let chip_w = (w - 4.0).min(MINIMAP_LABEL_MAX_WIDTH);
            let above_y = y - MINIMAP_LABEL_HEIGHT - 1.0;
            let above = (x + 2.0, above_y, chip_w, MINIMAP_LABEL_HEIGHT);
            let clear_above = y >= MINIMAP_LABEL_HEIGHT + 3.0
                && !rects_overlap(above, COLLAPSE_BUTTON)
                && rects
                    .iter()
                    .enumerate()
                    .all(|(other, rect)| other == index || !rects_overlap(above, *rect));
            let candidate_y = if clear_above { above_y } else { y + 2.0 };
            let chip = (x + 2.0, candidate_y, chip_w, MINIMAP_LABEL_HEIGHT);
            let inside = chip.0 >= 0.0
                && chip.1 >= 0.0
                && chip.0 + chip.2 <= MINIMAP_WIDTH
                && chip.1 + chip.3 <= MINIMAP_HEIGHT;
            if inside
                && !rects_overlap(chip, COLLAPSE_BUTTON)
                && placed_labels
                    .iter()
                    .all(|placed| !rects_overlap(chip, *placed))
            {
                show_label = true;
                label_y = candidate_y;
                placed_labels.push(chip);
            }
        }

        projected.push(MinimapRegion {
            id: node.id.as_str().to_string(),
            label,
            x,
            y,
            w,
            h,
            selected: node.selected,
            z_index: node.z_index,
            show_label,
            label_y,
        });
    }
    projected
}

fn nudge_pin(
    base_x: f32,
    base_y: f32,
    placed: &[(f32, f32)],
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
) -> (f32, f32) {
    let collides = |x: f32, y: f32| {
        placed
            .iter()
            .any(|&(px, py)| (px - x).hypot(py - y) < PIN_COLLISION_DISTANCE)
    };
    if !collides(base_x, base_y) {
        return (base_x, base_y);
    }
    for ring in 1..=64i32 {
        let mut candidates = Vec::new();
        candidates.extend([(ring, 0), (-ring, 0), (0, ring), (0, -ring)]);
        for dx in -ring..=ring {
            for dy in -ring..=ring {
                if (dx.abs() == ring || dy.abs() == ring) && dx != 0 && dy != 0 {
                    candidates.push((dx, dy));
                }
            }
        }
        for (dx, dy) in candidates {
            let x = (base_x + dx as f32 * PIN_NUDGE_STEP).clamp(min_x, max_x);
            let y = (base_y + dy as f32 * PIN_NUDGE_STEP).clamp(min_y, max_y);
            if !collides(x, y) {
                return (x, y);
            }
        }
    }
    (base_x, base_y)
}

/// Project saved bookmarks into clickable, non-overlapping minimap pins.
pub fn project_bookmarks(
    state: &FlowState,
    bounds: (f32, f32, f32, f32),
    container: (f32, f32),
) -> Vec<MinimapBookmarkPin> {
    if bounds.2 <= 0.0 || bounds.3 <= 0.0 {
        return Vec::new();
    }
    let (scale, ox, oy) = minimap_transform(bounds);
    let min_x = MINIMAP_PIN_MARGIN;
    let max_x = MINIMAP_WIDTH - MINIMAP_PIN_MARGIN;
    let min_y = MINIMAP_PIN_MARGIN;
    let max_y = MINIMAP_HEIGHT - MINIMAP_PIN_MARGIN;
    let mut pins: Vec<MinimapBookmarkPin> = Vec::with_capacity(state.bookmarks.len());
    let mut occupied: Vec<(f32, f32)> = Vec::with_capacity(state.bookmarks.len());
    for (index, bookmark) in state.bookmarks.iter().enumerate() {
        let (world_x, world_y) = bookmark_world_center(bookmark.viewport, container);
        let raw_x = ox + (world_x - bounds.0) * scale;
        let raw_y = oy + (world_y - bounds.1) * scale;
        let base_x = if raw_x.is_finite() {
            raw_x.clamp(min_x, max_x)
        } else {
            MINIMAP_WIDTH * 0.5
        };
        let base_y = if raw_y.is_finite() {
            raw_y.clamp(min_y, max_y)
        } else {
            MINIMAP_HEIGHT * 0.5
        };
        let (mx, my) = nudge_pin(base_x, base_y, &occupied, min_x, max_x, min_y, max_y);
        occupied.push((mx, my));
        pins.push(MinimapBookmarkPin {
            index,
            id: bookmark.id.clone(),
            name: bookmark.name.clone(),
            mx,
            my,
            active: viewport_matches_bookmark(state.viewport, bookmark.viewport),
        });
    }
    pins
}

/// Project collaborators with cursors into clamped minimap badges.
pub fn project_collaborators(
    state: &FlowState,
    bounds: (f32, f32, f32, f32),
) -> Vec<MinimapCollaboratorPin> {
    project_collaborators_avoiding(state, bounds, &[])
}

/// Project collaborators with cursors, nudging badges clear of occupied pins.
pub fn project_collaborators_avoiding(
    state: &FlowState,
    bounds: (f32, f32, f32, f32),
    occupied: &[(f32, f32)],
) -> Vec<MinimapCollaboratorPin> {
    if bounds.2 <= 0.0 || bounds.3 <= 0.0 {
        return Vec::new();
    }
    let (scale, ox, oy) = minimap_transform(bounds);
    let min_x = MINIMAP_PIN_MARGIN;
    let max_x = MINIMAP_WIDTH - MINIMAP_PIN_MARGIN;
    let min_y = MINIMAP_PIN_MARGIN;
    let max_y = MINIMAP_HEIGHT - MINIMAP_PIN_MARGIN;
    let mut placed: Vec<(f32, f32)> = occupied.to_vec();
    state
        .collaborators
        .iter()
        .filter_map(|collaborator| {
            let cursor = collaborator.cursor?;
            if !cursor.x.is_finite() || !cursor.y.is_finite() {
                return None;
            }
            let base_x = (ox + (cursor.x - bounds.0) * scale).clamp(min_x, max_x);
            let base_y = (oy + (cursor.y - bounds.1) * scale).clamp(min_y, max_y);
            let (mx, my) = nudge_pin(base_x, base_y, &placed, min_x, max_x, min_y, max_y);
            placed.push((mx, my));
            Some(MinimapCollaboratorPin {
                id: collaborator.id.clone(),
                name: collaborator.name.clone(),
                initials: collaborator.initials(),
                color: collaborator.color,
                mx,
                my,
            })
        })
        .collect()
}

struct MinimapProjection {
    bounds: (f32, f32, f32, f32),
    scale: f32,
    offset_x: f32,
    offset_y: f32,
}

impl MinimapProjection {
    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        let left = self.offset_x + (x - self.bounds.0) * self.scale;
        let top = self.offset_y + (y - self.bounds.1) * self.scale;
        Bounds::new(
            Point::new(px(left), px(top)),
            Size::new(
                px((width * self.scale).max(0.0)),
                px((height * self.scale).max(0.0)),
            ),
        )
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
        let container = state.canvas_size.unwrap_or(container);
        let (graph_bounds, has_any) = compute_minimap_bounds(state, container);
        if !has_any || graph_bounds.2 <= 0.0 || graph_bounds.3 <= 0.0 {
            return;
        }
        let (scale, offset_x, offset_y) = minimap_transform(graph_bounds);
        let flow_x = (mx - offset_x) / scale + graph_bounds.0;
        let flow_y = (my - offset_y) / scale + graph_bounds.1;
        state.set_center(flow_x, flow_y, container.0, container.1);
        state.clamp_viewport_extent();
        cx.notify();
    });
}

/// Resolve an edge's visible minimap endpoints, mapping collapsed children to
/// their outermost collapsed boundary proxy.
fn minimap_edge_nodes<'a>(
    state: &'a FlowState,
    edge: &crate::FlowEdge,
) -> Option<(&'a FlowNode, &'a FlowNode)> {
    if edge.hidden {
        return None;
    }
    let src_id = state.resolved_endpoint_id(&edge.source)?;
    let tgt_id = state.resolved_endpoint_id(&edge.target)?;
    if src_id == tgt_id {
        return None;
    }
    let source = state.get_node(&src_id)?;
    let target = state.get_node(&tgt_id)?;
    (!source.hidden && !target.hidden).then_some((source, target))
}

/// Paint the minimap contents.
fn paint_minimap(
    bounds: &Bounds<Pixels>,
    state: &FlowState,
    container: (f32, f32),
    ink: u32,
    bg: u32,
    window: &mut Window,
) {
    let (graph_bounds, has_any) = compute_minimap_bounds(state, container);
    if !has_any || graph_bounds.2 <= 0.0 || graph_bounds.3 <= 0.0 {
        return;
    }

    let light_surface = surface_is_light(bg);
    let (scale, ox, oy) = minimap_transform(graph_bounds);
    let offset_x = bounds.origin.x.as_f32() + ox;
    let offset_y = bounds.origin.y.as_f32() + oy;
    let projection = MinimapProjection {
        bounds: graph_bounds,
        scale,
        offset_x,
        offset_y,
    };

    let search = &state.search_highlight;
    let search_active = search.is_active();
    let presentation = &state.presentation;
    let presentation_active = !search_active && presentation.active;
    let isolated = if search_active || presentation_active {
        None
    } else {
        state.isolated_layer_set()
    };
    let (proxy_matches, proxy_active) = state.search_proxy_nodes();
    let node_search_state = |node: &FlowNode| -> (bool, bool) {
        if !search_active {
            return (false, false);
        }
        let active = search.is_active_node(&node.id) || proxy_active.as_ref() == Some(&node.id);
        let matched = active || search.matches_node(&node.id) || proxy_matches.contains(&node.id);
        (matched, active)
    };
    let active_ring = if light_surface {
        0x1d4ed8ff
    } else {
        0x93c5fdff
    };

    // 1. Named regions (subtle tinted fills and borders).
    for node in visible_region_nodes(state) {
        let (w, h) = node.dimensions();
        let rect = projection.rect(node.position.x, node.position.y, w, h);
        let paint_state = if search_active {
            let (matched, active) = node_search_state(node);
            if active {
                RegionPaintState::SearchActive
            } else if matched {
                RegionPaintState::SearchMatched
            } else {
                RegionPaintState::SearchUnmatched
            }
        } else if presentation_active {
            if presentation.is_node_focused(node.id.as_str()) {
                RegionPaintState::PresentationFocus
            } else if presentation.dim_unrevealed
                && !presentation.is_node_revealed(node.id.as_str())
            {
                RegionPaintState::PresentationUnmatched
            } else {
                RegionPaintState::Normal
            }
        } else if isolated
            .as_ref()
            .is_some_and(|isolated| !isolated.contains(&node.id))
        {
            RegionPaintState::IsolatedDim
        } else {
            RegionPaintState::Normal
        };
        let (background_rgba, border_rgba, border_width) =
            region_colors(node, ink, paint_state, active_ring);
        window.paint_quad(PaintQuad {
            bounds: rect,
            corner_radii: Corners::default(),
            background: gpui::rgba(background_rgba).into(),
            border_widths: Edges::all(px(border_width)),
            border_color: gpui::rgba(border_rgba).into(),
            border_style: BorderStyle::default(),
        });
    }

    // 2. Edges as 1px lines between visible (or proxied) node centers.
    for edge in &state.edges {
        let Some((src, tgt)) = minimap_edge_nodes(state, edge) else {
            continue;
        };
        let (sw, sh) = src.dimensions();
        let (tw, th) = tgt.dimensions();
        let sx = offset_x + (src.position.x + sw / 2.0 - graph_bounds.0) * scale;
        let sy = offset_y + (src.position.y + sh / 2.0 - graph_bounds.1) * scale;
        let tx = offset_x + (tgt.position.x + tw / 2.0 - graph_bounds.0) * scale;
        let ty = offset_y + (tgt.position.y + th / 2.0 - graph_bounds.1) * scale;
        let edge_isolated = isolated
            .as_ref()
            .is_some_and(|isolated| isolated.contains(&src.id) || isolated.contains(&tgt.id));
        let is_journey = presentation_active && presentation.journey_edges.contains(&edge.id);
        let edge_rgba = if search_active {
            if search.is_active_edge(&edge.id) {
                0x2563ebff
            } else if search.matches_edge(&edge.id) {
                0xf59e0bcc
            } else {
                (ink << 8) | 0x24
            }
        } else if is_journey {
            0x0d9488ff
        } else if presentation_active
            && presentation.dim_unrevealed
            && !presentation.is_edge_revealed(edge.id.as_str())
        {
            (ink << 8) | 0x20
        } else if isolated.is_some() && !edge_isolated {
            (ink << 8) | 0x24
        } else if src.selected || tgt.selected {
            0x3b82f688
        } else {
            (ink << 8) | 0x44
        };
        let edge_color: Background = gpui::rgba(edge_rgba).into();
        let mut builder = PathBuilder::stroke(px(if is_journey { 1.8 } else { 1.0 }));
        builder.move_to(Point::new(px(sx), px(sy)));
        builder.line_to(Point::new(px(tx), px(ty)));
        if let Ok(path) = builder.build() {
            window.paint_path(path, edge_color);
        }
    }

    // 3. Non-region nodes sorted by z-order.
    let mut non_regions: Vec<&FlowNode> = state
        .nodes
        .iter()
        .filter(|node| !node.hidden && !is_region_node(state, node))
        .collect();
    non_regions.sort_by_key(|node| node.z_index);
    for node in non_regions {
        let (w, h) = node.dimensions();
        let rect = projection.rect(node.position.x, node.position.y, w, h);
        if search_active {
            let (matched, active) = node_search_state(node);
            let (background, border, border_width) = if active {
                (0x2563ebff, active_ring, 1.5)
            } else if matched {
                (0xf59e0bdd, 0xd97706ff, 1.0)
            } else {
                let base = node
                    .fill_color
                    .map(|color| (color & 0x00ff_ffff) << 8)
                    .unwrap_or(ink << 8);
                (base | 0x28, (ink << 8) | 0x36, 1.0)
            };
            window.paint_quad(PaintQuad {
                bounds: rect,
                corner_radii: Corners::default(),
                background: gpui::rgba(background).into(),
                border_widths: Edges::all(px(border_width)),
                border_color: gpui::rgba(border).into(),
                border_style: BorderStyle::default(),
            });
        } else if presentation_active && presentation.is_node_focused(node.id.as_str()) {
            window.paint_quad(PaintQuad {
                bounds: rect,
                corner_radii: Corners::default(),
                background: gpui::rgba(0x0d9488ee).into(),
                border_widths: Edges::all(px(1.6)),
                border_color: gpui::rgba(0x0d9488ff).into(),
                border_style: BorderStyle::default(),
            });
        } else if presentation_active
            && presentation.dim_unrevealed
            && !presentation.is_node_revealed(node.id.as_str())
        {
            let base = node
                .fill_color
                .map(|color| (color & 0x00ff_ffff) << 8)
                .unwrap_or(ink << 8);
            window.paint_quad(PaintQuad {
                bounds: rect,
                corner_radii: Corners::default(),
                background: gpui::rgba(base | 0x20).into(),
                border_widths: Edges::all(px(1.0)),
                border_color: gpui::rgba((ink << 8) | 0x24).into(),
                border_style: BorderStyle::default(),
            });
        } else if isolated
            .as_ref()
            .is_some_and(|isolated| !isolated.contains(&node.id))
        {
            let base = node
                .fill_color
                .map(|color| (color & 0x00ff_ffff) << 8)
                .unwrap_or(ink << 8);
            window.paint_quad(PaintQuad {
                bounds: rect,
                corner_radii: Corners::default(),
                background: gpui::rgba(base | 0x28).into(),
                border_widths: Edges::all(px(1.0)),
                border_color: gpui::rgba((ink << 8) | 0x24).into(),
                border_style: BorderStyle::default(),
            });
        } else if node.selected {
            let ring = if light_surface {
                0x1d4ed8ff
            } else {
                0x93c5fdff
            };
            window.paint_quad(PaintQuad {
                bounds: rect,
                corner_radii: Corners::default(),
                background: gpui::rgba(0x3b82f6ee).into(),
                border_widths: Edges::all(px(1.5)),
                border_color: gpui::rgba(ring).into(),
                border_style: BorderStyle::default(),
            });
        } else {
            let rgba = node
                .fill_color
                .map(|color| ((color & 0x00ff_ffff) << 8) | 0x99)
                .unwrap_or((ink << 8) | 0x7a);
            window.paint_quad(fill(rect, gpui::rgba(rgba)));
        }
    }

    // 4. Collaborator selections and viewports.
    for collaborator in &state.collaborators {
        let color_base = (collaborator.color & 0x00ff_ffff) << 8;
        for selected_id in &collaborator.selection {
            let Some(node) = state
                .nodes
                .iter()
                .find(|node| !node.hidden && node.id.as_str() == selected_id.as_str())
            else {
                continue;
            };
            let (w, h) = node.dimensions();
            let rect = projection.rect(node.position.x, node.position.y, w, h);
            window.paint_quad(PaintQuad {
                bounds: rect,
                corner_radii: Corners::default(),
                background: gpui::rgba(0x00000000).into(),
                border_widths: Edges::all(px(1.5)),
                border_color: gpui::rgba(color_base | 0xdd).into(),
                border_style: BorderStyle::default(),
            });
        }
        if let Some(viewport) = collaborator.viewport
            && viewport.x.is_finite()
            && viewport.y.is_finite()
            && viewport.zoom.is_finite()
            && viewport.zoom > 0.0
        {
            let vp_left = -viewport.x / viewport.zoom;
            let vp_top = -viewport.y / viewport.zoom;
            let vp_width = container.0 / viewport.zoom;
            let vp_height = container.1 / viewport.zoom;
            let rect = projection.rect(vp_left, vp_top, vp_width, vp_height);
            window.paint_quad(PaintQuad {
                bounds: rect,
                corner_radii: Corners::default(),
                background: gpui::rgba(color_base | 0x16).into(),
                border_widths: Edges::all(px(1.0)),
                border_color: gpui::rgba(color_base | 0x88).into(),
                border_style: BorderStyle::default(),
            });
        }
    }

    // 5. Current viewport indicator.
    let viewport = &state.viewport;
    if viewport.x.is_finite()
        && viewport.y.is_finite()
        && viewport.zoom.is_finite()
        && viewport.zoom > 0.0
    {
        let vp_left = -viewport.x / viewport.zoom;
        let vp_top = -viewport.y / viewport.zoom;
        let vp_width = container.0 / viewport.zoom;
        let vp_height = container.1 / viewport.zoom;
        let rect = projection.rect(vp_left, vp_top, vp_width, vp_height);
        window.paint_quad(PaintQuad {
            bounds: rect,
            corner_radii: Corners::default(),
            background: gpui::rgba(0x3b82f61e).into(),
            border_widths: Edges::all(px(1.5)),
            border_color: gpui::rgba(0x3b82f6cc).into(),
            border_style: BorderStyle::default(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MINIMAP_HEIGHT, MINIMAP_WIDTH, RegionPaintState, bookmark_world_center,
        compute_minimap_bounds, graph_fits_view, is_region_node, minimap_edge_nodes, minimap_ink,
        project_bookmarks, project_collaborators, project_regions, region_colors, region_label,
        viewport_matches_bookmark,
    };
    use crate::{
        CollaboratorPresence, FlowEdge, FlowNode, FlowPoint, FlowState, FrameBackground, Viewport,
        ViewportBookmark,
    };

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
    fn minimap_resolves_proxied_edges_to_collapsed_boundary() {
        let mut boundary = FlowNode::new("boundary", 0.0, 0.0).size(400.0, 300.0);
        boundary.node_type = Some("Boundary".into());
        let mut child = FlowNode::new("child", 40.0, 60.0).size(100.0, 60.0);
        child.parent_id = Some("boundary".into());
        let mut peer = FlowNode::new("peer", 600.0, 0.0).size(100.0, 60.0);
        peer.node_type = Some("Service".into());
        let mut state = FlowState::new(
            vec![boundary, child, peer],
            vec![
                FlowEdge::new("external", "child", "peer"),
                FlowEdge::new("internal", "child", "boundary"),
            ],
        );
        assert!(state.set_boundary_collapsed("boundary", true));
        let external = &state.edges[0];
        let (source, target) = minimap_edge_nodes(&state, external).expect("proxied endpoints");
        assert_eq!(source.id.as_ref(), "boundary");
        assert_eq!(target.id.as_ref(), "peer");
        assert!(minimap_edge_nodes(&state, &state.edges[1]).is_none());

        let (bounds, has_any) = compute_minimap_bounds(&state, (300.0, 200.0));
        assert!(has_any);
        let (_, _, max_x, max_y) = bounds;
        assert_eq!(
            (max_x, max_y),
            (800.0, 184.0),
            "hidden child should not expand minimap bounds"
        );
    }

    #[test]
    fn minimap_ink_changes_with_surface_luminance() {
        assert_eq!(minimap_ink(0xfbf8ed), 0x343434);
        assert_eq!(minimap_ink(0x18181b), 0xd4d4d8);
    }

    #[test]
    fn minimap_bounds_union_nodes_bookmarks_collaborators_and_pad_single_points() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("visible", 0.0, 0.0).size(100.0, 50.0),
                FlowNode::new("hidden", 1000.0, 1000.0).size(100.0, 100.0),
            ],
            vec![],
        );
        state.nodes[1].hidden = true;
        let container = (800.0, 600.0);
        let (bounds, has_any) = compute_minimap_bounds(&state, container);
        assert!(has_any);
        assert_eq!(bounds, (-50.0, -50.0, 200.0, 150.0));

        // A bookmark at the default viewport center adds (400, 300).
        state.bookmarks.push(ViewportBookmark {
            id: "overview".into(),
            name: "Overview".into(),
            viewport: Viewport::default(),
        });
        state.collaborators.push(CollaboratorPresence {
            id: "ada".into(),
            name: "Ada Lovelace".into(),
            color: 0x3b82f6,
            cursor: Some(FlowPoint::new(-100.0, 500.0)),
            selection: Vec::new(),
            viewport: None,
        });
        let (bounds, has_any) = compute_minimap_bounds(&state, container);
        assert!(has_any);
        // Union spans x -100..400 and y 0..500, then 50px padding each side.
        assert_eq!(bounds, (-150.0, -50.0, 600.0, 600.0));

        let mut only_cursor = FlowState::new(vec![], vec![]);
        only_cursor.collaborators.push(CollaboratorPresence {
            id: "solo".into(),
            name: "Solo".into(),
            color: 0x111111,
            cursor: Some(FlowPoint::new(25.0, -10.0)),
            selection: Vec::new(),
            viewport: None,
        });
        let (bounds, has_any) = compute_minimap_bounds(&only_cursor, container);
        assert!(has_any);
        assert_eq!(bounds, (-25.0, -60.0, 100.0, 100.0));

        let empty = FlowState::new(vec![], vec![]);
        assert_eq!(
            compute_minimap_bounds(&empty, container),
            ((0.0, 0.0, 0.0, 0.0), false)
        );
    }

    #[test]
    fn regions_detect_boundaries_and_visible_parents_and_sort_by_z_index() {
        let mut boundary = FlowNode::new("boundary", 0.0, 0.0).size(200.0, 120.0);
        boundary.node_type = Some("Boundary".into());
        boundary.label = "  Group One \n second line".into();
        boundary.z_index = 5;
        let mut parent = FlowNode::new("parent", 300.0, 0.0).size(200.0, 120.0);
        parent.label = "Parent".into();
        parent.z_index = -2;
        let mut child = FlowNode::new("child", 320.0, 20.0).size(60.0, 40.0);
        child.parent_id = Some("parent".into());
        let mut plain = FlowNode::new("plain", 0.0, 300.0).size(100.0, 60.0);
        plain.label = "Plain".into();
        let state = FlowState::new(vec![boundary, parent, child, plain], vec![]);

        assert!(is_region_node(&state, &state.nodes[0]));
        assert!(is_region_node(&state, &state.nodes[1]));
        assert!(!is_region_node(&state, &state.nodes[2]));
        assert!(!is_region_node(&state, &state.nodes[3]));
        assert_eq!(region_label(&state.nodes[0]).as_deref(), Some("Group One"));
        assert_eq!(region_label(&state.nodes[3]).as_deref(), Some("Plain"));
        assert_eq!(
            region_label(&FlowNode::new("empty", 0.0, 0.0)).as_deref(),
            None
        );

        let bounds = (-50.0, -50.0, 700.0, 500.0);
        let regions = project_regions(&state, bounds, (800.0, 600.0));
        let ids: Vec<&str> = regions.iter().map(|region| region.id.as_str()).collect();
        assert_eq!(ids, vec!["parent", "boundary"]);
        assert_eq!(regions[0].z_index, -2);
        assert_eq!(regions[1].z_index, 5);
        assert!(regions[0].show_label);
        assert!(regions[1].show_label);

        for (index, region) in regions.iter().enumerate() {
            let chip = (
                region.x + 2.0,
                region.y + 2.0,
                (region.w - 4.0).min(88.0),
                14.0,
            );
            assert!(chip.0 >= 0.0);
            assert!(chip.1 >= 0.0);
            assert!(chip.0 + chip.2 <= MINIMAP_WIDTH + 0.001);
            assert!(chip.1 + chip.3 <= MINIMAP_HEIGHT + 0.001);
            for other in regions
                .iter()
                .skip(index + 1)
                .filter(|other| other.show_label)
            {
                let other_chip = (
                    other.x + 2.0,
                    other.y + 2.0,
                    (other.w - 4.0).min(88.0),
                    14.0,
                );
                let overlap = chip.0 < other_chip.0 + other_chip.2
                    && chip.0 + chip.2 > other_chip.0
                    && chip.1 < other_chip.1 + other_chip.3
                    && chip.1 + chip.3 > other_chip.1;
                assert!(!overlap);
            }
        }
    }

    #[test]
    fn region_labels_skip_small_overlapping_and_collapse_overlapping_chips() {
        // Large bounds keep region sizes small once projected.
        let mut state = FlowState::new(
            vec![
                FlowNode::new("small", 0.0, 0.0).size(20.0, 20.0),
                FlowNode::new("big", 300.0, 0.0).size(200.0, 120.0),
                FlowNode::new("overlap", 305.0, 4.0).size(200.0, 120.0),
            ],
            vec![],
        );
        for node in &mut state.nodes {
            node.node_type = Some("Boundary".into());
            node.label = "Region".into();
        }
        let bounds = (-50.0, -50.0, 1000.0, 700.0);
        let regions = project_regions(&state, bounds, (800.0, 600.0));
        assert!(
            !regions[0].show_label,
            "small regions should not show labels"
        );
        assert!(regions[1].show_label);
        assert!(!regions[2].show_label, "overlapping chip should be hidden");

        // Cap visible labels at six, and avoid the collapse button corner.
        let mut many = FlowState::new(
            (0..8)
                .map(|index| {
                    let column = (index % 4) as f32;
                    let row = (index / 4) as f32;
                    let mut node = FlowNode::new(
                        format!("region-{index}"),
                        20.0 + column * 140.0,
                        20.0 + row * 70.0,
                    )
                    .size(120.0, 60.0);
                    node.node_type = Some("Boundary".into());
                    node.label = format!("R{index}").into();
                    node
                })
                .collect(),
            vec![],
        );
        let bounds = (0.0, 0.0, 600.0, 400.0);
        let regions = project_regions(&many, bounds, (800.0, 600.0));
        assert_eq!(regions.iter().filter(|region| region.show_label).count(), 6);
        for region in regions.iter().filter(|region| region.show_label) {
            let chip = (
                region.x + 2.0,
                region.label_y,
                (region.w - 4.0).min(88.0),
                14.0,
            );
            let collapse = (MINIMAP_WIDTH - 24.0, 0.0, 24.0, 22.0);
            let overlap = chip.0 < collapse.0 + collapse.2
                && chip.0 + chip.2 > collapse.0
                && chip.1 < collapse.1 + collapse.3
                && chip.1 + chip.3 > collapse.1;
            assert!(!overlap);
        }

        // Ensure hidden regions are excluded.
        many.nodes[0].hidden = true;
        let regions = project_regions(&many, bounds, (800.0, 600.0));
        assert!(!regions.iter().any(|region| region.id == "region-0"));
    }

    #[test]
    fn bookmarks_project_clamp_nudge_collisions_and_match_active_viewport() {
        let mut state = FlowState::new(
            vec![FlowNode::new("a", 0.0, 0.0).size(100.0, 100.0)],
            vec![],
        );
        let container = (800.0, 600.0);
        state.bookmarks.push(ViewportBookmark {
            id: "same-a".into(),
            name: "Same A".into(),
            viewport: Viewport::default(),
        });
        state.bookmarks.push(ViewportBookmark {
            id: "same-b".into(),
            name: "Same B".into(),
            viewport: Viewport::default(),
        });
        let (bounds, has_any) = compute_minimap_bounds(&state, container);
        assert!(has_any);
        let pins = project_bookmarks(&state, bounds, container);
        assert_eq!(pins.len(), 2);
        for pin in &pins {
            assert!((12.0..=MINIMAP_WIDTH - 12.0).contains(&pin.mx));
            assert!((12.0..=MINIMAP_HEIGHT - 12.0).contains(&pin.my));
        }
        let distance = (pins[0].mx - pins[1].mx).hypot(pins[0].my - pins[1].my);
        assert!(
            distance >= 14.0,
            "colliding bookmark pins should be nudged apart, got {distance}"
        );
        assert!(pins[0].active && pins[1].active);
        assert_eq!(pins[0].index, 0);
        assert_eq!(pins[1].index, 1);
        assert_eq!(pins[0].name, "Same A");

        // Current viewport outside tolerances deactivates the pins.
        state.viewport = Viewport {
            x: 13.0,
            y: 0.0,
            zoom: 1.0,
        };
        let pins = project_bookmarks(&state, bounds, container);
        assert!(!pins[0].active);
        let bm = Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        };
        assert!(viewport_matches_bookmark(
            Viewport {
                x: 11.0,
                y: -11.0,
                zoom: 1.05
            },
            bm
        ));
        assert!(!viewport_matches_bookmark(
            Viewport {
                x: 0.0,
                y: 0.0,
                zoom: 1.061
            },
            bm
        ));

        // Explicit small bounds force projection far outside and clamp to margins.
        state.bookmarks.truncate(1);
        let pins = project_bookmarks(&state, (0.0, 0.0, 10.0, 10.0), container);
        assert!((pins[0].mx - (MINIMAP_WIDTH - 12.0)).abs() < 0.001);
        assert!((pins[0].my - (MINIMAP_HEIGHT - 12.0)).abs() < 0.001);
        assert_eq!(
            bookmark_world_center(
                Viewport {
                    x: 40.0,
                    y: 20.0,
                    zoom: 2.0
                },
                (400.0, 200.0)
            ),
            (80.0, 40.0)
        );
    }

    #[test]
    fn collaborators_project_valid_cursors_with_initials_and_clamping() {
        let mut state = FlowState::new(vec![], vec![]);
        state.collaborators.push(CollaboratorPresence {
            id: "ada".into(),
            name: "Ada Lovelace".into(),
            color: 0x3b82f6,
            cursor: Some(FlowPoint::new(100.0, 50.0)),
            selection: vec!["a".into()],
            viewport: None,
        });
        state.collaborators.push(CollaboratorPresence {
            id: "no-cursor".into(),
            name: "No Cursor".into(),
            color: 0x111111,
            cursor: None,
            selection: Vec::new(),
            viewport: None,
        });
        state.collaborators.push(CollaboratorPresence {
            id: "nan".into(),
            name: "Nan Cursor".into(),
            color: 0x222222,
            cursor: Some(FlowPoint::new(f32::NAN, 10.0)),
            selection: Vec::new(),
            viewport: None,
        });
        let container = (800.0, 600.0);
        let (bounds, has_any) = compute_minimap_bounds(&state, container);
        assert!(has_any);
        assert_eq!(bounds, (50.0, 0.0, 100.0, 100.0));
        let pins = project_collaborators(&state, bounds);
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[0].id, "ada");
        assert_eq!(pins[0].name, "Ada Lovelace");
        assert_eq!(pins[0].initials, "AL");
        assert_eq!(pins[0].color, 0x3b82f6);
        assert!((pins[0].mx - (MINIMAP_WIDTH * 0.5)).abs() < 1.0);
        assert!((pins[0].my - (MINIMAP_HEIGHT * 0.5)).abs() < 1.0);

        let clamped = project_collaborators(&state, (0.0, 0.0, 1.0, 1.0));
        assert_eq!(clamped.len(), 1);
        assert!((clamped[0].mx - (MINIMAP_WIDTH - 12.0)).abs() < 0.001);
        assert!((clamped[0].my - (MINIMAP_HEIGHT - 12.0)).abs() < 0.001);

        let occupied = [(pins[0].mx, pins[0].my)];
        let nudged = super::project_collaborators_avoiding(&state, bounds, &occupied);
        assert_eq!(nudged.len(), 1);
        assert!(
            (nudged[0].mx - occupied[0].0).hypot(nudged[0].my - occupied[0].1)
                >= super::PIN_COLLISION_DISTANCE
        );
    }

    #[test]
    fn region_paint_honors_frame_background_and_fill_preference() {
        let ink = 0xabcdefu32;
        let active_ring = 0x1d4ed8ffu32;
        let mut node = FlowNode::new("region", 0.0, 0.0)
            .fill_color(0x112233)
            .stroke_color(0x445566);
        let fill_tint = 0x112233u32 << 8;
        let fallback_tint = ink << 8;
        let stroke_border = (0x445566u32 << 8) | 0x99;

        assert_eq!(
            region_colors(&node, ink, RegionPaintState::Normal, active_ring),
            (fill_tint | 0x1c, stroke_border, 1.0)
        );
        assert_eq!(
            region_colors(&node, ink, RegionPaintState::IsolatedDim, active_ring),
            (fill_tint | 0x28, (ink << 8) | 0x24, 1.0)
        );
        assert_eq!(
            region_colors(&node, ink, RegionPaintState::SearchUnmatched, active_ring),
            (fill_tint | 0x28, (ink << 8) | 0x36, 1.0)
        );

        node.frame_style.background = FrameBackground::Solid;
        assert_eq!(
            region_colors(&node, ink, RegionPaintState::Normal, active_ring),
            (fill_tint | 0x2e, stroke_border, 1.0)
        );

        node.frame_style.background = FrameBackground::None;
        assert_eq!(
            region_colors(&node, ink, RegionPaintState::Normal, active_ring),
            (0, stroke_border, 1.0)
        );
        node.selected = true;
        assert_eq!(
            region_colors(&node, ink, RegionPaintState::Normal, active_ring),
            (fill_tint | 0x1c, 0x3b82f6dd, 1.0)
        );
        assert_eq!(
            region_colors(&node, ink, RegionPaintState::SearchMatched, active_ring),
            (0xf59e0bdd, 0xd97706ff, 1.0)
        );
        assert_eq!(
            region_colors(&node, ink, RegionPaintState::SearchActive, active_ring),
            (0x2563ebff, active_ring, 1.5)
        );
        node.selected = false;
        assert_eq!(
            region_colors(&node, ink, RegionPaintState::IsolatedDim, active_ring),
            (0, (ink << 8) | 0x24, 1.0)
        );

        let stroke_only = FlowNode::new("stroke", 0.0, 0.0).stroke_color(0x445566);
        let mut stroke_only = stroke_only;
        stroke_only.frame_style.background = FrameBackground::Solid;
        assert_eq!(
            region_colors(&stroke_only, ink, RegionPaintState::Normal, active_ring),
            ((0x445566u32 << 8) | 0x2e, stroke_border, 1.0)
        );

        let plain = FlowNode::new("plain", 0.0, 0.0);
        assert_eq!(
            region_colors(&plain, ink, RegionPaintState::Normal, active_ring),
            (fallback_tint | 0x1c, (ink << 8) | 0x66, 1.0)
        );
        let mut plain_none = plain;
        plain_none.frame_style.background = FrameBackground::None;
        assert_eq!(
            region_colors(&plain_none, ink, RegionPaintState::Normal, active_ring),
            (0, (ink << 8) | 0x66, 1.0)
        );
    }
}

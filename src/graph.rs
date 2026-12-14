use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::edges;
use crate::overlay::readable_ink;
use crate::store::FlowState;
use crate::types::*;

type NodeRendererFn = Box<dyn Fn(&FlowNode, &mut Window, &mut App) -> AnyElement>;
type NodeToolbarFn =
    Box<dyn Fn(&FlowNode, &Entity<FlowState>, &mut Window, &mut App) -> AnyElement>;
type EdgeToolbarFn =
    Box<dyn Fn(&FlowEdge, &Entity<FlowState>, &mut Window, &mut App) -> AnyElement>;
type ContextMenuFn =
    Box<dyn Fn(&ContextMenuState, &Entity<FlowState>, &mut Window, &mut App) -> AnyElement>;
type ViewportPortalFn = Box<dyn Fn(&Viewport, &mut Window, &mut App) -> AnyElement>;

fn settle(element: Div, id: SharedString, reduced: bool) -> AnyElement {
    if reduced {
        return element.into_any_element();
    }
    element
        .with_animation(
            id,
            Animation::new(std::time::Duration::from_millis(90))
                .with_easing(|t| 1.0 - (1.0 - t).powi(3)),
            |el, t| el.opacity(0.72 + 0.28 * t),
        )
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Chrome {
    Standard,
    Card,
    Custom,
}

/// The top-level flow graph component.
///
/// Renders nodes as positioned divs and edges via a canvas paint layer.
pub struct FlowGraph {
    state: Entity<FlowState>,
    focus_handle: FocusHandle,
    node_renderers: HashMap<SharedString, NodeRendererFn>,
    default_renderer: Option<NodeRendererFn>,
    /// Optional floating toolbar rendered above a single selected node (React Flow NodeToolbar).
    node_toolbar_renderer: Option<NodeToolbarFn>,
    /// Optional floating toolbar rendered above a single selected edge midpoint (React Flow EdgeToolbar).
    edge_toolbar_renderer: Option<EdgeToolbarFn>,
    /// Optional right-click context menu renderer for nodes and canvas background.
    context_menu_renderer: Option<ContextMenuFn>,
    /// Optional flow-coordinate overlay portal rendered on top of the canvas (React Flow ViewportPortal).
    viewport_portal_renderer: Option<ViewportPortalFn>,
    /// Called when a new connection is completed.
    on_connect: Option<Rc<dyn Fn(&Connection, &EdgeId, &mut FlowState)>>,
    /// Called when a new connection drag is released over empty canvas.
    on_connect_end_on_pane: Option<Rc<dyn Fn(&ConnectionDrop, &mut FlowState)>>,
    /// Custom validation for connections. Return false to reject.
    is_valid_connection: Option<Rc<dyn Fn(&Connection, &FlowState) -> bool>>,
    on_connection_attempt: Option<Rc<dyn Fn(&Connection, &FlowState)>>,
    /// Whether to show the default node wrapper chrome (bg, border, shadow, padding).
    chrome: Chrome,
    /// Background color for the canvas (default: 0xf8f8f8).
    bg_color: u32,
    /// Dot grid color (default: 0xd4d4d4).
    grid_color: u32,
    /// Background pattern style.
    bg_pattern: BackgroundPattern,
    /// Node wrapper background color.
    node_bg_color: u32,
    /// Node wrapper border color.
    node_border_color: u32,
    /// Whether we've done the initial measurement pass.
    measured: bool,
    /// Last painted canvas origin in window coordinates (updated during canvas paint).
    canvas_origin: Rc<Cell<(f32, f32)>>,
    /// Reference timestamp for animated edge marching-ants phase.
    anim_start: Instant,
    hovered_edge: Rc<RefCell<Option<EdgeId>>>,
    pressed_edge_delete: Rc<RefCell<Option<EdgeId>>>,
    tracing: Rc<Cell<bool>>,
    spotlight: crate::spotlight::Spotlight,
    last_spacing: Option<(Instant, [Option<SpacingGuide>; 4])>,
    cue_timer: Option<(Instant, Task<()>)>,
}

impl Focusable for FlowGraph {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FlowGraph {
    pub fn new(state: Entity<FlowState>, cx: &mut Context<Self>) -> Self {
        Self {
            state,
            focus_handle: cx.focus_handle(),
            node_renderers: HashMap::new(),
            default_renderer: None,
            node_toolbar_renderer: None,
            edge_toolbar_renderer: None,
            context_menu_renderer: None,
            viewport_portal_renderer: None,
            on_connect: None,
            on_connect_end_on_pane: None,
            is_valid_connection: None,
            on_connection_attempt: None,
            chrome: Chrome::Standard,
            bg_color: 0xf8f8f8,
            grid_color: 0xd4d4d4,
            bg_pattern: BackgroundPattern::Dots,
            node_bg_color: 0xffffff,
            node_border_color: 0xe2e2e2,
            measured: false,
            canvas_origin: Rc::new(Cell::new((0.0, 0.0))),
            anim_start: Instant::now(),
            hovered_edge: Rc::new(RefCell::new(None)),
            pressed_edge_delete: Rc::new(RefCell::new(None)),
            tracing: Rc::default(),
            spotlight: Default::default(),
            last_spacing: None,
            cue_timer: None,
        }
    }

    /// Window coordinates of the painted canvas, excluding external headers and panels.
    pub fn canvas_origin(&self) -> (f32, f32) {
        self.canvas_origin.get()
    }

    /// Register a renderer for a specific node type.
    pub fn node_renderer(
        mut self,
        node_type: impl Into<SharedString>,
        renderer: impl Fn(&FlowNode, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.node_renderers
            .insert(node_type.into(), Box::new(renderer));
        self
    }

    /// Set the default renderer for nodes without a specific type renderer.
    pub fn default_renderer(
        mut self,
        renderer: impl Fn(&FlowNode, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.default_renderer = Some(Box::new(renderer));
        self
    }

    /// Register a floating toolbar rendered above a single selected foreground node.
    pub fn node_toolbar(
        mut self,
        renderer: impl Fn(&FlowNode, &Entity<FlowState>, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.node_toolbar_renderer = Some(Box::new(renderer));
        self
    }

    /// Register a floating toolbar rendered above a single selected edge midpoint.
    pub fn edge_toolbar(
        mut self,
        renderer: impl Fn(&FlowEdge, &Entity<FlowState>, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.edge_toolbar_renderer = Some(Box::new(renderer));
        self
    }

    /// Register a right-click context menu renderer for nodes and the canvas.
    pub fn context_menu(
        mut self,
        renderer: impl Fn(&ContextMenuState, &Entity<FlowState>, &mut Window, &mut App) -> AnyElement
        + 'static,
    ) -> Self {
        self.context_menu_renderer = Some(Box::new(renderer));
        self
    }

    /// Register a flow-coordinate overlay portal rendered outside node wrappers
    /// that pans and zooms with the viewport (React Flow `ViewportPortal`).
    pub fn viewport_portal(
        mut self,
        renderer: impl Fn(&Viewport, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.viewport_portal_renderer = Some(Box::new(renderer));
        self
    }

    /// Called once after a connection is committed, with its exact edge ID.
    pub fn on_connect(
        mut self,
        callback: impl Fn(&Connection, &EdgeId, &mut FlowState) + 'static,
    ) -> Self {
        self.on_connect = Some(Rc::new(callback));
        self
    }

    /// Called when a new connection drag is released over empty canvas
    /// (not snapped to any existing handle), enabling "Add Node on Edge Drop".
    pub fn on_connect_end_on_pane(
        mut self,
        callback: impl Fn(&ConnectionDrop, &mut FlowState) + 'static,
    ) -> Self {
        self.on_connect_end_on_pane = Some(Rc::new(callback));
        self
    }

    /// Hide the default node wrapper chrome (bg, border, shadow, padding).
    pub fn no_node_chrome(mut self) -> Self {
        self.chrome = Chrome::Custom;
        self
    }

    /// Let `CardStyle::render` fill the node and follow its contour for
    /// selection and focus. Ports remain above all card layers.
    pub fn card_nodes(mut self) -> Self {
        self.chrome = Chrome::Card;
        self
    }

    /// Set the canvas background color.
    pub fn bg_color(mut self, color: u32) -> Self {
        self.bg_color = color;
        self
    }

    /// Set the dot grid color.
    pub fn grid_color(mut self, color: u32) -> Self {
        self.grid_color = color;
        self
    }

    /// Set the node wrapper background color.
    pub fn node_bg_color(mut self, color: u32) -> Self {
        self.node_bg_color = color;
        self
    }

    /// Set the node wrapper border color.
    pub fn node_border_color(mut self, color: u32) -> Self {
        self.node_border_color = color;
        self
    }

    /// Set the background pattern (Dots, Lines, Cross).
    pub fn bg_pattern(mut self, pattern: BackgroundPattern) -> Self {
        self.bg_pattern = pattern;
        self
    }

    /// Update the background pattern at runtime.
    pub fn set_bg_pattern(&mut self, pattern: BackgroundPattern) {
        self.bg_pattern = pattern;
    }

    /// Update canvas and node chrome colors at runtime (e.g. to match a host theme).
    pub fn set_theme_colors(&mut self, bg: u32, grid: u32, node_bg: u32, node_border: u32) {
        self.bg_color = bg;
        self.grid_color = grid;
        self.node_bg_color = node_bg;
        self.node_border_color = node_border;
    }

    /// Set pure custom connection validation, shared by hover previews and commits.
    pub fn validate_connection(
        mut self,
        validator: impl Fn(&Connection, &FlowState) -> bool + 'static,
    ) -> Self {
        self.is_valid_connection = Some(Rc::new(validator));
        self
    }

    /// Observe an actual release on a structurally eligible port, before
    /// application validation. Preview renders never invoke this callback.
    pub fn on_connection_attempt(
        mut self,
        observer: impl Fn(&Connection, &FlowState) + 'static,
    ) -> Self {
        self.on_connection_attempt = Some(Rc::new(observer));
        self
    }

    /// Render a single node using the appropriate renderer.
    #[allow(clippy::too_many_arguments)]
    fn render_node(
        &self,
        node: &FlowNode,
        opacity: f32,
        viewport: &Viewport,
        is_connecting: bool,
        is_intersecting: bool,
        snap_node_id: Option<&NodeId>,
        entity_id: EntityId,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if node.hidden {
            return div().into_any_element();
        }

        let (screen_x, screen_y) = viewport.flow_to_screen(node.position);

        // Choose renderer
        let content = if let Some(node_type) = &node.node_type {
            if let Some(renderer) = self.node_renderers.get(node_type) {
                renderer(node, window, cx)
            } else {
                self.render_default_node(node, window, cx)
            }
        } else {
            self.render_default_node(node, window, cx)
        };

        let node_id = node.id.clone();
        let state = self.state.clone();
        let selected = node.selected;
        let is_kbd_focused = matches!(
            state.read(cx).focused_element.as_ref(),
            Some(FocusedElement::Node(id)) if *id == node.id
        );
        let dragging = node.dragging;
        let show_chrome = self.chrome == Chrome::Standard;
        let card = self.chrome == Chrome::Card;
        let node_bg = self.node_bg_color;
        let node_border = self.node_border_color;
        let element_id: ElementId = ElementId::Name(node.id.clone());

        // Build handle dot elements (skip if not connecting to reduce overhead)
        let node_w_for_handles = node
            .width
            .or_else(|| node.measured_width.map(|p| p.as_f32()))
            .unwrap_or(160.0);
        let node_h_for_handles = node
            .height
            .or_else(|| node.measured_height.map(|p| p.as_f32()))
            .unwrap_or(56.0);
        let handle_elements = if !node.handles.is_empty() {
            self.render_handles(
                &node.handles,
                &node.id,
                node_w_for_handles * viewport.zoom,
                node_h_for_handles * viewport.zoom,
                &state,
                is_connecting,
                snap_node_id,
                node_bg,
                node_border,
                entity_id,
                cx,
            )
        } else {
            Vec::new()
        };

        // Per-node measurement canvas: captures actual wrapper size.
        // Writes dimensions silently — the graph-level re-render is triggered once.
        let measure_state = self.state.clone();
        let measure_node_id = node.id.clone();
        let prev_w = node.measured_width;
        let prev_h = node.measured_height;
        let zoom = viewport.zoom;
        let measure_canvas = canvas(
            |_bounds, _window, _cx| {},
            move |bounds, _: (), _window, cx| {
                let w = bounds.size.width / zoom;
                let h = bounds.size.height / zoom;
                if prev_w != Some(w) || prev_h != Some(h) {
                    measure_state.update(cx, |state, _| {
                        if let Some(node) = state.get_node_mut(&measure_node_id) {
                            node.measured_width = Some(w);
                            node.measured_height = Some(h);
                        }
                    });
                }
            },
        )
        .size_full()
        .absolute();

        let explicit_w = node.width;
        let explicit_h = node.height;
        let is_resizable = node.resizable;
        let measured_w_f = node.measured_width.map(|p| p.as_f32()).unwrap_or(160.0);
        let measured_h_f = node.measured_height.map(|p| p.as_f32()).unwrap_or(60.0);

        let mut resizer_elements: Vec<AnyElement> = Vec::new();
        if is_resizable && selected {
            // Subtle corner dots on top-left, top-right, bottom-left
            for &(left_side, top_side) in &[(true, true), (false, true), (true, false)] {
                let mut dot = div()
                    .absolute()
                    .w(px(7.0))
                    .h(px(7.0))
                    .rounded(px(2.0))
                    .bg(gpui::rgb(0x3b82f6))
                    .border_1()
                    .border_color(gpui::rgb(0xffffff));
                dot = if left_side {
                    dot.left(px(-4.0))
                } else {
                    dot.right(px(-4.0))
                };
                dot = if top_side {
                    dot.top(px(-4.0))
                } else {
                    dot.bottom(px(-4.0))
                };
                resizer_elements.push(dot.into_any_element());
            }

            // Interactive bottom-right resize grip
            let state_resize = state.clone();
            let nid_resize = node_id.clone();
            let origin_resize = self.canvas_origin.clone();
            let cur_w = explicit_w.unwrap_or(measured_w_f);
            let cur_h = explicit_h.unwrap_or(measured_h_f);
            resizer_elements.push(
                div()
                    .id(SharedString::from(format!("resize-br-{}", node_id)))
                    .absolute()
                    .right(px(-5.0))
                    .bottom(px(-5.0))
                    .w(px(12.0))
                    .h(px(12.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::ResizeUpLeftDownRight)
                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                        let (ox, oy) = origin_resize.get();
                        let mx = event.position.x.as_f32() - ox;
                        let my = event.position.y.as_f32() - oy;
                        state_resize.update(cx, |state, _| {
                            if !state.interactive {
                                return;
                            }
                            state.begin_gesture();
                            state.drag_state = None;
                            state.pan_drag = None;
                            state.resize_state = Some(ResizeState {
                                node_id: nid_resize.clone(),
                                origin_mouse: (mx, my),
                                origin_size: (cur_w, cur_h),
                            });
                        });
                    })
                    .child(
                        div()
                            .w(px(9.0))
                            .h(px(9.0))
                            .rounded(px(2.0))
                            .bg(gpui::rgb(0x3b82f6))
                            .border_1()
                            .border_color(gpui::rgb(0xffffff)),
                    )
                    .into_any_element(),
            );
        }

        div()
            .id(element_id)
            .role(gpui::Role::Group)
            .aria_label(if node.label.is_empty() {
                node.id.clone()
            } else {
                node.label.clone()
            })
            .when(is_kbd_focused, |element| element.aria_active_descendant())
            .absolute()
            .left(px(screen_x))
            .top(px(screen_y))
            .when_some(
                explicit_w.or(node.measured_width.map(|p| p.as_f32())),
                |el: Stateful<Div>, w| el.w(px(w * zoom)),
            )
            .when_some(
                explicit_h.or(node.measured_height.map(|p| p.as_f32())),
                |el: Stateful<Div>, h| el.h(px(h * zoom)),
            )
            .opacity(opacity)
            .when(show_chrome, |el: Stateful<Div>| {
                el.bg(gpui::rgb(node_bg))
                    .rounded_lg()
                    .shadow_sm()
                    .px_4()
                    .py_2()
            })
            // GPUI paints a parent's border after its children. Reserve the
            // same layout inset, but paint the outline before the ports.
            .when(show_chrome || is_intersecting, |el| {
                let (width, color) = if is_intersecting {
                    (2., 0xf43f5e)
                } else {
                    (1., node_border)
                };
                el.border(px(width))
                    .border_color(gpui::transparent_black())
                    .child(
                        div()
                            .absolute()
                            .inset(px(-width))
                            .border(px(width))
                            .border_color(gpui::rgb(color))
                            .when(show_chrome, |outline| outline.rounded_lg()),
                    )
            })
            .cursor(if dragging {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .when(selected && !card, |el: Stateful<Div>| {
                // Do not change the content box on selection: even a one-pixel
                // border change can rewrap a title and move the grab point.
                let ring = div().absolute().inset(px(-1.));
                let ring = if node.shape.is_some() && !show_chrome {
                    ring.border_1().border_color(gpui::rgba(0x3b82f680))
                } else {
                    ring.border_2()
                        .border_color(gpui::rgb(0x3b82f6))
                        .when(show_chrome, |ring| ring.rounded_lg())
                };
                el.child(settle(
                    ring,
                    "selection-ring".into(),
                    cx.reduce_motion() || !window.is_window_active(),
                ))
            })
            .when(is_kbd_focused && !card, |el: Stateful<Div>| {
                el.child(
                    div()
                        .absolute()
                        .inset(px(-5.0))
                        .rounded(px(12.0))
                        .border_2()
                        .border_color(gpui::rgb(0xf59e0b))
                        .bg(gpui::rgba(0xf59e0b14)),
                )
            })
            .on_mouse_down(MouseButton::Right, {
                let node_id = node_id.clone();
                let state = state.clone();
                let origin = self.canvas_origin.clone();
                move |event, _window, cx| {
                    let (ox, oy) = origin.get();
                    let mx = event.position.x.as_f32() - ox;
                    let my = event.position.y.as_f32() - oy;
                    state.update(cx, |state, _| {
                        if !state.elements_selectable {
                            return;
                        }
                        for n in &mut state.nodes {
                            n.selected = n.id == node_id && n.selectable && !n.hidden;
                        }
                        for e in &mut state.edges {
                            e.selected = false;
                        }
                        state.context_menu = Some(ContextMenuState {
                            screen_pos: (mx, my),
                            node_id: Some(node_id.clone()),
                        });
                    });
                    cx.notify(entity_id);
                    cx.stop_propagation();
                }
            })
            .on_mouse_down(MouseButton::Left, {
                let node_id = node_id.clone();
                let state = state.clone();
                let origin = self.canvas_origin.clone();
                move |event, _window, cx| {
                    let multi = event.modifiers.platform;
                    let (ox, oy) = origin.get();
                    let mouse_pos =
                        Point::new(event.position.x - px(ox), event.position.y - px(oy));

                    state.update(cx, |state, _| {
                        state.start_node_drag(
                            &node_id,
                            multi,
                            (mouse_pos.x.as_f32(), mouse_pos.y.as_f32()),
                        );
                    });
                }
            })
            .child(content)
            .when(card && selected, |el| {
                el.child(settle(
                    node.card_style.ring(3., 2., 0x3b82f6),
                    "selection-ring".into(),
                    cx.reduce_motion() || !window.is_window_active(),
                ))
            })
            .when(card && is_kbd_focused, |el| {
                el.child(node.card_style.ring(6., 2., 0xf59e0b))
            })
            .child(measure_canvas)
            .children(handle_elements)
            .children(resizer_elements)
            .into_any_element()
    }

    /// Render handle dots for a node.
    #[allow(clippy::too_many_arguments)]
    fn render_handles(
        &self,
        handles: &[HandleDef],
        node_id: &NodeId,
        node_w: f32,
        node_h: f32,
        state: &Entity<FlowState>,
        is_connecting: bool,
        _snap_node_id: Option<&NodeId>,
        default_bg: u32,
        default_border: u32,
        entity_id: EntityId,
        cx: &App,
    ) -> Vec<AnyElement> {
        let handle_size = 16.0;
        let port_border = if crate::contrast_ratio(default_bg, default_border) >= 3.0 {
            default_border
        } else if readable_ink(default_bg) == 0xffffff {
            0x9299a3
        } else {
            0x626975
        };
        let half = handle_size / 2.0;
        let draft = state.read(cx).connecting.as_ref();

        handles
            .iter()
            .enumerate()
            .map(|(i, handle)| {
                let node_id = node_id.clone();
                let handle_id = handle.id.clone();
                let handle_type = handle.handle_type;
                let handle_position = handle.position;
                let state = state.clone();

                let same_side_count = handles
                    .iter()
                    .filter(|h| h.position == handle_position)
                    .count();
                let slot_idx = handles[..i]
                    .iter()
                    .filter(|h| h.position == handle_position)
                    .count();
                let frac = if same_side_count <= 1 {
                    0.5
                } else {
                    0.14 + 0.72 * (slot_idx as f32 / (same_side_count - 1) as f32)
                };

                let candidate = SnapTarget {
                    node_id: node_id.clone(),
                    handle_id: handle_id.clone(),
                    handle_type,
                    position: handle_position,
                    point: (0.0, 0.0),
                };
                let eligible = draft.is_some_and(|draft| {
                    state
                        .read(cx)
                        .connection_eligibility(
                            draft,
                            &candidate,
                            self.is_valid_connection.as_deref(),
                        )
                        .is_ok()
                });
                let is_snap_target = draft
                    .and_then(|draft| draft.snap_target.as_ref())
                    .is_some_and(|target| {
                        target.node_id == node_id
                            && target.handle_id == handle_id
                            && target.handle_type == handle_type
                            && target.position == handle_position
                    });
                let is_potential_target = is_connecting && eligible;

                let (bg_color, border_color, size_mult) = if is_snap_target {
                    let color = if eligible { 0x10b981 } else { 0xc2410c };
                    (gpui::rgb(color), gpui::rgb(color), 1.4)
                } else if is_potential_target {
                    // Valid potential target — subtle blue
                    (gpui::rgb(0x93c5fd), gpui::rgb(0x3b82f6), 1.0)
                } else if let Some(custom) = handle.color {
                    (gpui::rgb(custom), gpui::rgb(0x0f172a), 1.0)
                } else {
                    (gpui::rgb(default_bg), gpui::rgb(port_border), 1.0)
                };
                let dot_size = 9.0 * size_mult;

                let dot = div()
                    .w(px(dot_size))
                    .h(px(dot_size))
                    .rounded_full()
                    .bg(bg_color)
                    .border_1()
                    .border_color(border_color)
                    .cursor(CursorStyle::Crosshair)
                    .flex_shrink_0();

                let container = div()
                    .id(ElementId::Integer(i as u64))
                    .group(SharedString::from(format!("port-{}-{i}", node_id)))
                    .role(gpui::Role::Button)
                    .aria_label(SharedString::from(format!(
                        "{} {}",
                        match handle_type {
                            HandleType::Source => "Output",
                            HandleType::Target => "Input",
                        },
                        handle_id.as_ref().map_or("port", |id| id.as_ref()),
                    )))
                    .absolute()
                    .flex()
                    .items_center()
                    .justify_center()
                    // Handle mouse down → start connection
                    .on_mouse_down(MouseButton::Left, {
                        let state = state.clone();
                        let node_id = node_id.clone();
                        let handle_id = handle_id.clone();
                        let origin = self.canvas_origin.clone();
                        move |event, _window, cx| {
                            cx.stop_propagation();
                            let (ox, oy) = origin.get();
                            let mouse_pos =
                                Point::new(event.position.x - px(ox), event.position.y - px(oy));
                            state.update(cx, |state, _| {
                                if !state.can_start_connection(&node_id, &handle_id, handle_type) {
                                    return;
                                }
                                // Find handle center for the from_point
                                let from_point = state
                                    .find_handle_center(&node_id, &handle_id, handle_position)
                                    .unwrap_or((mouse_pos.x.as_f32(), mouse_pos.y.as_f32()));

                                state.connecting = Some(ConnectionDraft {
                                    from_node: node_id.clone(),
                                    from_handle: handle_id.clone(),
                                    from_type: handle_type,
                                    from_position: handle_position,
                                    from_point,
                                    to_point: (mouse_pos.x.as_f32(), mouse_pos.y.as_f32()),
                                    snap_target: None,
                                    reconnecting_edge: None,
                                });
                                // Prevent node drag
                                state.drag_state = None;
                            });
                            cx.notify(entity_id);
                        }
                    })
                    // Handle mouse up → complete connection if valid
                    .on_mouse_up(MouseButton::Left, {
                        let state = state.clone();
                        let node_id = node_id.clone();
                        let handle_id = handle_id.clone();
                        let validator = self.is_valid_connection.clone();
                        let observer = self.on_connection_attempt.clone();
                        let on_connect = self.on_connect.clone();
                        move |_event, _window, cx| {
                            if state.read(cx).connecting.is_none() {
                                return;
                            }
                            cx.stop_propagation();
                            state.update(cx, |state, state_cx| {
                                if let Some(draft) = state.connecting.take() {
                                    let target = SnapTarget {
                                        node_id: node_id.clone(),
                                        handle_id: handle_id.clone(),
                                        handle_type,
                                        position: handle_position,
                                        point: (0.0, 0.0),
                                    };
                                    if state.connection_eligibility(&draft, &target, None).is_err()
                                    {
                                        return;
                                    }
                                    let connection =
                                        crate::connection_preview::connection_for(&draft, &target);
                                    if let Some(observer) = &observer {
                                        observer(&connection, state);
                                    }

                                    if state.complete_connection(
                                        &connection,
                                        draft.reconnecting_edge.as_ref(),
                                        validator.as_deref(),
                                        on_connect.as_deref(),
                                    ) {
                                        state_cx.notify();
                                    }
                                }
                            });
                            cx.notify(entity_id);
                        }
                    });

                let container = {
                    match handle.position {
                        HandlePosition::Top => container
                            .top(px(-half))
                            .left(px(node_w * frac - half))
                            .w(px(handle_size))
                            .h(px(handle_size)),
                        HandlePosition::Bottom => container
                            .bottom(px(-half))
                            .left(px(node_w * frac - half))
                            .w(px(handle_size))
                            .h(px(handle_size)),
                        HandlePosition::Left => container
                            .left(px(-half))
                            .top(px(node_h * frac - half))
                            .w(px(handle_size))
                            .h(px(handle_size)),
                        HandlePosition::Right => container
                            .right(px(-half))
                            .top(px(node_h * frac - half))
                            .w(px(handle_size))
                            .h(px(handle_size)),
                    }
                };

                let label = handle_id.as_ref().map_or_else(
                    || match handle_type {
                        HandleType::Source => "Output".to_string(),
                        HandleType::Target => "Input".to_string(),
                    },
                    |id| id.to_string(),
                );
                let port_label = div()
                    .absolute()
                    .when(handle_position == HandlePosition::Left, |el| {
                        el.right(px(16.0))
                    })
                    .when(handle_position != HandlePosition::Left, |el| {
                        el.left(px(16.0))
                    })
                    .top(px(-6.0))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(gpui::rgb(default_bg))
                    .border_1()
                    .border_color(gpui::rgb(default_border))
                    .text_xs()
                    .text_color(gpui::rgb(readable_ink(default_bg)))
                    .whitespace_nowrap()
                    .when(!is_snap_target, |el| {
                        el.invisible().group_hover(
                            SharedString::from(format!("port-{}-{i}", node_id)),
                            |style| style.visible(),
                        )
                    })
                    .child(label);
                container.child(dot).child(port_label).into_any_element()
            })
            .collect()
    }

    fn render_edge_delete(&self, edge: &FlowEdge) -> AnyElement {
        if !edge.deletable {
            return div().into_any_element();
        }
        let state = self.state.clone();
        let id = edge.id.clone();
        let armed = self.pressed_edge_delete.clone();
        div()
            .id(SharedString::from(format!("edge-delete-{}", edge.id)))
            .role(gpui::Role::Button)
            .aria_label("Delete edge")
            .px_3()
            .py_1()
            .rounded_md()
            .bg(gpui::rgb(self.node_bg_color))
            .border_1()
            .border_color(gpui::rgb(self.node_border_color))
            .text_xs()
            .text_color(gpui::rgb(readable_ink(self.node_bg_color)))
            .cursor(CursorStyle::PointingHand)
            .active(|style| style.bg(gpui::rgba(0xc2410c33)))
            .on_mouse_down(MouseButton::Left, {
                let armed = armed.clone();
                let id = id.clone();
                move |_, _, cx| {
                    *armed.borrow_mut() = Some(id.clone());
                    cx.stop_propagation();
                }
            })
            .on_click(move |_, _, cx| {
                let pressed = armed.borrow_mut().take();
                if pressed.as_ref() != Some(&id) {
                    return;
                }
                state.update(cx, |state, cx| {
                    if !state.interactive
                        || !state
                            .edges
                            .iter()
                            .any(|edge| edge.id == id && edge.deletable)
                    {
                        return;
                    }
                    state.push_undo();
                    state.edges.retain(|edge| edge.id != id);
                    cx.notify();
                });
                cx.stop_propagation();
            })
            .child("Delete edge")
            .into_any_element()
    }

    /// Default node rendering — just the label content (styling is on the wrapper).
    fn render_default_node(
        &self,
        node: &FlowNode,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        if let Some(renderer) = &self.default_renderer {
            return renderer(node, window, cx);
        }
        div()
            .min_w(px(80.0))
            .text_sm()
            .text_color(gpui::rgb(0x1a1a1a))
            .child(if node.label.is_empty() {
                node.id.to_string()
            } else {
                node.label.to_string()
            })
            .into_any_element()
    }

    /// Paint the background dot grid.
    fn paint_grid(
        bounds: &Bounds<Pixels>,
        viewport: &Viewport,
        grid_color: u32,
        pattern: BackgroundPattern,
        window: &mut Window,
    ) {
        let color = gpui::rgb(grid_color);
        let spacing = 20.0 * viewport.zoom;

        if spacing < 5.0 {
            return;
        }

        let start_x = viewport.x % spacing;
        let start_y = viewport.y % spacing;
        let bw = bounds.size.width.as_f32();
        let bh = bounds.size.height.as_f32();
        let ox = bounds.origin.x;
        let oy = bounds.origin.y;

        match pattern {
            BackgroundPattern::Dots => {
                let dot_size = px(1.5 * viewport.zoom.min(1.0));
                let mut x = start_x;
                while x < bw {
                    let mut y = start_y;
                    while y < bh {
                        let dot_bounds = Bounds::new(
                            Point::new(ox + px(x) - dot_size / 2.0, oy + px(y) - dot_size / 2.0),
                            Size {
                                width: dot_size,
                                height: dot_size,
                            },
                        );
                        window.paint_quad(gpui::fill(dot_bounds, color));
                        y += spacing;
                    }
                    x += spacing;
                }
            }
            BackgroundPattern::Lines => {
                let line_w = px(0.5);
                let mut x = start_x;
                while x < bw {
                    let line = Bounds::new(
                        Point::new(ox + px(x), oy),
                        Size {
                            width: line_w,
                            height: bounds.size.height,
                        },
                    );
                    window.paint_quad(gpui::fill(line, color));
                    x += spacing;
                }
            }
            BackgroundPattern::Cross => {
                let line_w = px(0.5);
                // Vertical lines
                let mut x = start_x;
                while x < bw {
                    let line = Bounds::new(
                        Point::new(ox + px(x), oy),
                        Size {
                            width: line_w,
                            height: bounds.size.height,
                        },
                    );
                    window.paint_quad(gpui::fill(line, color));
                    x += spacing;
                }
                // Horizontal lines
                let mut y = start_y;
                while y < bh {
                    let line = Bounds::new(
                        Point::new(ox, oy + px(y)),
                        Size {
                            width: bounds.size.width,
                            height: line_w,
                        },
                    );
                    window.paint_quad(gpui::fill(line, color));
                    y += spacing;
                }
            }
        }
    }

    /// Paint a selection box rectangle, offset by canvas origin in window coordinates.
    fn paint_selection_box(sel: &SelectionBox, origin: (f32, f32), window: &mut Window) {
        let (ox, oy) = origin;
        let x = sel.start.0.min(sel.current.0) + ox;
        let y = sel.start.1.min(sel.current.1) + oy;
        let w = (sel.start.0 - sel.current.0).abs();
        let h = (sel.start.1 - sel.current.1).abs();

        if w < 1.0 || h < 1.0 {
            return;
        }

        let bounds = Bounds::new(
            Point::new(px(x), px(y)),
            Size {
                width: px(w),
                height: px(h),
            },
        );

        // Semi-transparent blue fill
        window.paint_quad(fill(bounds, gpui::rgba(0x3b82f618)));

        // Blue border
        let border_color: Background = gpui::rgb(0x3b82f6).into();
        // Top
        let top = Bounds::new(
            Point::new(px(x), px(y)),
            Size {
                width: px(w),
                height: px(1.0),
            },
        );
        window.paint_quad(fill(top, border_color));
        // Bottom
        let bottom = Bounds::new(
            Point::new(px(x), px(y + h - 1.0)),
            Size {
                width: px(w),
                height: px(1.0),
            },
        );
        window.paint_quad(fill(bottom, border_color));
        // Left
        let left = Bounds::new(
            Point::new(px(x), px(y)),
            Size {
                width: px(1.0),
                height: px(h),
            },
        );
        window.paint_quad(fill(left, border_color));
        // Right
        let right = Bounds::new(
            Point::new(px(x + w - 1.0), px(y)),
            Size {
                width: px(1.0),
                height: px(h),
            },
        );
        window.paint_quad(fill(right, border_color));
    }

    /// Paint a live animated marching-ant connection line from handle to cursor,
    /// switching to emerald when snapped to a valid target handle.
    fn paint_connection_draft(
        draft: &ConnectionDraft,
        origin: (f32, f32),
        anim_phase: f32,
        eligibility: Option<Result<(), &'static str>>,
        window: &mut Window,
    ) {
        let (ox, oy) = origin;
        let line_rgb: u32 = match eligibility {
            Some(Ok(())) => 0x10b981,
            Some(Err(_)) => 0xc2410c,
            None => 0x3b82f6,
        };
        let halo: Background = gpui::rgba((line_rgb << 8) | 0x36).into();
        let color: Background = gpui::rgb(line_rgb).into();
        let (sx, sy) = (draft.from_point.0 + ox, draft.from_point.1 + oy);
        let (tx, ty) = (draft.to_point.0 + ox, draft.to_point.1 + oy);

        let dx = (tx - sx).abs() * 0.5 + 32.0;
        let (cx1, cy1, cx2, cy2) = match draft.from_position {
            HandlePosition::Right => (sx + dx, sy, tx - dx, ty),
            HandlePosition::Left => (sx - dx, sy, tx + dx, ty),
            HandlePosition::Bottom => (sx, sy + dx, tx, ty - dx),
            HandlePosition::Top => (sx, sy - dx, tx, ty + dx),
        };

        // Soft halo behind live draft curve
        let mut halo_builder = PathBuilder::stroke(px(6.0));
        halo_builder.move_to(Point::new(px(sx), px(sy)));
        halo_builder.cubic_bezier_to(
            Point::new(px(tx), px(ty)),
            Point::new(px(cx1), px(cy1)),
            Point::new(px(cx2), px(cy2)),
        );
        if let Ok(path) = halo_builder.build() {
            window.paint_path(path, halo);
        }

        // Animated marching-ant dashed curve
        let steps = 28usize;
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let mt = 1.0 - t;
            let x = mt * mt * mt * sx
                + 3.0 * mt * mt * t * cx1
                + 3.0 * mt * t * t * cx2
                + t * t * t * tx;
            let y = mt * mt * mt * sy
                + 3.0 * mt * mt * t * cy1
                + 3.0 * mt * t * t * cy2
                + t * t * t * ty;
            pts.push((x, y));
        }

        let dash_len = 7.0f32;
        let gap_len = 5.0f32;
        let period = dash_len + gap_len;
        let cycle = (period - (anim_phase % period)) % period;
        let mut in_dash = cycle < dash_len;
        let mut remaining = if in_dash {
            dash_len - cycle
        } else {
            period - cycle
        };
        let mut run: Vec<(f32, f32)> = Vec::new();
        if in_dash {
            run.push(pts[0]);
        }

        for seg in pts.windows(2) {
            let mut p0 = seg[0];
            let p1 = seg[1];
            let sdx = p1.0 - p0.0;
            let sdy = p1.1 - p0.1;
            let mut seg_len = (sdx * sdx + sdy * sdy).sqrt();
            if seg_len < 0.001 {
                continue;
            }
            let ux = sdx / seg_len;
            let uy = sdy / seg_len;
            while seg_len >= remaining {
                let next_pt = (p0.0 + ux * remaining, p0.1 + uy * remaining);
                if in_dash {
                    run.push(next_pt);
                    if run.len() >= 2 {
                        let mut b = PathBuilder::stroke(px(2.5));
                        b.move_to(Point::new(px(run[0].0), px(run[0].1)));
                        for &(rx, ry) in &run[1..] {
                            b.line_to(Point::new(px(rx), px(ry)));
                        }
                        if let Ok(path) = b.build() {
                            window.paint_path(path, color);
                        }
                    }
                    run.clear();
                } else {
                    run.push(next_pt);
                }
                p0 = next_pt;
                seg_len -= remaining;
                in_dash = !in_dash;
                remaining = if in_dash { dash_len } else { gap_len };
            }
            if seg_len > 0.001 {
                if in_dash {
                    run.push(p1);
                }
                remaining -= seg_len;
            }
        }
        if in_dash && run.len() >= 2 {
            let mut b = PathBuilder::stroke(px(2.5));
            b.move_to(Point::new(px(run[0].0), px(run[0].1)));
            for &(rx, ry) in &run[1..] {
                b.line_to(Point::new(px(rx), px(ry)));
            }
            if let Ok(path) = b.build() {
                window.paint_path(path, color);
            }
        }
    }
}

impl Render for FlowGraph {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // On second render, edges will have correct node measurements
        // from the first render's measurement canvases.
        if !self.measured {
            self.measured = true;
            cx.notify(); // triggers one immediate re-render
        }

        let reduced = cx.reduce_motion();
        let now = Instant::now();
        if let Some(transition) = self.state.read(cx).viewport_transition {
            let tick = if reduced {
                transition.started_at + std::time::Duration::from_millis(transition.duration_ms)
            } else {
                now
            };
            if self
                .state
                .update(cx, |s, _| s.step_viewport_transition(tick))
            {
                window.request_animation_frame();
            }
        }
        if !self.focus_handle.is_focused(window) || !window.is_window_active() {
            self.tracing.set(false);
        }
        self.spotlight.held = self.tracing.get();
        let trace = self.spotlight.frame(self.state.read(cx), reduced, now);
        if self.spotlight.moving() {
            window.request_animation_frame();
        }

        let entity_id = cx.entity_id();
        let window_size = window.viewport_size();
        let (win_w, win_h) = self
            .state
            .read(cx)
            .canvas_size()
            .unwrap_or((window_size.width.as_f32(), window_size.height.as_f32()));
        let cull_margin = 200.0;
        let mut obstacles = Vec::new();

        // Read state, extract what we need, then release the borrow
        let (
            viewport,
            is_panning,
            is_connecting,
            snap_node_id,
            connecting_draft,
            selection_box,
            visible_nodes,
            intersecting_nodes,
            edge_label_elements,
            reconnect_anchors,
            helper_lines,
            context_menu_state,
        ) = {
            let state = self.state.read(cx);
            let viewport = state.viewport;
            let is_panning = state.pan_drag.is_some();
            let is_connecting = state.connecting.is_some();
            let snap_node_id = state
                .connecting
                .as_ref()
                .and_then(|d| d.snap_target.as_ref())
                .map(|t| t.node_id.clone());
            let connecting_draft = state.connecting.clone();
            let selection_box = state.selection_box;

            // Build visible node indices
            let mut visible_indices: Vec<usize> = Vec::new();
            for (i, node) in state.nodes.iter().enumerate() {
                if node.hidden {
                    continue;
                }
                let (sx, sy) = viewport.flow_to_screen(node.position);
                let (nw, nh) = node.dimensions();
                let (nw, nh) = (nw * viewport.zoom, nh * viewport.zoom);
                if sx + nw < -cull_margin
                    || sx > win_w + cull_margin
                    || sy + nh < -cull_margin
                    || sy > win_h + cull_margin
                {
                    continue;
                }
                visible_indices.push(i);
            }
            visible_indices.sort_by_key(|&i| state.nodes[i].z_index);
            let dragged: Vec<&FlowNode> = state.nodes.iter().filter(|node| node.dragging).collect();
            let intersecting_nodes: HashSet<NodeId> = visible_indices
                .iter()
                .map(|&index| &state.nodes[index])
                .filter(|node| {
                    !node.dragging
                        && node.z_index >= 0
                        && dragged.iter().any(|dragged| dragged.intersects(node))
                })
                .map(|node| node.id.clone())
                .collect();

            let visible_nodes: Vec<FlowNode> = visible_indices
                .iter()
                .map(|&i| state.nodes[i].clone())
                .collect();

            // Reuse one screen-space obstacle list for labels and toolbars.
            obstacles.extend(
                visible_nodes
                    .iter()
                    .filter(|n| n.z_index >= 0)
                    .map(|node| crate::overlay::node_rect(node, &viewport, 10.0)),
            );
            // Edge labels & reconnectable endpoint handles for selected edges
            let bg = self.bg_color;
            let mut edge_label_elements: Vec<AnyElement> = Vec::new();
            let mut reconnect_anchors: Vec<(
                EdgeId,
                NodeId,
                Option<SharedString>,
                HandleType,
                HandlePosition,
                (f32, f32),
                (f32, f32),
            )> = Vec::new();
            for edge in &state.edges {
                if edge.hidden {
                    continue;
                }
                let edge_focused =
                    state.focused_element.as_ref() == Some(&FocusedElement::Edge(edge.id.clone()));
                if let Some(ref label) = edge.label {
                    let label = SharedString::from(label.replace('\n', " "));
                    let width = window
                        .text_system()
                        .shape_line(
                            label.clone(),
                            px(12.0),
                            &[window.text_style().to_run(label.len())],
                            None,
                        )
                        .width
                        .as_f32()
                        + 20.0
                        + if edge.color.is_some() { 14.0 } else { 0.0 };
                    let size = (width, 24.0);
                    let placement = edges::label_rect(state, edge, size, &obstacles);
                    let hovered = self.hovered_edge.borrow().as_ref() == Some(&edge.id);
                    let placement = placement.or_else(|| {
                        if !hovered && !edge_focused {
                            return None;
                        }
                        let point = edges::compute_edge_label_position(state, edge)?;
                        let anchor = crate::overlay::Rect::centered(point, (0.0, 0.0));
                        let (x, y) = crate::overlay::toolbar_position(
                            anchor,
                            size,
                            (win_w, win_h),
                            &obstacles,
                        );
                        Some(crate::overlay::Rect {
                            x,
                            y,
                            w: width,
                            h: 24.0,
                        })
                    });
                    if let Some(placement) = placement {
                        obstacles.push(placement);
                        let pill = div()
                            .id(SharedString::from(format!("edge-label-{}", edge.id)))
                            .role(gpui::Role::Group)
                            .aria_label(SharedString::from(format!(
                                "Edge from {} to {}{}",
                                edge.source,
                                edge.target,
                                edge.label
                                    .as_ref()
                                    .map_or(String::new(), |label| format!(": {label}"))
                            )))
                            .when(
                                state.focused_element.as_ref()
                                    == Some(&FocusedElement::Edge(edge.id.clone())),
                                |element| element.aria_active_descendant(),
                            )
                            .absolute()
                            .left(px(placement.x))
                            .opacity(
                                trace
                                    .as_ref()
                                    .filter(|path| !path.edges.contains(&edge.id))
                                    .map_or(1.0, |path| 1.0 - 0.7 * path.strength),
                            )
                            .top(px(placement.y))
                            .w(px(width))
                            .h(px(24.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .px_2()
                            .bg(gpui::rgb(bg))
                            .border_1()
                            .border_color(gpui::rgb(if edge.selected {
                                0x3b82f6
                            } else {
                                self.node_border_color
                            }))
                            .rounded_sm()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .whitespace_nowrap()
                            .text_color(gpui::rgb(readable_ink(bg)))
                            .when_some(edge.color, |pill, color| {
                                pill.child(
                                    div()
                                        .size(px(8.0))
                                        .flex_shrink_0()
                                        .rounded_full()
                                        .bg(gpui::rgb(color))
                                        .border_1()
                                        .border_color(gpui::rgb(self.node_border_color)),
                                )
                            })
                            .child(label);

                        edge_label_elements.push(pill.into_any_element());
                    }
                }
                if edge.selected
                    && !is_connecting
                    && let Some((src_pt, src_pos, dst_pt, dst_pos)) =
                        edges::edge_endpoints(state, edge)
                {
                    // Anchor at target end (dragging it reconnects target, anchored at source)
                    reconnect_anchors.push((
                        edge.id.clone(),
                        edge.source.clone(),
                        edge.source_handle.clone(),
                        HandleType::Source,
                        src_pos,
                        src_pt,
                        dst_pt,
                    ));
                    // Anchor at source end (dragging it reconnects source, anchored at target)
                    reconnect_anchors.push((
                        edge.id.clone(),
                        edge.target.clone(),
                        edge.target_handle.clone(),
                        HandleType::Target,
                        dst_pos,
                        dst_pt,
                        src_pt,
                    ));
                }
            }

            let helper_lines = state.helper_lines;
            let context_menu_state = state.context_menu.clone();
            (
                viewport,
                is_panning,
                is_connecting,
                snap_node_id,
                connecting_draft,
                selection_box,
                visible_nodes,
                intersecting_nodes,
                edge_label_elements,
                reconnect_anchors,
                helper_lines,
                context_menu_state,
            )
        }; // state borrow ends here

        // Split background group nodes (z_index < 0) from foreground nodes so edges paint above groups
        let eligibility = connecting_draft.as_ref().and_then(|draft| {
            draft.snap_target.as_ref().map(|target| {
                self.state.read(cx).connection_eligibility(
                    draft,
                    target,
                    self.is_valid_connection.as_deref(),
                )
            })
        });
        let mut bg_node_elements: Vec<AnyElement> = Vec::new();
        let mut fg_node_elements: Vec<AnyElement> = Vec::with_capacity(visible_nodes.len());
        let selected_fg_count = visible_nodes
            .iter()
            .filter(|n| n.selected && n.z_index >= 0)
            .count();
        let mut toolbar_elements: Vec<AnyElement> = Vec::new();
        if let Some(Err(reason)) = eligibility
            && let Some(draft) = connecting_draft.as_ref()
        {
            toolbar_elements.push(
                div()
                    .absolute()
                    .left(px(draft.to_point.0.clamp(8.0, (win_w - 270.0).max(8.0))))
                    .top(px(
                        (draft.to_point.1 + 18.0).clamp(8.0, (win_h - 32.0).max(8.0))
                    ))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(gpui::rgb(self.bg_color))
                    .text_xs()
                    .text_color(gpui::rgb(readable_ink(self.bg_color)))
                    .child(reason)
                    .into_any_element(),
            );
        }
        let state = self.state.read(cx);
        let cue = state.history_cue.as_ref().and_then(|cue| {
            Some((
                cue.created,
                format!("{} {}   Reveal", cue.direction(state)?, cue.label),
            ))
        });
        if let Some((created, label)) = cue {
            let elapsed = now.saturating_duration_since(created);
            let delay = std::time::Duration::from_millis(1500);
            if elapsed < delay && self.cue_timer.as_ref().is_none_or(|(id, _)| *id != created) {
                let timer = cx.background_executor().timer(delay - elapsed);
                self.cue_timer = Some((
                    created,
                    cx.spawn(async move |view, cx| {
                        timer.await;
                        let _ = view.update(cx, |_, cx| cx.notify());
                    }),
                ));
            }
            let opacity = if reduced && elapsed >= delay {
                0.0
            } else {
                (1.0 - elapsed.saturating_sub(delay).as_secs_f32() * 10.).max(0.)
            };
            if opacity > 0. && trace.is_none() {
                if elapsed >= delay {
                    window.request_animation_frame();
                }
                let state = self.state.clone();
                toolbar_elements.push(
                    div()
                        .id("history-reveal")
                        .absolute()
                        .bottom(px(16.))
                        .left(px(60.))
                        .role(Role::Button)
                        .aria_label("Reveal last history change")
                        .rounded_md()
                        .px_3()
                        .py_1()
                        .text_sm()
                        .bg(rgb(0x273343))
                        .text_color(rgb(0xffffff))
                        .cursor_pointer()
                        .opacity(opacity)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, _, cx| {
                            state.update(cx, |s, cx| {
                                s.reveal_history();
                                cx.notify();
                            });
                            cx.notify(entity_id);
                            cx.stop_propagation();
                        })
                        .child(label)
                        .into_any_element(),
                );
            }
        }
        if let Some(path) = &trace {
            toolbar_elements.push(
                div()
                    .absolute()
                    .bottom(px(16.))
                    .left(px(60.))
                    .rounded_md()
                    .px_3()
                    .py_1()
                    .text_sm()
                    .bg(rgb(self.node_bg_color))
                    .text_color(rgb(if self.bg_color & 0xff > 128 {
                        0x202020
                    } else {
                        0xf4f4f4
                    }))
                    .opacity(path.strength)
                    .child(format!(
                        "← {} upstream    {} downstream →",
                        path.upstream, path.downstream
                    ))
                    .into_any_element(),
            );
        }
        for node in &visible_nodes {
            let opacity = trace
                .as_ref()
                .filter(|p| !p.nodes.contains(&node.id))
                .map_or(1.0, |p| 1.0 - 0.7 * p.strength);
            let el = self.render_node(
                node,
                opacity,
                &viewport,
                is_connecting,
                intersecting_nodes.contains(&node.id),
                snap_node_id.as_ref(),
                entity_id,
                window,
                cx,
            );
            if node.z_index < 0 {
                bg_node_elements.push(el);
            } else {
                fg_node_elements.push(el);
                if selected_fg_count == 1
                    && node.selected
                    && !node.dragging
                    && trace.is_none()
                    && !is_connecting
                    && let Some(ref toolbar_fn) = self.node_toolbar_renderer
                {
                    let mut toolbar_content = toolbar_fn(node, &self.state, window, cx);
                    let size = toolbar_content.layout_as_root(
                        Size {
                            width: AvailableSpace::MaxContent,
                            height: AvailableSpace::MaxContent,
                        },
                        window,
                        cx,
                    );
                    let toolbar_content = toolbar_fn(node, &self.state, window, cx);
                    let (sx, sy) = crate::overlay::toolbar_position(
                        crate::overlay::node_rect(node, &viewport, 0.0),
                        (size.width.as_f32(), size.height.as_f32()),
                        (win_w, win_h),
                        &obstacles,
                    );
                    toolbar_elements.push(settle(
                        div()
                            .absolute()
                            .left(px(sx))
                            .top(px(sy))
                            .child(toolbar_content),
                        format!("node-actions-{}", node.id).into(),
                        reduced || !window.is_window_active(),
                    ));
                }
            }
        }

        // Optional ViewportPortal overlay in flow-coordinate space
        if let Some(ref portal_fn) = self.viewport_portal_renderer {
            toolbar_elements.push(portal_fn(&viewport, window, cx));
        }

        // Optional floating EdgeToolbar above a single selected edge midpoint
        if !is_connecting && trace.is_none() && self.state.read(cx).waypoint_drag.is_none() {
            let selected_edge_with_pos: Option<(FlowEdge, (f32, f32))> = {
                let state = self.state.read(cx);
                let mut selected = state.edges.iter().filter(|e| e.selected && !e.hidden);
                if let (Some(edge), None) = (selected.next(), selected.next()) {
                    edges::compute_edge_label_position(state, edge).map(|pos| (edge.clone(), pos))
                } else {
                    None
                }
            };
            // Clamping a distant anchor pins unrelated controls to the canvas edge.
            if let Some((edge, (lx, ly))) = selected_edge_with_pos
                && (0.0..=win_w).contains(&lx)
                && (0.0..=win_h).contains(&ly)
            {
                let content =
                    |window: &mut Window, cx: &mut App| match self.edge_toolbar_renderer.as_ref() {
                        Some(renderer) => renderer(&edge, &self.state, window, cx),
                        None => self.render_edge_delete(&edge),
                    };
                let mut toolbar_content = content(window, cx);
                let size = toolbar_content.layout_as_root(
                    Size {
                        width: AvailableSpace::MaxContent,
                        height: AvailableSpace::MaxContent,
                    },
                    window,
                    cx,
                );
                let toolbar_content = content(window, cx);
                let (x, y) = crate::overlay::toolbar_position(
                    crate::overlay::Rect::centered((lx, ly), (0.0, 24.0)),
                    (size.width.as_f32(), size.height.as_f32()),
                    (win_w, win_h),
                    &obstacles,
                );
                toolbar_elements.push(settle(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .child(toolbar_content),
                    format!("edge-actions-{}", edge.id).into(),
                    reduced || !window.is_window_active(),
                ));
            }
        }

        // Draggable bend waypoint handles for selected edges
        let waypoint_anchors: Vec<(EdgeId, usize, (f32, f32))> = {
            let state = self.state.read(cx);
            let mut out = Vec::new();
            for edge in &state.edges {
                if edge.selected && !edge.hidden && !edge.waypoints.is_empty() {
                    for (wp_idx, wp) in edge.waypoints.iter().enumerate() {
                        out.push((edge.id.clone(), wp_idx, state.viewport.flow_to_screen(*wp)));
                    }
                }
            }
            out
        };
        for (idx, (edge_id, wp_idx, (wx, wy))) in waypoint_anchors.into_iter().enumerate() {
            let state_ref = self.state.clone();
            toolbar_elements.push(
                div()
                    .id(("edge-waypoint", idx))
                    .absolute()
                    .left(px(wx - 7.0))
                    .top(px(wy - 7.0))
                    .w(px(14.0))
                    .h(px(14.0))
                    .rounded_full()
                    .bg(gpui::rgb(0xf59e0b))
                    .border_2()
                    .border_color(gpui::rgb(0xffffff))
                    .shadow_sm()
                    .cursor(CursorStyle::Crosshair)
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        state_ref.update(cx, |s, _| {
                            if !s.interactive {
                                return;
                            }
                            s.begin_gesture();
                            s.waypoint_drag = Some(WaypointDragState {
                                edge_id: edge_id.clone(),
                                index: wp_idx,
                            });
                        });
                        cx.notify(entity_id);
                        cx.stop_propagation();
                    })
                    .into_any_element(),
            );
        }

        // Draggable reconnect endpoint rings for selected edges
        let mut reconnect_elements: Vec<AnyElement> = Vec::with_capacity(reconnect_anchors.len());
        for (idx, (edge_id, fixed_node, fixed_handle, fixed_type, fixed_pos, fixed_pt, drag_pt)) in
            reconnect_anchors.into_iter().enumerate()
        {
            let state_ref = self.state.clone();
            let origin_ref = self.canvas_origin.clone();
            reconnect_elements.push(
                div()
                    .id(("edge-reconnect", idx))
                    .absolute()
                    .left(px(drag_pt.0 - 8.0))
                    .top(px(drag_pt.1 - 8.0))
                    .w(px(16.0))
                    .h(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor(CursorStyle::Crosshair)
                    .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                        let (ox, oy) = origin_ref.get();
                        let mx = event.position.x.as_f32() - ox;
                        let my = event.position.y.as_f32() - oy;
                        state_ref.update(cx, |state, _| {
                            if !state.interactive || !state.nodes_connectable {
                                return;
                            }
                            state.connecting = Some(ConnectionDraft {
                                from_node: fixed_node.clone(),
                                from_handle: fixed_handle.clone(),
                                from_type: fixed_type,
                                from_position: fixed_pos,
                                from_point: fixed_pt,
                                to_point: (mx, my),
                                snap_target: None,
                                reconnecting_edge: Some(edge_id.clone()),
                            });
                            state.drag_state = None;
                            state.pan_drag = None;
                        });
                        cx.notify(entity_id);
                    })
                    .child(
                        div()
                            .w(px(10.0))
                            .h(px(10.0))
                            .rounded_full()
                            .bg(gpui::rgb(0x3b82f6))
                            .border_2()
                            .border_color(gpui::rgb(0xffffff)),
                    )
                    .into_any_element(),
            );
        }

        let context_menu_element: Option<AnyElement> =
            context_menu_state.as_ref().and_then(|menu| {
                self.context_menu_renderer.as_ref().map(|render_fn| {
                    let content = render_fn(menu, &self.state, window, cx);
                    div()
                        .absolute()
                        .left(px(menu.screen_pos.0))
                        .top(px(menu.screen_pos.1))
                        .child(content)
                        .into_any_element()
                })
            });

        let state_for_right_click = self.state.clone();
        let state_for_canvas = self.state.clone();
        let viewport_for_canvas = viewport;
        let bg_color = self.bg_color;
        let grid_color = self.grid_color;
        let bg_pattern = self.bg_pattern;
        let state_for_scroll = self.state.clone();
        let state_for_mouse_down = self.state.clone();
        let state_for_mouse_move = self.state.clone();
        let state_for_mouse_up = self.state.clone();
        let state_for_key = self.state.clone();
        let state_for_pinch = self.state.clone();

        let anim_phase = self.anim_start.elapsed().as_secs_f32() * 32.0;
        let (spacing, spacing_alpha) =
            if reduced || helper_lines.spacing.iter().any(Option::is_some) {
                self.last_spacing = (!reduced).then_some((now, helper_lines.spacing));
                (helper_lines.spacing, 1.)
            } else if let Some((last, guides)) = self.last_spacing {
                let alpha = 1. - now.duration_since(last).as_secs_f32() / 0.070;
                if alpha > 0. {
                    window.request_animation_frame();
                    (guides, alpha)
                } else {
                    self.last_spacing = None;
                    (helper_lines.spacing, 1.)
                }
            } else {
                (helper_lines.spacing, 1.)
            };
        let tracing = self.tracing.clone();

        div()
            .id("flow-graph")
            .role(gpui::Role::Group)
            .aria_label("Flow diagram")
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_hidden()
            .relative()
            .bg(gpui::rgb(bg_color))
            .cursor(if is_panning {
                CursorStyle::ClosedHand
            } else if is_connecting {
                CursorStyle::Crosshair
            } else {
                CursorStyle::Arrow
            })
            // Background grid layer
            .child(
                canvas(|_bounds, _window, _cx| {}, {
                    let origin_cell = self.canvas_origin.clone();
                    let state = self.state.clone();
                    move |bounds, _: (), window, cx| {
                        let origin = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                        origin_cell.set(origin);
                        state.update(cx, |state, _| {
                            state.canvas_size =
                                Some((bounds.size.width.as_f32(), bounds.size.height.as_f32()));
                        });
                        Self::paint_grid(
                            &bounds,
                            &viewport_for_canvas,
                            grid_color,
                            bg_pattern,
                            window,
                        );
                    }
                })
                .absolute()
                .size_full(),
            )
            // Background group nodes (z_index < 0) render behind edges
            .children(bg_node_elements)
            // Edge painting, connection draft & selection box layer
            .child(
                canvas(
                    |_bounds, _window, _cx| {},
                    move |bounds, _: (), window, cx| {
                        let origin = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                        let state = state_for_canvas.read(cx);
                        let moving = edges::paint_paths(
                            state,
                            origin,
                            if reduced { 0. } else { anim_phase },
                            trace.as_ref(),
                            window,
                        );
                        if !reduced
                            && (moving || is_connecting || state.proximity_preview.is_some())
                        {
                            window.request_animation_frame();
                        }

                        // Paint draft connection line
                        if let Some(ref draft) = connecting_draft {
                            Self::paint_connection_draft(
                                draft,
                                origin,
                                if reduced { 0. } else { anim_phase },
                                eligibility,
                                window,
                            );
                        }

                        // Paint selection box
                        if let Some(ref sel) = selection_box {
                            Self::paint_selection_box(sel, origin, window);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            // Foreground node layer
            .children(fg_node_elements)
            // Smart alignment helper lines during drag
            .when_some(helper_lines.horizontal, |this, hy| {
                let (_, sy) = viewport.flow_to_screen(FlowPoint::new(0.0, hy));
                this.child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .right(px(0.0))
                        .top(px(sy))
                        .h(px(1.5))
                        .bg(gpui::rgb(0x06b6d4)),
                )
            })
            .when_some(helper_lines.vertical, |this, vx| {
                let (sx, _) = viewport.flow_to_screen(FlowPoint::new(vx, 0.0));
                this.child(
                    div()
                        .absolute()
                        .top(px(0.0))
                        .bottom(px(0.0))
                        .left(px(sx))
                        .w(px(1.5))
                        .bg(gpui::rgb(0x06b6d4)),
                )
            })
            .children(spacing.into_iter().flatten().map(|guide| {
                let (x1, y1) = viewport.flow_to_screen(guide.start);
                let (x2, y2) = viewport.flow_to_screen(guide.end);
                let horizontal = (y2 - y1).abs() < 0.1;
                let color = gpui::rgb(0x06b6d4);
                div()
                    .opacity(spacing_alpha)
                    .absolute()
                    .left(px(x1))
                    .top(px(y1))
                    .w(px((x2 - x1).max(1.0)))
                    .h(px((y2 - y1).max(1.0)))
                    .bg(color)
                    .children([false, true].into_iter().map(move |end| {
                        div()
                            .absolute()
                            .left(px(if horizontal {
                                if end { x2 - x1 } else { 0.0 }
                            } else {
                                -3.0
                            }))
                            .top(px(if horizontal {
                                -3.0
                            } else if end {
                                y2 - y1
                            } else {
                                0.0
                            }))
                            .w(px(if horizontal { 1.0 } else { 7.0 }))
                            .h(px(if horizontal { 7.0 } else { 1.0 }))
                            .bg(color)
                    }))
                    .child(
                        div()
                            .absolute()
                            .left(px(if horizontal {
                                (x2 - x1) * 0.5 - 8.0
                            } else {
                                5.0
                            }))
                            .top(px(if horizontal {
                                -18.0
                            } else {
                                (y2 - y1) * 0.5 - 7.0
                            }))
                            .text_size(px(10.0))
                            .text_color(color)
                            .child(format!("{:.0}", guide.gap)),
                    )
            }))
            // Edge labels
            .children(edge_label_elements)
            // Reconnectable endpoint handles on selected edges
            .children(reconnect_elements)
            // Floating NodeToolbar above single selected node
            .children(toolbar_elements)
            // Right-click context menu overlay
            .when_some(context_menu_element, |this, menu_el| this.child(menu_el))
            // Right-click on canvas background → open canvas context menu
            .on_mouse_down(MouseButton::Right, {
                let origin = self.canvas_origin.clone();
                move |event, _window, cx| {
                    let (ox, oy) = origin.get();
                    let mx = event.position.x.as_f32() - ox;
                    let my = event.position.y.as_f32() - oy;
                    state_for_right_click.update(cx, |state, _| {
                        state.context_menu = Some(ContextMenuState {
                            screen_pos: (mx, my),
                            node_id: None,
                        });
                    });
                    cx.notify(entity_id);
                }
            })
            // Mouse down on empty space → start panning, deselect, or edge selection
            .capture_any_mouse_down({
                let focus = self.focus_handle.clone();
                let state = self.state.clone();
                move |_, window, cx| {
                    // Capture also reaches ports that stop bubbling. A child input can
                    // subsequently claim focus in its own mouse handler.
                    focus.focus(window, cx);
                    state.update(cx, |state, _| state.viewport_transition = None);
                }
            })
            .on_mouse_down(MouseButton::Left, {
                let origin = self.canvas_origin.clone();
                move |event, _window, cx| {
                    let (ox, oy) = origin.get();
                    let mouse_pos =
                        Point::new(event.position.x - px(ox), event.position.y - px(oy));
                    state_for_mouse_down.update(cx, |state, _| {
                        state.viewport_transition = None;
                        state.context_menu = None;
                        // If a node drag, resize, or connection was already started, skip
                        if state.drag_state.is_some()
                            || state.resize_state.is_some()
                            || state.connecting.is_some()
                        {
                            return;
                        }

                        // Try edge hit testing (generous 9px click tolerance)
                        let mx = mouse_pos.x.as_f32();
                        let my = mouse_pos.y.as_f32();
                        if let Some(edge_id) = edges::hit_test_edges(state, mx, my, 9.0) {
                            if !state.elements_selectable {
                                return;
                            }
                            if !event.modifiers.platform {
                                for n in &mut state.nodes {
                                    n.selected = false;
                                }
                                for e in &mut state.edges {
                                    e.selected = false;
                                }
                            }
                            if let Some(edge) = state.edges.iter_mut().find(|e| e.id == edge_id) {
                                edge.selected = true;
                            }
                            return;
                        }

                        // Shift+drag (or plain drag when selection_on_drag is true) → start box selection
                        if (event.modifiers.shift || state.selection_on_drag)
                            && state.elements_selectable
                        {
                            if !event.modifiers.platform {
                                for n in &mut state.nodes {
                                    n.selected = false;
                                }
                                for e in &mut state.edges {
                                    e.selected = false;
                                }
                            }
                            state.selection_box = Some(SelectionBox {
                                start: (mx, my),
                                current: (mx, my),
                            });
                            return;
                        }

                        // Deselect all nodes and edges
                        if !event.modifiers.platform {
                            for n in &mut state.nodes {
                                n.selected = false;
                            }
                            for e in &mut state.edges {
                                e.selected = false;
                            }
                        }

                        // Start pan drag
                        state.start_pan((mx, my));
                    });
                    cx.notify(entity_id);
                }
            })
            // Global mouse move → handle dragging, panning, or connecting
            .on_mouse_move({
                let origin = self.canvas_origin.clone();
                let hovered_edge = self.hovered_edge.clone();
                move |event, _window, cx| {
                    let (ox, oy) = origin.get();
                    let mx = event.position.x.as_f32() - ox;
                    let my = event.position.y.as_f32() - oy;

                    let mut changed = false;

                    state_for_mouse_move.update(cx, |state, _| {
                        let hovered = edges::hit_test_edges(state, mx, my, 9.0);
                        if *hovered_edge.borrow() != hovered {
                            *hovered_edge.borrow_mut() = hovered;
                            changed = true;
                        }
                        if !state.interactive
                            && (state.connecting.is_some()
                                || state.drag_state.is_some()
                                || state.resize_state.is_some()
                                || state.waypoint_drag.is_some())
                        {
                            state.cancel_active_gesture();
                        }
                        // Box selection
                        if let Some(ref mut sel) = state.selection_box {
                            sel.current = (mx, my);
                            // Select nodes whose screen bounds intersect the box
                            let (sx, sy, ex, ey) = (
                                sel.start.0.min(sel.current.0),
                                sel.start.1.min(sel.current.1),
                                sel.start.0.max(sel.current.0),
                                sel.start.1.max(sel.current.1),
                            );
                            let viewport = state.viewport;
                            for node in &mut state.nodes {
                                if node.hidden || !node.selectable || !state.elements_selectable {
                                    continue;
                                }
                                let (nx, ny) = viewport.flow_to_screen(node.position);
                                let (nw, nh) = node.dimensions();
                                let (nw, nh) = (nw * viewport.zoom, nh * viewport.zoom);
                                // AABB intersection
                                let intersects = nx < ex && nx + nw > sx && ny < ey && ny + nh > sy;
                                node.selected = intersects;
                            }
                            changed = true;
                        }
                        // Connection dragging with snap-to-handle
                        else if state.connecting.is_some() {
                            // Clone draft to avoid borrow conflict with find_snap_target
                            let mut draft = state.connecting.clone().unwrap();
                            let snap = state.connection_candidate(&draft, mx, my);
                            if let Some(ref target) = snap {
                                draft.to_point = target.point;
                            } else {
                                draft.to_point = (mx, my);
                            }
                            draft.snap_target = snap;
                            state.connecting = Some(draft);
                            changed = true;
                        }
                        // Editable edge bend waypoint dragging
                        else if let Some(ref wp_drag) = state.waypoint_drag {
                            let mut pt = state.viewport.screen_to_flow(mx, my);
                            if state.snap_to_grid {
                                let (gx, gy) = state.snap_grid;
                                pt.x = (pt.x / gx).round() * gx;
                                pt.y = (pt.y / gy).round() * gy;
                            }
                            let eid = wp_drag.edge_id.clone();
                            let widx = wp_drag.index;
                            if state
                                .edges
                                .iter()
                                .find(|edge| edge.id == eid)
                                .and_then(|edge| edge.waypoints.get(widx))
                                .is_some_and(|point| *point != pt)
                            {
                                state.record_gesture_change();
                            }
                            if let Some(slot) = state
                                .get_edge_mut(&eid)
                                .and_then(|edge| edge.waypoints.get_mut(widx))
                            {
                                *slot = pt;
                            }
                            changed = true;
                        }
                        // Node resizing (Node Resizer with min/max & keepAspectRatio)
                        else if let Some(ref resize) = state.resize_state {
                            let dx = (mx - resize.origin_mouse.0) / state.viewport.zoom;
                            let dy = (my - resize.origin_mouse.1) / state.viewport.zoom;
                            let nid = resize.node_id.clone();
                            let Some(node) = state.get_node(&nid) else {
                                return;
                            };
                            let Some((new_w, new_h)) = node.resized_dimensions(
                                resize.origin_size,
                                (dx, dy),
                                state.snap_to_grid.then_some(state.snap_grid),
                            ) else {
                                return;
                            };
                            if (new_w, new_h) != node.dimensions() {
                                state.record_gesture_change();
                                if let Some(node) = state.get_node_mut(&nid) {
                                    node.width = Some(new_w);
                                    node.height = Some(new_h);
                                    node.measured_width = Some(px(new_w));
                                    node.measured_height = Some(px(new_h));
                                }
                            }
                            changed = true;
                        }
                        // Node dragging
                        else if state.drag_state.is_some() {
                            changed = state.update_node_drag((mx, my), event.modifiers.alt);
                        }
                        // Canvas panning
                        else if state.pan_drag.is_some() {
                            changed = state.update_pan((mx, my));
                        }
                    });

                    if changed {
                        cx.notify(entity_id);
                    }
                }
            })
            .on_mouse_up_out(MouseButton::Left, {
                let state = self.state.clone();
                move |_, _, cx| {
                    if state.update(cx, |state, _| state.cancel_active_gesture()) {
                        cx.notify(entity_id);
                    }
                }
            })
            // Global mouse up → end dragging, panning, or cancel connection
            .on_mouse_up(MouseButton::Left, {
                let on_connect_end_on_pane = self.on_connect_end_on_pane.clone();
                let observer = self.on_connection_attempt.clone();
                let validator = self.is_valid_connection.clone();
                let on_connect = self.on_connect.clone();
                let origin = self.canvas_origin.clone();
                move |event, _window, cx| {
                    let mut changed = false;
                    let (ox, oy) = origin.get();
                    let (mx, my) = (
                        event.position.x.as_f32() - ox,
                        event.position.y.as_f32() - oy,
                    );

                    state_for_mouse_up.update(cx, |state, state_cx| {
                        let mut topology_changed = false;
                        if state.selection_box.is_some() {
                            state.selection_box = None;
                            changed = true;
                        }
                        if let Some(mut draft) = state.connecting.take() {
                            draft.to_point = (mx, my);
                            draft.snap_target = state.connection_candidate(&draft, mx, my);
                            let on_pane = !state.connection_target_at_screen_point(mx, my);
                            if let Some(ref snap) = draft.snap_target {
                                let eligible =
                                    state.connection_eligibility(&draft, snap, None).is_ok();
                                let connection =
                                    crate::connection_preview::connection_for(&draft, snap);
                                if eligible && let Some(observer) = &observer {
                                    observer(&connection, state);
                                }

                                topology_changed |= eligible
                                    && state.complete_connection(
                                        &connection,
                                        draft.reconnecting_edge.as_ref(),
                                        validator.as_deref(),
                                        on_connect.as_deref(),
                                    );
                            } else if let Some(existing_id) = draft.reconnecting_edge {
                                if on_pane
                                    && state.interactive
                                    && state.nodes_connectable
                                    && state.delete_edge_on_drop
                                {
                                    let deletable = state
                                        .edges
                                        .iter()
                                        .any(|e| e.id == existing_id && e.deletable);
                                    if deletable {
                                        state.push_undo();
                                        state.edges.retain(|e| e.id != existing_id);
                                        topology_changed = true;
                                    }
                                }
                            } else if on_pane
                                && state.can_start_connection(
                                    &draft.from_node,
                                    &draft.from_handle,
                                    draft.from_type,
                                )
                                && let Some(cb) = &on_connect_end_on_pane
                            {
                                let dist = (draft.to_point.0 - draft.from_point.0)
                                    .hypot(draft.to_point.1 - draft.from_point.1);
                                if dist >= 12.0 {
                                    let drop_info = ConnectionDrop {
                                        from_node: draft.from_node.clone(),
                                        from_handle: draft.from_handle.clone(),
                                        from_type: draft.from_type,
                                        flow_position: state
                                            .viewport
                                            .screen_to_flow(draft.to_point.0, draft.to_point.1),
                                    };
                                    cb(&drop_info, state);
                                    topology_changed = true;
                                }
                            }
                            changed = true;
                        }
                        if state.waypoint_drag.is_some() {
                            state.waypoint_drag = None;
                            changed = true;
                        }
                        if state.resize_state.is_some() {
                            state.resize_state = None;
                            changed = true;
                        }
                        if state.drag_state.is_some() {
                            state.drag_state = None;
                            state.helper_lines = HelperLines::default();
                            if let Some((src, dst)) = state.proximity_preview.take()
                                && let Some(connection) = state.connection_between(&src, &dst)
                            {
                                topology_changed |= state.complete_connection(
                                    &connection,
                                    None,
                                    validator.as_deref(),
                                    on_connect.as_deref(),
                                );
                            }
                            for n in &mut state.nodes {
                                n.dragging = false;
                            }
                            changed = true;
                        }
                        if state.pan_drag.is_some() {
                            state.pan_drag = None;
                            changed = true;
                        }
                        state.end_gesture();
                        if topology_changed {
                            state_cx.notify();
                        }
                    });

                    if changed {
                        cx.notify(entity_id);
                    }
                }
            })
            // Keyboard shortcuts (delete, undo/redo)
            .on_key_up({
                let tracing = tracing.clone();
                move |event: &KeyUpEvent, _, cx| {
                    if event.keystroke.key == "t" && tracing.replace(false) {
                        cx.notify(entity_id);
                    }
                }
            })
            .on_key_down({
                let focus = self.focus_handle.clone();
                let pressed_edge_delete = self.pressed_edge_delete.clone();
                move |event: &KeyDownEvent, window, cx| {
                    let key: &str = event.keystroke.key.as_ref();

                    // Only handle destructive keys (delete/backspace) when the
                    // flow graph itself is focused — not when a child element
                    // (like an Input inside a node) has focus.
                    let graph_focused = focus.is_focused(window);
                    let mods = event.keystroke.modifiers;
                    if graph_focused && !mods.platform && !mods.control && !mods.alt {
                        if key == "t" && !mods.shift {
                            if !tracing.replace(true) {
                                cx.notify(entity_id);
                            }
                            cx.stop_propagation();
                            return;
                        }
                        if tracing.get() && (key == "left" || key == "right") {
                            state_for_key.update(cx, |s, _| {
                                crate::spotlight::follow(s, key == "right", mods.shift)
                            });
                            cx.notify(entity_id);
                            cx.stop_propagation();
                            return;
                        }
                        if key == "m" && mods.shift && !event.is_held {
                            cx.set_reduce_motion(!cx.reduce_motion());
                            cx.notify(entity_id);
                            cx.stop_propagation();
                            return;
                        }
                        if key == "h" && mods.shift && state_for_key.read(cx).history_cue.is_some()
                        {
                            state_for_key.update(cx, |s, _| s.reveal_history());
                            cx.notify(entity_id);
                            cx.stop_propagation();
                            return;
                        }
                    }

                    // Cancel manipulation before ordinary focus handling; release is then inert.
                    if key == "escape" {
                        pressed_edge_delete.borrow_mut().take();
                        let changed = state_for_key.update(cx, |state, _| {
                            if state.cancel_active_gesture() {
                                return true;
                            }
                            let menu = state.context_menu.take().is_some();
                            let focus = state.clear_focus();
                            menu || focus
                        });
                        if changed {
                            cx.notify(entity_id);
                            cx.stop_propagation();
                        }
                        return;
                    }

                    // Tab / Shift+Tab cycles visible keyboard focus across nodes and edges
                    if key == "tab" && graph_focused {
                        let reverse = event.keystroke.modifiers.shift;
                        let moved = state_for_key
                            .update(cx, |state, _| state.focus_next_element(reverse).is_some());
                        if moved {
                            cx.notify(entity_id);
                            cx.stop_propagation();
                        }
                        return;
                    }

                    // Enter / Space toggles selection on the keyboard-focused element
                    if (key == "enter" || key == "space") && graph_focused {
                        let toggled =
                            state_for_key.update(cx, |state, _| state.toggle_focused_selection());
                        if toggled {
                            cx.notify(entity_id);
                            cx.stop_propagation();
                        }
                        return;
                    }

                    // Undo: Cmd+Z (always allowed)
                    if key == "z"
                        && graph_focused
                        && event.keystroke.modifiers.platform
                        && !event.keystroke.modifiers.shift
                    {
                        state_for_key.update(cx, |state, state_cx| {
                            if state.undo() {
                                state_cx.notify();
                            }
                        });
                        cx.notify(entity_id);
                        return;
                    }
                    // Redo: Cmd+Shift+Z
                    if key == "z"
                        && graph_focused
                        && event.keystroke.modifiers.platform
                        && event.keystroke.modifiers.shift
                    {
                        state_for_key.update(cx, |state, state_cx| {
                            if state.redo() {
                                state_cx.notify();
                            }
                        });
                        cx.notify(entity_id);
                        return;
                    }

                    // Select all: Cmd+A
                    if key == "a" && event.keystroke.modifiers.platform && graph_focused {
                        state_for_key.update(cx, |state, _| {
                            state.select_all();
                        });
                        cx.notify(entity_id);
                        return;
                    }

                    // Copy selected nodes & internal edges: Cmd+C
                    if key == "c" && event.keystroke.modifiers.platform && graph_focused {
                        state_for_key.update(cx, |state, _| {
                            state.copy_selected();
                        });
                        return;
                    }

                    // Paste clipboard nodes & edges: Cmd+V
                    if key == "v" && event.keystroke.modifiers.platform && graph_focused {
                        let pasted = state_for_key.update(cx, |state, state_cx| {
                            let pasted = state.paste_clipboard();
                            if pasted > 0 {
                                state_cx.notify();
                            }
                            pasted
                        });
                        if pasted > 0 {
                            cx.notify(entity_id);
                        }
                        return;
                    }

                    // Duplicate selected nodes: Cmd+D
                    if key == "d" && event.keystroke.modifiers.platform && graph_focused {
                        let pasted = state_for_key.update(cx, |state, state_cx| {
                            if state.copy_selected() > 0 {
                                let pasted = state.paste_clipboard();
                                if pasted > 0 {
                                    state_cx.notify();
                                }
                                pasted
                            } else {
                                0
                            }
                        });
                        if pasted > 0 {
                            cx.notify(entity_id);
                        }
                        return;
                    }

                    // Arrow-key nudging (8px, or 24px with Shift)
                    if graph_focused && !event.keystroke.modifiers.platform {
                        let step = if event.keystroke.modifiers.shift {
                            24.0
                        } else {
                            8.0
                        };
                        let nudge = match key {
                            "up" => Some((0.0, -step)),
                            "down" => Some((0.0, step)),
                            "left" => Some((-step, 0.0)),
                            "right" => Some((step, 0.0)),
                            _ => None,
                        };
                        if let Some((dx, dy)) = nudge {
                            let moved = state_for_key
                                .update(cx, |state, _| state.nudge_selected_nodes(dx, dy));
                            if moved {
                                cx.notify(entity_id);
                            }
                            return;
                        }
                    }

                    let is_delete_key = state_for_key
                        .read(cx)
                        .delete_key_codes
                        .iter()
                        .any(|k| k.as_ref() == key);
                    if is_delete_key && graph_focused {
                        state_for_key.update(cx, |state, state_cx| {
                            if state.delete_selected() {
                                state_cx.notify();
                            }
                        });
                        cx.notify(entity_id);
                    }
                }
            })
            // Scroll to zoom / pan
            .on_scroll({
                let origin = self.canvas_origin.clone();
                move |event, _window, cx| {
                    let delta = event.delta.pixel_delta(px(20.0));
                    let (ox, oy) = origin.get();
                    let mouse_pos =
                        Point::new(event.position.x - px(ox), event.position.y - px(oy));

                    state_for_scroll.update(cx, |state, _| {
                        let wants_zoom = if state.pan_on_scroll {
                            event.modifiers.platform || event.modifiers.control
                        } else {
                            true
                        };
                        if wants_zoom && state.zoom_on_scroll {
                            state.viewport_transition = None;
                            let zoom_delta = -delta.y.as_f32() * 0.01;
                            let old_zoom = state.viewport.zoom;
                            let new_zoom =
                                (old_zoom + zoom_delta).clamp(state.min_zoom, state.max_zoom);
                            let mx = mouse_pos.x.as_f32();
                            let my = mouse_pos.y.as_f32();
                            state.viewport.x = mx - (mx - state.viewport.x) * (new_zoom / old_zoom);
                            state.viewport.y = my - (my - state.viewport.y) * (new_zoom / old_zoom);
                            state.viewport.zoom = new_zoom;
                            state.clamp_viewport_extent();
                        } else if state.pan_on_scroll {
                            state.viewport_transition = None;
                            state.viewport.x += delta.x.as_f32();
                            state.viewport.y += delta.y.as_f32();
                            state.clamp_viewport_extent();
                        }
                    });

                    cx.notify(entity_id);
                }
            })
            // Pinch to zoom (macOS trackpad / Linux Wayland)
            .on_pinch({
                let origin = self.canvas_origin.clone();
                move |event, _window, cx| {
                    let (ox, oy) = origin.get();
                    let mouse_pos =
                        Point::new(event.position.x - px(ox), event.position.y - px(oy));
                    let zoom_delta = event.delta;
                    state_for_pinch.update(cx, |state, _| {
                        state.viewport_transition = None;
                        let old_zoom = state.viewport.zoom;
                        let new_zoom =
                            (old_zoom * (1.0 + zoom_delta)).clamp(state.min_zoom, state.max_zoom);
                        let mx = mouse_pos.x.as_f32();
                        let my = mouse_pos.y.as_f32();
                        state.viewport.x = mx - (mx - state.viewport.x) * (new_zoom / old_zoom);
                        state.viewport.y = my - (my - state.viewport.y) * (new_zoom / old_zoom);
                        state.viewport.zoom = new_zoom;
                    });
                    cx.notify(entity_id);
                }
            })
    }
}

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
type EdgeLabelDoubleClickFn = Box<dyn Fn(&EdgeId, &EdgeLabelTarget, &mut Window, &mut App)>;
type ConnectionCallback = Rc<dyn Fn(&Connection, &EdgeId, &mut FlowState)>;

#[derive(Clone, Default)]
struct ConnectionCallbacks {
    created: Option<ConnectionCallback>,
    committed: Option<ConnectionCallback>,
}

impl ConnectionCallbacks {
    fn notify(&self, connection: &Connection, id: &EdgeId, state: &mut FlowState, created: bool) {
        if created && let Some(callback) = &self.created {
            callback(connection, id, state);
        }
        if let Some(callback) = &self.committed {
            callback(connection, id, state);
        }
    }
}

fn local_point(origin: &Cell<(f32, f32)>, pos: Point<gpui::Pixels>) -> (f32, f32) {
    let (ox, oy) = origin.get();
    (pos.x.as_f32() - ox, pos.y.as_f32() - oy)
}

#[allow(clippy::type_complexity)]
fn finish_connection(
    state: &mut FlowState,
    draft: &ConnectionDraft,
    target: &SnapTarget,
    validator: Option<&(dyn Fn(&Connection, &FlowState) -> bool + 'static)>,
    observer: Option<&(dyn Fn(&Connection, &FlowState) + 'static)>,
    callbacks: &ConnectionCallbacks,
) -> bool {
    if state.connection_eligibility(draft, target, None).is_err() {
        return false;
    }
    let connection = crate::connection_preview::connection_for(draft, target);
    if let Some(observer) = observer {
        observer(&connection, state);
    }
    state.complete_connection(
        &connection,
        draft.reconnecting_edge.as_ref(),
        validator,
        Some(&|c, id, s| callbacks.notify(c, id, s, draft.reconnecting_edge.is_none())),
    )
}

#[core::prelude::v1::test]
fn reconnect_keeps_user_edits_after_initialising_a_new_edge() {
    let mut state = FlowState::new(
        vec![
            FlowNode::new("a", 0., 0.).handles(vec![HandleDef::source(HandlePosition::Right)]),
            FlowNode::new("b", 200., 0.).handles(vec![HandleDef::target(HandlePosition::Left)]),
            FlowNode::new("c", 400., 0.).handles(vec![HandleDef::target(HandlePosition::Left)]),
        ],
        vec![],
    );
    let callbacks = ConnectionCallbacks {
        created: Some(Rc::new(|_, id, s| {
            s.get_edge_mut(id).unwrap().label = Some("default".into())
        })),
        committed: Some(Rc::new(|c, id, s| {
            s.get_edge_mut(id).unwrap().color = Some(if c.target == "b" { 1 } else { 2 })
        })),
    };
    let mut draft = ConnectionDraft {
        from_node: "a".into(),
        from_handle: None,
        from_type: HandleType::Source,
        from_position: HandlePosition::Right,
        from_point: (0., 0.),
        to_point: (200., 0.),
        snap_target: None,
        reconnecting_edge: None,
    };
    let mut target = SnapTarget {
        node_id: "b".into(),
        handle_id: None,
        handle_type: HandleType::Target,
        position: HandlePosition::Left,
        point: (200., 0.),
    };
    assert!(finish_connection(
        &mut state, &draft, &target, None, None, &callbacks
    ));
    assert_eq!(state.edges[0].label.as_deref(), Some("default"));
    assert_eq!(state.edges[0].color, Some(1));
    state.edges[0].label = Some("edited".into());
    draft.reconnecting_edge = Some(state.edges[0].id.clone());
    target.node_id = "c".into();
    assert!(finish_connection(
        &mut state, &draft, &target, None, None, &callbacks
    ));
    assert_eq!(state.edges[0].label.as_deref(), Some("edited"));
    assert_eq!(state.edges[0].color, Some(2));
}

fn settle(element: Div, id: SharedString, window: &Window, cx: &App) -> AnyElement {
    if cx.reduce_motion() || !window.is_window_active() {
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

fn place_floating_toolbar(
    id: SharedString,
    anchor: crate::overlay::Rect,
    viewport_size: (f32, f32),
    obstacles: &[crate::overlay::Rect],
    window: &mut Window,
    cx: &mut App,
    build: impl Fn(&mut Window, &mut App) -> AnyElement,
) -> AnyElement {
    let mut content = build(window, cx);
    let size = content.layout_as_root(
        Size {
            width: AvailableSpace::MaxContent,
            height: AvailableSpace::MaxContent,
        },
        window,
        cx,
    );
    let content = build(window, cx);
    let (x, y) = crate::overlay::toolbar_position(
        anchor,
        (size.width.as_f32(), size.height.as_f32()),
        viewport_size,
        obstacles,
    );
    settle(
        div().absolute().left(px(x)).top(px(y)).child(content),
        id,
        window,
        cx,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeSearchState {
    None,
    Dimmed,
    Matched,
    Active,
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
    /// Called when a connector label is double-clicked.
    on_edge_label_double_click: Option<Rc<EdgeLabelDoubleClickFn>>,
    /// Optional right-click context menu renderer for nodes and canvas background.
    context_menu_renderer: Option<ContextMenuFn>,
    /// When true, right-clicks are left to the parent container (for radial menus).
    suppress_context_menu: bool,
    /// Optional flow-coordinate overlay portal rendered on top of the canvas (React Flow ViewportPortal).
    viewport_portal_renderer: Option<ViewportPortalFn>,
    /// Called when a new connection is completed.
    connections: ConnectionCallbacks,
    /// Called when a new connection drag is released over empty canvas.
    on_connect_end_on_pane: Option<Rc<dyn Fn(&ConnectionDrop, &mut FlowState)>>,
    /// Custom validation for connections. Return false to reject.
    is_valid_connection: Option<Rc<dyn Fn(&Connection, &FlowState) -> bool>>,
    on_connection_attempt: Option<Rc<dyn Fn(&Connection, &FlowState)>>,
    /// Whether to show the default node wrapper chrome (bg, border, shadow, padding).
    chrome: Chrome,
    quiet_ports: bool,
    /// Background color for the canvas (default: 0xf8f8f8).
    bg_color: u32,
    /// Dot grid color (default: 0xd4d4d4).
    grid_color: u32,
    /// Background pattern style override; `None` follows the document paper pattern.
    bg_pattern: Option<BackgroundPattern>,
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
    journey_timer: Option<Task<()>>,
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
            on_edge_label_double_click: None,
            context_menu_renderer: None,
            suppress_context_menu: false,
            viewport_portal_renderer: None,
            connections: ConnectionCallbacks::default(),
            on_connect_end_on_pane: None,
            is_valid_connection: None,
            on_connection_attempt: None,
            chrome: Chrome::Standard,
            quiet_ports: false,
            bg_color: 0xf8f8f8,
            grid_color: 0xd4d4d4,
            bg_pattern: None,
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
            journey_timer: None,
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

    /// Called when a connector label is double-clicked.
    pub fn on_edge_label_double_click(
        mut self,
        f: impl Fn(&EdgeId, &EdgeLabelTarget, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_edge_label_double_click = Some(Rc::new(Box::new(f)));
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
        self.connections.committed = Some(Rc::new(callback));
        self
    }

    /// Initialise a new edge before `on_connect`. Reconnecting an existing edge skips this hook.
    pub fn on_edge_created(
        mut self,
        callback: impl Fn(&Connection, &EdgeId, &mut FlowState) + 'static,
    ) -> Self {
        self.connections.created = Some(Rc::new(callback));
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

    /// Reveal ports on hover, selection or connection without shrinking their hit targets.
    pub fn quiet_ports(mut self) -> Self {
        self.quiet_ports = true;
        self
    }

    /// Suppress built-in node and canvas right-click context menus so an outer
    /// container can own the right-button gesture. Defaults to false.
    pub fn suppress_context_menu(mut self, suppress: bool) -> Self {
        self.suppress_context_menu = suppress;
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

    /// Set the background pattern (Dots, Lines, Cross, Plain).
    pub fn bg_pattern(mut self, pattern: BackgroundPattern) -> Self {
        self.bg_pattern = Some(pattern);
        self
    }

    /// Update the background pattern at runtime.
    pub fn set_bg_pattern(&mut self, pattern: BackgroundPattern) {
        self.bg_pattern = Some(pattern);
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
        search_state: NodeSearchState,
        viewport: &Viewport,
        is_connecting: bool,
        is_intersecting: bool,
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
        let (version_status, version_focused, version_dimmed) = {
            let state = state.read(cx);
            if state.version_diff.active {
                (
                    state.version_diff.status_for_node(&node.id),
                    state.version_diff.focused_node.as_ref() == Some(&node.id),
                    state.version_diff.focused_node.is_some(),
                )
            } else {
                (None, false, false)
            }
        };
        let opacity = if version_dimmed && !version_focused {
            opacity.min(0.45)
        } else {
            opacity
        };
        let presentation_spotlight = {
            let state = state.read(cx);
            state.presentation.active
                && !state.search_highlight.is_active()
                && search_state != NodeSearchState::Active
                && !is_kbd_focused
                && state.presentation.is_node_focused(&node.id)
        };
        let dragging = node.dragging;
        let show_chrome = self.chrome == Chrome::Standard;
        let card = self.chrome == Chrome::Card;
        let node_bg = self.node_bg_color;
        let node_border = self.node_border_color;
        let element_id: ElementId = ElementId::Name(node.id.clone());

        // Build handle dot elements (skip if not connecting to reduce overhead)
        let (node_w, node_h) = node.dimensions();
        let handle_elements = if !node.handles.is_empty() {
            self.render_handles(
                &node.handles,
                &node.id,
                node_w * viewport.zoom,
                node_h * viewport.zoom,
                &state,
                is_connecting,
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

        let mut resizer_elements: Vec<AnyElement> = Vec::new();
        if is_resizable && selected && !node.collapsed && !node.locked && state.read(cx).interactive
        {
            let (w, h) = (node_w * viewport.zoom, node_h * viewport.zoom);
            let origin_position = node.position;
            if state
                .read(cx)
                .resize_state
                .as_ref()
                .is_some_and(|drag| drag.node_id == node_id)
            {
                resizer_elements.push(
                    div()
                        .absolute()
                        .left(px(w / 2. - 46.))
                        .bottom(px(-34.))
                        .w(px(92.))
                        .text_center()
                        .rounded_md()
                        .py_1()
                        .text_xs()
                        .bg(gpui::rgb(0x1d4ed8))
                        .text_color(gpui::rgb(0xffffff))
                        .child(format!("{node_w:.0} × {node_h:.0}"))
                        .into_any_element(),
                );
            }
            for (sx, sy) in [
                (-1, -1),
                (1, -1),
                (-1, 1),
                (1, 1),
                (0, -1),
                (0, 1),
                (-1, 0),
                (1, 0),
            ] {
                let side = match (sx, sy) {
                    (-1, 0) => Some(HandlePosition::Left),
                    (1, 0) => Some(HandlePosition::Right),
                    (0, -1) => Some(HandlePosition::Top),
                    (0, 1) => Some(HandlePosition::Bottom),
                    _ => None,
                };
                let mut x = (f32::from(sx) + 1.) * w / 2.;
                let mut y = (f32::from(sy) + 1.) * h / 2.;
                if let Some(side) = side {
                    let count = node
                        .handles
                        .iter()
                        .filter(|port| port.position == side)
                        .count();
                    let length = if sx == 0 { w } else { h };
                    let Some(center) = [0.5_f32, 0.25, 0.75].into_iter().find(|&f| {
                        length * f.min(1. - f) >= 16.
                            && (0..count).all(|i| {
                                (FlowState::handle_slot_fraction(count, i) - f).abs() * length
                                    >= 16.
                            })
                    }) else {
                        continue;
                    };
                    if sx == 0 {
                        x = w * center;
                    } else {
                        y = h * center;
                    }
                }
                let cursor = match (sx, sy) {
                    (0, _) => CursorStyle::ResizeUpDown,
                    (_, 0) => CursorStyle::ResizeLeftRight,
                    _ if sx == sy => CursorStyle::ResizeUpLeftDownRight,
                    _ => CursorStyle::ResizeUpRightDownLeft,
                };
                let state_resize = state.clone();
                let nid_resize = node_id.clone();
                let origin_resize = self.canvas_origin.clone();
                let origin_size = node.dimensions_or(160.0, 60.0);
                resizer_elements.push(
                    div()
                        .id(SharedString::from(format!("resize-{sx}-{sy}-{node_id}")))
                        .absolute()
                        .left(px(x - 8.))
                        .top(px(y - 8.))
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(cursor)
                        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                            cx.stop_propagation();
                            let origin_mouse = local_point(&origin_resize, event.position);
                            state_resize.update(cx, |state, cx| {
                                if !state.interactive
                                    || state
                                        .get_node(&nid_resize)
                                        .is_some_and(|node| node.collapsed || node.locked)
                                {
                                    return;
                                }
                                state.begin_gesture();
                                state.drag_state = None;
                                state.pan_drag = None;
                                state.resize_state = Some(ResizeState {
                                    node_id: nid_resize.clone(),
                                    origin_mouse,
                                    origin_size,
                                    origin_position,
                                    direction: (sx, sy),
                                });
                                cx.notify();
                            });
                        })
                        .child(
                            div()
                                .w(px(if sx == 0 {
                                    13.
                                } else if sy == 0 {
                                    5.
                                } else {
                                    9.
                                }))
                                .h(px(if sy == 0 {
                                    13.
                                } else if sx == 0 {
                                    5.
                                } else {
                                    9.
                                }))
                                .rounded(px(2.0))
                                .bg(gpui::rgb(0xffffff))
                                .border_1()
                                .border_color(gpui::rgb(0x2563eb)),
                        )
                        .into_any_element(),
                );
            }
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
                el.child(settle(ring, "selection-ring".into(), window, cx))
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
            .when(
                search_state == NodeSearchState::Active,
                |el: Stateful<Div>| {
                    el.child(
                        div()
                            .absolute()
                            .inset(px(-3.0))
                            .rounded(px(12.0))
                            .border_2()
                            .border_color(gpui::rgb(0x2563eb))
                            .bg(gpui::rgba(0x2563eb14)),
                    )
                },
            )
            .when(
                search_state == NodeSearchState::Matched,
                |el: Stateful<Div>| {
                    el.child(
                        div()
                            .absolute()
                            .inset(px(-2.0))
                            .rounded(px(12.0))
                            .border_2()
                            .border_color(gpui::rgb(0xf59e0b))
                            .bg(gpui::rgba(0xf59e0b12)),
                    )
                },
            )
            .when(presentation_spotlight, |el: Stateful<Div>| {
                el.child(
                    div()
                        .absolute()
                        .inset(px(-3.0))
                        .rounded(px(12.0))
                        .border_2()
                        .border_color(gpui::rgb(0x0d9488))
                        .bg(gpui::rgba(0x14b8a614)),
                )
            })
            .when(
                version_status == Some(DiffStatus::Deleted),
                |el: Stateful<Div>| {
                    el.child(
                        div()
                            .absolute()
                            .inset(px(-4.0))
                            .rounded(px(14.0))
                            .border(px(2.5))
                            .border_color(gpui::rgb(0x10b981))
                            .bg(gpui::rgba(0x10b9811a)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-22.0))
                            .right(px(-2.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(gpui::rgb(0x10b981))
                            .text_size(px(9.0))
                            .line_height(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::rgb(0xffffff))
                            .child("Deleted"),
                    )
                },
            )
            .when(
                version_status == Some(DiffStatus::Modified),
                |el: Stateful<Div>| {
                    el.child(
                        div()
                            .absolute()
                            .inset(px(-3.0))
                            .rounded(px(13.0))
                            .border(px(2.5))
                            .border_color(gpui::rgb(0xf59e0b))
                            .bg(gpui::rgba(0xf59e0b12)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-21.0))
                            .right(px(-2.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .bg(gpui::rgb(0xf59e0b))
                            .text_size(px(9.0))
                            .line_height(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::rgb(0x111827))
                            .child("Modified"),
                    )
                },
            )
            .when(version_focused, |el: Stateful<Div>| {
                el.child(
                    div()
                        .absolute()
                        .inset(px(-6.0))
                        .rounded(px(16.0))
                        .border(px(3.0))
                        .border_color(gpui::rgb(0x06b6d4))
                        .bg(gpui::rgba(0x06b6d41a)),
                )
            })
            .on_mouse_down(MouseButton::Right, {
                let node_id = node_id.clone();
                let state = state.clone();
                let origin = self.canvas_origin.clone();
                let suppress_context_menu = self.suppress_context_menu;
                move |event, _window, cx| {
                    if suppress_context_menu {
                        return;
                    }
                    let screen_pos = local_point(&origin, event.position);
                    state.update(cx, |state, _| {
                        if !state.elements_selectable {
                            return;
                        }
                        if !state.get_node(&node_id).is_some_and(|n| n.selected) {
                            for n in &mut state.nodes {
                                n.selected = n.id == node_id && n.selectable && !n.hidden;
                            }
                            for e in &mut state.edges {
                                e.selected = false;
                            }
                        }
                        state.context_menu = Some(ContextMenuState {
                            screen_pos,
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
                    let pos = local_point(&origin, event.position);
                    let handled = state.update(cx, |state, cx| {
                        if !state.interactive {
                            return false;
                        }
                        // A frame's interior belongs to its children, wires and canvas.
                        if let Some(frame) = state.get_node(&node_id)
                            && frame.z_index < 0
                            && !frame.collapsed
                            && let Some(height) = frame.drag_handle_height
                        {
                            let local_y =
                                state.viewport.screen_to_flow(pos.0, pos.1).y - frame.position.y;
                            if !(0.0..=height).contains(&local_y) {
                                return false;
                            }
                        }
                        state.context_menu = None;
                        state.start_node_drag(&node_id, event.modifiers.platform, pos);
                        cx.notify();
                        true
                    });
                    if handled {
                        cx.stop_propagation();
                    }
                }
            })
            .child(content)
            .when(card && selected, |el| {
                el.child(settle(
                    node.card_style.ring(3., 2., 0x3b82f6),
                    "selection-ring".into(),
                    window,
                    cx,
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
        let detail_level = state.read(cx).detail_level();
        let node_selected = state.read(cx).get_node(node_id).is_some_and(|n| n.selected);
        let has_named = handles.iter().any(|handle| handle.id.is_some());
        let system_quiet = detail_level == DetailLevel::System && !is_connecting && !node_selected;
        if system_quiet && !has_named {
            return Vec::new();
        }
        let draft = state.read(cx).connecting.as_ref();

        handles
            .iter()
            .enumerate()
            .filter(|(_, handle)| !(system_quiet && handle.id.is_none()))
            .map(|(i, handle)| {
                let node_id = node_id.clone();
                let handle_id = handle.id.clone();
                let is_named = handle_id.is_some();
                let handle_type = handle.handle_type;
                let handle_position = handle.position;
                let state = state.clone();
                let group_name = SharedString::from(format!("port-{}-{i}", node_id));
                let quiet = if is_named {
                    detail_level != DetailLevel::Detail
                        && !is_connecting
                        && !node_selected
                        && (self.quiet_ports || detail_level == DetailLevel::System)
                } else {
                    self.quiet_ports && !is_connecting && !node_selected
                };

                let same_side_count = handles
                    .iter()
                    .filter(|h| h.position == handle_position)
                    .count();
                let slot_idx = handles[..i]
                    .iter()
                    .filter(|h| h.position == handle_position)
                    .count();
                let frac = FlowState::handle_slot_fraction(same_side_count, slot_idx);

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
                    .when(quiet, |el| {
                        el.invisible()
                            .group_hover(group_name.clone(), |style| style.visible())
                    })
                    .w(px(dot_size))
                    .h(px(dot_size))
                    .rounded_full()
                    .bg(bg_color)
                    .border_1()
                    .border_color(border_color)
                    .cursor(CursorStyle::Crosshair)
                    .flex_shrink_0();

                let type_label = match handle_type {
                    HandleType::Source => "Output",
                    HandleType::Target => "Input",
                };
                let container = div()
                    .id(ElementId::Integer(i as u64))
                    .group(group_name.clone())
                    .role(gpui::Role::Button)
                    .aria_label(SharedString::from(format!(
                        "{type_label} {}",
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
                            let to_point = local_point(&origin, event.position);
                            state.update(cx, |state, _| {
                                if !state.can_start_connection(&node_id, &handle_id, handle_type) {
                                    return;
                                }
                                let from_point = state
                                    .find_handle_center(&node_id, &handle_id, handle_position)
                                    .unwrap_or(to_point);

                                state.connecting = Some(ConnectionDraft {
                                    from_node: node_id.clone(),
                                    from_handle: handle_id.clone(),
                                    from_type: handle_type,
                                    from_position: handle_position,
                                    from_point,
                                    to_point,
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
                        let callbacks = self.connections.clone();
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
                                    if finish_connection(
                                        state,
                                        &draft,
                                        &target,
                                        validator.as_deref(),
                                        observer.as_deref(),
                                        &callbacks,
                                    ) {
                                        state_cx.notify();
                                    }
                                }
                            });
                            cx.notify(entity_id);
                        }
                    });

                let container = container.w(px(handle_size)).h(px(handle_size));
                let container = match handle.position {
                    HandlePosition::Top => container.top(px(-half)).left(px(node_w * frac - half)),
                    HandlePosition::Bottom => {
                        container.bottom(px(-half)).left(px(node_w * frac - half))
                    }
                    HandlePosition::Left => container.left(px(-half)).top(px(node_h * frac - half)),
                    HandlePosition::Right => {
                        container.right(px(-half)).top(px(node_h * frac - half))
                    }
                };

                let label = handle_id
                    .as_ref()
                    .map_or_else(|| type_label.to_string(), |id| id.to_string());
                let quiet_tag =
                    !is_snap_target && !(is_named && detail_level == DetailLevel::Detail);
                let pill = div()
                    .flex()
                    .items_center()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(gpui::rgb(default_bg))
                    .border_1()
                    .border_color(gpui::rgb(default_border))
                    .text_size(px(10.0))
                    .line_height(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(gpui::rgb(readable_ink(default_bg)))
                    .whitespace_nowrap()
                    .child(label);
                let port_label = match handle_position {
                    HandlePosition::Left | HandlePosition::Right => {
                        let pill = pill
                            .absolute()
                            .top(px(-6.0))
                            .when(handle_position == HandlePosition::Left, |el| {
                                el.right(px(16.0))
                            });
                        let pill = if handle_position == HandlePosition::Left {
                            pill
                        } else {
                            pill.left(px(16.0))
                        };
                        pill.when(quiet_tag, |el| {
                            el.invisible()
                                .group_hover(group_name.clone(), |style| style.visible())
                        })
                    }
                    HandlePosition::Top | HandlePosition::Bottom => div()
                        .absolute()
                        .left(px(-72.0))
                        .w(px(160.0))
                        .flex()
                        .justify_center()
                        .when(handle_position == HandlePosition::Top, |el| {
                            el.bottom(px(10.0))
                        })
                        .when(handle_position == HandlePosition::Bottom, |el| {
                            el.top(px(10.0))
                        })
                        .when(quiet_tag, |el| {
                            el.invisible()
                                .group_hover(group_name.clone(), |style| style.visible())
                        })
                        .child(pill),
                };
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
                    if state.delete_edge(&id) {
                        cx.notify();
                    }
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

    /// Paint the adaptive background grid.
    fn paint_grid(
        bounds: &Bounds<Pixels>,
        viewport: &Viewport,
        bg_color: u32,
        grid_color: u32,
        pattern: BackgroundPattern,
        margin_rule: Option<(f32, u32)>,
        window: &mut Window,
    ) {
        if pattern == BackgroundPattern::Plain && margin_rule.is_none() {
            return;
        }
        let step = adaptive_grid_step(viewport.zoom);
        if !step.screen_major.is_finite() || step.screen_major < 4.0 {
            return;
        }

        let bw = bounds.size.width.as_f32();
        let bh = bounds.size.height.as_f32();
        let ox = bounds.origin.x;
        let oy = bounds.origin.y;

        let major_x = viewport.x.rem_euclid(step.screen_major);
        let major_y = viewport.y.rem_euclid(step.screen_major);
        let minor_x = (viewport.x + step.screen_minor).rem_euclid(step.screen_major);
        let minor_y = (viewport.y + step.screen_minor).rem_euclid(step.screen_major);
        let major_color = gpui::rgb(grid_color);
        let draw_minor = step.minor_alpha > 0.01;
        let minor_color = gpui::rgb(blend_rgb(bg_color, grid_color, step.minor_alpha));

        match pattern {
            BackgroundPattern::Dots => {
                let mut dot = |x: f32, y: f32, size: Pixels, color: gpui::Rgba| {
                    let dot_bounds = Bounds::new(
                        Point::new(ox + px(x) - size / 2.0, oy + px(y) - size / 2.0),
                        Size {
                            width: size,
                            height: size,
                        },
                    );
                    window.paint_quad(gpui::fill(dot_bounds, color));
                };
                let major_dot = px(1.8);
                let mut x = major_x;
                while x < bw {
                    let mut y = major_y;
                    while y < bh {
                        dot(x, y, major_dot, major_color);
                        y += step.screen_major;
                    }
                    x += step.screen_major;
                }
                if draw_minor {
                    let minor_dot = px(1.3);
                    for (base_x, base_y) in
                        [(minor_x, major_y), (major_x, minor_y), (minor_x, minor_y)]
                    {
                        let mut x = base_x;
                        while x < bw {
                            let mut y = base_y;
                            while y < bh {
                                dot(x, y, minor_dot, minor_color);
                                y += step.screen_major;
                            }
                            x += step.screen_major;
                        }
                    }
                }
            }
            BackgroundPattern::Lines | BackgroundPattern::Cross => {
                let line_w = px(1.0);
                if draw_minor {
                    let mut x = minor_x;
                    while x < bw {
                        window.paint_quad(gpui::fill(
                            Bounds::new(
                                Point::new(ox + px(x), oy),
                                Size::new(line_w, bounds.size.height),
                            ),
                            minor_color,
                        ));
                        x += step.screen_major;
                    }
                    if pattern == BackgroundPattern::Cross {
                        let mut y = minor_y;
                        while y < bh {
                            window.paint_quad(gpui::fill(
                                Bounds::new(
                                    Point::new(ox, oy + px(y)),
                                    Size::new(bounds.size.width, line_w),
                                ),
                                minor_color,
                            ));
                            y += step.screen_major;
                        }
                    }
                }
                let mut x = major_x;
                while x < bw {
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            Point::new(ox + px(x), oy),
                            Size::new(line_w, bounds.size.height),
                        ),
                        major_color,
                    ));
                    x += step.screen_major;
                }
                if pattern == BackgroundPattern::Cross {
                    let mut y = major_y;
                    while y < bh {
                        window.paint_quad(gpui::fill(
                            Bounds::new(
                                Point::new(ox, oy + px(y)),
                                Size::new(bounds.size.width, line_w),
                            ),
                            major_color,
                        ));
                        y += step.screen_major;
                    }
                }
            }
            BackgroundPattern::Ruled => {
                let line_w = px(1.0);
                let mut y = major_y;
                while y < bh {
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            Point::new(ox, oy + px(y)),
                            Size::new(bounds.size.width, line_w),
                        ),
                        major_color,
                    ));
                    y += step.screen_major;
                }
            }
            BackgroundPattern::Plain => {}
        }
        if let Some((world_x, margin_color)) = margin_rule {
            let screen_x = viewport.flow_to_screen(FlowPoint::new(world_x, 0.0)).0;
            if (-2.0..=bw + 2.0).contains(&screen_x) {
                window.paint_quad(gpui::fill(
                    Bounds::new(
                        Point::new(ox + px(screen_x), oy),
                        Size::new(px(1.5), bounds.size.height),
                    ),
                    gpui::rgb(margin_color),
                ));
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
        window.paint_quad(PaintQuad {
            bounds: Bounds::new(Point::new(px(x), px(y)), Size::new(px(w), px(h))),
            corner_radii: Corners::default(),
            background: gpui::rgba(0x3b82f618).into(),
            border_widths: Edges::all(px(1.0)),
            border_color: gpui::rgb(0x3b82f6).into(),
            border_style: BorderStyle::default(),
        });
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

        let pts = edges::sample_cubic_bezier((sx, sy), (cx1, cy1), (cx2, cy2), (tx, ty), 28);
        edges::paint_dashed_polyline(&pts, 2.5, anim_phase, &color, window);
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
            let still_running = self.state.update(cx, |s, cx| {
                let running = s.step_viewport_transition(tick);
                cx.notify();
                running
            });
            if still_running {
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
        let journey_animating = {
            let state_ref = self.state.read(cx);
            !reduced
                && !state_ref.search_highlight.is_active()
                && state_ref.presentation.active
                && !state_ref.presentation.paused
                && !state_ref.presentation.journey_edges.is_empty()
        };
        if journey_animating {
            window.request_animation_frame();
            if self.journey_timer.is_none() {
                let timer = cx
                    .background_executor()
                    .timer(std::time::Duration::from_millis(33));
                self.journey_timer = Some(cx.spawn(async move |view, cx| {
                    timer.await;
                    let _ = view.update(cx, |this, cx| {
                        this.journey_timer = None;
                        cx.notify();
                    });
                }));
            }
        } else {
            self.journey_timer = None;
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
            connecting_draft,
            selection_box,
            visible_nodes,
            intersecting_nodes,
            node_search_states,
            edge_label_elements,
            reconnect_anchors,
            helper_lines,
            context_menu_state,
            bg_color,
            grid_color,
            bg_pattern,
            margin_rule,
            edge_ink,
            isolated_layer,
            trunk_pills,
            search_active,
            presentation,
        ) = {
            let state = self.state.read(cx);
            let canvas = state
                .style
                .resolve_canvas(state.paper, self.bg_color, self.grid_color);
            let bg_color = canvas.bg;
            let grid_color = canvas.major;
            let bg_pattern = self.bg_pattern.unwrap_or(canvas.pattern);
            let margin_rule = canvas.margin_rule;
            let edge_ink = canvas.edge_ink;
            let viewport = state.viewport;
            let is_panning = state.pan_drag.is_some();
            let is_connecting = state.connecting.is_some();
            let connecting_draft = state.connecting.clone();
            let selection_box = state.selection_box;
            let detail_level = state.detail_level();
            let search = &state.search_highlight;
            let search_active = search.is_active();
            let (proxy_matches, proxy_active) = state.search_proxy_nodes();
            let isolated_layer = state.isolated_layer_set();
            let presentation = state.presentation.clone();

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
            let node_search_states: HashMap<NodeId, NodeSearchState> = visible_nodes
                .iter()
                .map(|node| {
                    let search_state = if !search_active {
                        NodeSearchState::None
                    } else if search.is_active_node(&node.id)
                        || proxy_active.as_ref() == Some(&node.id)
                    {
                        NodeSearchState::Active
                    } else if search.matches_node(&node.id) || proxy_matches.contains(&node.id) {
                        NodeSearchState::Matched
                    } else {
                        NodeSearchState::Dimmed
                    };
                    (node.id.clone(), search_state)
                })
                .collect();

            // Reuse one screen-space obstacle list for labels and toolbars.
            obstacles.extend(
                visible_nodes
                    .iter()
                    .filter(|n| n.z_index >= 0)
                    .map(|node| crate::overlay::node_rect(node, &viewport, 10.0)),
            );
            let scene = edges::resolve_edges(state, None);
            let trunk_pills: Vec<(edges::SharedTrunk, bool)> = scene
                .trunks
                .iter()
                .cloned()
                .map(|trunk| {
                    let highlighted = trunk.edge_ids.iter().any(|edge_id| {
                        state
                            .edges
                            .iter()
                            .find(|edge| edge.id == *edge_id)
                            .is_some_and(|edge| edge.selected)
                            || search.is_active_edge(edge_id)
                            || search.matches_edge(edge_id)
                    });
                    let (sx, sy) = viewport.flow_to_screen(trunk.badge_center);
                    obstacles.push(crate::overlay::Rect::centered((sx, sy), (78.0, 26.0)));
                    (trunk, highlighted)
                })
                .collect();
            let placed_labels = edges::layout_edge_labels(state);
            let placed_cardinalities = edges::layout_edge_cardinalities(state);
            // Edge labels & reconnectable endpoint handles for selected edges
            let bg = bg_color;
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
                let in_collapsed_trunk = scene.edges.iter().any(|resolved| {
                    resolved.is_collapsed_trunk && resolved.member_ids.contains(&edge.id)
                });
                if edge.selected
                    && !in_collapsed_trunk
                    && !is_connecting
                    && !state.is_edge_proxied(edge)
                    && let Some((src_pt, src_pos, dst_pt, dst_pos)) =
                        edges::resolved_edge_endpoints(state, edge)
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

            for placed in &placed_labels {
                let Some(edge) = state.edges.iter().find(|edge| edge.id == placed.edge_id) else {
                    continue;
                };
                if edge.hidden {
                    continue;
                }
                let edge_focused =
                    state.focused_element.as_ref() == Some(&FocusedElement::Edge(edge.id.clone()));
                let hovered = self.hovered_edge.borrow().as_ref() == Some(&edge.id);
                let edge_matched = search_active && search.matches_edge(&edge.id);
                let edge_active = search_active && search.is_active_edge(&edge.id);
                let show_label = detail_level != DetailLevel::System
                    || edge.selected
                    || hovered
                    || edge_focused
                    || edge_matched;
                if !show_label {
                    continue;
                }
                let label = SharedString::from(placed.text.replace('\n', " "));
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
                let (sx, sy) = viewport.flow_to_screen(placed.center);
                obstacles.push(crate::overlay::Rect::centered(
                    (sx, sy),
                    (width + 12.0, 32.0),
                ));
                let x = sx - width * 0.5;
                let y = sy - 12.0;
                let dragging_this = state.label_drag.as_ref().is_some_and(|drag| {
                    drag.edge_id == placed.edge_id && drag.target == placed.target
                });
                let interactive = state.interactive;
                let node_border = if canvas.dark_surface {
                    canvas.major
                } else {
                    self.node_border_color
                };
                let element_id = match &placed.target {
                    EdgeLabelTarget::Primary => format!("edge-label-{}", placed.edge_id),
                    EdgeLabelTarget::Extra(id) => format!("edge-label-{}-{id}", placed.edge_id),
                };
                let state_ref = self.state.clone();
                let origin_ref = self.canvas_origin.clone();
                let double_click = self.on_edge_label_double_click.clone();
                let click_edge_id = placed.edge_id.clone();
                let click_target = placed.target.clone();
                let click_center = placed.center;
                let half_w = (placed.size.0 * 0.5).clamp(12.0, 120.0);
                let half_h = (placed.size.1 * 0.5).clamp(12.0, 120.0);
                let pill = div()
                    .id(SharedString::from(element_id))
                    .role(gpui::Role::Group)
                    .aria_label(SharedString::from(format!(
                        "Edge from {} to {}: {}",
                        edge.source, edge.target, placed.text
                    )))
                    .when(
                        state.focused_element.as_ref()
                            == Some(&FocusedElement::Edge(edge.id.clone())),
                        |element| element.aria_active_descendant(),
                    )
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .opacity({
                        let mut opacity = trace
                            .as_ref()
                            .filter(|path| !path.edges.contains(&edge.id))
                            .map_or(1.0, |path| 1.0 - 0.7 * path.strength);
                        if search_active && !edge_matched {
                            opacity = opacity.min(0.24);
                        }
                        if let Some(ref isolated) = isolated_layer {
                            let source_isolated = state
                                .resolved_endpoint_id(&edge.source)
                                .is_some_and(|id| isolated.contains(&id));
                            let target_isolated = state
                                .resolved_endpoint_id(&edge.target)
                                .is_some_and(|id| isolated.contains(&id));
                            match (source_isolated, target_isolated) {
                                (false, false) => opacity = opacity.min(0.18),
                                (true, false) | (false, true) => {
                                    opacity = opacity.min(0.65);
                                }
                                (true, true) => {}
                            }
                        }
                        if !search_active
                            && state.presentation.active
                            && !state.presentation.is_edge_revealed(&edge.id)
                        {
                            opacity = opacity.min(0.14);
                        }
                        opacity
                    })
                    .w(px(width))
                    .h(px(24.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .bg(gpui::rgb(bg))
                    .border_1()
                    .border_color(gpui::rgb(if search_active && edge_active {
                        0x2563eb
                    } else if search_active && edge_matched {
                        0xf59e0b
                    } else if edge.selected {
                        0x3b82f6
                    } else {
                        node_border
                    }))
                    .rounded_sm()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .whitespace_nowrap()
                    .text_color(gpui::rgb(readable_ink(bg)))
                    .cursor(if dragging_this {
                        CursorStyle::ClosedHand
                    } else if interactive {
                        CursorStyle::OpenHand
                    } else {
                        CursorStyle::Arrow
                    })
                    .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                        cx.stop_propagation();
                        if event.click_count >= 2 {
                            if let Some(callback) = double_click.as_ref() {
                                callback(&click_edge_id, &click_target, window, cx);
                            }
                            return;
                        }
                        let (mx, my) = local_point(&origin_ref, event.position);
                        let platform = event.modifiers.platform;
                        let started = state_ref.update(cx, |state, _| {
                            if !state.interactive {
                                return false;
                            }
                            if !platform {
                                state.clear_selection();
                            }
                            let Some(edge) = state
                                .edges
                                .iter_mut()
                                .find(|edge| edge.id == *click_edge_id)
                            else {
                                return false;
                            };
                            edge.selected = true;
                            state.begin_gesture();
                            let mouse_flow = state.viewport.screen_to_flow(mx, my);
                            let grab_offset = FlowPoint::new(
                                (click_center.x - mouse_flow.x).clamp(-half_w, half_w),
                                (click_center.y - mouse_flow.y).clamp(-half_h, half_h),
                            );
                            state.label_drag = Some(LabelDragState {
                                edge_id: click_edge_id.clone(),
                                target: click_target.clone(),
                                grab_offset,
                            });
                            true
                        });
                        if started {
                            cx.notify(entity_id);
                        }
                    })
                    .when_some(edge.color, |pill, color| {
                        pill.child(
                            div()
                                .size(px(8.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(gpui::rgb(color))
                                .border_1()
                                .border_color(gpui::rgb(node_border)),
                        )
                    })
                    .child(label);
                edge_label_elements.push(pill.into_any_element());
            }

            for placed in &placed_cardinalities {
                let Some(edge) = state.edges.iter().find(|edge| edge.id == placed.edge_id) else {
                    continue;
                };
                if edge.hidden {
                    continue;
                }
                let edge_focused =
                    state.focused_element.as_ref() == Some(&FocusedElement::Edge(edge.id.clone()));
                let hovered = self.hovered_edge.borrow().as_ref() == Some(&edge.id);
                let edge_matched = search_active && search.matches_edge(&edge.id);
                let edge_active = search_active && search.is_active_edge(&edge.id);
                let show_cardinality = detail_level != DetailLevel::System
                    || edge.selected
                    || hovered
                    || edge_focused
                    || edge_matched;
                if !show_cardinality {
                    continue;
                }
                let (cx, cy) =
                    viewport.flow_to_screen(FlowPoint::new(placed.center.0, placed.center.1));
                obstacles.push(crate::overlay::Rect::centered(
                    (cx, cy),
                    (placed.size.0 + 4.0, placed.size.1 + 4.0),
                ));
                let mut opacity = trace
                    .as_ref()
                    .filter(|path| !path.edges.contains(&edge.id))
                    .map_or(1.0, |path| 1.0 - 0.7 * path.strength);
                if search_active && !edge_matched {
                    opacity = opacity.min(0.24);
                }
                if let Some(ref isolated) = isolated_layer {
                    let source_isolated = state
                        .resolved_endpoint_id(&edge.source)
                        .is_some_and(|id| isolated.contains(&id));
                    let target_isolated = state
                        .resolved_endpoint_id(&edge.target)
                        .is_some_and(|id| isolated.contains(&id));
                    match (source_isolated, target_isolated) {
                        (false, false) => opacity = opacity.min(0.18),
                        (true, false) | (false, true) => opacity = opacity.min(0.65),
                        (true, true) => {}
                    }
                }
                if !search_active
                    && state.presentation.active
                    && !state.presentation.is_edge_revealed(&edge.id)
                {
                    opacity = opacity.min(0.14);
                }
                let ink = if search_active && edge_active {
                    0x2563eb
                } else if search_active && edge_matched {
                    0xd97706
                } else if edge.selected || hovered || edge_focused {
                    0x2563eb
                } else {
                    readable_ink(bg_color)
                };
                let badge = div()
                    .absolute()
                    .left(px(cx - placed.size.0 * 0.5))
                    .top(px(cy - placed.size.1 * 0.5))
                    .min_w(px(placed.size.0))
                    .h(px(placed.size.1))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(4.0))
                    .bg(gpui::rgba((bg_color << 8) | 0xe6))
                    .border_1()
                    .border_color(gpui::rgba((self.node_border_color << 8) | 0x99))
                    .text_size(px(10.5))
                    .line_height(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .font_features(gpui::FontFeatures(std::sync::Arc::new(vec![(
                        "tnum".to_string(),
                        1,
                    )])))
                    .text_color(gpui::rgb(ink))
                    .whitespace_nowrap()
                    .opacity(opacity)
                    .child(placed.text.clone());
                edge_label_elements.push(badge.into_any_element());
            }

            if !search_active
                && state.presentation.active
                && !state.presentation.journey_edges.is_empty()
            {
                let active_hop = if reduced || state.presentation.paused {
                    None
                } else {
                    state
                        .presentation
                        .active_journey_hop(now)
                        .map(|(index, _)| index)
                };
                for (hop_idx, edge_id) in state.presentation.journey_edges.iter().enumerate() {
                    let Some(resolved) = scene
                        .edges
                        .iter()
                        .find(|resolved| resolved.member_ids.contains(edge_id))
                    else {
                        continue;
                    };
                    let samples = resolved.route.samples();
                    let label_center = resolved.route.label_position();
                    let mut point = edges::point_along_polyline(&samples, 0.26);
                    if let Some((x, y)) = point
                        && (x - label_center.0).hypot(y - label_center.1) < 34.0
                    {
                        point = edges::point_along_polyline(&samples, 0.74).or(point);
                    }
                    let Some(world_point) = point else {
                        continue;
                    };
                    let (sx, sy) =
                        viewport.flow_to_screen(FlowPoint::new(world_point.0, world_point.1));
                    let is_active = active_hop == Some(hop_idx);
                    let size = if is_active { 20.0 } else { 18.0 };
                    let badge = div()
                        .absolute()
                        .left(px(sx - size * 0.5))
                        .top(px(sy - size * 0.5))
                        .size(px(size))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(gpui::rgb(if is_active { 0x14b8a6 } else { 0x0d9488 }))
                        .border(px(if is_active { 2.0 } else { 1.5 }))
                        .border_color(gpui::rgb(0xffffff))
                        .text_size(px(10.0))
                        .line_height(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(gpui::rgb(0xffffff))
                        .when(is_active, |el| el.shadow_sm())
                        .child(format!("{}", hop_idx + 1));
                    edge_label_elements.push(badge.into_any_element());
                }
            }

            let helper_lines = state.helper_lines;
            let context_menu_state = state.context_menu.clone();
            (
                viewport,
                is_panning,
                is_connecting,
                connecting_draft,
                selection_box,
                visible_nodes,
                intersecting_nodes,
                node_search_states,
                edge_label_elements,
                reconnect_anchors,
                helper_lines,
                context_menu_state,
                bg_color,
                grid_color,
                bg_pattern,
                margin_rule,
                edge_ink,
                isolated_layer,
                trunk_pills,
                search_active,
                presentation,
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
        for (trunk, highlighted) in trunk_pills {
            let (sx, sy) = viewport.flow_to_screen(trunk.badge_center);
            let count = trunk.edge_ids.len();
            let expanded = trunk.expanded;
            let label = format!("{count} links {}", if expanded { "▾" } else { "▸" });
            let aria_label = if expanded {
                format!("Collapse {count} shared links")
            } else {
                format!("Expand {count} shared links")
            };
            let (pill_bg, pill_ink, pill_border) = if highlighted {
                (0x2563eb, 0xffffff, 0x1d4ed8)
            } else {
                (bg_color, readable_ink(bg_color), self.node_border_color)
            };
            let hover_bg = if highlighted {
                0x1d4ed8
            } else if bg_color & 0xff > 128 {
                0xbfdbfe
            } else {
                0x1e3a8a
            };
            let trunk_id = trunk.id.clone();
            let state_ref = self.state.clone();
            toolbar_elements.push(
                div()
                    .id(SharedString::from(format!("trunk-toggle-{}", trunk.id)))
                    .role(Role::Button)
                    .aria_label(SharedString::from(aria_label))
                    .absolute()
                    .left(px(sx - 39.0))
                    .top(px(sy - 11.0))
                    .w(px(78.0))
                    .h(px(22.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(11.0))
                    .border_1()
                    .border_color(gpui::rgb(pill_border))
                    .bg(gpui::rgb(pill_bg))
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .whitespace_nowrap()
                    .text_color(gpui::rgb(pill_ink))
                    .cursor_pointer()
                    .hover(move |style| style.bg(gpui::rgb(hover_bg)))
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                        state_ref.update(cx, |state, cx| {
                            state.toggle_trunk(trunk_id.clone());
                            cx.notify();
                        });
                        cx.notify(entity_id);
                    })
                    .child(label)
                    .into_any_element(),
            );
        }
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
                    .bg(gpui::rgb(bg_color))
                    .text_xs()
                    .text_color(gpui::rgb(readable_ink(bg_color)))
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
                    .text_color(rgb(if bg_color & 0xff > 128 {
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
            let search_state = node_search_states
                .get(&node.id)
                .copied()
                .unwrap_or(NodeSearchState::None);
            let mut opacity = trace
                .as_ref()
                .filter(|p| !p.nodes.contains(&node.id))
                .map_or(1.0, |p| 1.0 - 0.7 * p.strength);
            if search_state == NodeSearchState::Dimmed {
                opacity = opacity.min(0.24);
            }
            if let Some(ref isolated) = isolated_layer
                && !isolated.contains(&node.id)
            {
                opacity = opacity.min(0.18);
            }
            if !search_active && presentation.active && !presentation.is_node_revealed(&node.id) {
                opacity = opacity.min(0.14);
            }
            let el = self.render_node(
                node,
                opacity,
                search_state,
                &viewport,
                is_connecting,
                intersecting_nodes.contains(&node.id),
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
                    toolbar_elements.push(place_floating_toolbar(
                        format!("node-actions-{}", node.id).into(),
                        crate::overlay::node_rect(node, &viewport, 0.0),
                        (win_w, win_h),
                        &obstacles,
                        window,
                        cx,
                        |window, cx| toolbar_fn(node, &self.state, window, cx),
                    ));
                }
            }
        }

        // Optional ViewportPortal overlay in flow-coordinate space
        if let Some(ref portal_fn) = self.viewport_portal_renderer {
            toolbar_elements.push(portal_fn(&viewport, window, cx));
        }

        // Optional floating EdgeToolbar above a single selected edge midpoint
        if !is_connecting
            && trace.is_none()
            && self.state.read(cx).waypoint_drag.is_none()
            && self.state.read(cx).label_drag.is_none()
        {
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
                toolbar_elements.push(place_floating_toolbar(
                    format!("edge-actions-{}", edge.id).into(),
                    crate::overlay::Rect::centered((lx, ly), (0.0, 24.0)),
                    (win_w, win_h),
                    &obstacles,
                    window,
                    cx,
                    |window, cx| match self.edge_toolbar_renderer.as_ref() {
                        Some(renderer) => renderer(&edge, &self.state, window, cx),
                        None => self.render_edge_delete(&edge),
                    },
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
                        let to_point = local_point(&origin_ref, event.position);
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
                                to_point,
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
                    let (w, h) = self
                        .state
                        .read(cx)
                        .canvas_size()
                        .unwrap_or((f32::MAX, f32::MAX));
                    let (x, y) = menu.screen_pos;
                    div()
                        .absolute()
                        .when(x <= w / 2., |el| el.left(px(x)))
                        .when(x > w / 2., |el| el.right(px(w - x)))
                        .when(y <= h / 2., |el| el.top(px(y)))
                        .when(y > h / 2., |el| el.bottom(px(h - y)))
                        .child(content)
                        .into_any_element()
                })
            });

        let state_for_right_click = self.state.clone();
        let state_for_canvas = self.state.clone();
        let viewport_for_canvas = viewport;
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
                            bg_color,
                            grid_color,
                            bg_pattern,
                            margin_rule,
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
                            reduced,
                            trace.as_ref(),
                            bg_color,
                            edge_ink,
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
                let suppress_context_menu = self.suppress_context_menu;
                move |event, _window, cx| {
                    if suppress_context_menu {
                        return;
                    }
                    let screen_pos = local_point(&origin, event.position);
                    state_for_right_click.update(cx, |state, _| {
                        state.context_menu = Some(ContextMenuState {
                            screen_pos,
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
                    let (mx, my) = local_point(&origin, event.position);
                    state_for_mouse_down.update(cx, |state, state_cx| {
                        state_cx.notify();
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
                        if let Some(edge_id) = edges::hit_test_edges(state, mx, my, 9.0) {
                            if !state.elements_selectable {
                                return;
                            }
                            if !event.modifiers.platform {
                                state.clear_selection();
                            }
                            if let Some(edge) = state.edges.iter_mut().find(|e| e.id == edge_id) {
                                edge.selected = true;
                            }
                            return;
                        }

                        if !event.modifiers.platform {
                            state.clear_selection();
                        }

                        // Shift+drag (or plain drag when selection_on_drag is true) → start box selection
                        if (event.modifiers.shift || state.selection_on_drag)
                            && state.elements_selectable
                        {
                            state.selection_box = Some(SelectionBox {
                                start: (mx, my),
                                current: (mx, my),
                            });
                            return;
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
                    let (mx, my) = local_point(&origin, event.position);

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
                                || state.waypoint_drag.is_some()
                                || state.label_drag.is_some())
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
                        // Dragging a connector label along (or off) its route
                        else if let Some(drag) = state.label_drag.clone() {
                            let mouse_flow = state.viewport.screen_to_flow(mx, my);
                            let pt = FlowPoint::new(
                                mouse_flow.x + drag.grab_offset.x,
                                mouse_flow.y + drag.grab_offset.y,
                            );
                            let eid = drag.edge_id.clone();
                            let placement = state
                                .edges
                                .iter()
                                .find(|edge| edge.id == eid)
                                .and_then(|edge| edges::project_point_to_edge(state, edge, pt));
                            if let Some(placement) = placement {
                                let changed_label =
                                    state.edges.iter().find(|edge| edge.id == eid).is_some_and(
                                        |edge| match &drag.target {
                                            EdgeLabelTarget::Primary => {
                                                edge.label_placement != Some(placement)
                                            }
                                            EdgeLabelTarget::Extra(id) => edge
                                                .extra_labels
                                                .iter()
                                                .find(|label| label.id == *id)
                                                .is_some_and(|label| {
                                                    label.t != placement.t
                                                        || label.offset_x != placement.offset_x
                                                        || label.offset_y != placement.offset_y
                                                }),
                                        },
                                    );
                                if changed_label {
                                    state.record_gesture_change();
                                    if let Some(edge) =
                                        state.edges.iter_mut().find(|edge| edge.id == eid)
                                    {
                                        match &drag.target {
                                            EdgeLabelTarget::Primary => {
                                                edge.label_placement = Some(placement);
                                            }
                                            EdgeLabelTarget::Extra(id) => {
                                                if let Some(label) = edge
                                                    .extra_labels
                                                    .iter_mut()
                                                    .find(|label| label.id == *id)
                                                {
                                                    label.t = placement.t;
                                                    label.offset_x = placement.offset_x;
                                                    label.offset_y = placement.offset_y;
                                                }
                                            }
                                        }
                                        changed = true;
                                    }
                                }
                            }
                        }
                        // Editable edge bend waypoint dragging
                        else if let Some(ref wp_drag) = state.waypoint_drag {
                            let mut pt = state.viewport.screen_to_flow(mx, my);
                            if state.snap_to_grid {
                                pt = state.snap_point(pt);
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
                        else if state.resize_state.is_some() {
                            changed = state.update_resize(
                                (mx, my),
                                event.modifiers.shift,
                                event.modifiers.alt,
                            );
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
                    if state.update(cx, |state, scx| {
                        let cancelled = state.cancel_active_gesture();
                        if cancelled {
                            scx.notify();
                        }
                        cancelled
                    }) {
                        cx.notify(entity_id);
                    }
                }
            })
            // Global mouse up → end dragging, panning, or cancel connection
            .on_mouse_up(MouseButton::Left, {
                let on_connect_end_on_pane = self.on_connect_end_on_pane.clone();
                let observer = self.on_connection_attempt.clone();
                let validator = self.is_valid_connection.clone();
                let callbacks = self.connections.clone();
                let origin = self.canvas_origin.clone();
                move |event, _window, cx| {
                    let mut changed = false;
                    let (mx, my) = local_point(&origin, event.position);

                    state_for_mouse_up.update(cx, |state, state_cx| {
                        let mut topology_changed = false;
                        if state.selection_box.take().is_some() {
                            state_cx.notify();
                            changed = true;
                        }
                        if let Some(mut draft) = state.connecting.take() {
                            draft.to_point = (mx, my);
                            draft.snap_target = state.connection_candidate(&draft, mx, my);
                            let on_pane = !state.connection_target_at_screen_point(mx, my);
                            if let Some(ref snap) = draft.snap_target {
                                topology_changed |= finish_connection(
                                    state,
                                    &draft,
                                    snap,
                                    validator.as_deref(),
                                    observer.as_deref(),
                                    &callbacks,
                                );
                            } else if let Some(existing_id) = draft.reconnecting_edge {
                                if on_pane
                                    && state.nodes_connectable
                                    && state.delete_edge_on_drop
                                    && state.delete_edge(&existing_id)
                                {
                                    topology_changed = true;
                                }
                            } else if on_pane
                                && state.can_start_connection(
                                    &draft.from_node,
                                    &draft.from_handle,
                                    draft.from_type,
                                )
                                && let Some(cb) = &on_connect_end_on_pane
                                && (draft.to_point.0 - draft.from_point.0)
                                    .hypot(draft.to_point.1 - draft.from_point.1)
                                    >= 12.0
                            {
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
                            changed = true;
                        }
                        changed |= state.waypoint_drag.take().is_some();
                        changed |= state.label_drag.take().is_some();
                        if state.resize_state.take().is_some() {
                            state.helper_lines = HelperLines::default();
                            state_cx.notify();
                            changed = true;
                        }
                        if let Some(drag) = state.drag_state.take() {
                            state_cx.notify();
                            state.helper_lines = HelperLines::default();
                            if let Some((src, dst)) = state.proximity_preview.take()
                                && let Some(connection) = state.connection_between(&src, &dst)
                            {
                                topology_changed |= state.complete_connection(
                                    &connection,
                                    None,
                                    validator.as_deref(),
                                    Some(&|c, id, s| callbacks.notify(c, id, s, true)),
                                );
                            }
                            state.reflow_dragged_parents(&drag.node_origins);
                            for n in &mut state.nodes {
                                n.dragging = false;
                            }
                            changed = true;
                        }
                        changed |= state.pan_drag.take().is_some();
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
                            state.cancel_active_gesture()
                                || (state.context_menu.take().is_some() | state.clear_focus())
                        });
                        if changed {
                            cx.notify(entity_id);
                            cx.stop_propagation();
                        }
                        return;
                    }

                    if !graph_focused {
                        return;
                    }

                    match (mods.platform, mods.shift, key) {
                        (false, _, "tab") => {
                            if state_for_key
                                .update(cx, |s, _| s.focus_next_element(mods.shift).is_some())
                            {
                                cx.notify(entity_id);
                                cx.stop_propagation();
                            }
                        }
                        (false, _, "enter" | "space") => {
                            if state_for_key.update(cx, |s, scx| {
                                let changed = s.toggle_focused_selection();
                                if changed {
                                    scx.notify();
                                }
                                changed
                            }) {
                                cx.notify(entity_id);
                                cx.stop_propagation();
                            }
                        }
                        (true, redo, "z") => {
                            state_for_key.update(cx, |s, scx| {
                                if if redo { s.redo() } else { s.undo() } {
                                    scx.notify();
                                }
                            });
                            cx.notify(entity_id);
                        }
                        (true, _, "a") => {
                            state_for_key.update(cx, |s, scx| {
                                s.select_all();
                                scx.notify();
                            });
                            cx.notify(entity_id);
                        }
                        (true, _, "c") => {
                            state_for_key.update(cx, |s, _| {
                                s.copy_selected();
                            });
                        }
                        (true, _, "v" | "d") => {
                            let duplicate = key == "d";
                            let pasted = state_for_key.update(cx, |s, scx| {
                                let count = if duplicate && s.copy_selected() == 0 {
                                    0
                                } else {
                                    s.paste_clipboard()
                                };
                                if count > 0 {
                                    scx.notify();
                                }
                                count
                            });
                            if pasted > 0 {
                                cx.notify(entity_id);
                            }
                        }
                        (false, _, "up" | "down" | "left" | "right") => {
                            let step = if mods.shift { 24.0 } else { 8.0 };
                            let (dx, dy) = match key {
                                "up" => (0.0, -step),
                                "down" => (0.0, step),
                                "left" => (-step, 0.0),
                                _ => (step, 0.0),
                            };
                            if state_for_key.update(cx, |s, scx| {
                                let changed = s.nudge_selected_nodes(dx, dy);
                                if changed {
                                    scx.notify();
                                }
                                changed
                            }) {
                                cx.notify(entity_id);
                            }
                        }
                        _ if state_for_key
                            .read(cx)
                            .delete_key_codes
                            .iter()
                            .any(|k| k.as_ref() == key) =>
                        {
                            state_for_key.update(cx, |s, scx| {
                                if s.delete_selected() {
                                    scx.notify();
                                }
                            });
                            cx.notify(entity_id);
                        }
                        _ => {}
                    }
                }
            })
            // Scroll to zoom / pan
            .on_scroll({
                let origin = self.canvas_origin.clone();
                move |event, _window, cx| {
                    let delta = event.delta.pixel_delta(px(20.0));
                    let anchor = local_point(&origin, event.position);

                    state_for_scroll.update(cx, |state, scx| {
                        scx.notify();
                        let wants_zoom = !state.pan_on_scroll
                            || event.modifiers.platform
                            || event.modifiers.control;
                        if wants_zoom && state.zoom_on_scroll {
                            state.viewport_transition = None;
                            state.zoom_at(state.viewport.zoom - delta.y.as_f32() * 0.01, anchor);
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
                    let anchor = local_point(&origin, event.position);
                    let zoom_delta = event.delta;
                    state_for_pinch.update(cx, |state, scx| {
                        scx.notify();
                        state.viewport_transition = None;
                        state.zoom_at(state.viewport.zoom * (1.0 + zoom_delta), anchor);
                    });
                    cx.notify(entity_id);
                }
            })
    }
}

use std::collections::HashMap;

use gpui::{Bounds, Pixels, SharedString};

use crate::types::*;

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

/// A snapshot of the graph state for undo/redo.
#[derive(Clone)]
struct HistoryEntry {
    nodes: Vec<FlowNode>,
    edges: Vec<FlowEdge>,
}

/// The central state store for a flow graph. Wrapped in `Entity<FlowState>`.
pub struct FlowState {
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
    node_lookup: HashMap<NodeId, usize>,
    pub viewport: Viewport,
    pub handle_bounds: HashMap<HandleKey, ResolvedHandle>,
    // Interaction state
    pub drag_state: Option<DragState>,
    pub resize_state: Option<ResizeState>,
    pub waypoint_drag: Option<WaypointDragState>,
    pub pan_drag: Option<PanDragState>,
    pub connecting: Option<ConnectionDraft>,
    pub selection_box: Option<SelectionBox>,
    pub helper_lines: HelperLines,
    pub context_menu: Option<ContextMenuState>,
    /// Currently keyboard-focused node or edge (Tab / Shift+Tab cycling).
    pub focused_element: Option<FocusedElement>,
    /// Active smooth viewport transition (cubic ease-out).
    pub viewport_transition: Option<ViewportTransition>,
    /// Optional radius (in flow pixels) for Proximity Auto-Connect while dragging.
    pub proximity_connect_radius: Option<f32>,
    /// Active `(source, target)` preview edge computed while dragging near a neighbor.
    pub proximity_preview: Option<(NodeId, NodeId)>,
    // Undo/redo
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    // Clipboard for copy/paste (Cmd+C / Cmd+V)
    clipboard_nodes: Vec<FlowNode>,
    clipboard_edges: Vec<FlowEdge>,
    paste_count: u32,
    // Collapsed tree roots (Expand & Collapse subtrees)
    collapsed_nodes: Vec<NodeId>,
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
    pub fn new(nodes: Vec<FlowNode>, edges: Vec<FlowEdge>) -> Self {
        let mut node_lookup = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            node_lookup.insert(node.id.clone(), i);
        }

        Self {
            nodes,
            edges,
            node_lookup,
            viewport: Viewport::default(),
            handle_bounds: HashMap::new(),
            drag_state: None,
            resize_state: None,
            waypoint_drag: None,
            pan_drag: None,
            connecting: None,
            selection_box: None,
            helper_lines: HelperLines::default(),
            context_menu: None,
            focused_element: None,
            viewport_transition: None,
            proximity_connect_radius: None,
            proximity_preview: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            clipboard_nodes: Vec::new(),
            clipboard_edges: Vec::new(),
            paste_count: 0,
            collapsed_nodes: Vec::new(),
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

    /// Push the current state onto the undo stack. Call before destructive operations.
    pub fn push_undo(&mut self) {
        self.undo_stack.push(HistoryEntry {
            nodes: self.nodes.clone(),
            edges: self.edges.clone(),
        });
        // Clear redo stack on new action
        self.redo_stack.clear();
        // Limit history size
        if self.undo_stack.len() > 100 {
            self.undo_stack.remove(0);
        }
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

    /// Undo the last operation. Returns true if undo was performed.
    pub fn undo(&mut self) -> bool {
        if let Some(entry) = self.undo_stack.pop() {
            self.redo_stack.push(HistoryEntry {
                nodes: self.nodes.clone(),
                edges: self.edges.clone(),
            });
            self.nodes = entry.nodes;
            self.edges = entry.edges;
            self.rebuild_lookup();
            true
        } else {
            false
        }
    }

    /// Redo the last undone operation. Returns true if redo was performed.
    pub fn redo(&mut self) -> bool {
        if let Some(entry) = self.redo_stack.pop() {
            self.undo_stack.push(HistoryEntry {
                nodes: self.nodes.clone(),
                edges: self.edges.clone(),
            });
            self.nodes = entry.nodes;
            self.edges = entry.edges;
            self.rebuild_lookup();
            true
        } else {
            false
        }
    }

    /// Get a node by ID.
    pub fn get_node(&self, id: &NodeId) -> Option<&FlowNode> {
        self.node_lookup.get(id).map(|&i| &self.nodes[i])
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
        true
    }

    /// Set all nodes, rebuilding the index.
    pub fn set_nodes(&mut self, nodes: Vec<FlowNode>) {
        self.nodes = nodes;
        self.rebuild_lookup();
    }

    /// Set all edges.
    pub fn set_edges(&mut self, edges: Vec<FlowEdge>) {
        self.edges = edges;
    }

    /// Apply a batch of node changes.
    pub fn apply_node_changes(&mut self, changes: &[NodeChange]) {
        let mut needs_rebuild = false;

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
                NodeChange::Dimensions {
                    id,
                    width,
                    height,
                } => {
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
                    if let Some(&idx) = self.node_lookup.get(id) {
                        self.nodes.remove(idx);
                        needs_rebuild = true;
                    }
                }
            }
        }

        if needs_rebuild {
            self.rebuild_lookup();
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
                }
            }
        }
    }

    /// Set the viewport, clamping zoom to min/max and pan to `translate_extent`.
    pub fn set_viewport(&mut self, viewport: Viewport) {
        let mut x = viewport.x;
        let mut y = viewport.y;
        if let Some(((min_x, min_y), (max_x, max_y))) = self.translate_extent {
            x = x.clamp(min_x, max_x);
            y = y.clamp(min_y, max_y);
        }
        self.viewport = Viewport {
            x,
            y,
            zoom: viewport.zoom.clamp(self.min_zoom, self.max_zoom),
        };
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

        let w = node
            .width
            .or_else(|| node.measured_width.map(|p| p.as_f32()))
            .unwrap_or(114.0);
        let h = node
            .height
            .or_else(|| node.measured_height.map(|p| p.as_f32()))
            .unwrap_or(54.0);

        let same_side: Vec<&HandleDef> = node
            .handles
            .iter()
            .filter(|hd| hd.position == handle_position)
            .collect();
        let count = same_side.len();
        let slot_idx = if let Some(target_id) = handle_id {
            same_side
                .iter()
                .position(|hd| hd.id.as_ref() == Some(target_id))
                .unwrap_or(0)
        } else {
            0
        };
        let frac = if count <= 1 {
            0.5
        } else {
            0.14 + 0.72 * (slot_idx as f32 / (count - 1) as f32)
        };

        let (cx, cy) = match handle_position {
            HandlePosition::Top => (sx + w * frac, sy),
            HandlePosition::Bottom => (sx + w * frac, sy + h),
            HandlePosition::Left => (sx, sy + h * frac),
            HandlePosition::Right => (sx + w, sy + h * frac),
        };
        Some((cx, cy))
    }

    /// Fit the viewport to show all nodes with padding.
    pub fn fit_view(&mut self, padding: f32, container_width: f32, container_height: f32) {
        if self.nodes.is_empty() {
            return;
        }

        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;

        for node in &self.nodes {
            if node.hidden {
                continue;
            }
            let w = node.measured_width.map(|p| p.as_f32()).unwrap_or(150.0);
            let h = node.measured_height.map(|p| p.as_f32()).unwrap_or(40.0);
            min_x = min_x.min(node.position.x);
            min_y = min_y.min(node.position.y);
            max_x = max_x.max(node.position.x + w);
            max_y = max_y.max(node.position.y + h);
        }

        let content_width = max_x - min_x + padding * 2.0;
        let content_height = max_y - min_y + padding * 2.0;

        if content_width <= 0.0 || content_height <= 0.0 {
            return;
        }

        let zoom_x = container_width / content_width;
        let zoom_y = container_height / content_height;
        let zoom = zoom_x.min(zoom_y).clamp(self.min_zoom, self.max_zoom);

        self.viewport.zoom = zoom;
        self.viewport.x = (container_width - content_width * zoom) / 2.0 - (min_x - padding) * zoom;
        self.viewport.y = (container_height - content_height * zoom) / 2.0 - (min_y - padding) * zoom;
    }

    /// Zoom in by a step, centered on the container center.
    pub fn zoom_in(&mut self, container_width: f32, container_height: f32) {
        let factor = 1.2;
        let cx = container_width / 2.0;
        let cy = container_height / 2.0;
        let old_zoom = self.viewport.zoom;
        let new_zoom = (old_zoom * factor).clamp(self.min_zoom, self.max_zoom);
        self.viewport.x = cx - (cx - self.viewport.x) * (new_zoom / old_zoom);
        self.viewport.y = cy - (cy - self.viewport.y) * (new_zoom / old_zoom);
        self.viewport.zoom = new_zoom;
    }

    /// Zoom out by a step, centered on the container center.
    pub fn zoom_out(&mut self, container_width: f32, container_height: f32) {
        let factor = 1.0 / 1.2;
        let cx = container_width / 2.0;
        let cy = container_height / 2.0;
        let old_zoom = self.viewport.zoom;
        let new_zoom = (old_zoom * factor).clamp(self.min_zoom, self.max_zoom);
        self.viewport.x = cx - (cx - self.viewport.x) * (new_zoom / old_zoom);
        self.viewport.y = cy - (cy - self.viewport.y) * (new_zoom / old_zoom);
        self.viewport.zoom = new_zoom;
    }

    /// Center the viewport on a specific flow coordinate.
    pub fn set_center(&mut self, flow_x: f32, flow_y: f32, container_width: f32, container_height: f32) {
        self.viewport.x = container_width / 2.0 - flow_x * self.viewport.zoom;
        self.viewport.y = container_height / 2.0 - flow_y * self.viewport.zoom;
    }

    /// Select all nodes and edges.
    pub fn select_all(&mut self) {
        for node in &mut self.nodes {
            if node.selectable {
                node.selected = true;
            }
        }
        for edge in &mut self.edges {
            if edge.selectable {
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

    /// Returns true if the specified handle on `node_id` has room for another edge.
    fn handle_under_limit(&self, node_id: &NodeId, handle_id: &Option<SharedString>) -> bool {
        let Some(node) = self.get_node(node_id) else {
            return true;
        };
        let handle = node.handles.iter().find(|h| h.id == *handle_id);
        let Some(limit) = handle.and_then(|h| h.max_connections) else {
            return true;
        };
        self.handle_connection_count(node_id, handle_id) < limit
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
                // In Strict mode: Source→Target or Target→Source only.
                if self.connection_mode == ConnectionMode::Strict
                    && handle.handle_type == draft.from_type
                {
                    continue;
                }
                // Check per-handle connectable flag
                if !handle.is_connectable {
                    continue;
                }
                // Check per-handle connection limit
                if let Some(limit) = handle.max_connections
                    && self.handle_connection_count(&node.id, &handle.id) >= limit
                {
                    continue;
                }

                if let Some((hx, hy)) = self.find_handle_center(&node.id, &handle.id, handle.position) {
                    let dx = mouse_x - hx;
                    let dy = mouse_y - hy;
                    let dist = (dx * dx + dy * dy).sqrt();

                    // In easy_connect mode, hovering anywhere inside the target node's screen rect qualifies
                    let inside_node = if self.easy_connect {
                        let (nx, ny) = self.viewport.flow_to_screen(node.position);
                        let nw = node
                            .width
                            .or_else(|| node.measured_width.map(|p| p.as_f32()))
                            .unwrap_or(160.0);
                        let nh = node
                            .height
                            .or_else(|| node.measured_height.map(|p| p.as_f32()))
                            .unwrap_or(56.0);
                        mouse_x >= nx && mouse_x <= nx + nw && mouse_y >= ny && mouse_y <= ny + nh
                    } else {
                        false
                    };

                    if dist <= radius || inside_node {
                        if best.is_none() || dist < best.as_ref().unwrap().0 {
                            best = Some((
                                dist,
                                SnapTarget {
                                    node_id: node.id.clone(),
                                    handle_id: handle.id.clone(),
                                    handle_type: handle.handle_type,
                                    position: handle.position,
                                    point: (hx, hy),
                                },
                            ));
                        }
                    }
                }
            }
        }

        best.map(|(_, target)| target)
    }

    /// Check if a connection is valid (default rules).
    pub fn is_valid_connection(&self, connection: &Connection) -> bool {
        // No self-connections
        if connection.source == connection.target {
            return false;
        }

        // No duplicate edges
        let duplicate = self.edges.iter().any(|e| {
            e.source == connection.source
                && e.target == connection.target
                && e.source_handle == connection.source_handle
                && e.target_handle == connection.target_handle
        });
        if duplicate {
            return false;
        }

        // Respect per-handle connection limits on both source and target
        if !self.handle_under_limit(&connection.source, &connection.source_handle)
            || !self.handle_under_limit(&connection.target, &connection.target_handle)
        {
            return false;
        }

        true
    }

    /// Add an edge from a completed connection.
    pub fn add_edge_from_connection(&mut self, connection: &Connection, edge_id: impl Into<SharedString>) {
        let mut edge = FlowEdge::new(edge_id, connection.source.clone(), connection.target.clone());
        if let Some(ref sh) = connection.source_handle {
            edge.source_handle = Some(sh.clone());
        }
        if let Some(ref th) = connection.target_handle {
            edge.target_handle = Some(th.clone());
        }
        self.edges.push(edge);
    }

    /// Look up a mutable reference to an edge by id.
    pub fn get_edge_mut(&mut self, id: &EdgeId) -> Option<&mut FlowEdge> {
        self.edges.iter_mut().find(|edge| edge.id == *id)
    }

    /// Toggle marching-ant animation on an edge by id. Returns `true` if found.
    pub fn set_edge_animated(&mut self, id: &EdgeId, animated: bool) -> bool {
        let Some(edge) = self.get_edge_mut(id) else {
            return false;
        };
        edge.animated = animated;
        true
    }

    /// Toggle animated pulse particle on an edge by id. Returns `true` if found.
    pub fn set_edge_particle(&mut self, id: &EdgeId, particle: bool) -> bool {
        let Some(edge) = self.get_edge_mut(id) else {
            return false;
        };
        edge.particle = particle;
        true
    }

    /// Set the stroke color (or reset to theme default with `None`) on an edge by id.
    pub fn set_edge_color(&mut self, id: &EdgeId, color: Option<u32>) -> bool {
        let Some(edge) = self.get_edge_mut(id) else {
            return false;
        };
        edge.color = color;
        true
    }

    /// Update the midpoint label of an edge by id.
    pub fn set_edge_label(&mut self, id: &EdgeId, label: Option<SharedString>) -> bool {
        let Some(edge) = self.get_edge_mut(id) else {
            return false;
        };
        edge.label = label;
        true
    }

    /// Nudge all selected draggable nodes (and their transitive Subflow
    /// descendants) by `(dx, dy)` in flow coordinates, recording an undo step.
    pub fn nudge_selected_nodes(&mut self, dx: f32, dy: f32) -> bool {
        if !self.interactive {
            return false;
        }
        let mut moving_ids: Vec<NodeId> = self
            .nodes
            .iter()
            .filter(|n| n.selected && n.draggable)
            .map(|n| n.id.clone())
            .collect();
        if moving_ids.is_empty() {
            return false;
        }

        // Expand transitively to include descendants of any selected group node.
        let mut cursor = 0;
        while cursor < moving_ids.len() {
            let parent = moving_ids[cursor].clone();
            cursor += 1;
            for node in &self.nodes {
                if node.parent_id.as_ref() == Some(&parent) && !moving_ids.contains(&node.id) {
                    moving_ids.push(node.id.clone());
                }
            }
        }

        self.push_undo();
        for node in &mut self.nodes {
            if moving_ids.contains(&node.id) {
                node.position.x += dx;
                node.position.y += dy;
            }
        }
        true
    }

    /// Snapshot all currently selected nodes (and internal edges connecting
    /// them) into the internal clipboard. Returns the number of copied nodes.
    pub fn copy_selected(&mut self) -> usize {
        let copied_nodes: Vec<FlowNode> = self
            .nodes
            .iter()
            .filter(|n| n.selected)
            .cloned()
            .collect();
        if copied_nodes.is_empty() {
            return 0;
        }
        let copied_ids: Vec<NodeId> = copied_nodes.iter().map(|n| n.id.clone()).collect();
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
        for node in &mut self.nodes {
            node.selected = false;
        }
        for edge in &mut self.edges {
            edge.selected = false;
        }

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
            new_nodes.push(cloned);
        }

        // Remap parent_id for pasted subflow children whose parent was also pasted.
        for node in &mut new_nodes {
            if let Some(ref pid) = node.parent_id {
                if let Some(mapped) = id_map.get(pid) {
                    node.parent_id = Some(mapped.clone());
                }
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
            cloned_edge.id = format!("{}-copy-{}-{idx}", src_edge.id, self.paste_count).into();
            cloned_edge.source = new_src.clone();
            cloned_edge.target = new_dst.clone();
            cloned_edge.selected = true;
            self.edges.push(cloned_edge);
        }

        pasted_count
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
        let pw = primary
            .width
            .or_else(|| primary.measured_width.map(|p| p.as_f32()))
            .unwrap_or(150.0);
        let ph = primary
            .height
            .or_else(|| primary.measured_height.map(|p| p.as_f32()))
            .unwrap_or(54.0);

        let mut best_dx = threshold + 1.0;
        let mut snap_x = proposed_x;
        let mut guide_x: Option<f32> = None;

        let mut best_dy = threshold + 1.0;
        let mut snap_y = proposed_y;
        let mut guide_y: Option<f32> = None;

        for other in &self.nodes {
            if other.hidden || other.z_index < 0 || dragged_ids.contains(&other.id) {
                continue;
            }
            let ow = other
                .width
                .or_else(|| other.measured_width.map(|p| p.as_f32()))
                .unwrap_or(150.0);
            let oh = other
                .height
                .or_else(|| other.measured_height.map(|p| p.as_f32()))
                .unwrap_or(54.0);

            // Vertical alignment candidates: left-left, center-center, right-right
            let x_pairs = [
                (proposed_x, other.position.x, other.position.x),
                (
                    proposed_x + pw * 0.5,
                    other.position.x + ow * 0.5,
                    other.position.x + ow * 0.5 - pw * 0.5,
                ),
                (
                    proposed_x + pw,
                    other.position.x + ow,
                    other.position.x + ow - pw,
                ),
            ];
            for (p_edge, o_edge, target_x) in x_pairs {
                let dist = (p_edge - o_edge).abs();
                if dist <= threshold && dist < best_dx {
                    best_dx = dist;
                    snap_x = target_x;
                    guide_x = Some(o_edge);
                }
            }

            // Horizontal alignment candidates: top-top, center-center, bottom-bottom
            let y_pairs = [
                (proposed_y, other.position.y, other.position.y),
                (
                    proposed_y + ph * 0.5,
                    other.position.y + oh * 0.5,
                    other.position.y + oh * 0.5 - ph * 0.5,
                ),
                (
                    proposed_y + ph,
                    other.position.y + oh,
                    other.position.y + oh - ph,
                ),
            ];
            for (p_edge, o_edge, target_y) in y_pairs {
                let dist = (p_edge - o_edge).abs();
                if dist <= threshold && dist < best_dy {
                    best_dy = dist;
                    snap_y = target_y;
                    guide_y = Some(o_edge);
                }
            }
        }

        (
            snap_x,
            snap_y,
            HelperLines {
                horizontal: guide_y,
                vertical: guide_x,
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
                if edge.source == curr
                    && edge.target != *root_id
                    && !visited.contains(&edge.target)
                {
                    visited.push(edge.target.clone());
                    stack.push(edge.target.clone());
                }
            }
        }
        visited
    }

    /// Toggle collapse/expand for all downstream descendants of `root_id`.
    /// Returns the new collapsed state (`true` = collapsed, `false` = expanded).
    pub fn toggle_subtree_collapse(&mut self, root_id: &NodeId) -> bool {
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
        self.collapsed_nodes.clear();
        self.recompute_collapsed_visibility();
    }

    fn recompute_collapsed_visibility(&mut self) {
        let mut hidden_nodes: Vec<NodeId> = Vec::new();
        for root in &self.collapsed_nodes {
            for desc in self.collect_descendants(root) {
                if !hidden_nodes.contains(&desc) {
                    hidden_nodes.push(desc);
                }
            }
        }
        for node in &mut self.nodes {
            node.hidden = hidden_nodes.contains(&node.id);
            if node.hidden {
                node.selected = false;
            }
        }
        for edge in &mut self.edges {
            edge.hidden = hidden_nodes.contains(&edge.source) || hidden_nodes.contains(&edge.target);
            if edge.hidden {
                edge.selected = false;
            }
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
        let dw = dragged
            .width
            .or_else(|| dragged.measured_width.map(|p| p.as_f32()))
            .unwrap_or(150.0);
        let dh = dragged
            .height
            .or_else(|| dragged.measured_height.map(|p| p.as_f32()))
            .unwrap_or(54.0);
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
            let ow = other
                .width
                .or_else(|| other.measured_width.map(|p| p.as_f32()))
                .unwrap_or(150.0);
            let oh = other
                .height
                .or_else(|| other.measured_height.map(|p| p.as_f32()))
                .unwrap_or(54.0);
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
        let w = node
            .width
            .or_else(|| node.measured_width.map(|p| p.as_f32()))
            .unwrap_or(150.0);
        let h = node
            .height
            .or_else(|| node.measured_height.map(|p| p.as_f32()))
            .unwrap_or(54.0);
        let cx_flow = node.position.x + w * 0.5;
        let cy_flow = node.position.y + h * 0.5;

        for n in &mut self.nodes {
            n.selected = n.id == *node_id;
        }
        for e in &mut self.edges {
            e.selected = false;
        }
        self.viewport.zoom = target_zoom.clamp(self.min_zoom, self.max_zoom);
        self.set_center(cx_flow, cy_flow, container_width, container_height);
        true
    }

    /// Align all selected draggable foreground nodes to their minimum X coordinate.
    pub fn align_selected_left(&mut self) -> usize {
        if !self.interactive {
            return 0;
        }
        let min_x = self
            .nodes
            .iter()
            .filter(|n| n.selected && n.draggable && n.z_index >= 0)
            .map(|n| n.position.x)
            .fold(f32::INFINITY, f32::min);
        if !min_x.is_finite() {
            return 0;
        }
        self.push_undo();
        let mut count = 0;
        for node in &mut self.nodes {
            if node.selected && node.draggable && node.z_index >= 0 {
                node.position.x = min_x;
                count += 1;
            }
        }
        count
    }

    /// Align all selected draggable foreground nodes to their minimum Y coordinate.
    pub fn align_selected_top(&mut self) -> usize {
        if !self.interactive {
            return 0;
        }
        let min_y = self
            .nodes
            .iter()
            .filter(|n| n.selected && n.draggable && n.z_index >= 0)
            .map(|n| n.position.y)
            .fold(f32::INFINITY, f32::min);
        if !min_y.is_finite() {
            return 0;
        }
        self.push_undo();
        let mut count = 0;
        for node in &mut self.nodes {
            if node.selected && node.draggable && node.z_index >= 0 {
                node.position.y = min_y;
                count += 1;
            }
        }
        count
    }

    /// Evenly space selected draggable foreground nodes horizontally between
    /// the leftmost and rightmost selected nodes (requires 3+ selected nodes).
    pub fn distribute_selected_horizontally(&mut self) -> usize {
        if !self.interactive {
            return 0;
        }
        let mut indices: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.selected && n.draggable && n.z_index >= 0)
            .map(|(i, _)| i)
            .collect();
        if indices.len() < 3 {
            return 0;
        }
        indices.sort_by(|&a, &b| {
            self.nodes[a]
                .position
                .x
                .total_cmp(&self.nodes[b].position.x)
        });
        let first_x = self.nodes[indices[0]].position.x;
        let last_x = self.nodes[*indices.last().unwrap()].position.x;
        let step = (last_x - first_x) / ((indices.len() - 1) as f32);

        self.push_undo();
        for (pos, &idx) in indices.iter().enumerate() {
            self.nodes[idx].position.x = first_x + step * (pos as f32);
        }
        indices.len()
    }

    /// Export all visible nodes and edges to a standalone SVG document.
    pub fn export_svg(&self, dark_theme: bool) -> String {
        use std::fmt::Write as _;

        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;

        for node in &self.nodes {
            if node.hidden {
                continue;
            }
            let w = node
                .width
                .or_else(|| node.measured_width.map(|p| p.as_f32()))
                .unwrap_or(160.0);
            let h = node
                .height
                .or_else(|| node.measured_height.map(|p| p.as_f32()))
                .unwrap_or(56.0);
            min_x = min_x.min(node.position.x);
            min_y = min_y.min(node.position.y);
            max_x = max_x.max(node.position.x + w);
            max_y = max_y.max(node.position.y + h);
        }

        if !min_x.is_finite() {
            min_x = 0.0;
            min_y = 0.0;
            max_x = 400.0;
            max_y = 240.0;
        }

        let pad = 48.0;
        let vx = min_x - pad;
        let vy = min_y - pad;
        let vw = (max_x - min_x + pad * 2.0).max(200.0);
        let vh = (max_y - min_y + pad * 2.0).max(120.0);

        let (bg, card_bg, card_stroke, text_fill, edge_default) = if dark_theme {
            ("#18181b", "#27272a", "#3f3f46", "#f4f4f5", "#71717a")
        } else {
            ("#fafaf9", "#ffffff", "#d4d4d8", "#18181b", "#71717a")
        };

        let mut out = String::new();
        let _ = writeln!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{vx:.1} {vy:.1} {vw:.1} {vh:.1}\" width=\"{vw:.0}\" height=\"{vh:.0}\">"
        );
        let _ = writeln!(
            out,
            "  <defs><marker id=\"arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" markerWidth=\"6\" markerHeight=\"6\" orient=\"auto-start-reverse\"><path d=\"M 0 1 L 10 5 L 0 9 z\" fill=\"context-stroke\"/></marker></defs>"
        );
        let _ = writeln!(
            out,
            "  <rect x=\"{vx:.1}\" y=\"{vy:.1}\" width=\"{vw:.1}\" height=\"{vh:.1}\" fill=\"{bg}\"/>"
        );

        // Edges
        for edge in &self.edges {
            if edge.hidden {
                continue;
            }
            let (Some(src), Some(dst)) = (self.get_node(&edge.source), self.get_node(&edge.target))
            else {
                continue;
            };
            let sw = src
                .width
                .or_else(|| src.measured_width.map(|p| p.as_f32()))
                .unwrap_or(160.0);
            let sh = src
                .height
                .or_else(|| src.measured_height.map(|p| p.as_f32()))
                .unwrap_or(56.0);
            let dh = dst
                .height
                .or_else(|| dst.measured_height.map(|p| p.as_f32()))
                .unwrap_or(56.0);

            let x1 = src.position.x + sw;
            let y1 = src.position.y + sh * 0.5;
            let x2 = dst.position.x;
            let y2 = dst.position.y + dh * 0.5;
            let cx_off = ((x2 - x1).abs() * 0.45).max(36.0);
            let color = edge
                .color
                .map(|c| format!("#{c:06x}"))
                .unwrap_or_else(|| edge_default.to_string());
            let stroke_w = edge.stroke_width.unwrap_or(2.0);
            let dash = if edge.animated || edge.dashed {
                " stroke-dasharray=\"6 4\""
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "  <path d=\"M {x1:.1} {y1:.1} C {:.1} {y1:.1}, {:.1} {y2:.1}, {x2:.1} {y2:.1}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"{stroke_w:.1}\"{dash} marker-end=\"url(#arrow)\"/>",
                x1 + cx_off,
                x2 - cx_off
            );
        }

        // Nodes
        for node in &self.nodes {
            if node.hidden {
                continue;
            }
            let w = node
                .width
                .or_else(|| node.measured_width.map(|p| p.as_f32()))
                .unwrap_or(160.0);
            let h = node
                .height
                .or_else(|| node.measured_height.map(|p| p.as_f32()))
                .unwrap_or(56.0);
            let stroke_owned = node.stroke_color.map(|c| format!("#{c:06x}"));
            let stroke = if node.selected {
                "#3b82f6"
            } else {
                stroke_owned.as_deref().unwrap_or(card_stroke)
            };
            let fill_owned = node.fill_color.map(|c| format!("#{c:06x}"));
            let fill = fill_owned.as_deref().unwrap_or(card_bg);
            let label = escape_svg_text(&node.label);
            let tx = node.position.x + 14.0;
            let ty = node.position.y + h * 0.5 + 4.0;
            match node.shape {
                Some(NodeShape::Ellipse) => {
                    let cx_p = node.position.x + w * 0.5;
                    let cy_p = node.position.y + h * 0.5;
                    let _ = writeln!(
                        out,
                        "  <ellipse cx=\"{cx_p:.1}\" cy=\"{cy_p:.1}\" rx=\"{:.1}\" ry=\"{:.1}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"1.5\"/>",
                        w * 0.5,
                        h * 0.5
                    );
                }
                Some(NodeShape::Diamond) => {
                    let cx_p = node.position.x + w * 0.5;
                    let cy_p = node.position.y + h * 0.5;
                    let _ = writeln!(
                        out,
                        "  <polygon points=\"{cx_p:.1},{:.1} {:.1},{cy_p:.1} {cx_p:.1},{:.1} {:.1},{cy_p:.1}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"1.5\"/>",
                        node.position.y,
                        node.position.x + w,
                        node.position.y + h,
                        node.position.x
                    );
                }
                Some(NodeShape::Text) => {}
                Some(NodeShape::Rectangle) => {
                    let _ = writeln!(
                        out,
                        "  <rect x=\"{:.1}\" y=\"{:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" rx=\"0\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"1.5\"/>",
                        node.position.x, node.position.y
                    );
                }
                Some(NodeShape::RoundedRect) | None => {
                    let _ = writeln!(
                        out,
                        "  <rect x=\"{:.1}\" y=\"{:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" rx=\"8\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"1.5\"/>",
                        node.position.x, node.position.y
                    );
                }
            }
            let _ = writeln!(
                out,
                "  <text x=\"{tx:.1}\" y=\"{ty:.1}\" fill=\"{text_fill}\" font-family=\"Inter, system-ui, sans-serif\" font-size=\"13\" font-weight=\"600\">{label}</text>"
            );
        }

        let _ = writeln!(out, "</svg>");
        out
    }

    /// Rasterize the current visible graph into a standalone PNG image (RGB,
    /// zero external dependencies) suitable for saving or sharing.
    pub fn export_png(&self, dark_theme: bool) -> Vec<u8> {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for node in &self.nodes {
            if node.hidden {
                continue;
            }
            let w = node
                .width
                .or_else(|| node.measured_width.map(|p| p.as_f32()))
                .unwrap_or(160.0);
            let h = node
                .height
                .or_else(|| node.measured_height.map(|p| p.as_f32()))
                .unwrap_or(56.0);
            min_x = min_x.min(node.position.x);
            min_y = min_y.min(node.position.y);
            max_x = max_x.max(node.position.x + w);
            max_y = max_y.max(node.position.y + h);
        }
        if !min_x.is_finite() {
            min_x = 0.0;
            min_y = 0.0;
            max_x = 400.0;
            max_y = 240.0;
        }
        let pad = 36.0;
        let ox = min_x - pad;
        let oy = min_y - pad;
        let width = ((max_x - min_x + pad * 2.0).ceil() as usize).clamp(120, 1600);
        let height = ((max_y - min_y + pad * 2.0).ceil() as usize).clamp(80, 1200);
        let scale_x = width as f32 / (max_x - min_x + pad * 2.0).max(1.0);
        let scale_y = height as f32 / (max_y - min_y + pad * 2.0).max(1.0);
        let scale = scale_x.min(scale_y).min(1.0);

        let bg: [u8; 3] = if dark_theme { [0x16, 0x18, 0x1d] } else { [0xf8, 0xfa, 0xfc] };
        let card_bg: [u8; 3] = if dark_theme { [0x22, 0x26, 0x2f] } else { [0xff, 0xff, 0xff] };
        let card_border: [u8; 3] = if dark_theme { [0x47, 0x55, 0x69] } else { [0xcb, 0xd5, 0xe1] };
        let default_edge: [u8; 3] = if dark_theme { [0x94, 0xa3, 0xb8] } else { [0x64, 0x74, 0x8b] };

        let mut pixels = vec![0u8; width * height * 3];
        for chunk in pixels.chunks_exact_mut(3) {
            chunk.copy_from_slice(&bg);
        }

        let set_px = |buf: &mut [u8], x: i32, y: i32, rgb: [u8; 3]| {
            if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
                let idx = ((y as usize) * width + (x as usize)) * 3;
                buf[idx..idx + 3].copy_from_slice(&rgb);
            }
        };

        // Draw edges
        for edge in &self.edges {
            if edge.hidden {
                continue;
            }
            let (Some(src), Some(dst)) = (self.get_node(&edge.source), self.get_node(&edge.target))
            else {
                continue;
            };
            let sw = src.width.or_else(|| src.measured_width.map(|p| p.as_f32())).unwrap_or(160.0);
            let sh = src.height.or_else(|| src.measured_height.map(|p| p.as_f32())).unwrap_or(56.0);
            let dh = dst.height.or_else(|| dst.measured_height.map(|p| p.as_f32())).unwrap_or(56.0);
            let x0 = ((src.position.x + sw - ox) * scale) as i32;
            let y0 = ((src.position.y + sh * 0.5 - oy) * scale) as i32;
            let x1 = ((dst.position.x - ox) * scale) as i32;
            let y1 = ((dst.position.y + dh * 0.5 - oy) * scale) as i32;
            let rgb = edge
                .color
                .map(|c| [((c >> 16) & 0xff) as u8, ((c >> 8) & 0xff) as u8, (c & 0xff) as u8])
                .unwrap_or(default_edge);

            let steps = ((x1 - x0).abs().max((y1 - y0).abs())).max(1);
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let px_x = (x0 as f32 + (x1 - x0) as f32 * t).round() as i32;
                let px_y = (y0 as f32 + (y1 - y0) as f32 * t).round() as i32;
                for dy in 0..=1 {
                    for dx in 0..=1 {
                        set_px(&mut pixels, px_x + dx, px_y + dy, rgb);
                    }
                }
            }
        }

        // Draw nodes
        for node in &self.nodes {
            if node.hidden {
                continue;
            }
            let w = node.width.or_else(|| node.measured_width.map(|p| p.as_f32())).unwrap_or(160.0);
            let h = node.height.or_else(|| node.measured_height.map(|p| p.as_f32())).unwrap_or(56.0);
            let x0 = ((node.position.x - ox) * scale).round() as i32;
            let y0 = ((node.position.y - oy) * scale).round() as i32;
            let x1 = ((node.position.x + w - ox) * scale).round() as i32;
            let y1 = ((node.position.y + h - oy) * scale).round() as i32;
            let border = if node.selected {
                [0x3b, 0x82, 0xf6]
            } else {
                node.stroke_color
                    .map(|c| [((c >> 16) & 0xff) as u8, ((c >> 8) & 0xff) as u8, (c & 0xff) as u8])
                    .unwrap_or(card_border)
            };
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let is_edge = x <= x0 + 1 || x >= x1 - 1 || y <= y0 + 1 || y >= y1 - 1;
                    set_px(&mut pixels, x, y, if is_edge { border } else { card_bg });
                }
            }
        }

        encode_rgb_png(width as u32, height as u32, &pixels)
    }

    /// Pan and zoom the viewport to frame only the currently selected visible
    /// nodes. Returns `false` if no visible nodes are selected.
    pub fn fit_selection(
        &mut self,
        padding: f32,
        container_width: f32,
        container_height: f32,
    ) -> bool {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut count = 0usize;

        for node in &self.nodes {
            if !node.selected || node.hidden {
                continue;
            }
            let w = node
                .width
                .or_else(|| node.measured_width.map(|p| p.as_f32()))
                .unwrap_or(160.0);
            let h = node
                .height
                .or_else(|| node.measured_height.map(|p| p.as_f32()))
                .unwrap_or(56.0);
            min_x = min_x.min(node.position.x);
            min_y = min_y.min(node.position.y);
            max_x = max_x.max(node.position.x + w);
            max_y = max_y.max(node.position.y + h);
            count += 1;
        }

        if count == 0 {
            return false;
        }

        let bounds_w = (max_x - min_x).max(1.0);
        let bounds_h = (max_y - min_y).max(1.0);
        let avail_w = (container_width - padding * 2.0).max(1.0);
        let avail_h = (container_height - padding * 2.0).max(1.0);
        let zoom = (avail_w / bounds_w)
            .min(avail_h / bounds_h)
            .clamp(self.min_zoom, self.max_zoom.min(1.5));

        let center_x = (min_x + max_x) * 0.5;
        let center_y = (min_y + max_y) * 0.5;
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
        if !node.deletable {
            return false;
        }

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

        self.edges
            .retain(|e| e.source != *node_id && e.target != *node_id);
        self.nodes.retain(|n| n.id != *node_id);
        self.rebuild_lookup();

        for (src, src_h, color) in &incoming_sources {
            for (dst, dst_h) in &outgoing_targets {
                if src == dst {
                    continue;
                }
                let duplicate = self
                    .edges
                    .iter()
                    .any(|e| e.source == *src && e.target == *dst);
                if duplicate {
                    continue;
                }
                let mut edge = FlowEdge::new(format!("e-bridge-{src}-{dst}"), src.clone(), dst.clone())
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
        for edge in self.edges.iter().filter(|e| !e.hidden) {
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
        let Some(focused) = self.focused_element.clone() else {
            return false;
        };
        match focused {
            FocusedElement::Node(id) => {
                if let Some(node) = self.get_node_mut(&id) {
                    node.selected = !node.selected;
                    return true;
                }
            }
            FocusedElement::Edge(id) => {
                if let Some(edge) = self.get_edge_mut(&id) {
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
        self.set_viewport(vp);
        if t >= 1.0 {
            self.viewport_transition = None;
            false
        } else {
            true
        }
    }

    /// Smoothly animate `fit_view` over `duration_ms` milliseconds.
    pub fn fit_view_animated(
        &mut self,
        padding: f32,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) {
        let start = self.viewport;
        self.fit_view(padding, container_width, container_height);
        let target = self.viewport;
        self.viewport = start;
        self.animate_viewport_to(target, duration_ms);
    }

    /// Smoothly animate `fit_selection` over `duration_ms` milliseconds.
    pub fn fit_selection_animated(
        &mut self,
        padding: f32,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) -> bool {
        let start = self.viewport;
        if !self.fit_selection(padding, container_width, container_height) {
            return false;
        }
        let target = self.viewport;
        self.viewport = start;
        self.animate_viewport_to(target, duration_ms);
        true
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
        let start = self.viewport;
        if !self.focus_node(node_id, target_zoom, container_width, container_height) {
            return false;
        }
        let target = self.viewport;
        self.viewport = start;
        self.animate_viewport_to(target, duration_ms);
        true
    }

    /// Smoothly animate `zoom_in` over `duration_ms` milliseconds.
    pub fn zoom_in_animated(
        &mut self,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) {
        let start = self.viewport;
        self.zoom_in(container_width, container_height);
        let target = self.viewport;
        self.viewport = start;
        self.animate_viewport_to(target, duration_ms);
    }

    /// Smoothly animate `zoom_out` over `duration_ms` milliseconds.
    pub fn zoom_out_animated(
        &mut self,
        container_width: f32,
        container_height: f32,
        duration_ms: u64,
    ) {
        let start = self.viewport;
        self.zoom_out(container_width, container_height);
        let target = self.viewport;
        self.viewport = start;
        self.animate_viewport_to(target, duration_ms);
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
        let tw = target
            .width
            .or_else(|| target.measured_width.map(|p| p.as_f32()))
            .unwrap_or(160.0);
        let th = target
            .height
            .or_else(|| target.measured_height.map(|p| p.as_f32()))
            .unwrap_or(56.0);
        let tx1 = target.position.x;
        let ty1 = target.position.y;
        let tx2 = tx1 + tw;
        let ty2 = ty1 + th;

        self.nodes
            .iter()
            .filter(|n| {
                if n.hidden || n.z_index < 0 || n.id == *node_id {
                    return false;
                }
                let nw = n
                    .width
                    .or_else(|| n.measured_width.map(|p| p.as_f32()))
                    .unwrap_or(160.0);
                let nh = n
                    .height
                    .or_else(|| n.measured_height.map(|p| p.as_f32()))
                    .unwrap_or(56.0);
                let nx1 = n.position.x;
                let ny1 = n.position.y;
                let nx2 = nx1 + nw;
                let ny2 = ny1 + nh;
                tx1 < nx2 && tx2 > nx1 && ty1 < ny2 && ty2 > ny1
            })
            .map(|n| n.id.clone())
            .collect()
    }
}

fn escape_svg_text(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn push_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = crc32_ieee(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn encode_rgb_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize * 3 + 1) * height as usize);
    let row_bytes = width as usize * 3;
    for y in 0..height as usize {
        raw.push(0u8); // filter type: None
        raw.extend_from_slice(&rgb[y * row_bytes..(y + 1) * row_bytes]);
    }

    // Wrap raw scanlines in valid uncompressed zlib stored blocks
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    while offset < raw.len() {
        let len = (raw.len() - offset).min(65535);
        let is_last = offset + len >= raw.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        zlib.extend_from_slice(&(len as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(len as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + len]);
        offset += len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(2); // color type: truecolor RGB
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

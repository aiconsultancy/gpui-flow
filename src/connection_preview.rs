use crate::{Connection, ConnectionDraft, FlowState, HandleType, SnapTarget};

pub(crate) fn connection_for(draft: &ConnectionDraft, target: &SnapTarget) -> Connection {
    match draft.from_type {
        HandleType::Source => Connection {
            source: draft.from_node.clone(),
            source_handle: draft.from_handle.clone(),
            target: target.node_id.clone(),
            target_handle: target.handle_id.clone(),
        },
        HandleType::Target => Connection {
            source: target.node_id.clone(),
            source_handle: target.handle_id.clone(),
            target: draft.from_node.clone(),
            target_handle: draft.from_handle.clone(),
        },
    }
}

impl FlowState {
    pub(crate) fn connection_eligibility(
        &self,
        draft: &ConnectionDraft,
        target: &SnapTarget,
        validator: Option<&dyn Fn(&Connection, &FlowState) -> bool>,
    ) -> Result<(), &'static str> {
        if !self.interactive_endpoints_valid(draft, target) {
            return Err("Port unavailable or incompatible");
        }
        let connection = connection_for(draft, target);
        if !self.is_valid_reconnection(&connection, draft.reconnecting_edge.as_ref()) {
            return Err("Connection not allowed");
        }
        if let Some(id) = draft.reconnecting_edge.as_ref() {
            let Some(edge) = self.edges.iter().find(|edge| edge.id == *id) else {
                return Err("Edge no longer exists");
            };
            if edge.source == connection.source
                && edge.target == connection.target
                && edge.source_handle == connection.source_handle
                && edge.target_handle == connection.target_handle
            {
                return Err("Connection unchanged");
            }
        }
        if validator.is_some_and(|validate| !validate(&connection, self)) {
            return Err("Connection blocked by application");
        }
        Ok(())
    }

    pub(crate) fn connection_candidate(
        &self,
        draft: &ConnectionDraft,
        x: f32,
        y: f32,
    ) -> Option<SnapTarget> {
        let mut best = self.connection_radius;
        let mut candidate = None;
        for node in &self.nodes {
            if node.hidden || node.id == draft.from_node {
                continue;
            }
            for handle in &node.handles {
                if self.connection_mode == crate::ConnectionMode::Strict
                    && handle.handle_type == draft.from_type
                {
                    continue;
                }
                let Some(point) = self.find_handle_center(&node.id, &handle.id, handle.position)
                else {
                    continue;
                };
                let distance = (x - point.0).hypot(y - point.1);
                if distance <= best {
                    best = distance;
                    candidate = Some(SnapTarget {
                        node_id: node.id.clone(),
                        handle_id: handle.id.clone(),
                        handle_type: handle.handle_type,
                        position: handle.position,
                        point,
                    });
                }
            }
        }
        if let Some(port) = candidate.as_ref() {
            let direct = (port.point.0 - x).abs() <= 8.0 && (port.point.1 - y).abs() <= 8.0;
            if direct || self.connection_eligibility(draft, port, None).is_ok() {
                return candidate;
            }
        } else if !self.easy_connect {
            return None;
        }
        // Preserve rejection feedback on a direct hit. Within the surrounding
        // magnetic radius, a disabled port must not mask an eligible neighbor.
        self.find_snap_target(draft, x, y).or(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FlowNode, HandleDef, HandlePosition};

    #[test]
    fn nearby_disabled_port_does_not_mask_a_valid_neighbor() {
        let mut disabled = HandleDef::target(HandlePosition::Left).id("locked");
        disabled.is_connectable = false;
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0., 0.).handles(vec![HandleDef::source(HandlePosition::Right)]),
                FlowNode::new("b", 300., 0.).size(200., 40.).handles(vec![
                    disabled,
                    HandleDef::target(HandlePosition::Left).id("open"),
                ]),
            ],
            vec![],
        );
        state.connection_radius = 42.;
        let draft = ConnectionDraft {
            from_node: "a".into(),
            from_handle: None,
            from_type: HandleType::Source,
            from_position: HandlePosition::Right,
            from_point: (150., 30.),
            to_point: (288., 10.),
            snap_target: None,
            reconnecting_edge: None,
        };
        let candidate = |x| state.connection_candidate(&draft, x, 6.).unwrap().handle_id;
        assert_eq!(candidate(288.).as_deref(), Some("open"));
        assert_eq!(candidate(300.).as_deref(), Some("locked"));
    }

    #[test]
    fn easy_connect_keeps_node_body_as_a_drop_target() {
        let mut state = FlowState::new(
            vec![
                FlowNode::new("a", 0., 0.).handles(vec![HandleDef::source(HandlePosition::Right)]),
                FlowNode::new("b", 300., 0.)
                    .size(200., 60.)
                    .handles(vec![HandleDef::target(HandlePosition::Left)]),
            ],
            vec![],
        );
        let draft = ConnectionDraft {
            from_node: "a".into(),
            from_handle: None,
            from_type: HandleType::Source,
            from_position: HandlePosition::Right,
            from_point: (150., 30.),
            to_point: (400., 30.),
            snap_target: None,
            reconnecting_edge: None,
        };
        state.easy_connect = false;
        assert!(state.connection_candidate(&draft, 400., 30.).is_none());
        state.easy_connect = true;
        assert_eq!(
            state
                .connection_candidate(&draft, 400., 30.)
                .unwrap()
                .node_id
                .as_ref(),
            "b"
        );
    }

    #[test]
    fn app_rejection_is_pure_and_reverse_port_identity_is_preserved() {
        let state = FlowState::new(
            vec![
                FlowNode::new("a", 0.0, 0.0).handles(vec![
                    HandleDef::source(HandlePosition::Right).id("true"),
                    HandleDef::source(HandlePosition::Right).id("false"),
                ]),
                FlowNode::new("b", 300.0, 0.0)
                    .handles(vec![HandleDef::target(HandlePosition::Left).id("input")]),
            ],
            vec![],
        );
        let point = state
            .find_handle_center(&"a".into(), &Some("false".into()), HandlePosition::Right)
            .unwrap();
        let draft = ConnectionDraft {
            from_node: "b".into(),
            from_handle: Some("input".into()),
            from_type: HandleType::Target,
            from_position: HandlePosition::Left,
            from_point: (300.0, 28.0),
            to_point: point,
            snap_target: None,
            reconnecting_edge: None,
        };
        let candidate = state
            .connection_candidate(&draft, point.0, point.1)
            .unwrap();
        assert_eq!(candidate.handle_id, Some("false".into()));
        assert_eq!(candidate.handle_type, HandleType::Source);
        assert!(
            state
                .connection_eligibility(&draft, &candidate, None)
                .is_ok()
        );
        assert_eq!(
            state.connection_eligibility(&draft, &candidate, Some(&|_, _| false)),
            Err("Connection blocked by application"),
        );
        assert!(state.edges.is_empty());
    }
}

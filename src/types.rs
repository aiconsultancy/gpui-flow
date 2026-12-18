use std::collections::{HashMap, HashSet};

use gpui::{Pixels, SharedString};
use serde::{Deserialize, Serialize};

fn is_false(value: &bool) -> bool {
    !*value
}

/// Compact width of a collapsed boundary container in flow pixels.
pub const COLLAPSED_BOUNDARY_WIDTH: f32 = 224.0;
/// Compact height of a collapsed boundary container in flow pixels.
pub const COLLAPSED_BOUNDARY_HEIGHT: f32 = 84.0;

/// Minimum pointer travel from the radial menu origin before a gesture selects a direction.
pub const RADIAL_DEAD_ZONE_PX: f32 = 24.0;
/// Nominal visual radius of a radial context menu in screen pixels.
pub const RADIAL_RADIUS_PX: f32 = 88.0;

/// Alignment and distribution action for a multi-node selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AlignAction {
    Left,
    CenterX,
    Right,
    Top,
    MiddleY,
    Bottom,
    Row,
    DistributeH,
    DistributeV,
}

impl AlignAction {
    pub const ALL: [Self; 9] = [
        Self::Left,
        Self::CenterX,
        Self::Right,
        Self::Top,
        Self::MiddleY,
        Self::Bottom,
        Self::Row,
        Self::DistributeH,
        Self::DistributeV,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::CenterX => "center-x",
            Self::Right => "right",
            Self::Top => "top",
            Self::MiddleY => "middle-y",
            Self::Bottom => "bottom",
            Self::Row => "row",
            Self::DistributeH => "distribute-h",
            Self::DistributeV => "distribute-v",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::CenterX => "Center",
            Self::Right => "Right",
            Self::Top => "Top",
            Self::MiddleY => "Middle",
            Self::Bottom => "Bottom",
            Self::Row => "Row",
            Self::DistributeH => "Distribute H",
            Self::DistributeV => "Distribute V",
        }
    }

    pub fn min_nodes(self) -> usize {
        match self {
            Self::DistributeH | Self::DistributeV => 3,
            _ => 2,
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == id)
    }
}

/// Compass direction of a radial menu gesture, ordered clockwise from North.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RadialDirection {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

impl RadialDirection {
    pub const ALL: [RadialDirection; 8] = [
        Self::North,
        Self::NorthEast,
        Self::East,
        Self::SouthEast,
        Self::South,
        Self::SouthWest,
        Self::West,
        Self::NorthWest,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::North => 0,
            Self::NorthEast => 1,
            Self::East => 2,
            Self::SouthEast => 3,
            Self::South => 4,
            Self::SouthWest => 5,
            Self::West => 6,
            Self::NorthWest => 7,
        }
    }

    pub const fn from_index(index: usize) -> Self {
        match index % 8 {
            0 => Self::North,
            1 => Self::NorthEast,
            2 => Self::East,
            3 => Self::SouthEast,
            4 => Self::South,
            5 => Self::SouthWest,
            6 => Self::West,
            _ => Self::NorthWest,
        }
    }

    pub const fn key_digit(self) -> char {
        (b'1' + self.index() as u8) as char
    }

    pub fn from_key_digit(ch: char) -> Option<Self> {
        match ch {
            '1'..='8' => Some(Self::from_index(ch as usize - '1' as usize)),
            _ => None,
        }
    }

    /// Angle in screen coordinates (positive Y points down).
    pub const fn angle_rad(self) -> f32 {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        match self {
            Self::North => -FRAC_PI_2,
            Self::NorthEast => -FRAC_PI_4,
            Self::East => 0.0,
            Self::SouthEast => FRAC_PI_4,
            Self::South => FRAC_PI_2,
            Self::SouthWest => 3.0 * FRAC_PI_4,
            Self::West => PI,
            Self::NorthWest => -3.0 * FRAC_PI_4,
        }
    }

    pub fn unit_vector(self) -> (f32, f32) {
        let angle = self.angle_rad();
        (angle.cos(), angle.sin())
    }

    pub fn offset(self, radius: f32) -> (f32, f32) {
        let (ux, uy) = self.unit_vector();
        (ux * radius, uy * radius)
    }

    /// Snap a pointer delta to the nearest of eight compass sectors once it leaves the dead zone.
    pub fn from_delta(dx: f32, dy: f32, dead_zone: f32) -> Option<Self> {
        use std::f32::consts::{FRAC_PI_2, TAU};
        if !dx.is_finite()
            || !dy.is_finite()
            || !dead_zone.is_finite()
            || dx.hypot(dy) < dead_zone.max(0.0)
        {
            return None;
        }
        let angle = dy.atan2(dx) + FRAC_PI_2;
        let norm = angle.rem_euclid(TAU);
        let sector = ((norm / (TAU / 8.0)).round() as usize) % 8;
        Some(Self::from_index(sector))
    }

    /// Snap a pointer delta to the closest available direction, rejecting matches
    /// further than 67.5 degrees from the pointer ray.
    pub fn nearest_available(
        dx: f32,
        dy: f32,
        dead_zone: f32,
        available: &[RadialDirection],
    ) -> Option<Self> {
        if available.is_empty()
            || !dx.is_finite()
            || !dy.is_finite()
            || dx.hypot(dy) < dead_zone.max(0.0)
        {
            return None;
        }
        let len = dx.hypot(dy);
        if len <= 0.0 || !len.is_finite() {
            return None;
        }
        let (ux, uy) = (dx / len, dy / len);
        let mut best: Option<(RadialDirection, f32)> = None;
        for &dir in available {
            let (vx, vy) = dir.unit_vector();
            let dot = ux * vx + uy * vy;
            if best.is_none_or(|(_, best_dot)| dot > best_dot) {
                best = Some((dir, dot));
            }
        }
        best.filter(|(_, dot)| *dot >= 0.38268343)
            .map(|(dir, _)| dir)
    }

    /// Step clockwise (positive) or counter-clockwise (negative) modulo 8.
    pub fn step(self, delta: isize) -> Self {
        let index = (self.index() as isize).wrapping_add(delta).rem_euclid(8) as usize;
        Self::from_index(index)
    }
}

/// Clamp a radial menu center to the canvas with room for the menu plus a margin.
pub fn clamp_radial_center(
    pos: (f32, f32),
    canvas: (f32, f32),
    half_w: f32,
    half_h: f32,
    margin: f32,
) -> (f32, f32) {
    let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
    let canvas_w = finite(canvas.0).max(0.0);
    let canvas_h = finite(canvas.1).max(0.0);
    let margin = finite(margin).max(0.0);
    let half_w = finite(half_w).max(0.0);
    let half_h = finite(half_h).max(0.0);
    let clamp_axis = |position: f32, extent: f32, half: f32| {
        if extent <= 2.0 * (half + margin) {
            extent * 0.5
        } else {
            let value = if position.is_finite() {
                position
            } else {
                extent * 0.5
            };
            value.clamp(half + margin, extent - half - margin)
        }
    };
    (
        clamp_axis(pos.0, canvas_w, half_w),
        clamp_axis(pos.1, canvas_h, half_h),
    )
}

/// Default inner padding of a boundary frame in flow pixels.
pub const DEFAULT_FRAME_PADDING: u16 = 24;
/// Maximum accepted inner padding of a boundary frame in flow pixels.
pub const MAX_FRAME_PADDING: u16 = 96;
/// Default gap between reflowed items inside a boundary frame in flow pixels.
pub const DEFAULT_FRAME_GAP: u16 = 40;
/// Minimum accepted gap between reflowed items inside a boundary frame.
pub const MIN_FRAME_GAP: u16 = 4;
/// Maximum accepted gap between reflowed items inside a boundary frame.
pub const MAX_FRAME_GAP: u16 = 96;
/// Height of a boundary frame title header in flow pixels.
pub const FRAME_HEADER_HEIGHT: f32 = 36.0;
/// Minimum width of a boundary frame in flow pixels.
pub const MIN_FRAME_WIDTH: f32 = 160.0;
/// Minimum height of a boundary frame in flow pixels.
pub const MIN_FRAME_HEIGHT: f32 = 96.0;

/// Unique identifier for a node.
pub type NodeId = SharedString;

/// Unique identifier for an edge.
pub type EdgeId = SharedString;

/// Maximum number of expanded shared trunks persisted on a flow state.
pub const MAX_EXPANDED_TRUNKS: usize = 256;

/// Maximum accepted byte length of a shared trunk identifier.
pub const MAX_TRUNK_ID_LEN: usize = 256;

/// Maximum number of layout constraints persisted on a flow state.
pub const MAX_LAYOUT_CONSTRAINTS: usize = 256;

/// Maximum accepted byte length of a layout constraint identifier.
pub const MAX_CONSTRAINT_ID_LEN: usize = 128;

/// Maximum accepted character length of an endpoint cardinality label.
pub const MAX_CARDINALITY_LEN: usize = 12;
/// Preset cardinality cycle. The empty slot represents the unset state.
pub const CARDINALITY_CYCLE: [&str; 6] = ["", "1", "0..1", "1..*", "0..*", "*"];
/// Maximum number of handles attached to one node.
pub const MAX_NODE_HANDLES: usize = 16;
/// Maximum accepted character length of a named handle identifier.
pub const MAX_HANDLE_ID_LEN: usize = 48;

/// Maximum accepted character length of a design system name.
pub const MAX_DESIGN_SYSTEM_NAME_LEN: usize = 64;
/// Maximum accepted byte length of serialized design system JSON.
pub const MAX_DESIGN_SYSTEM_JSON_BYTES: usize = 32 * 1024;

/// Whether `id` is a non-empty, bounded trunk identifier without control characters.
pub fn is_valid_trunk_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_TRUNK_ID_LEN && !id.chars().any(char::is_control)
}

/// Whether `value` is a bounded, trimmed cardinality label without control characters.
pub fn is_valid_cardinality(value: &str) -> bool {
    !value.is_empty()
        && value == value.trim()
        && value.chars().count() <= MAX_CARDINALITY_LEN
        && !value.chars().any(char::is_control)
}

/// Maximum number of pages persisted alongside a flow document.
pub const MAX_PAGES: usize = 32;

/// Maximum accepted byte length of a page identifier.
pub const MAX_PAGE_ID_LEN: usize = 64;

/// Maximum accepted character length of a page name.
pub const MAX_PAGE_NAME_LEN: usize = 64;

/// Whether `id` is a bounded, trimmed page identifier using only ASCII
/// alphanumerics, hyphens, and underscores.
pub fn is_valid_page_id(id: &str) -> bool {
    !id.is_empty()
        && id == id.trim()
        && id.len() <= MAX_PAGE_ID_LEN
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Whether `name` is a bounded, trimmed page name without control characters.
pub fn is_valid_page_name(name: &str) -> bool {
    !name.is_empty()
        && name == name.trim()
        && name.chars().count() <= MAX_PAGE_NAME_LEN
        && !name.chars().any(char::is_control)
}

/// Maximum number of reusable components persisted on a document.
pub const MAX_COMPONENTS: usize = 64;

/// Maximum accepted byte length of a component identifier.
pub const MAX_COMPONENT_ID_LEN: usize = 64;

/// Maximum accepted character length of a component name.
pub const MAX_COMPONENT_NAME_LEN: usize = 64;

/// Whether `id` is a bounded, trimmed component identifier using only ASCII
/// alphanumerics, hyphens, and underscores.
pub fn is_valid_component_id(id: &str) -> bool {
    !id.is_empty()
        && id == id.trim()
        && id.len() <= MAX_COMPONENT_ID_LEN
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Whether `name` is a bounded, trimmed component name without control characters.
pub fn is_valid_component_name(name: &str) -> bool {
    !name.is_empty()
        && name == name.trim()
        && name.chars().count() <= MAX_COMPONENT_NAME_LEN
        && !name.chars().any(char::is_control)
}

/// Whether `id` is a bounded, trimmed handle identifier without control characters.
pub fn is_valid_handle_id(id: &str) -> bool {
    !id.is_empty()
        && id == id.trim()
        && id.chars().count() <= MAX_HANDLE_ID_LEN
        && !id.chars().any(char::is_control)
}

/// Cycle through the preset endpoint cardinalities, returning to the unset state after `*`.
pub fn next_cardinality(current: Option<&str>) -> Option<&'static str> {
    let next = match current {
        None => 1,
        Some("1") => 2,
        Some("0..1") => 3,
        Some("1..*") => 4,
        Some("0..*") => 5,
        Some(_) => return None,
    };
    CARDINALITY_CYCLE.get(next).copied()
}

/// A 2D point in flow (graph) coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct FlowPoint {
    pub x: f32,
    pub y: f32,
}

impl FlowPoint {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Minimum accepted ink stroke pressure.
pub const MIN_STROKE_PRESSURE: f32 = 0.05;
/// Maximum accepted ink stroke pressure.
pub const MAX_STROKE_PRESSURE: f32 = 1.0;

/// Clamp a stroke pressure into the renderable range, defaulting non-finite values to 0.5.
pub fn clamp_stroke_pressure(p: f32) -> f32 {
    if p.is_finite() {
        p.clamp(MIN_STROKE_PRESSURE, MAX_STROKE_PRESSURE)
    } else {
        0.5
    }
}

/// Whether an ink node's pressure list is empty or matches its points with finite values in 0..=1.
pub fn is_valid_stroke_pressures(points: &[FlowPoint], pressures: &[f32]) -> bool {
    pressures.is_empty()
        || (pressures.len() == points.len()
            && pressures
                .iter()
                .all(|&p| p.is_finite() && (0.0..=1.0).contains(&p)))
}

/// The type of a handle — determines connection direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HandleType {
    Source,
    Target,
}

/// Where on the node a handle is positioned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HandlePosition {
    Top,
    Right,
    Bottom,
    Left,
}

/// Definition of a handle on a node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandleDef {
    pub id: Option<SharedString>,
    pub handle_type: HandleType,
    pub position: HandlePosition,
    /// Whether this handle can accept/start connections. Default: true.
    pub is_connectable: bool,
    /// Optional maximum number of edges allowed on this handle (React Flow Connection Limit).
    pub max_connections: Option<usize>,
    /// Optional custom fill color (0xRRGGBB), e.g. Max/MSP hot (orange), cold (blue), or audio (yellow) inlets.
    pub color: Option<u32>,
}

impl HandleDef {
    fn new(handle_type: HandleType, position: HandlePosition) -> Self {
        Self {
            id: None,
            handle_type,
            position,
            is_connectable: true,
            max_connections: None,
            color: None,
        }
    }

    pub fn source(position: HandlePosition) -> Self {
        Self::new(HandleType::Source, position)
    }

    pub fn target(position: HandlePosition) -> Self {
        Self::new(HandleType::Target, position)
    }

    pub fn connectable(mut self, connectable: bool) -> Self {
        self.is_connectable = connectable;
        self
    }

    pub fn id(mut self, id: impl Into<SharedString>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn max_connections(mut self, limit: usize) -> Self {
        self.max_connections = Some(limit);
        self
    }

    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }
}

/// World-space center of a handle on a node for a side slot.
pub fn handle_world_position(
    node: &FlowNode,
    handle: &HandleDef,
    index_on_side: usize,
    count_on_side: usize,
) -> FlowPoint {
    let (w, h) = node.dimensions();
    let frac = crate::store::FlowState::handle_slot_fraction(count_on_side, index_on_side);
    match handle.position {
        HandlePosition::Top => FlowPoint::new(node.position.x + w * frac, node.position.y),
        HandlePosition::Bottom => FlowPoint::new(node.position.x + w * frac, node.position.y + h),
        HandlePosition::Left => FlowPoint::new(node.position.x, node.position.y + h * frac),
        HandlePosition::Right => FlowPoint::new(node.position.x + w, node.position.y + h * frac),
    }
}

/// World-space center of a node handle addressed by its index in `node.handles`.
pub fn node_handle_world_position(node: &FlowNode, handle_index: usize) -> Option<FlowPoint> {
    let handle = node.handles.get(handle_index)?;
    let count_on_side = node
        .handles
        .iter()
        .filter(|h| h.position == handle.position)
        .count();
    let index_on_side = node.handles[..handle_index]
        .iter()
        .filter(|h| h.position == handle.position)
        .count();
    Some(handle_world_position(
        node,
        handle,
        index_on_side,
        count_on_side,
    ))
}

/// Controls whether handles only connect Source↔Target (`Strict`) or any-to-any (`Loose`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ConnectionMode {
    #[default]
    Strict,
    Loose,
}

/// Background grid pattern style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackgroundPattern {
    #[default]
    Dots,
    Lines,
    Cross,
    Ruled,
    Plain,
}

/// User-selectable paper backdrop pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaperPattern {
    #[default]
    Dots,
    Lines,
    Plain,
}

impl PaperPattern {
    pub const ALL: [Self; 3] = [Self::Dots, Self::Lines, Self::Plain];

    pub fn background_pattern(self) -> BackgroundPattern {
        match self {
            Self::Dots => BackgroundPattern::Dots,
            Self::Lines => BackgroundPattern::Cross,
            Self::Plain => BackgroundPattern::Plain,
        }
    }
}

/// User-selectable paper color tone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PaperTone {
    #[default]
    Theme,
    Warm,
    Cool,
}

impl PaperTone {
    pub const ALL: [Self; 3] = [Self::Theme, Self::Warm, Self::Cool];
}

/// Paper backdrop configuration stored on the document state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paper {
    #[serde(default)]
    pub pattern: PaperPattern,
    #[serde(default)]
    pub tone: PaperTone,
}

impl Paper {
    pub fn is_default(self) -> bool {
        self == Self::default()
    }

    /// Resolve `(background, major_grid, minor_grid)` colors against the host theme's canvas colors.
    pub fn resolve_colors(self, theme_bg: u32, theme_grid: u32) -> (u32, u32, u32) {
        let dark = is_dark_rgb(theme_bg);
        match self.tone {
            PaperTone::Theme => (theme_bg, theme_grid, blend_rgb(theme_bg, theme_grid, 0.45)),
            PaperTone::Warm => {
                if dark {
                    (0x231d16, 0x4c4031, 0x342c22)
                } else {
                    (0xf6ecd8, 0xd0bfa3, 0xe5dac4)
                }
            }
            PaperTone::Cool => {
                if dark {
                    (0x131b26, 0x2e435e, 0x1e2c3f)
                } else {
                    (0xecf3fb, 0xb6cce4, 0xd4e2f2)
                }
            }
        }
    }
}

/// Whether a `0xRRGGBB` color falls on the dark side of the luminance midpoint.
fn is_dark_rgb(rgb: u32) -> bool {
    let r = f32::from(((rgb >> 16) & 0xff) as u8);
    let g = f32::from(((rgb >> 8) & 0xff) as u8);
    let b = f32::from((rgb & 0xff) as u8);
    0.2126 * r + 0.7152 * g + 0.0722 * b < 128.0
}

/// User-selectable visual theme applied across the canvas, text, and edges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VisualStyle {
    #[default]
    Clean,
    Pencil,
    Marker,
    Notebook,
    Blueprint,
    Architectural,
    Comic,
}

impl VisualStyle {
    pub const ALL: [Self; 7] = [
        Self::Clean,
        Self::Pencil,
        Self::Marker,
        Self::Notebook,
        Self::Blueprint,
        Self::Architectural,
        Self::Comic,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Pencil => "pencil",
            Self::Marker => "marker",
            Self::Notebook => "notebook",
            Self::Blueprint => "blueprint",
            Self::Architectural => "architectural",
            Self::Comic => "comic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Clean => "Clean",
            Self::Pencil => "Pencil",
            Self::Marker => "Marker",
            Self::Notebook => "Notebook",
            Self::Blueprint => "Blueprint",
            Self::Architectural => "Architectural",
            Self::Comic => "Comic",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Clean => "Crisp vectors and neutral sans",
            Self::Pencil => "Soft graphite double-stroke and hand notes",
            Self::Marker => "Bold felt-tip outlines and lively colour",
            Self::Notebook => "Ruled paper, margin rule and pen ink",
            Self::Blueprint => "Cyanotype technical grid and white drafting",
            Self::Architectural => "Vellum drafting grid, corner ticks and mono",
            Self::Comic => "Bold ink outlines, hard drop shadows and pop",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        let id = id.trim();
        Self::ALL
            .into_iter()
            .find(|style| style.id().eq_ignore_ascii_case(id))
    }

    pub fn is_default(&self) -> bool {
        *self == Self::Clean
    }

    pub fn is_hand_drawn(self) -> bool {
        matches!(
            self,
            Self::Pencil | Self::Marker | Self::Notebook | Self::Comic
        )
    }

    pub fn auto_font(self) -> TextFont {
        match self {
            Self::Clean => TextFont::Sans,
            Self::Pencil | Self::Marker | Self::Notebook | Self::Comic => TextFont::Hand,
            Self::Blueprint | Self::Architectural => TextFont::Mono,
        }
    }

    pub fn effective(self, legacy_sketch: bool) -> Self {
        if self != Self::Clean {
            self
        } else if legacy_sketch {
            Self::Pencil
        } else {
            Self::Clean
        }
    }

    pub fn edge_stroke_scale(self) -> f32 {
        match self {
            Self::Clean => 1.0,
            Self::Pencil => 1.0,
            Self::Marker => 1.65,
            Self::Notebook => 0.95,
            Self::Blueprint => 0.95,
            Self::Architectural => 0.9,
            Self::Comic => 1.45,
        }
    }

    pub fn edge_sketch_roughness(self) -> Option<(f32, f32)> {
        match self {
            Self::Pencil => Some((1.0, 0.62)),
            Self::Marker => Some((0.72, 0.78)),
            Self::Notebook => Some((0.48, 0.35)),
            Self::Clean | Self::Blueprint | Self::Architectural | Self::Comic => None,
        }
    }

    pub fn resolve_canvas(
        self,
        paper: Paper,
        theme_bg: u32,
        theme_grid: u32,
    ) -> ResolvedCanvasStyle {
        let pattern = if paper.pattern != PaperPattern::Dots {
            paper.pattern.background_pattern()
        } else {
            match self {
                Self::Notebook => BackgroundPattern::Ruled,
                Self::Blueprint | Self::Architectural => BackgroundPattern::Cross,
                Self::Clean | Self::Pencil | Self::Marker | Self::Comic => BackgroundPattern::Dots,
            }
        };
        let (bg, major, minor, margin_rule, edge_ink) = match self {
            Self::Clean => {
                let (bg, major, minor) = paper.resolve_colors(theme_bg, theme_grid);
                (bg, major, minor, None, None)
            }
            Self::Blueprint => {
                let (bg, major, minor) = match paper.tone {
                    PaperTone::Theme => {
                        if is_dark_rgb(theme_bg) {
                            (0x0a294a, 0x23598c, 0x153e66)
                        } else {
                            (0x0d3660, 0x2c6ca8, 0x1a4d7f)
                        }
                    }
                    PaperTone::Warm => (0x103557, 0x326a99, 0x1d4d75),
                    PaperTone::Cool => (0x092c54, 0x2462a1, 0x144375),
                };
                (bg, major, minor, None, Some(0xe6f4ff))
            }
            Self::Pencil | Self::Marker | Self::Notebook | Self::Architectural | Self::Comic => {
                let (bg, major, minor) = if paper.tone == PaperTone::Theme {
                    match (self, is_dark_rgb(theme_bg)) {
                        (Self::Pencil, false) => (0xf7f4ec, 0xcbc3b2, 0xded8ca),
                        (Self::Pencil, true) => (0x1c1b18, 0x3b3831, 0x2b2924),
                        (Self::Marker, false) => (0xfcfcfd, 0xd0d6e0, 0xe3e7ee),
                        (Self::Marker, true) => (0x161920, 0x323947, 0x232833),
                        (Self::Notebook, false) => (0xfbf7ea, 0xb9d3ea, 0xd9e7f3),
                        (Self::Notebook, true) => (0x191d28, 0x2c3954, 0x222b3e),
                        (Self::Architectural, false) => (0xf4f2ec, 0xc2c0b6, 0xdcdad2),
                        (Self::Architectural, true) => (0x181a1c, 0x343940, 0x25292e),
                        (Self::Comic, false) => (0xfffbec, 0xe3d5b2, 0xf0e7cf),
                        (Self::Comic, true) => (0x1c1a24, 0x3a354d, 0x292638),
                        _ => unreachable!("grouped hand-drawn styles only"),
                    }
                } else {
                    paper.resolve_colors(theme_bg, theme_grid)
                };
                let dark_surface = is_dark_rgb(bg);
                let margin_rule = if self == Self::Notebook && pattern == BackgroundPattern::Ruled {
                    Some((40.0, if dark_surface { 0x7d3f4a } else { 0xe5989b }))
                } else {
                    None
                };
                let edge_ink = match self {
                    Self::Pencil => Some(if dark_surface { 0xd1d5db } else { 0x3f4959 }),
                    Self::Marker => Some(if dark_surface { 0xf8fafc } else { 0x111827 }),
                    Self::Notebook => Some(if dark_surface { 0x9ec5ff } else { 0x1e3a6e }),
                    Self::Architectural => Some(if dark_surface { 0xdbe2ea } else { 0x22272c }),
                    Self::Comic => Some(if dark_surface { 0xf8fafc } else { 0x111827 }),
                    Self::Clean | Self::Blueprint => None,
                };
                (bg, major, minor, margin_rule, edge_ink)
            }
        };
        ResolvedCanvasStyle {
            bg,
            major,
            minor,
            pattern,
            margin_rule,
            edge_ink,
            dark_surface: is_dark_rgb(bg),
        }
    }
}

/// Concrete canvas colors and surface flags resolved from a `VisualStyle` and `Paper`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedCanvasStyle {
    pub bg: u32,
    pub major: u32,
    pub minor: u32,
    pub pattern: BackgroundPattern,
    pub margin_rule: Option<(f32, u32)>,
    pub edge_ink: Option<u32>,
    pub dark_surface: bool,
}

/// Blend two `0xRRGGBB` colors channel-wise.
pub fn blend_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |shift: u32| -> u32 {
        let from = ((a >> shift) & 0xff) as f32;
        let to = ((b >> shift) & 0xff) as f32;
        ((from + (to - from) * t).round() as i32).clamp(0, 255) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

/// Base world-space spacing of the adaptive canvas grid.
pub const GRID_BASE_WORLD: f32 = 20.0;

/// Screen-space grid metrics for one viewport zoom level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridStep {
    pub world_major: f32,
    pub screen_major: f32,
    pub screen_minor: f32,
    pub minor_alpha: f32,
}

/// Pick a power-of-two world grid spacing so major lines stay comfortably spaced on screen.
pub fn adaptive_grid_step(zoom: f32) -> GridStep {
    let z = if zoom.is_finite() && zoom > 0.0 {
        zoom.clamp(1e-3, 1e3)
    } else {
        1.0
    };
    let level = (-z.log2()).ceil() as i32;
    let world_major = GRID_BASE_WORLD * 2.0_f32.powi(level);
    let screen_major = world_major * z;
    let screen_minor = screen_major * 0.5;
    let minor_alpha = ((screen_major - 22.0) / 18.0).clamp(0.0, 1.0) * 0.55;
    GridStep {
        world_major,
        screen_major,
        screen_minor,
        minor_alpha,
    }
}

/// The visual type and parameters of an edge.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum EdgeType {
    Bezier {
        curvature: f32,
    },
    /// Simplified cubic bezier using midpoint control points along the handle axis.
    SimpleBezier,
    SmoothStep {
        border_radius: f32,
        offset: f32,
    },
    /// Sharp 90° orthogonal step path (border radius = 0).
    Step {
        offset: f32,
    },
    Straight,
}

impl Default for EdgeType {
    fn default() -> Self {
        EdgeType::Bezier { curvature: 0.25 }
    }
}

/// Geometric shape primitive for diagramming and whiteboard nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NodeShape {
    Rectangle,
    RoundedRect,
    Ellipse,
    Diamond,
    Text,
}

/// Document-space shape appearance. Opacity applies to the outline and fill,
/// independently of the label. An unset width or radius uses the renderer default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShapeStyle {
    pub stroke_width: Option<u8>,
    pub opacity: u8,
    pub radius: Option<u8>,
}

impl Default for ShapeStyle {
    fn default() -> Self {
        Self {
            stroke_width: None,
            opacity: 100,
            radius: None,
        }
    }
}

impl ShapeStyle {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn alpha(self) -> f32 {
        f32::from(self.opacity.min(100)) / 100.
    }

    pub fn width(self, default: f32) -> f32 {
        self.stroke_width
            .map_or(default, |w| f32::from(w.clamp(1, 6)))
    }
}

/// Presentation style for a boundary frame's title.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameTitleStyle {
    #[default]
    Inline,
    Banner,
    Pill,
    Hidden,
}

/// Background treatment for a boundary frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameBackground {
    #[default]
    Tinted,
    Solid,
    None,
}

/// Automatic arrangement of direct children inside a boundary frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameReflow {
    #[default]
    None,
    Row,
    Column,
    Grid,
}

/// Persistent layout and appearance options for a boundary frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FrameStyle {
    pub padding: u16,
    pub gap: u16,
    pub title: FrameTitleStyle,
    pub background: FrameBackground,
    pub reflow: FrameReflow,
}

impl Default for FrameStyle {
    fn default() -> Self {
        Self {
            padding: DEFAULT_FRAME_PADDING,
            gap: DEFAULT_FRAME_GAP,
            title: FrameTitleStyle::Inline,
            background: FrameBackground::Tinted,
            reflow: FrameReflow::None,
        }
    }
}

impl FrameStyle {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn is_valid(&self) -> bool {
        self.padding <= MAX_FRAME_PADDING && (MIN_FRAME_GAP..=MAX_FRAME_GAP).contains(&self.gap)
    }

    pub fn header_clearance(&self) -> f32 {
        match self.title {
            FrameTitleStyle::Hidden => 0.0,
            FrameTitleStyle::Banner => 38.0,
            FrameTitleStyle::Inline | FrameTitleStyle::Pill => 32.0,
        }
    }

    pub fn top_inset(&self) -> f32 {
        self.header_clearance() + f32::from(self.padding)
    }
}

/// Relative placement relationship enforced between two nodes during layout runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConstraintKind {
    LeftOf,
    RightOf,
    Above,
    Below,
    SameRow,
    SameColumn,
    RelativeOffset,
}

impl ConstraintKind {
    pub const ALL: [ConstraintKind; 7] = [
        Self::LeftOf,
        Self::RightOf,
        Self::Above,
        Self::Below,
        Self::SameRow,
        Self::SameColumn,
        Self::RelativeOffset,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::LeftOf => "left_of",
            Self::RightOf => "right_of",
            Self::Above => "above",
            Self::Below => "below",
            Self::SameRow => "same_row",
            Self::SameColumn => "same_column",
            Self::RelativeOffset => "relative_offset",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::LeftOf => "Left of",
            Self::RightOf => "Right of",
            Self::Above => "Above",
            Self::Below => "Below",
            Self::SameRow => "Same row",
            Self::SameColumn => "Same column",
            Self::RelativeOffset => "Keep offset",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::LeftOf => "Left of",
            Self::RightOf => "Right of",
            Self::Above => "Above",
            Self::Below => "Below",
            Self::SameRow => "Same row",
            Self::SameColumn => "Same col",
            Self::RelativeOffset => "Offset",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }
}

/// Persistent relative placement constraint between a subject and an anchor node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutConstraint {
    pub id: SharedString,
    pub subject: NodeId,
    pub anchor: NodeId,
    pub kind: ConstraintKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<FlowPoint>,
}

impl LayoutConstraint {
    pub fn new(
        id: impl Into<SharedString>,
        subject: impl Into<NodeId>,
        anchor: impl Into<NodeId>,
        kind: ConstraintKind,
    ) -> Self {
        Self {
            id: id.into(),
            subject: subject.into(),
            anchor: anchor.into(),
            kind,
            offset: None,
        }
    }

    pub fn with_offset(mut self, offset: FlowPoint) -> Self {
        self.offset = Some(offset);
        self
    }

    pub fn is_valid(&self) -> bool {
        let id = self.id.as_str();
        if id.is_empty() || id.len() > MAX_CONSTRAINT_ID_LEN || id.chars().any(char::is_control) {
            return false;
        }
        if self.subject.is_empty() || self.anchor.is_empty() || self.subject == self.anchor {
            return false;
        }
        match self.kind {
            ConstraintKind::RelativeOffset => self.offset.is_some_and(|point| {
                point.x.is_finite()
                    && point.y.is_finite()
                    && point.x.abs() <= 1e6
                    && point.y.abs() <= 1e6
            }),
            _ => self.offset.is_none(),
        }
    }
}

/// Font family preference for node labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextFont {
    #[default]
    Auto,
    Sans,
    Hand,
    Mono,
}

impl TextFont {
    pub fn is_auto(&self) -> bool {
        matches!(self, Self::Auto)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Sans => "Sans",
            Self::Hand => "Hand",
            Self::Mono => "Mono",
        }
    }
}

/// Semantic diagram role assigned to a node or inferred from its node type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SemanticRole {
    Service,
    Store,
    External,
    Decision,
    Queue,
    Risk,
    Boundary,
}

impl SemanticRole {
    pub const ALL: [Self; 7] = [
        Self::Service,
        Self::Store,
        Self::External,
        Self::Decision,
        Self::Queue,
        Self::Risk,
        Self::Boundary,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Service => "service",
            Self::Store => "store",
            Self::External => "external",
            Self::Decision => "decision",
            Self::Queue => "queue",
            Self::Risk => "risk",
            Self::Boundary => "boundary",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Service => "Service",
            Self::Store => "Store",
            Self::External => "External",
            Self::Decision => "Decision",
            Self::Queue => "Queue",
            Self::Risk => "Risk",
            Self::Boundary => "Boundary",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::Service => "SERVICE",
            Self::Store => "STORE",
            Self::External => "EXTERNAL",
            Self::Decision => "DECISION",
            Self::Queue => "QUEUE",
            Self::Risk => "RISK",
            Self::Boundary => "BOUNDARY",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        let normalized = id.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|role| role.id() == normalized)
    }

    pub fn inferred_from_kind(kind: &str) -> Option<Self> {
        match kind {
            "Boundary" => Some(Self::Boundary),
            "diamond" => Some(Self::Decision),
            "cylinder" | "database" | "Database" | "store" => Some(Self::Store),
            "queue" | "ellipse" | "Queue" => Some(Self::Queue),
            "External" | "cloud" | "person" | "Person" | "System" => Some(Self::External),
            "Container" | "Component" | "rectangle" | "oval" | "hexagon" | "parallelogram"
            | "document" | "triangle" => Some(Self::Service),
            _ => None,
        }
    }
}

/// Visual token applied to a node with a given semantic role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleToken {
    pub fill: u32,
    pub stroke: u32,
    #[serde(default, skip_serializing_if = "TextFont::is_auto")]
    pub font: TextFont,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<u8>,
}

impl RoleToken {
    pub fn is_valid(self) -> bool {
        self.fill <= 0xffffff
            && self.stroke <= 0xffffff
            && self.radius.is_none_or(|r| r <= 32)
            && self.stroke_width.is_none_or(|w| (1..=8).contains(&w))
    }
}

/// Built-in diagram design system presets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DesignSystemPreset {
    #[default]
    Default,
    ExecutiveSlate,
    CloudNeon,
    HighContrast,
    PrintMono,
}

impl DesignSystemPreset {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::ExecutiveSlate,
        Self::CloudNeon,
        Self::HighContrast,
        Self::PrintMono,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::ExecutiveSlate => "executive-slate",
            Self::CloudNeon => "cloud-neon",
            Self::HighContrast => "high-contrast",
            Self::PrintMono => "print-mono",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Subspace Default",
            Self::ExecutiveSlate => "Executive Slate",
            Self::CloudNeon => "Cloud Neon",
            Self::HighContrast => "High Contrast",
            Self::PrintMono => "Print Mono",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Default => "Soft pastel shapes and classic C4 blue",
            Self::ExecutiveSlate => "Boardroom navy, deep teal and warm stone",
            Self::CloudNeon => "Cobalt, emerald and violet technical accents",
            Self::HighContrast => "WCAG AAA bold outlines and high-contrast ink",
            Self::PrintMono => "Publication grayscale and crisp monospace",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        let normalized = id.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|preset| preset.id() == normalized)
    }

    pub fn is_default(self) -> bool {
        matches!(self, Self::Default)
    }

    pub fn token(self, role: SemanticRole) -> RoleToken {
        match (self, role) {
            (Self::Default, SemanticRole::Service) => RoleToken {
                fill: 0xdceaff,
                stroke: 0x263752,
                font: TextFont::Auto,
                radius: None,
                stroke_width: None,
            },
            (Self::Default, SemanticRole::Store) => RoleToken {
                fill: 0xcaf1df,
                stroke: 0x1f5f47,
                font: TextFont::Auto,
                radius: None,
                stroke_width: None,
            },
            (Self::Default, SemanticRole::External) => RoleToken {
                fill: 0xe8e0ff,
                stroke: 0x4b3b8c,
                font: TextFont::Auto,
                radius: None,
                stroke_width: None,
            },
            (Self::Default, SemanticRole::Decision) => RoleToken {
                fill: 0xffedb5,
                stroke: 0x7a5410,
                font: TextFont::Auto,
                radius: None,
                stroke_width: None,
            },
            (Self::Default, SemanticRole::Queue) => RoleToken {
                fill: 0xffe1d6,
                stroke: 0x8c3b28,
                font: TextFont::Auto,
                radius: None,
                stroke_width: None,
            },
            (Self::Default, SemanticRole::Risk) => RoleToken {
                fill: 0xfbd9d0,
                stroke: 0x9f2336,
                font: TextFont::Auto,
                radius: None,
                stroke_width: None,
            },
            (Self::Default, SemanticRole::Boundary) => RoleToken {
                fill: 0xe2e8f0,
                stroke: 0x64748b,
                font: TextFont::Auto,
                radius: Some(8),
                stroke_width: None,
            },
            (Self::ExecutiveSlate, SemanticRole::Service) => RoleToken {
                fill: 0x1e3a5f,
                stroke: 0x0f2540,
                font: TextFont::Sans,
                radius: Some(6),
                stroke_width: None,
            },
            (Self::ExecutiveSlate, SemanticRole::Store) => RoleToken {
                fill: 0x115e59,
                stroke: 0x0b3f3c,
                font: TextFont::Sans,
                radius: Some(6),
                stroke_width: None,
            },
            (Self::ExecutiveSlate, SemanticRole::External) => RoleToken {
                fill: 0x475569,
                stroke: 0x1e293b,
                font: TextFont::Sans,
                radius: Some(6),
                stroke_width: None,
            },
            (Self::ExecutiveSlate, SemanticRole::Decision) => RoleToken {
                fill: 0xd97706,
                stroke: 0x92400e,
                font: TextFont::Sans,
                radius: Some(4),
                stroke_width: None,
            },
            (Self::ExecutiveSlate, SemanticRole::Queue) => RoleToken {
                fill: 0x334155,
                stroke: 0x0f172a,
                font: TextFont::Mono,
                radius: Some(10),
                stroke_width: None,
            },
            (Self::ExecutiveSlate, SemanticRole::Risk) => RoleToken {
                fill: 0x9f1239,
                stroke: 0x6b0d28,
                font: TextFont::Sans,
                radius: Some(6),
                stroke_width: None,
            },
            (Self::ExecutiveSlate, SemanticRole::Boundary) => RoleToken {
                fill: 0xcbd5e1,
                stroke: 0x475569,
                font: TextFont::Sans,
                radius: Some(6),
                stroke_width: None,
            },
            (Self::CloudNeon, SemanticRole::Service) => RoleToken {
                fill: 0x1d4ed8,
                stroke: 0x60a5fa,
                font: TextFont::Mono,
                radius: Some(10),
                stroke_width: None,
            },
            (Self::CloudNeon, SemanticRole::Store) => RoleToken {
                fill: 0x047857,
                stroke: 0x34d399,
                font: TextFont::Mono,
                radius: Some(10),
                stroke_width: None,
            },
            (Self::CloudNeon, SemanticRole::External) => RoleToken {
                fill: 0x6d28d9,
                stroke: 0xc4b5fd,
                font: TextFont::Mono,
                radius: Some(10),
                stroke_width: None,
            },
            (Self::CloudNeon, SemanticRole::Decision) => RoleToken {
                fill: 0xb45309,
                stroke: 0xfbbf24,
                font: TextFont::Mono,
                radius: Some(4),
                stroke_width: None,
            },
            (Self::CloudNeon, SemanticRole::Queue) => RoleToken {
                fill: 0x0e7490,
                stroke: 0x22d3ee,
                font: TextFont::Mono,
                radius: Some(12),
                stroke_width: None,
            },
            (Self::CloudNeon, SemanticRole::Risk) => RoleToken {
                fill: 0xbe123c,
                stroke: 0xfb7185,
                font: TextFont::Mono,
                radius: Some(8),
                stroke_width: None,
            },
            (Self::CloudNeon, SemanticRole::Boundary) => RoleToken {
                fill: 0x312e81,
                stroke: 0x818cf8,
                font: TextFont::Mono,
                radius: Some(10),
                stroke_width: None,
            },
            (Self::HighContrast, SemanticRole::Service) => RoleToken {
                fill: 0xffffff,
                stroke: 0x000000,
                font: TextFont::Sans,
                radius: Some(4),
                stroke_width: Some(3),
            },
            (Self::HighContrast, SemanticRole::Store) => RoleToken {
                fill: 0xe0f2fe,
                stroke: 0x000000,
                font: TextFont::Sans,
                radius: Some(4),
                stroke_width: Some(3),
            },
            (Self::HighContrast, SemanticRole::External) => RoleToken {
                fill: 0xf3e8ff,
                stroke: 0x000000,
                font: TextFont::Sans,
                radius: Some(4),
                stroke_width: Some(3),
            },
            (Self::HighContrast, SemanticRole::Decision) => RoleToken {
                fill: 0xfef08a,
                stroke: 0x000000,
                font: TextFont::Sans,
                radius: Some(0),
                stroke_width: Some(3),
            },
            (Self::HighContrast, SemanticRole::Queue) => RoleToken {
                fill: 0xdcfce7,
                stroke: 0x000000,
                font: TextFont::Sans,
                radius: Some(12),
                stroke_width: Some(3),
            },
            (Self::HighContrast, SemanticRole::Risk) => RoleToken {
                fill: 0xfecdd3,
                stroke: 0x991b1b,
                font: TextFont::Sans,
                radius: Some(4),
                stroke_width: Some(3),
            },
            (Self::HighContrast, SemanticRole::Boundary) => RoleToken {
                fill: 0xf8fafc,
                stroke: 0x000000,
                font: TextFont::Sans,
                radius: Some(4),
                stroke_width: Some(3),
            },
            (Self::PrintMono, SemanticRole::Service) => RoleToken {
                fill: 0xf8fafc,
                stroke: 0x1e293b,
                font: TextFont::Mono,
                radius: Some(2),
                stroke_width: None,
            },
            (Self::PrintMono, SemanticRole::Store) => RoleToken {
                fill: 0xe2e8f0,
                stroke: 0x0f172a,
                font: TextFont::Mono,
                radius: Some(2),
                stroke_width: None,
            },
            (Self::PrintMono, SemanticRole::External) => RoleToken {
                fill: 0xcbd5e1,
                stroke: 0x0f172a,
                font: TextFont::Mono,
                radius: Some(2),
                stroke_width: None,
            },
            (Self::PrintMono, SemanticRole::Decision) => RoleToken {
                fill: 0xf1f5f9,
                stroke: 0x0f172a,
                font: TextFont::Mono,
                radius: Some(0),
                stroke_width: None,
            },
            (Self::PrintMono, SemanticRole::Queue) => RoleToken {
                fill: 0xdce3ec,
                stroke: 0x1e293b,
                font: TextFont::Mono,
                radius: Some(8),
                stroke_width: None,
            },
            (Self::PrintMono, SemanticRole::Risk) => RoleToken {
                fill: 0x1e293b,
                stroke: 0x020617,
                font: TextFont::Mono,
                radius: Some(2),
                stroke_width: None,
            },
            (Self::PrintMono, SemanticRole::Boundary) => RoleToken {
                fill: 0xf1f5f9,
                stroke: 0x334155,
                font: TextFont::Mono,
                radius: Some(2),
                stroke_width: None,
            },
        }
    }
}

fn is_default_preset(preset: &DesignSystemPreset) -> bool {
    preset.is_default()
}

/// Reusable design system configuration applied to semantic diagram roles.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesignSystem {
    #[serde(default, skip_serializing_if = "is_default_preset")]
    pub preset: DesignSystemPreset,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub overrides: std::collections::BTreeMap<SemanticRole, RoleToken>,
}

impl DesignSystem {
    pub fn is_default(&self) -> bool {
        self.preset.is_default() && self.name.trim().is_empty() && self.overrides.is_empty()
    }

    pub fn display_name(&self) -> &str {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            self.preset.label()
        } else {
            trimmed
        }
    }

    pub fn from_preset(preset: DesignSystemPreset) -> Self {
        Self {
            preset,
            name: String::new(),
            overrides: std::collections::BTreeMap::new(),
        }
    }

    pub fn is_valid(&self) -> bool {
        self.name.chars().count() <= MAX_DESIGN_SYSTEM_NAME_LEN
            && !self.name.chars().any(char::is_control)
            && self.overrides.values().all(|token| token.is_valid())
    }

    pub fn token(&self, role: SemanticRole) -> RoleToken {
        self.overrides
            .get(&role)
            .copied()
            .unwrap_or_else(|| self.preset.token(role))
    }

    pub fn resolved_tokens(&self) -> std::collections::BTreeMap<SemanticRole, RoleToken> {
        SemanticRole::ALL
            .into_iter()
            .map(|role| (role, self.token(role)))
            .collect()
    }

    pub fn resolve_node_token(
        &self,
        explicit_role: Option<SemanticRole>,
        kind: &str,
    ) -> Option<(SemanticRole, RoleToken)> {
        if let Some(role) = explicit_role {
            Some((role, self.token(role)))
        } else if !self.is_default() {
            SemanticRole::inferred_from_kind(kind).map(|role| (role, self.token(role)))
        } else {
            None
        }
    }

    pub fn set_role_token(&mut self, role: SemanticRole, token: RoleToken) {
        if token == self.preset.token(role) {
            self.overrides.remove(&role);
        } else {
            self.overrides.insert(role, token);
        }
    }

    pub fn to_json(&self) -> Result<String, String> {
        if !self.is_valid() {
            return Err("design system is invalid".to_string());
        }
        serde_json::to_string_pretty(self).map_err(|err| err.to_string())
    }

    pub fn from_json(raw: &str) -> Result<Self, String> {
        if raw.len() > MAX_DESIGN_SYSTEM_JSON_BYTES {
            return Err("design system JSON exceeds maximum size".to_string());
        }
        let mut system: Self = serde_json::from_str(raw).map_err(|err| err.to_string())?;
        system.name = system.name.trim().to_string();
        let preset = system.preset;
        system
            .overrides
            .retain(|role, token| *token != preset.token(*role));
        if !system.is_valid() {
            return Err("design system is invalid".to_string());
        }
        Ok(system)
    }
}

/// Relative label size preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    Small,
    #[default]
    Medium,
    Large,
    XLarge,
}

impl TextSize {
    pub fn is_medium(&self) -> bool {
        matches!(self, Self::Medium)
    }

    pub fn scale(self) -> f32 {
        match self {
            Self::Small => 0.85,
            Self::Medium => 1.0,
            Self::Large => 1.25,
            Self::XLarge => 1.55,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Small => "S",
            Self::Medium => "M",
            Self::Large => "L",
            Self::XLarge => "XL",
        }
    }
}

/// Horizontal text alignment within a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

impl TextAlign {
    pub fn is_center(&self) -> bool {
        matches!(self, Self::Center)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Center => "Center",
            Self::Right => "Right",
        }
    }
}

/// Typography overrides applied to a node's label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextStyle {
    #[serde(default, skip_serializing_if = "TextFont::is_auto")]
    pub font: TextFont,
    #[serde(default, skip_serializing_if = "TextSize::is_medium")]
    pub size: TextSize,
    #[serde(default, skip_serializing_if = "TextAlign::is_center")]
    pub align: TextAlign,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
}

impl TextStyle {
    pub fn is_default(&self) -> bool {
        self.font.is_auto()
            && self.size.is_medium()
            && self.align.is_center()
            && !self.bold
            && !self.italic
    }
}

/// A node in the flow graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowNode {
    pub id: NodeId,
    pub position: FlowPoint,
    pub node_type: Option<SharedString>,
    pub label: SharedString,
    pub handles: Vec<HandleDef>,
    pub selected: bool,
    pub dragging: bool,
    pub draggable: bool,
    pub selectable: bool,
    pub connectable: bool,
    pub deletable: bool,
    pub resizable: bool,
    pub hidden: bool,
    pub z_index: i32,
    /// Optional parent node ID (e.g. a Subflow group container). Dragging the
    /// parent moves all of its descendants together.
    pub parent_id: Option<NodeId>,
    /// Optional geometric shape primitive (Rectangle, RoundedRect, Ellipse, Diamond, Text).
    pub shape: Option<NodeShape>,
    /// Path samples in the node's unit square, independent of its position and size.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stroke_points: Vec<FlowPoint>,
    /// Per-point ink pressure samples parallel to `stroke_points`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stroke_pressures: Vec<f32>,
    /// Optional fill color (0xRRGGBB) for shape/whiteboard nodes.
    pub fill_color: Option<u32>,
    /// Optional stroke/border color (0xRRGGBB) for shape/whiteboard nodes.
    pub stroke_color: Option<u32>,
    #[serde(default, skip_serializing_if = "ShapeStyle::is_default")]
    pub shape_style: ShapeStyle,
    /// Render this node with hand-drawn rough sketch strokes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub sketch: bool,
    /// Appearance used by accent card renderers, in logical screen pixels.
    #[serde(default, skip_serializing_if = "crate::CardStyle::is_default")]
    pub card_style: crate::CardStyle,
    /// Padding, title, background, and optional reflow behavior for a boundary frame.
    #[serde(default, skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    /// Whether this boundary container is collapsed to a compact proxy card.
    #[serde(default, skip_serializing_if = "is_false")]
    pub collapsed: bool,
    /// Whether the user explicitly hid this layer independently of boundary collapse.
    #[serde(default, skip_serializing_if = "is_false")]
    pub user_hidden: bool,
    /// Whether this layer is locked against dragging, resizing, editing, and deletion.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// Whether this node stays fixed in place during layout runs while remaining manually editable.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
    /// Size of the boundary before it was collapsed, restored on expansion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expanded_size: Option<(f32, f32)>,
    /// Optional target page ID for multi-page drill-down navigation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_page: Option<SharedString>,
    /// Typography overrides for the node label.
    #[serde(default, skip_serializing_if = "TextStyle::is_default")]
    pub text_style: TextStyle,
    /// Optional semantic role used by the document design system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_role: Option<SemanticRole>,
    /// Optional reusable component this node is an instance of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_id: Option<SharedString>,
    /// Per-field flags recording which fields this instance overrides from its component master.
    #[serde(default, skip_serializing_if = "component_overrides_is_empty")]
    pub component_overrides: ComponentOverrides,
    /// Explicit width override (e.g. from Node Resizer).
    pub width: Option<f32>,
    /// Explicit height override (e.g. from Node Resizer).
    pub height: Option<f32>,
    /// Minimum width constraint for Node Resizer.
    pub min_width: Option<f32>,
    /// Minimum height constraint for Node Resizer.
    pub min_height: Option<f32>,
    /// Maximum width constraint for Node Resizer.
    pub max_width: Option<f32>,
    /// Maximum height constraint for Node Resizer.
    pub max_height: Option<f32>,
    /// When true, Node Resizer preserves the node's initial aspect ratio.
    pub keep_aspect_ratio: bool,
    /// Optional top header grip height (in flow pixels) that restricts dragging
    /// to the top strip of the node (React Flow `dragHandle`).
    pub drag_handle_height: Option<f32>,
    #[serde(skip)]
    pub measured_width: Option<Pixels>,
    #[serde(skip)]
    pub measured_height: Option<Pixels>,
}

impl FlowNode {
    /// Node wrapper size in world coordinates, independent of viewport zoom.
    pub fn dimensions(&self) -> (f32, f32) {
        self.dimensions_or(160.0, 56.0)
    }

    pub fn dimensions_or(&self, default_w: f32, default_h: f32) -> (f32, f32) {
        (
            self.width
                .or_else(|| self.measured_width.map(|value| value.as_f32()))
                .unwrap_or(default_w),
            self.height
                .or_else(|| self.measured_height.map(|value| value.as_f32()))
                .unwrap_or(default_h),
        )
    }

    pub(crate) fn intersects(&self, other: &Self) -> bool {
        let (width, height) = self.dimensions();
        let (other_width, other_height) = other.dimensions();
        self.position.x < other.position.x + other_width
            && self.position.x + width > other.position.x
            && self.position.y < other.position.y + other_height
            && self.position.y + height > other.position.y
    }

    /// Resolve a world-space size delta with the same limits, grid and aspect
    /// ratio rules used by interactive resize handles.
    pub fn resized_dimensions(
        &self,
        origin: (f32, f32),
        delta: (f32, f32),
        grid: Option<(f32, f32)>,
        proportional: bool,
    ) -> Option<(f32, f32)> {
        let min_w = self.min_width.unwrap_or(60.0).max(0.0);
        let min_h = self.min_height.unwrap_or(32.0).max(0.0);
        let max_w = self.max_width.unwrap_or(f32::INFINITY);
        let max_h = self.max_height.unwrap_or(f32::INFINITY);
        if min_w > max_w || min_h > max_h {
            return None;
        }
        let snap = |value: f32, spacing: f32| {
            if spacing.is_finite() && spacing > 0.0 {
                (value / spacing).round() * spacing
            } else {
                value
            }
        };
        if (self.keep_aspect_ratio || proportional) && origin.0 > 0.0 && origin.1 > 0.0 {
            let ratio = origin.1 / origin.0;
            let min_w = min_w.max(min_h / ratio);
            let max_w = max_w.min(max_h / ratio);
            if min_w > max_w {
                return None;
            }
            let width = if delta.0.abs() >= (delta.1 / ratio).abs() {
                origin.0 + delta.0
            } else {
                (origin.1 + delta.1) / ratio
            };
            let width = grid
                .map_or(width, |(gx, _)| snap(width, gx))
                .clamp(min_w, max_w);
            return Some((width, width * ratio));
        }
        let width = origin.0 + delta.0;
        let height = origin.1 + delta.1;
        let (width, height) = grid.map_or((width, height), |(gx, gy)| {
            (snap(width, gx), snap(height, gy))
        });
        Some((width.clamp(min_w, max_w), height.clamp(min_h, max_h)))
    }

    pub fn new(id: impl Into<SharedString>, x: f32, y: f32) -> Self {
        Self {
            id: id.into(),
            position: FlowPoint::new(x, y),
            node_type: None,
            label: SharedString::default(),
            handles: Vec::new(),
            selected: false,
            dragging: false,
            draggable: true,
            selectable: true,
            connectable: true,
            deletable: true,
            resizable: false,
            hidden: false,
            z_index: 0,
            parent_id: None,
            shape: None,
            stroke_points: Vec::new(),
            stroke_pressures: Vec::new(),
            fill_color: None,
            stroke_color: None,
            shape_style: ShapeStyle::default(),
            sketch: false,
            card_style: Default::default(),
            frame_style: FrameStyle::default(),
            collapsed: false,
            user_hidden: false,
            locked: false,
            pinned: false,
            expanded_size: None,
            link_page: None,
            text_style: TextStyle::default(),
            semantic_role: None,
            component_id: None,
            component_overrides: ComponentOverrides::default(),
            width: None,
            height: None,
            min_width: None,
            min_height: None,
            max_width: None,
            max_height: None,
            keep_aspect_ratio: false,
            drag_handle_height: None,
            measured_width: None,
            measured_height: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    pub fn card_style(mut self, style: crate::CardStyle) -> Self {
        self.card_style = style;
        self
    }

    pub fn frame_style(mut self, style: FrameStyle) -> Self {
        self.frame_style = style;
        self
    }

    pub fn node_type(mut self, node_type: impl Into<SharedString>) -> Self {
        self.node_type = Some(node_type.into());
        self
    }

    pub fn handles(mut self, handles: Vec<HandleDef>) -> Self {
        self.handles = handles;
        self
    }

    /// Set initial estimated size (width, height in pixels).
    /// Used for edge positioning before the node is rendered and measured.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.measured_width = Some(gpui::px(width));
        self.measured_height = Some(gpui::px(height));
        self
    }

    pub fn z_index(mut self, z: i32) -> Self {
        self.z_index = z;
        self
    }

    pub fn user_hidden(mut self, hidden: bool) -> Self {
        self.user_hidden = hidden;
        self
    }

    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    pub fn link_page(mut self, page_id: impl Into<SharedString>) -> Self {
        self.link_page = Some(page_id.into());
        self
    }

    pub fn text_style(mut self, style: TextStyle) -> Self {
        self.text_style = style;
        self
    }

    pub fn semantic_role(mut self, role: SemanticRole) -> Self {
        self.semantic_role = Some(role);
        self
    }

    pub fn component_id(mut self, id: impl Into<SharedString>) -> Self {
        self.component_id = Some(id.into());
        self
    }

    pub fn component_overrides(mut self, overrides: ComponentOverrides) -> Self {
        self.component_overrides = overrides;
        self
    }

    /// Whether this node can seed or update a reusable component master.
    pub fn can_be_component(&self) -> bool {
        !self.locked && !self.hidden && !self.user_hidden && self.stroke_points.is_empty()
    }

    pub fn parent(mut self, parent_id: impl Into<SharedString>) -> Self {
        self.parent_id = Some(parent_id.into());
        self
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    pub fn shape(mut self, shape: NodeShape) -> Self {
        self.shape = Some(shape);
        self
    }

    pub fn fill_color(mut self, color: u32) -> Self {
        self.fill_color = Some(color);
        self
    }

    pub fn stroke_color(mut self, color: u32) -> Self {
        self.stroke_color = Some(color);
        self
    }

    pub fn sketch(mut self, sketch: bool) -> Self {
        self.sketch = sketch;
        self
    }

    pub fn min_size(mut self, min_w: f32, min_h: f32) -> Self {
        self.min_width = Some(min_w);
        self.min_height = Some(min_h);
        self
    }

    pub fn max_size(mut self, max_w: f32, max_h: f32) -> Self {
        self.max_width = Some(max_w);
        self.max_height = Some(max_h);
        self
    }

    pub fn keep_aspect_ratio(mut self, keep: bool) -> Self {
        self.keep_aspect_ratio = keep;
        self
    }

    pub fn drag_handle_height(mut self, height: f32) -> Self {
        self.drag_handle_height = Some(height);
        self
    }

    /// Returns `true` if a pointer press at `local_y` pixels from the top of
    /// this node is allowed to initiate dragging.
    pub fn can_start_drag_at(&self, local_y: f32) -> bool {
        !self.locked
            && self.draggable
            && (self.collapsed
                || self
                    .drag_handle_height
                    .is_none_or(|h| local_y >= 0.0 && local_y <= h))
    }
}

/// Flags recording which fields an instance overrides from its component master.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ComponentOverrides {
    #[serde(default, skip_serializing_if = "is_false")]
    pub label: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub fill: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub stroke: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub style: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub text: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub frame: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub size: bool,
}

fn component_overrides_is_empty(overrides: &ComponentOverrides) -> bool {
    overrides.is_empty()
}

impl ComponentOverrides {
    pub fn is_empty(self) -> bool {
        !self.label
            && !self.fill
            && !self.stroke
            && !self.style
            && !self.text
            && !self.frame
            && !self.size
    }

    pub fn count(self) -> usize {
        usize::from(self.label)
            + usize::from(self.fill)
            + usize::from(self.stroke)
            + usize::from(self.style)
            + usize::from(self.text)
            + usize::from(self.frame)
            + usize::from(self.size)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Reusable master definition captured from a node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentDef {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_type: Option<SharedString>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<NodeShape>,
    #[serde(default)]
    pub label: SharedString,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_color: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_color: Option<u32>,
    #[serde(default, skip_serializing_if = "ShapeStyle::is_default")]
    pub shape_style: ShapeStyle,
    #[serde(default, skip_serializing_if = "TextStyle::is_default")]
    pub text_style: TextStyle,
    #[serde(default, skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_role: Option<SemanticRole>,
    pub width: f32,
    pub height: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handles: Vec<HandleDef>,
}

impl ComponentDef {
    pub fn is_valid(&self) -> bool {
        if !is_valid_component_id(&self.id) || !is_valid_component_name(&self.name) {
            return false;
        }
        if !self.width.is_finite()
            || !(32.0..=4096.0).contains(&self.width)
            || !self.height.is_finite()
            || !(24.0..=4096.0).contains(&self.height)
        {
            return false;
        }
        if !self.frame_style.is_valid() {
            return false;
        }
        if self.handles.len() > MAX_NODE_HANDLES {
            return false;
        }
        let mut seen: HashSet<(HandleType, SharedString)> = HashSet::new();
        for handle in &self.handles {
            let Some(id) = handle.id.as_ref() else {
                continue;
            };
            if !is_valid_handle_id(id) || !seen.insert((handle.handle_type, id.clone())) {
                return false;
            }
        }
        true
    }

    pub fn from_node(id: String, name: String, node: &FlowNode) -> Self {
        let (width, height) = node.dimensions();
        Self {
            id,
            name,
            node_type: node.node_type.clone(),
            shape: node.shape,
            label: node.label.clone(),
            fill_color: node.fill_color,
            stroke_color: node.stroke_color,
            shape_style: node.shape_style,
            text_style: node.text_style,
            frame_style: node.frame_style,
            semantic_role: node.semantic_role,
            width,
            height,
            handles: node.handles.clone(),
        }
    }

    pub fn compute_overrides(&self, node: &FlowNode) -> ComponentOverrides {
        let (width, height) = node.dimensions();
        ComponentOverrides {
            label: node.label != self.label,
            fill: node.fill_color != self.fill_color,
            stroke: node.stroke_color != self.stroke_color,
            style: node.shape_style != self.shape_style,
            text: node.text_style != self.text_style,
            frame: node.frame_style != self.frame_style,
            size: (width - self.width).abs() > 0.5 || (height - self.height).abs() > 0.5,
        }
    }

    pub fn apply_to_node(&self, node: &mut FlowNode, overrides: ComponentOverrides) {
        if !overrides.label {
            node.label = self.label.clone();
        }
        if !overrides.fill {
            node.fill_color = self.fill_color;
        }
        if !overrides.stroke {
            node.stroke_color = self.stroke_color;
        }
        if !overrides.style {
            node.shape_style = self.shape_style;
        }
        if !overrides.text {
            node.text_style = self.text_style;
        }
        if !overrides.frame {
            node.frame_style = self.frame_style;
        }
        node.semantic_role = self.semantic_role;
        if !overrides.size {
            node.width = Some(self.width);
            node.height = Some(self.height);
            node.measured_width = None;
            node.measured_height = None;
        }
    }
}

/// Layer stacking-order action within a node's rendering plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerOrder {
    Front,
    Forward,
    Backward,
    Back,
}

/// Endpoint marker style for an edge (matching React Flow's MarkerType plus Diamond).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MarkerType {
    None,
    #[default]
    ArrowClosed,
    ArrowOpen,
    Diamond,
}

/// Maximum number of additional labels allowed on one connector.
pub const MAX_EDGE_EXTRA_LABELS: usize = 5;

fn is_zero_offset(v: &f32) -> bool {
    *v == 0.0
}

fn default_label_t() -> f32 {
    0.5
}

/// Optional persisted placement for a connector label along its route.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeLabelPlacement {
    pub t: f32,
    #[serde(default, skip_serializing_if = "is_zero_offset")]
    pub offset_x: f32,
    #[serde(default, skip_serializing_if = "is_zero_offset")]
    pub offset_y: f32,
}

impl Default for EdgeLabelPlacement {
    fn default() -> Self {
        Self {
            t: 0.5,
            offset_x: 0.0,
            offset_y: 0.0,
        }
    }
}

impl EdgeLabelPlacement {
    pub fn is_valid(&self) -> bool {
        self.t.is_finite()
            && (0.0..=1.0).contains(&self.t)
            && self.offset_x.is_finite()
            && self.offset_y.is_finite()
            && self.offset_x.abs() <= 400.0
            && self.offset_y.abs() <= 400.0
    }
}

/// Additional positioned label on a connector (e.g. cardinality, protocol, role).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeLabel {
    pub id: SharedString,
    pub text: SharedString,
    #[serde(default = "default_label_t")]
    pub t: f32,
    #[serde(default, skip_serializing_if = "is_zero_offset")]
    pub offset_x: f32,
    #[serde(default, skip_serializing_if = "is_zero_offset")]
    pub offset_y: f32,
}

impl EdgeLabel {
    pub fn new(id: impl Into<SharedString>, text: impl Into<SharedString>, t: f32) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            t,
            offset_x: 0.0,
            offset_y: 0.0,
        }
    }

    pub fn is_valid(&self) -> bool {
        !self.id.is_empty()
            && EdgeLabelPlacement {
                t: self.t,
                offset_x: self.offset_x,
                offset_y: self.offset_y,
            }
            .is_valid()
    }
}

/// An edge connecting two nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowEdge {
    pub id: EdgeId,
    pub source: NodeId,
    pub target: NodeId,
    pub source_handle: Option<SharedString>,
    pub target_handle: Option<SharedString>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_cardinality: Option<SharedString>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_cardinality: Option<SharedString>,
    pub edge_type: EdgeType,
    pub selected: bool,
    pub selectable: bool,
    pub deletable: bool,
    pub hidden: bool,
    pub animated: bool,
    /// Whether to render a glowing animated pulse particle traveling along the edge path.
    pub particle: bool,
    /// Whether the edge renders as a static dashed line.
    pub dashed: bool,
    /// Render this edge with hand-drawn rough double sketch strokes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub sketch: bool,
    /// When true, attaches dynamically to the closest perimeter point of the source
    /// and target nodes (React Flow Floating Edges).
    pub floating: bool,
    /// Optional label displayed at the edge midpoint.
    pub label: Option<SharedString>,
    /// Optional persisted placement for the primary label along the route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_placement: Option<EdgeLabelPlacement>,
    /// Additional positioned labels on this connector.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_labels: Vec<EdgeLabel>,
    /// Custom edge color as 0xRRGGBB. If None, uses the default.
    pub color: Option<u32>,
    /// Custom stroke width. If None, uses default (2.0).
    pub stroke_width: Option<f32>,
    /// Optional marker rendered at the source endpoint (default: None).
    pub marker_start: MarkerType,
    /// Marker rendered at the target endpoint (default: ArrowClosed).
    pub marker_end: MarkerType,
    /// Optional editable intermediate bend waypoints in flow coordinates.
    pub waypoints: Vec<FlowPoint>,
    /// When true, renders as a subtle dashed preview edge and can be cleared via `clear_temporary_edges`.
    pub temporary: bool,
}

impl FlowEdge {
    pub fn new(
        id: impl Into<SharedString>,
        source: impl Into<SharedString>,
        target: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            source: source.into(),
            target: target.into(),
            source_handle: None,
            target_handle: None,
            source_cardinality: None,
            target_cardinality: None,
            edge_type: EdgeType::default(),
            selected: false,
            selectable: true,
            deletable: true,
            hidden: false,
            animated: false,
            particle: false,
            dashed: false,
            sketch: false,
            floating: false,
            label: None,
            label_placement: None,
            extra_labels: Vec::new(),
            color: None,
            stroke_width: None,
            marker_start: MarkerType::None,
            marker_end: MarkerType::ArrowClosed,
            waypoints: Vec::new(),
            temporary: false,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn label_placement(mut self, placement: EdgeLabelPlacement) -> Self {
        self.label_placement = Some(placement);
        self
    }

    pub fn extra_labels(mut self, labels: Vec<EdgeLabel>) -> Self {
        self.extra_labels = labels;
        self
    }

    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }

    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = Some(width);
        self
    }

    pub fn source_handle(mut self, handle: impl Into<SharedString>) -> Self {
        self.source_handle = Some(handle.into());
        self
    }

    pub fn target_handle(mut self, handle: impl Into<SharedString>) -> Self {
        self.target_handle = Some(handle.into());
        self
    }

    pub fn source_cardinality(mut self, value: impl Into<SharedString>) -> Self {
        self.source_cardinality = Some(value.into());
        self
    }

    pub fn target_cardinality(mut self, value: impl Into<SharedString>) -> Self {
        self.target_cardinality = Some(value.into());
        self
    }

    pub fn edge_type(mut self, edge_type: EdgeType) -> Self {
        self.edge_type = edge_type;
        self
    }

    pub fn animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    pub fn particle(mut self, particle: bool) -> Self {
        self.particle = particle;
        self
    }

    pub fn dashed(mut self, dashed: bool) -> Self {
        self.dashed = dashed;
        self
    }

    pub fn sketch(mut self, sketch: bool) -> Self {
        self.sketch = sketch;
        self
    }

    pub fn floating(mut self, floating: bool) -> Self {
        self.floating = floating;
        self
    }

    pub fn marker_start(mut self, marker: MarkerType) -> Self {
        self.marker_start = marker;
        self
    }

    pub fn marker_end(mut self, marker: MarkerType) -> Self {
        self.marker_end = marker;
        self
    }

    pub fn waypoints(mut self, waypoints: Vec<FlowPoint>) -> Self {
        self.waypoints = waypoints;
        self
    }

    pub fn temporary(mut self, temporary: bool) -> Self {
        self.temporary = temporary;
        self
    }
}

/// Active drag state for an editable edge bend waypoint.
#[derive(Debug, Clone)]
pub struct WaypointDragState {
    pub edge_id: EdgeId,
    pub index: usize,
}

/// Identifies one of the labels rendered on a connector.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EdgeLabelTarget {
    Primary,
    Extra(SharedString),
}

/// Active drag state for a positioned connector label.
#[derive(Debug, Clone)]
pub struct LabelDragState {
    pub edge_id: EdgeId,
    pub target: EdgeLabelTarget,
    pub grab_offset: FlowPoint,
}

/// Viewport state: pan offset and zoom level.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        }
    }
}

impl Viewport {
    /// Convert a point from flow coordinates to screen coordinates.
    pub fn flow_to_screen(&self, point: FlowPoint) -> (f32, f32) {
        (point.x * self.zoom + self.x, point.y * self.zoom + self.y)
    }

    /// Convert a point from screen coordinates to flow coordinates.
    pub fn screen_to_flow(&self, screen_x: f32, screen_y: f32) -> FlowPoint {
        FlowPoint::new(
            (screen_x - self.x) / self.zoom,
            (screen_y - self.y) / self.zoom,
        )
    }
}

/// Below this zoom the canvas shows only the system-level overview.
pub const SEMANTIC_SYSTEM_MAX_ZOOM: f32 = 0.55;
/// Below this zoom the canvas hides implementation detail but keeps services.
pub const SEMANTIC_SERVICE_MAX_ZOOM: f32 = 0.90;

/// Resolved semantic detail tier for the current camera zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DetailLevel {
    System,
    Service,
    #[default]
    Detail,
}

impl DetailLevel {
    pub fn from_zoom(zoom: f32) -> Self {
        if !zoom.is_finite() {
            Self::Detail
        } else if zoom < SEMANTIC_SYSTEM_MAX_ZOOM {
            Self::System
        } else if zoom < SEMANTIC_SERVICE_MAX_ZOOM {
            Self::Service
        } else {
            Self::Detail
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Service => "Service",
            Self::Detail => "Detail",
        }
    }
}

/// User-selected semantic zoom mode. `Auto` follows the camera zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SemanticZoom {
    #[default]
    Auto,
    System,
    Service,
    Detail,
}

impl SemanticZoom {
    pub fn resolve(self, zoom: f32) -> DetailLevel {
        match self {
            Self::Auto => DetailLevel::from_zoom(zoom),
            Self::System => DetailLevel::System,
            Self::Service => DetailLevel::Service,
            Self::Detail => DetailLevel::Detail,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::System,
            Self::System => Self::Service,
            Self::Service => Self::Detail,
            Self::Detail => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::System => "System",
            Self::Service => "Service",
            Self::Detail => "Detail",
        }
    }

    pub fn is_pinned(self) -> bool {
        !matches!(self, Self::Auto)
    }

    pub fn pill_label(self, zoom: f32) -> String {
        if self == Self::Auto {
            format!("Auto · {}", self.resolve(zoom).label())
        } else {
            self.label().to_string()
        }
    }
}

/// State tracked during a node drag operation.
#[derive(Debug, Clone)]
pub struct DragState {
    /// Screen coordinates where the drag started.
    pub origin_mouse: (f32, f32),
    /// Original flow-space positions of all dragged nodes.
    pub node_origins: Vec<(NodeId, FlowPoint)>,
}

/// State tracked during a node resize operation (Node Resizer).
#[derive(Debug, Clone)]
pub struct ResizeState {
    pub node_id: NodeId,
    pub origin_position: FlowPoint,
    /// Signed axes: -1 moves the leading edge, 0 leaves the axis idle, 1 moves the trailing edge.
    pub direction: (i8, i8),
    /// Canvas-local mouse position where resizing started.
    pub origin_mouse: (f32, f32),
    /// Original (width, height) in flow coordinates.
    pub origin_size: (f32, f32),
}

/// State tracked during a canvas pan drag.
#[derive(Debug, Clone, Copy)]
pub struct PanDragState {
    /// Screen coordinates where the drag started.
    pub start_mouse: (f32, f32),
    /// Viewport position at drag start.
    pub start_viewport: (f32, f32),
}

/// State tracked during a box/lasso selection.
#[derive(Debug, Clone, Copy)]
pub struct SelectionBox {
    /// Screen coordinates where the selection started.
    pub start: (f32, f32),
    /// Current screen coordinates of the selection end.
    pub current: (f32, f32),
}

/// State tracked while dragging a connection from a handle.
#[derive(Debug, Clone)]
pub struct ConnectionDraft {
    pub from_node: NodeId,
    pub from_handle: Option<SharedString>,
    pub from_type: HandleType,
    pub from_position: HandlePosition,
    /// Screen coordinates of the source handle center.
    pub from_point: (f32, f32),
    /// Current mouse screen coordinates (the dangling end).
    pub to_point: (f32, f32),
    /// If the cursor is near a valid target handle, snap to it.
    pub snap_target: Option<SnapTarget>,
    /// When reconnecting an existing edge, holds its ID so releasing updates it in place.
    pub reconnecting_edge: Option<EdgeId>,
}

/// Info passed to `FlowGraph::on_connect_end_on_pane` when a new connection drag
/// is released over empty canvas (React Flow's "Add Node on Edge Drop" pattern).
#[derive(Debug, Clone)]
pub struct ConnectionDrop {
    pub from_node: NodeId,
    pub from_handle: Option<SharedString>,
    pub from_type: HandleType,
    /// Release position converted into flow coordinates.
    pub flow_position: FlowPoint,
}

/// A handle that the connection draft is snapping to.
#[derive(Debug, Clone)]
pub struct SnapTarget {
    pub node_id: NodeId,
    pub handle_id: Option<SharedString>,
    pub handle_type: HandleType,
    pub position: HandlePosition,
    /// Screen coordinates of the snapped handle center.
    pub point: (f32, f32),
}

/// A completed connection between two handles.
#[derive(Debug, Clone)]
pub struct Connection {
    pub source: NodeId,
    pub target: NodeId,
    pub source_handle: Option<SharedString>,
    pub target_handle: Option<SharedString>,
}

/// Change events for nodes.
#[derive(Debug, Clone)]
pub enum NodeChange {
    Position {
        id: NodeId,
        position: FlowPoint,
        dragging: bool,
    },
    Dimensions {
        id: NodeId,
        width: Pixels,
        height: Pixels,
    },
    Select {
        id: NodeId,
        selected: bool,
    },
    Remove {
        id: NodeId,
    },
}

/// Change events for edges.
#[derive(Debug, Clone)]
pub enum EdgeChange {
    Select { id: EdgeId, selected: bool },
    Remove { id: EdgeId },
}

/// Active smart alignment helper lines shown while dragging a node.
#[derive(Debug, Clone, Copy, Default)]
pub struct HelperLines {
    /// Horizontal guide Y coordinate in flow space.
    pub horizontal: Option<f32>,
    /// Vertical guide X coordinate in flow space.
    pub vertical: Option<f32>,
    /// Equal-spacing brackets in flow coordinates, with measured world-unit gaps.
    pub spacing: [Option<SpacingGuide>; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct SpacingGuide {
    pub start: FlowPoint,
    pub end: FlowPoint,
    pub gap: f32,
}

/// Active right-click context menu state anchored at canvas-local screen coordinates.
#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub screen_pos: (f32, f32),
    /// Target node ID when right-clicking a node, or `None` for the canvas background.
    pub node_id: Option<NodeId>,
}

/// Currently keyboard-focused graph element (cycled via Tab / Shift+Tab).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusedElement {
    Node(NodeId),
    Edge(EdgeId),
}

/// Maximum number of named viewport bookmarks per document.
pub const MAX_BOOKMARKS: usize = 24;
/// Maximum length of a bookmark name, in characters.
pub const MAX_BOOKMARK_NAME: usize = 64;
/// Maximum number of collaborators tracked in ephemeral presence state.
pub const MAX_COLLABORATORS: usize = 32;
/// Default duration of animated camera transitions, in milliseconds.
pub const CAMERA_TRANSITION_MS: u64 = 240;

/// A named saved camera view within a document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewportBookmark {
    pub id: String,
    pub name: String,
    pub viewport: Viewport,
}

impl ViewportBookmark {
    pub fn is_valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 80
            && !self.name.trim().is_empty()
            && self.name.chars().count() <= MAX_BOOKMARK_NAME
            && !self.name.chars().any(char::is_control)
            && self.viewport.x.is_finite()
            && self.viewport.y.is_finite()
            && self.viewport.zoom.is_finite()
            && self.viewport.zoom > 0.0
    }
}

/// Ephemeral search highlight state rendered by the graph and minimap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchHighlight {
    pub active: bool,
    pub nodes: HashSet<NodeId>,
    pub edges: HashSet<EdgeId>,
    pub active_node: Option<NodeId>,
    pub active_edge: Option<EdgeId>,
}

impl SearchHighlight {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn clear(&mut self) {
        self.active = false;
        self.nodes.clear();
        self.edges.clear();
        self.active_node = None;
        self.active_edge = None;
    }

    pub fn matches_node(&self, id: &NodeId) -> bool {
        self.nodes.contains(id) || self.active_node.as_ref() == Some(id)
    }

    pub fn matches_edge(&self, id: &EdgeId) -> bool {
        self.edges.contains(id) || self.active_edge.as_ref() == Some(id)
    }

    pub fn is_active_node(&self, id: &NodeId) -> bool {
        self.active_node.as_ref() == Some(id)
    }

    pub fn is_active_edge(&self, id: &EdgeId) -> bool {
        self.active_edge.as_ref() == Some(id)
    }
}

/// Maximum number of presentation frames saved on a flow document.
pub const MAX_PRESENTATION_FRAMES: usize = 32;
/// Maximum accepted character length of a presentation frame title.
pub const MAX_PRESENTATION_TITLE_LEN: usize = 80;
/// Maximum accepted character length of a presentation frame notes.
pub const MAX_PRESENTATION_NOTES_LEN: usize = 280;
/// Maximum number of explicit reveal nodes on one presentation frame.
pub const MAX_PRESENTATION_REVEAL_NODES: usize = 128;
/// Maximum number of request journey edges on one presentation frame.
pub const MAX_PRESENTATION_JOURNEY_EDGES: usize = 64;
/// Duration of one request journey hop in seconds.
pub const PRESENTATION_HOP_DURATION_SECS: f32 = 1.15;
/// Pause at the end of a journey loop before restarting in seconds.
pub const PRESENTATION_LOOP_PAUSE_SECS: f32 = 0.35;

/// One saved slide of a flow presentation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresentationFrame {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<Viewport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_node: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reveal_nodes: Vec<NodeId>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub progressive: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub journey_edges: Vec<EdgeId>,
}

impl PresentationFrame {
    pub fn is_valid(&self) -> bool {
        if self.id.is_empty()
            || self.id.len() > 80
            || self.id.trim() != self.id
            || self.id.chars().any(char::is_control)
        {
            return false;
        }
        if self.title.is_empty()
            || self.title.trim() != self.title
            || self.title.chars().count() > MAX_PRESENTATION_TITLE_LEN
            || self.title.chars().any(char::is_control)
        {
            return false;
        }
        if self.notes.chars().count() > MAX_PRESENTATION_NOTES_LEN
            || self.notes.chars().any(|c| c != '\n' && c.is_control())
        {
            return false;
        }
        if let Some(viewport) = self.viewport
            && (!viewport.x.is_finite()
                || !viewport.y.is_finite()
                || !viewport.zoom.is_finite()
                || viewport.zoom <= 0.0)
        {
            return false;
        }
        if self
            .target_node
            .as_ref()
            .is_some_and(|id| id.trim().is_empty())
        {
            return false;
        }
        if self.reveal_nodes.len() > MAX_PRESENTATION_REVEAL_NODES {
            return false;
        }
        let mut nodes = HashSet::with_capacity(self.reveal_nodes.len());
        if self
            .reveal_nodes
            .iter()
            .any(|id| id.trim().is_empty() || !nodes.insert(id.as_str()))
        {
            return false;
        }
        if self.journey_edges.len() > MAX_PRESENTATION_JOURNEY_EDGES {
            return false;
        }
        let mut edges = HashSet::with_capacity(self.journey_edges.len());
        !self
            .journey_edges
            .iter()
            .any(|id| id.trim().is_empty() || !edges.insert(id.as_str()))
    }
}

/// Ephemeral presentation playback state rendered by the graph and minimap.
#[derive(Debug, Clone, PartialEq)]
pub struct PresentationPlayback {
    pub active: bool,
    pub frame_index: usize,
    pub revealed_nodes: HashSet<NodeId>,
    pub focus_nodes: HashSet<NodeId>,
    pub revealed_edges: HashSet<EdgeId>,
    pub journey_edges: Vec<EdgeId>,
    pub dim_unrevealed: bool,
    pub started_at: std::time::Instant,
    pub paused: bool,
}

impl Default for PresentationPlayback {
    fn default() -> Self {
        Self {
            active: false,
            frame_index: 0,
            revealed_nodes: HashSet::new(),
            focus_nodes: HashSet::new(),
            revealed_edges: HashSet::new(),
            journey_edges: Vec::new(),
            dim_unrevealed: false,
            started_at: std::time::Instant::now(),
            paused: false,
        }
    }
}

impl PresentationPlayback {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_node_revealed(&self, id: &str) -> bool {
        !self.active
            || !self.dim_unrevealed
            || self.revealed_nodes.iter().any(|node| node.as_str() == id)
    }

    pub fn is_node_focused(&self, id: &str) -> bool {
        self.active && self.focus_nodes.iter().any(|node| node.as_str() == id)
    }

    pub fn is_edge_revealed(&self, id: &str) -> bool {
        !self.active
            || !self.dim_unrevealed
            || self.revealed_edges.iter().any(|edge| edge.as_str() == id)
    }

    pub fn journey_step(&self, edge_id: &str) -> Option<usize> {
        self.journey_edges
            .iter()
            .position(|id| id.as_str() == edge_id)
    }

    pub fn active_journey_hop_at(&self, elapsed_secs: f32) -> Option<(usize, f32)> {
        if !self.active || self.journey_edges.is_empty() {
            return None;
        }
        let hop_count = self.journey_edges.len();
        let cycle =
            hop_count as f32 * PRESENTATION_HOP_DURATION_SECS + PRESENTATION_LOOP_PAUSE_SECS;
        let pos = elapsed_secs.rem_euclid(cycle);
        if pos >= hop_count as f32 * PRESENTATION_HOP_DURATION_SECS {
            return Some((hop_count - 1, 1.0));
        }
        let idx = ((pos / PRESENTATION_HOP_DURATION_SECS).floor() as usize).min(hop_count - 1);
        let t =
            (pos - idx as f32 * PRESENTATION_HOP_DURATION_SECS) / PRESENTATION_HOP_DURATION_SECS;
        Some((idx, t.clamp(0.0, 1.0)))
    }

    pub fn active_journey_hop(&self, now: std::time::Instant) -> Option<(usize, f32)> {
        self.active_journey_hop_at(now.saturating_duration_since(self.started_at).as_secs_f32())
    }
}

/// Ephemeral presence information for a remote collaborator.
///
/// Presence is intentionally not part of document history: it is live session
/// state that is replaced by the host rather than undoable graph edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollaboratorPresence {
    pub id: String,
    pub name: String,
    pub color: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<FlowPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selection: Vec<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<Viewport>,
}

impl CollaboratorPresence {
    pub fn is_valid(&self) -> bool {
        if self.id.is_empty() || self.id.len() > 80 || self.id.chars().any(char::is_control) {
            return false;
        }
        let name = self.name.trim();
        let name_len = name.chars().count();
        if !(1..=64).contains(&name_len) || name.chars().any(char::is_control) {
            return false;
        }
        if !self
            .cursor
            .is_none_or(|cursor| cursor.x.is_finite() && cursor.y.is_finite())
        {
            return false;
        }
        if !self.viewport.is_none_or(|viewport| {
            viewport.x.is_finite()
                && viewport.y.is_finite()
                && viewport.zoom.is_finite()
                && viewport.zoom > 0.0
        }) {
            return false;
        }
        true
    }

    /// Up to two uppercase initials derived from the trimmed display name.
    pub fn initials(&self) -> String {
        let trimmed = self.name.trim();
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        let mut initials = String::new();
        match words.as_slice() {
            [] => {}
            [word] => {
                for ch in word.chars().take(2) {
                    initials.extend(ch.to_uppercase());
                }
            }
            [first, second, ..] => {
                for word in [first, second] {
                    if let Some(ch) = word.chars().next() {
                        initials.extend(ch.to_uppercase());
                    }
                }
            }
        }
        initials.chars().take(2).collect()
    }
}

/// Active smooth viewport pan/zoom transition (cubic ease-out).
#[derive(Debug, Clone, Copy)]
pub struct ViewportTransition {
    pub from: Viewport,
    pub to: Viewport,
    pub started_at: std::time::Instant,
    pub duration_ms: u64,
}

/// Maximum number of saved version snapshots retained for a document.
pub const MAX_VERSION_SNAPSHOTS: usize = 40;
/// Maximum accepted byte length of a version snapshot identifier.
pub const MAX_SNAPSHOT_ID_LEN: usize = 64;
/// Maximum accepted character length of a version snapshot label.
pub const MAX_SNAPSHOT_LABEL_LEN: usize = 80;
/// Maximum number of nodes stored inside one version snapshot.
pub const MAX_SNAPSHOT_NODES: usize = 2000;
/// Maximum number of edges stored inside one version snapshot.
pub const MAX_SNAPSHOT_EDGES: usize = 5000;

/// Whether `id` is a bounded snapshot identifier using only ASCII
/// alphanumerics, hyphens, and underscores.
pub fn is_valid_snapshot_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_SNAPSHOT_ID_LEN
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Whether `label` is a trimmed, non-empty snapshot label without control characters.
pub fn is_valid_snapshot_label(label: &str) -> bool {
    !label.is_empty()
        && label == label.trim()
        && label.chars().count() <= MAX_SNAPSHOT_LABEL_LEN
        && !label.chars().any(char::is_control)
}

/// Why a version snapshot was captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnapshotTrigger {
    #[default]
    Checkpoint,
    Save,
    Auto,
}

impl SnapshotTrigger {
    pub fn label(self) -> &'static str {
        match self {
            Self::Checkpoint => "Checkpoint",
            Self::Save => "Saved",
            Self::Auto => "Auto",
        }
    }
}

/// How a connector routes between its endpoints.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectorRoute {
    #[default]
    Straight,
    Elbow,
    Curve,
}

impl ConnectorRoute {
    pub const ALL: [Self; 3] = [Self::Straight, Self::Elbow, Self::Curve];

    pub fn id(self) -> &'static str {
        match self {
            Self::Straight => "straight",
            Self::Elbow => "elbow",
            Self::Curve => "curve",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Straight => "Straight",
            Self::Elbow => "Elbow",
            Self::Curve => "Curve",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        if id.eq_ignore_ascii_case("straight") {
            Some(Self::Straight)
        } else if id.eq_ignore_ascii_case("elbow") {
            Some(Self::Elbow)
        } else if id.eq_ignore_ascii_case("curve") {
            Some(Self::Curve)
        } else {
            None
        }
    }

    pub fn to_edge_type(self) -> EdgeType {
        match self {
            Self::Straight => EdgeType::Straight,
            Self::Elbow => EdgeType::Step { offset: 18.0 },
            Self::Curve => EdgeType::SimpleBezier,
        }
    }
}

/// Scope that supplied the effective tool defaults for a tool.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DefaultsScope {
    #[default]
    Baseline,
    Workspace,
    Document,
}

impl DefaultsScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Baseline => "Default",
            Self::Workspace => "Workspace",
            Self::Document => "Doc",
        }
    }
}

/// Maximum accepted stroke or pencil width for tool defaults.
pub const MAX_TOOL_STROKE_WIDTH: u8 = 12;

/// Sparse per-shape tool overrides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShapeToolDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke_width: Option<u8>,
}

impl ShapeToolDefaults {
    pub fn is_empty(self) -> bool {
        self.fill.is_none() && self.stroke.is_none() && self.stroke_width.is_none()
    }

    pub fn is_empty_ref(&self) -> bool {
        self.is_empty()
    }

    pub fn is_valid(self) -> bool {
        self.fill.is_none_or(|c| c <= 0x00ff_ffff)
            && self.stroke.is_none_or(|c| c <= 0x00ff_ffff)
            && self
                .stroke_width
                .is_none_or(|w| (1..=MAX_TOOL_STROKE_WIDTH).contains(&w))
    }

    pub fn merge_over(base: Self, over: Self) -> Self {
        Self {
            fill: over.fill.or(base.fill),
            stroke: over.stroke.or(base.stroke),
            stroke_width: over.stroke_width.or(base.stroke_width),
        }
    }
}

/// Sparse per-connector tool overrides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConnectorToolDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<ConnectorRoute>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dashed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_marker: Option<MarkerType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_marker: Option<MarkerType>,
}

impl ConnectorToolDefaults {
    pub fn is_empty(self) -> bool {
        self.route.is_none()
            && self.dashed.is_none()
            && self.start_marker.is_none()
            && self.end_marker.is_none()
    }

    pub fn is_empty_ref(&self) -> bool {
        self.is_empty()
    }

    pub fn is_valid(self) -> bool {
        true
    }

    pub fn merge_over(base: Self, over: Self) -> Self {
        Self {
            route: over.route.or(base.route),
            dashed: over.dashed.or(base.dashed),
            start_marker: over.start_marker.or(base.start_marker),
            end_marker: over.end_marker.or(base.end_marker),
        }
    }
}

/// Sparse pencil tool overrides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PencilToolDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recognize: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taper: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smoothing: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gestures: Option<bool>,
}

impl PencilToolDefaults {
    pub fn is_empty(self) -> bool {
        self.color.is_none()
            && self.width.is_none()
            && self.recognize.is_none()
            && self.taper.is_none()
            && self.smoothing.is_none()
            && self.gestures.is_none()
    }

    pub fn is_empty_ref(&self) -> bool {
        self.is_empty()
    }

    pub fn is_valid(self) -> bool {
        self.color.is_none_or(|c| c <= 0x00ff_ffff)
            && self
                .width
                .is_none_or(|w| (1..=MAX_TOOL_STROKE_WIDTH).contains(&w))
    }

    pub fn merge_over(base: Self, over: Self) -> Self {
        Self {
            color: over.color.or(base.color),
            width: over.width.or(base.width),
            recognize: over.recognize.or(base.recognize),
            taper: over.taper.or(base.taper),
            smoothing: over.smoothing.or(base.smoothing),
            gestures: over.gestures.or(base.gestures),
        }
    }
}

/// Sparse eraser tool overrides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EraserToolDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub whole: Option<bool>,
}

impl EraserToolDefaults {
    pub fn is_empty(self) -> bool {
        self.whole.is_none()
    }

    pub fn is_empty_ref(&self) -> bool {
        self.is_empty()
    }

    pub fn is_valid(self) -> bool {
        true
    }

    pub fn merge_over(base: Self, over: Self) -> Self {
        Self {
            whole: over.whole.or(base.whole),
        }
    }
}

/// Sparse note tool overrides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NoteToolDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<TextFont>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<TextSize>,
}

impl NoteToolDefaults {
    pub fn is_empty(self) -> bool {
        self.font.is_none() && self.size.is_none()
    }

    pub fn is_empty_ref(&self) -> bool {
        self.is_empty()
    }

    pub fn is_valid(self) -> bool {
        true
    }

    pub fn merge_over(base: Self, over: Self) -> Self {
        Self {
            font: over.font.or(base.font),
            size: over.size.or(base.size),
        }
    }
}

/// Sparse persistent defaults for every drawing tool.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ToolDefaults {
    #[serde(skip_serializing_if = "ShapeToolDefaults::is_empty_ref")]
    pub rectangle: ShapeToolDefaults,
    #[serde(skip_serializing_if = "ShapeToolDefaults::is_empty_ref")]
    pub diamond: ShapeToolDefaults,
    #[serde(skip_serializing_if = "ShapeToolDefaults::is_empty_ref")]
    pub ellipse: ShapeToolDefaults,
    #[serde(skip_serializing_if = "ShapeToolDefaults::is_empty_ref")]
    pub triangle: ShapeToolDefaults,
    #[serde(skip_serializing_if = "ConnectorToolDefaults::is_empty_ref")]
    pub arrow: ConnectorToolDefaults,
    #[serde(skip_serializing_if = "ConnectorToolDefaults::is_empty_ref")]
    pub line: ConnectorToolDefaults,
    #[serde(skip_serializing_if = "PencilToolDefaults::is_empty_ref")]
    pub pencil: PencilToolDefaults,
    #[serde(skip_serializing_if = "EraserToolDefaults::is_empty_ref")]
    pub eraser: EraserToolDefaults,
    #[serde(skip_serializing_if = "NoteToolDefaults::is_empty_ref")]
    pub note: NoteToolDefaults,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sticky: Option<bool>,
}

impl ToolDefaults {
    pub fn is_empty(&self) -> bool {
        self.rectangle.is_empty()
            && self.diamond.is_empty()
            && self.ellipse.is_empty()
            && self.triangle.is_empty()
            && self.arrow.is_empty()
            && self.line.is_empty()
            && self.pencil.is_empty()
            && self.eraser.is_empty()
            && self.note.is_empty()
            && self.sticky.is_none()
    }

    pub fn is_valid(&self) -> bool {
        self.rectangle.is_valid()
            && self.diamond.is_valid()
            && self.ellipse.is_valid()
            && self.triangle.is_valid()
            && self.arrow.is_valid()
            && self.line.is_valid()
            && self.pencil.is_valid()
            && self.eraser.is_valid()
            && self.note.is_valid()
    }

    pub fn shape(&self, kind: &str) -> Option<&ShapeToolDefaults> {
        match kind {
            "rectangle" => Some(&self.rectangle),
            "diamond" => Some(&self.diamond),
            "ellipse" => Some(&self.ellipse),
            "triangle" => Some(&self.triangle),
            _ => None,
        }
    }

    pub fn shape_mut(&mut self, kind: &str) -> Option<&mut ShapeToolDefaults> {
        match kind {
            "rectangle" => Some(&mut self.rectangle),
            "diamond" => Some(&mut self.diamond),
            "ellipse" => Some(&mut self.ellipse),
            "triangle" => Some(&mut self.triangle),
            _ => None,
        }
    }

    pub fn connector(&self, kind: &str) -> Option<&ConnectorToolDefaults> {
        match kind {
            "arrow" => Some(&self.arrow),
            "line" => Some(&self.line),
            _ => None,
        }
    }

    pub fn connector_mut(&mut self, kind: &str) -> Option<&mut ConnectorToolDefaults> {
        match kind {
            "arrow" => Some(&mut self.arrow),
            "line" => Some(&mut self.line),
            _ => None,
        }
    }

    pub fn has_tool(&self, tool: &str) -> bool {
        match tool {
            "rectangle" | "diamond" | "ellipse" | "triangle" => self
                .shape(tool)
                .is_some_and(|defaults| !defaults.is_empty()),
            "arrow" | "line" => self
                .connector(tool)
                .is_some_and(|defaults| !defaults.is_empty()),
            "pencil" => !self.pencil.is_empty(),
            "eraser" => !self.eraser.is_empty(),
            "text" | "note" => !self.note.is_empty(),
            "sticky" => self.sticky.is_some(),
            _ => false,
        }
    }

    pub fn clear_tool(&mut self, tool: &str) -> bool {
        match tool {
            "rectangle" | "diamond" | "ellipse" | "triangle" => {
                let slot = self.shape_mut(tool).expect("known shape tool");
                if slot.is_empty() {
                    return false;
                }
                *slot = ShapeToolDefaults::default();
                true
            }
            "arrow" | "line" => {
                let slot = self.connector_mut(tool).expect("known connector tool");
                if slot.is_empty() {
                    return false;
                }
                *slot = ConnectorToolDefaults::default();
                true
            }
            "pencil" => {
                if self.pencil.is_empty() {
                    return false;
                }
                self.pencil = PencilToolDefaults::default();
                true
            }
            "eraser" => {
                if self.eraser.is_empty() {
                    return false;
                }
                self.eraser = EraserToolDefaults::default();
                true
            }
            "text" | "note" => {
                if self.note.is_empty() {
                    return false;
                }
                self.note = NoteToolDefaults::default();
                true
            }
            "sticky" => {
                if self.sticky.is_none() {
                    return false;
                }
                self.sticky = None;
                true
            }
            _ => false,
        }
    }

    pub fn copy_tool_from(&mut self, tool: &str, resolved: &ResolvedToolDefaults) {
        match tool {
            "rectangle" | "diamond" | "ellipse" | "triangle" => {
                let shape = resolved.shape(tool);
                if let Some(slot) = self.shape_mut(tool) {
                    *slot = ShapeToolDefaults {
                        fill: shape.fill,
                        stroke: shape.stroke,
                        stroke_width: shape.stroke_width,
                    };
                }
                self.sticky = Some(resolved.sticky);
            }
            "arrow" | "line" => {
                let connector = resolved.connector(tool);
                if let Some(slot) = self.connector_mut(tool) {
                    *slot = ConnectorToolDefaults {
                        route: Some(connector.route),
                        dashed: Some(connector.dashed),
                        start_marker: Some(connector.start_marker),
                        end_marker: Some(connector.end_marker),
                    };
                }
                self.sticky = Some(resolved.sticky);
            }
            "pencil" => {
                self.pencil = PencilToolDefaults {
                    color: resolved.pencil.color,
                    width: resolved.pencil.width,
                    recognize: Some(resolved.pencil.recognize),
                    taper: Some(resolved.pencil.taper),
                    smoothing: Some(resolved.pencil.smoothing),
                    gestures: Some(resolved.pencil.gestures),
                };
            }
            "eraser" => {
                self.eraser = EraserToolDefaults {
                    whole: Some(resolved.eraser.whole),
                };
            }
            "text" | "note" => {
                self.note = NoteToolDefaults {
                    font: Some(resolved.note.font),
                    size: Some(resolved.note.size),
                };
            }
            "sticky" => {
                self.sticky = Some(resolved.sticky);
            }
            _ => {}
        }
    }

    pub fn merge(workspace: &Self, document: &Self) -> Self {
        Self {
            rectangle: ShapeToolDefaults::merge_over(workspace.rectangle, document.rectangle),
            diamond: ShapeToolDefaults::merge_over(workspace.diamond, document.diamond),
            ellipse: ShapeToolDefaults::merge_over(workspace.ellipse, document.ellipse),
            triangle: ShapeToolDefaults::merge_over(workspace.triangle, document.triangle),
            arrow: ConnectorToolDefaults::merge_over(workspace.arrow, document.arrow),
            line: ConnectorToolDefaults::merge_over(workspace.line, document.line),
            pencil: PencilToolDefaults::merge_over(workspace.pencil, document.pencil),
            eraser: EraserToolDefaults::merge_over(workspace.eraser, document.eraser),
            note: NoteToolDefaults::merge_over(workspace.note, document.note),
            sticky: document.sticky.or(workspace.sticky),
        }
    }

    pub fn resolve(workspace: &Self, document: &Self) -> ResolvedToolDefaults {
        let merged = Self::merge(workspace, document);
        let shape = |defaults: ShapeToolDefaults| ResolvedShapeDefaults {
            fill: defaults.fill,
            stroke: defaults.stroke,
            stroke_width: defaults.stroke_width,
        };
        let arrow = &merged.arrow;
        let line = &merged.line;
        ResolvedToolDefaults {
            rectangle: shape(merged.rectangle),
            diamond: shape(merged.diamond),
            ellipse: shape(merged.ellipse),
            triangle: shape(merged.triangle),
            arrow: ResolvedConnectorDefaults {
                route: arrow.route.unwrap_or(ConnectorRoute::Straight),
                dashed: arrow.dashed.unwrap_or(false),
                start_marker: arrow.start_marker.unwrap_or(MarkerType::None),
                end_marker: arrow.end_marker.unwrap_or(MarkerType::ArrowClosed),
            },
            line: ResolvedConnectorDefaults {
                route: line.route.unwrap_or(ConnectorRoute::Straight),
                dashed: line.dashed.unwrap_or(false),
                start_marker: line.start_marker.unwrap_or(MarkerType::None),
                end_marker: line.end_marker.unwrap_or(MarkerType::None),
            },
            pencil: ResolvedPencilDefaults {
                color: merged.pencil.color,
                width: merged.pencil.width,
                recognize: merged.pencil.recognize.unwrap_or(true),
                taper: merged.pencil.taper.unwrap_or(true),
                smoothing: merged.pencil.smoothing.unwrap_or(true),
                gestures: merged.pencil.gestures.unwrap_or(false),
            },
            eraser: ResolvedEraserDefaults {
                whole: merged.eraser.whole.unwrap_or(false),
            },
            note: ResolvedNoteDefaults {
                font: merged.note.font.unwrap_or(TextFont::Auto),
                size: merged.note.size.unwrap_or(TextSize::Medium),
            },
            sticky: merged.sticky.unwrap_or(false),
        }
    }

    pub fn tool_source(tool: &str, workspace: &Self, document: &Self) -> DefaultsScope {
        if document.has_tool(tool) {
            DefaultsScope::Document
        } else if workspace.has_tool(tool) {
            DefaultsScope::Workspace
        } else {
            DefaultsScope::Baseline
        }
    }
}

/// Concrete effective defaults for one shape tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedShapeDefaults {
    pub fill: Option<u32>,
    pub stroke: Option<u32>,
    pub stroke_width: Option<u8>,
}

/// Concrete effective defaults for one connector tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedConnectorDefaults {
    pub route: ConnectorRoute,
    pub dashed: bool,
    pub start_marker: MarkerType,
    pub end_marker: MarkerType,
}

/// Concrete effective defaults for the pencil tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedPencilDefaults {
    pub color: Option<u32>,
    pub width: Option<u8>,
    pub recognize: bool,
    pub taper: bool,
    pub smoothing: bool,
    pub gestures: bool,
}

/// Concrete effective defaults for the eraser tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedEraserDefaults {
    pub whole: bool,
}

/// Concrete effective defaults for the note tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedNoteDefaults {
    pub font: TextFont,
    pub size: TextSize,
}

/// Fully resolved tool defaults after applying baseline, workspace, and document layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedToolDefaults {
    pub rectangle: ResolvedShapeDefaults,
    pub diamond: ResolvedShapeDefaults,
    pub ellipse: ResolvedShapeDefaults,
    pub triangle: ResolvedShapeDefaults,
    pub arrow: ResolvedConnectorDefaults,
    pub line: ResolvedConnectorDefaults,
    pub pencil: ResolvedPencilDefaults,
    pub eraser: ResolvedEraserDefaults,
    pub note: ResolvedNoteDefaults,
    pub sticky: bool,
}

impl Default for ResolvedToolDefaults {
    fn default() -> Self {
        let shape = ResolvedShapeDefaults {
            fill: None,
            stroke: None,
            stroke_width: None,
        };
        Self {
            rectangle: shape,
            diamond: shape,
            ellipse: shape,
            triangle: shape,
            arrow: ResolvedConnectorDefaults {
                route: ConnectorRoute::Straight,
                dashed: false,
                start_marker: MarkerType::None,
                end_marker: MarkerType::ArrowClosed,
            },
            line: ResolvedConnectorDefaults {
                route: ConnectorRoute::Straight,
                dashed: false,
                start_marker: MarkerType::None,
                end_marker: MarkerType::None,
            },
            pencil: ResolvedPencilDefaults {
                color: None,
                width: None,
                recognize: true,
                taper: true,
                smoothing: true,
                gestures: false,
            },
            eraser: ResolvedEraserDefaults { whole: false },
            note: ResolvedNoteDefaults {
                font: TextFont::Auto,
                size: TextSize::Medium,
            },
            sticky: false,
        }
    }
}

impl ResolvedToolDefaults {
    pub fn shape(&self, kind: &str) -> ResolvedShapeDefaults {
        match kind {
            "rectangle" => self.rectangle,
            "diamond" => self.diamond,
            "ellipse" => self.ellipse,
            "triangle" => self.triangle,
            _ => ResolvedShapeDefaults {
                fill: None,
                stroke: None,
                stroke_width: None,
            },
        }
    }

    pub fn connector(&self, kind: &str) -> ResolvedConnectorDefaults {
        match kind {
            "arrow" => self.arrow,
            "line" => self.line,
            _ => ResolvedConnectorDefaults {
                route: ConnectorRoute::Straight,
                dashed: false,
                start_marker: MarkerType::None,
                end_marker: MarkerType::None,
            },
        }
    }
}

/// Persisted point-in-time copy of a flow document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionSnapshot {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub trigger: SnapshotTrigger,
    #[serde(default)]
    pub nodes: Vec<FlowNode>,
    #[serde(default)]
    pub edges: Vec<FlowEdge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<Paper>,
    #[serde(default, skip_serializing_if = "VisualStyle::is_default")]
    pub style: VisualStyle,
    #[serde(default, skip_serializing_if = "DesignSystem::is_default")]
    pub design_system: DesignSystem,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<ViewportBookmark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expanded_trunks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layout_constraints: Vec<LayoutConstraint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presentation_frames: Vec<PresentationFrame>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<ComponentDef>,
    #[serde(default, skip_serializing_if = "ToolDefaults::is_empty")]
    pub tool_defaults: ToolDefaults,
}

impl VersionSnapshot {
    fn normalized_node(node: &FlowNode) -> FlowNode {
        let mut node = node.clone();
        node.selected = false;
        node.dragging = false;
        node.measured_width = None;
        node.measured_height = None;
        node
    }

    fn normalized_edge(edge: &FlowEdge) -> FlowEdge {
        let mut edge = edge.clone();
        edge.selected = false;
        edge
    }

    /// Whether every stored field, reference, and identifier is structurally valid.
    pub fn is_valid(&self) -> bool {
        if !is_valid_snapshot_id(&self.id) || !is_valid_snapshot_label(&self.label) {
            return false;
        }
        if self.nodes.len() > MAX_SNAPSHOT_NODES || self.edges.len() > MAX_SNAPSHOT_EDGES {
            return false;
        }
        let mut node_ids: HashSet<&str> = HashSet::with_capacity(self.nodes.len());
        for node in &self.nodes {
            if node.id.is_empty() || !node_ids.insert(node.id.as_str()) {
                return false;
            }
            if !node.position.x.is_finite() || !node.position.y.is_finite() {
                return false;
            }
            let dimensions = [
                node.width,
                node.height,
                node.min_width,
                node.min_height,
                node.max_width,
                node.max_height,
            ];
            if dimensions
                .into_iter()
                .flatten()
                .any(|value| !value.is_finite())
            {
                return false;
            }
        }
        let mut edge_ids: HashSet<&str> = HashSet::with_capacity(self.edges.len());
        for edge in &self.edges {
            if edge.id.is_empty() || !edge_ids.insert(edge.id.as_str()) {
                return false;
            }
            if !node_ids.contains(edge.source.as_str()) || !node_ids.contains(edge.target.as_str())
            {
                return false;
            }
        }
        if !self.design_system.is_valid() || !self.tool_defaults.is_valid() {
            return false;
        }
        if self.bookmarks.len() > MAX_BOOKMARKS {
            return false;
        }
        let mut bookmark_ids: HashSet<&str> = HashSet::with_capacity(self.bookmarks.len());
        if self
            .bookmarks
            .iter()
            .any(|bookmark| !bookmark.is_valid() || !bookmark_ids.insert(bookmark.id.as_str()))
        {
            return false;
        }
        if self.expanded_trunks.len() > MAX_EXPANDED_TRUNKS
            || self
                .expanded_trunks
                .iter()
                .any(|trunk_id| !is_valid_trunk_id(trunk_id))
        {
            return false;
        }
        if self.layout_constraints.len() > MAX_LAYOUT_CONSTRAINTS
            || self
                .layout_constraints
                .iter()
                .any(|constraint| !constraint.is_valid())
        {
            return false;
        }
        if self.presentation_frames.len() > MAX_PRESENTATION_FRAMES {
            return false;
        }
        let mut frame_ids: HashSet<&str> = HashSet::with_capacity(self.presentation_frames.len());
        if self
            .presentation_frames
            .iter()
            .any(|frame| !frame.is_valid() || !frame_ids.insert(frame.id.as_str()))
        {
            return false;
        }
        if self.components.len() > MAX_COMPONENTS {
            return false;
        }
        let mut component_ids: HashSet<&str> = HashSet::with_capacity(self.components.len());
        !self
            .components
            .iter()
            .any(|component| !component.is_valid() || !component_ids.insert(component.id.as_str()))
    }

    /// Compare document contents while ignoring metadata, selection, drag, and measurement.
    pub fn content_matches(&self, other: &Self) -> bool {
        let nodes_match =
            self.nodes.len() == other.nodes.len()
                && self.nodes.iter().zip(&other.nodes).all(|(left, right)| {
                    Self::normalized_node(left) == Self::normalized_node(right)
                });
        let edges_match =
            self.edges.len() == other.edges.len()
                && self.edges.iter().zip(&other.edges).all(|(left, right)| {
                    Self::normalized_edge(left) == Self::normalized_edge(right)
                });
        nodes_match
            && edges_match
            && self.paper == other.paper
            && self.style == other.style
            && self.design_system == other.design_system
            && self.bookmarks == other.bookmarks
            && self.expanded_trunks == other.expanded_trunks
            && self.layout_constraints == other.layout_constraints
            && self.presentation_frames == other.presentation_frames
            && self.components == other.components
            && self.tool_defaults == other.tool_defaults
    }
}

/// How one element differs between a snapshot and the live graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffStatus {
    Deleted,
    Modified,
    Added,
    Unchanged,
}

/// One node row in a snapshot diff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotNodeDiff {
    pub id: NodeId,
    pub label: String,
    pub node_type: String,
    pub status: DiffStatus,
    pub summary: String,
    pub connected_edges: usize,
}

/// One edge row in a snapshot diff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotEdgeDiff {
    pub id: EdgeId,
    pub source: NodeId,
    pub target: NodeId,
    pub label: String,
    pub status: DiffStatus,
    pub summary: String,
}

/// Differences between a saved snapshot and the live document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotDiff {
    pub snapshot_id: String,
    pub nodes: Vec<SnapshotNodeDiff>,
    pub edges: Vec<SnapshotEdgeDiff>,
    pub deleted_nodes: usize,
    pub modified_nodes: usize,
    pub added_nodes: usize,
    pub unchanged_nodes: usize,
    pub deleted_edges: usize,
    pub modified_edges: usize,
    pub added_edges: usize,
    pub style_changed: bool,
    pub paper_changed: bool,
    pub design_system_changed: bool,
}

impl SnapshotDiff {
    pub fn has_changes(&self) -> bool {
        self.deleted_nodes > 0
            || self.modified_nodes > 0
            || self.added_nodes > 0
            || self.deleted_edges > 0
            || self.modified_edges > 0
            || self.added_edges > 0
            || self.style_changed
            || self.paper_changed
            || self.design_system_changed
    }
}

/// Elements restored by a single-object recovery operation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecoveryOutcome {
    pub recovered_nodes: Vec<NodeId>,
    pub recovered_edges: Vec<EdgeId>,
}

/// Ephemeral snapshot-diff highlight overlay rendered by the graph and edges.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VersionDiffOverlay {
    pub active: bool,
    pub snapshot_id: Option<String>,
    pub node_statuses: HashMap<NodeId, DiffStatus>,
    pub edge_statuses: HashMap<EdgeId, DiffStatus>,
    pub focused_node: Option<NodeId>,
    pub focused_edge: Option<EdgeId>,
}

impl VersionDiffOverlay {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn from_diff(diff: &SnapshotDiff) -> Self {
        let mut overlay = Self {
            active: true,
            snapshot_id: Some(diff.snapshot_id.clone()),
            ..Self::default()
        };
        for node in &diff.nodes {
            if node.status != DiffStatus::Unchanged {
                overlay.node_statuses.insert(node.id.clone(), node.status);
            }
        }
        for edge in &diff.edges {
            if edge.status != DiffStatus::Unchanged {
                overlay.edge_statuses.insert(edge.id.clone(), edge.status);
            }
        }
        overlay
    }

    pub fn status_for_node(&self, id: &NodeId) -> Option<DiffStatus> {
        self.node_statuses.get(id).copied()
    }

    pub fn status_for_edge(&self, id: &EdgeId) -> Option<DiffStatus> {
        self.edge_statuses.get(id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_action_ids_labels_min_nodes_and_kebab_case_round_trip() {
        assert_eq!(AlignAction::ALL.len(), 9);
        let expected = [
            (AlignAction::Left, "left", "Left", 2),
            (AlignAction::CenterX, "center-x", "Center", 2),
            (AlignAction::Right, "right", "Right", 2),
            (AlignAction::Top, "top", "Top", 2),
            (AlignAction::MiddleY, "middle-y", "Middle", 2),
            (AlignAction::Bottom, "bottom", "Bottom", 2),
            (AlignAction::Row, "row", "Row", 2),
            (AlignAction::DistributeH, "distribute-h", "Distribute H", 3),
            (AlignAction::DistributeV, "distribute-v", "Distribute V", 3),
        ];
        for (index, (action, id, label, min_nodes)) in expected.into_iter().enumerate() {
            assert_eq!(AlignAction::ALL[index], action);
            assert_eq!(action.id(), id);
            assert_eq!(action.label(), label);
            assert_eq!(action.min_nodes(), min_nodes);
            assert_eq!(AlignAction::from_id(id), Some(action));
            let json = serde_json::to_string(&action).expect("serialize align action");
            assert_eq!(json, format!("\"{id}\""));
            let decoded: AlignAction =
                serde_json::from_str(&json).expect("deserialize align action");
            assert_eq!(decoded, action);
        }
        assert_eq!(AlignAction::from_id("center"), None);
        assert_eq!(AlignAction::from_id(""), None);
    }

    #[test]
    fn shape_appearance_round_trips_and_exports_separately_from_text() {
        let mut node = FlowNode::new("n", 0., 0.).label("Review");
        assert!(
            !serde_json::to_string(&node)
                .unwrap()
                .contains("shape_style")
        );
        node.shape_style = ShapeStyle {
            stroke_width: Some(4),
            opacity: 60,
            radius: Some(16),
        };
        let decoded: FlowNode =
            serde_json::from_slice(&serde_json::to_vec(&node).unwrap()).unwrap();
        assert_eq!(decoded.shape_style, node.shape_style);
        let svg = crate::FlowState::new(vec![decoded], vec![]).export_svg(false);
        assert!(svg.contains(r#"rx="16""#));
        assert!(svg.contains(r#"stroke-width="4" opacity="0.6""#));
        assert!(svg.contains(">Review</text>"));
    }

    #[test]
    fn sketch_field_defaults_false_skips_false_and_round_trips_true() {
        let default_node = FlowNode::new("n", 0.0, 0.0);
        let default_node_json = serde_json::to_string(&default_node).expect("serialize node");
        assert!(!default_node_json.contains("\"sketch\""));
        let decoded_node: FlowNode = serde_json::from_str(&default_node_json).expect("decode node");
        assert!(!decoded_node.sketch);

        let sketch_node_json =
            serde_json::to_string(&default_node.sketch(true)).expect("serialize sketch node");
        assert!(sketch_node_json.contains("\"sketch\":true"));
        let decoded_sketch_node: FlowNode =
            serde_json::from_str(&sketch_node_json).expect("decode sketch node");
        assert!(decoded_sketch_node.sketch);

        let default_edge = FlowEdge::new("e", "a", "b");
        let default_edge_json = serde_json::to_string(&default_edge).expect("serialize edge");
        assert!(!default_edge_json.contains("\"sketch\""));
        let decoded_edge: FlowEdge = serde_json::from_str(&default_edge_json).expect("decode edge");
        assert!(!decoded_edge.sketch);

        let sketch_edge_json =
            serde_json::to_string(&default_edge.sketch(true)).expect("serialize sketch edge");
        assert!(sketch_edge_json.contains("\"sketch\":true"));
        let decoded_sketch_edge: FlowEdge =
            serde_json::from_str(&sketch_edge_json).expect("decode sketch edge");
        assert!(decoded_sketch_edge.sketch);
    }

    #[test]
    fn collapsed_boundary_fields_default_omitted_and_round_trip_when_set() {
        let default_node = FlowNode::new("n", 0.0, 0.0);
        assert!(!default_node.collapsed);
        assert!(default_node.expanded_size.is_none());
        let default_json = serde_json::to_string(&default_node).expect("serialize node");
        assert!(!default_json.contains("\"collapsed\""));
        assert!(!default_json.contains("\"expanded_size\""));
        let decoded: FlowNode = serde_json::from_str(&default_json).expect("decode node");
        assert!(!decoded.collapsed);
        assert!(decoded.expanded_size.is_none());

        let mut collapsed = FlowNode::new("b", 10.0, 20.0);
        collapsed.width = Some(COLLAPSED_BOUNDARY_WIDTH);
        collapsed.height = Some(COLLAPSED_BOUNDARY_HEIGHT);
        collapsed.collapsed = true;
        collapsed.expanded_size = Some((640.0, 420.0));
        let collapsed_json = serde_json::to_string(&collapsed).expect("serialize collapsed");
        assert!(collapsed_json.contains("\"collapsed\":true"));
        assert!(collapsed_json.contains("\"expanded_size\":[640.0,420.0]"));
        let decoded: FlowNode = serde_json::from_str(&collapsed_json).expect("decode collapsed");
        assert!(decoded.collapsed);
        assert_eq!(decoded.expanded_size, Some((640.0, 420.0)));
        assert_eq!(decoded, collapsed);
    }

    #[test]
    fn adaptive_grid_step_keeps_major_spacing_readable_across_zoom_levels() {
        let zooms = [0.05, 0.25, 0.5, 0.75, 1.0, 1.1, 1.5, 1.99, 2.0, 2.5, 5.0];
        let mut previous: Option<(f32, f32)> = None;
        for zoom in zooms {
            let step = adaptive_grid_step(zoom);
            assert!(
                (20.0..40.001).contains(&step.screen_major),
                "zoom {zoom} produced screen_major {}",
                step.screen_major
            );
            assert!((step.screen_minor - step.screen_major * 0.5).abs() < 1e-4);
            assert!((0.0..=0.55).contains(&step.minor_alpha));
            let expected_alpha = ((step.screen_major - 22.0) / 18.0).clamp(0.0, 1.0) * 0.55;
            assert!((step.minor_alpha - expected_alpha).abs() < 1e-6);
            if let Some((previous_world, previous_alpha)) = previous {
                if (previous_world - step.world_major).abs() < 1e-4 {
                    assert!(
                        step.minor_alpha >= previous_alpha - 1e-6,
                        "minor_alpha should grow smoothly with major spacing within one grid level"
                    );
                } else {
                    assert!(step.world_major < previous_world);
                }
            }
            previous = Some((step.world_major, step.minor_alpha));
        }

        // Exact power-of-two promotion: screen spacing stays at 20 while world spacing changes.
        for (zoom, world) in [(0.5, 40.0), (1.0, 20.0), (2.0, 10.0)] {
            let step = adaptive_grid_step(zoom);
            assert_eq!(step.world_major, world);
            assert!((step.screen_major - 20.0).abs() < 1e-4);
            assert!((step.screen_minor - 10.0).abs() < 1e-4);
            assert_eq!(step.minor_alpha, 0.0);
        }

        // Invalid zooms fall back to 1.0.
        let fallback = adaptive_grid_step(1.0);
        for invalid in [0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -2.0] {
            assert_eq!(adaptive_grid_step(invalid), fallback);
        }

        // Very large and small finite zooms clamp instead of producing non-finite spacing.
        assert!(adaptive_grid_step(1e9).screen_major.is_finite());
        assert!(adaptive_grid_step(1e-9).screen_major.is_finite());
    }

    #[test]
    fn paper_tone_resolves_theme_warm_and_cool_colors_for_light_and_dark_canvases() {
        let light_bg = 0xf8f8f8;
        let light_grid = 0xd4d4d4;
        let dark_bg = 0x16181d;
        let dark_grid = 0x334155;

        let theme = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Theme,
        };
        assert_eq!(
            theme.resolve_colors(light_bg, light_grid),
            (light_bg, light_grid, blend_rgb(light_bg, light_grid, 0.45))
        );
        assert_eq!(
            theme.resolve_colors(dark_bg, dark_grid),
            (dark_bg, dark_grid, blend_rgb(dark_bg, dark_grid, 0.45))
        );

        let warm = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        };
        assert_eq!(
            warm.resolve_colors(light_bg, light_grid),
            (0xf6ecd8, 0xd0bfa3, 0xe5dac4)
        );
        assert_eq!(
            warm.resolve_colors(dark_bg, dark_grid),
            (0x231d16, 0x4c4031, 0x342c22)
        );

        let cool = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Cool,
        };
        assert_eq!(
            cool.resolve_colors(light_bg, light_grid),
            (0xecf3fb, 0xb6cce4, 0xd4e2f2)
        );
        assert_eq!(
            cool.resolve_colors(dark_bg, dark_grid),
            (0x131b26, 0x2e435e, 0x1e2c3f)
        );

        let warm_light = warm.resolve_colors(light_bg, light_grid);
        let cool_light = cool.resolve_colors(light_bg, light_grid);
        let warm_dark = warm.resolve_colors(dark_bg, dark_grid);
        let cool_dark = cool.resolve_colors(dark_bg, dark_grid);
        assert_ne!(warm_light, cool_light);
        assert_ne!(warm_dark, cool_dark);
        for (bg, major, minor) in [warm_light, cool_light, warm_dark, cool_dark] {
            assert_ne!(bg, major);
            assert_ne!(bg, minor);
        }
    }

    #[test]
    fn paper_serde_round_trips_lowercase_names_defaults_and_rejects_unknown_fields() {
        assert!(Paper::default().is_default());
        assert_eq!(
            Paper::default(),
            Paper {
                pattern: PaperPattern::Dots,
                tone: PaperTone::Theme,
            }
        );
        assert!(
            !Paper {
                pattern: PaperPattern::Plain,
                tone: PaperTone::Theme,
            }
            .is_default()
        );

        assert_eq!(
            PaperPattern::ALL.map(PaperPattern::background_pattern),
            [
                BackgroundPattern::Dots,
                BackgroundPattern::Cross,
                BackgroundPattern::Plain,
            ]
        );
        assert_eq!(PaperPattern::ALL.len(), 3);
        assert_eq!(PaperTone::ALL.len(), 3);

        let paper = Paper {
            pattern: PaperPattern::Lines,
            tone: PaperTone::Cool,
        };
        let json = serde_json::to_string(&paper).unwrap();
        assert_eq!(json, r#"{"pattern":"lines","tone":"cool"}"#);
        let decoded: Paper = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, paper);

        for pattern in PaperPattern::ALL {
            let encoded = serde_json::to_string(&pattern).unwrap();
            assert_eq!(
                encoded,
                format!(r#""{}""#, format!("{pattern:?}").to_lowercase())
            );
            let decoded: PaperPattern = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, pattern);
        }
        for tone in PaperTone::ALL {
            let encoded = serde_json::to_string(&tone).unwrap();
            assert_eq!(
                encoded,
                format!(r#""{}""#, format!("{tone:?}").to_lowercase())
            );
            let decoded: PaperTone = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, tone);
        }

        let from_empty: Paper = serde_json::from_str("{}").unwrap();
        assert_eq!(from_empty, Paper::default());
        let partial: Paper = serde_json::from_str(r#"{"pattern":"plain"}"#).unwrap();
        assert_eq!(
            partial,
            Paper {
                pattern: PaperPattern::Plain,
                tone: PaperTone::Theme,
            }
        );
        let partial_tone: Paper = serde_json::from_str(r#"{"tone":"warm"}"#).unwrap();
        assert_eq!(
            partial_tone,
            Paper {
                pattern: PaperPattern::Dots,
                tone: PaperTone::Warm,
            }
        );

        assert!(serde_json::from_str::<Paper>(r#"{"pattern":"dots","extra":true}"#).is_err());
    }

    #[test]
    fn visual_style_metadata_serde_lookup_and_auto_font() {
        let ids = [
            "clean",
            "pencil",
            "marker",
            "notebook",
            "blueprint",
            "architectural",
            "comic",
        ];
        let labels = [
            "Clean",
            "Pencil",
            "Marker",
            "Notebook",
            "Blueprint",
            "Architectural",
            "Comic",
        ];
        let summaries = [
            "Crisp vectors and neutral sans",
            "Soft graphite double-stroke and hand notes",
            "Bold felt-tip outlines and lively colour",
            "Ruled paper, margin rule and pen ink",
            "Cyanotype technical grid and white drafting",
            "Vellum drafting grid, corner ticks and mono",
            "Bold ink outlines, hard drop shadows and pop",
        ];
        let fonts = [
            TextFont::Sans,
            TextFont::Hand,
            TextFont::Hand,
            TextFont::Hand,
            TextFont::Mono,
            TextFont::Mono,
            TextFont::Hand,
        ];
        assert_eq!(VisualStyle::default(), VisualStyle::Clean);
        assert_eq!(VisualStyle::ALL.len(), ids.len());
        for (index, style) in VisualStyle::ALL.into_iter().enumerate() {
            assert_eq!(style.id(), ids[index]);
            assert_eq!(style.label(), labels[index]);
            assert_eq!(style.summary(), summaries[index]);
            assert_eq!(style.auto_font(), fonts[index]);
            assert_eq!(style.is_default(), style == VisualStyle::Clean);
            assert_eq!(
                style.is_hand_drawn(),
                matches!(
                    style,
                    VisualStyle::Pencil
                        | VisualStyle::Marker
                        | VisualStyle::Notebook
                        | VisualStyle::Comic
                )
            );
            let encoded = serde_json::to_string(&style).expect("serialize style");
            assert_eq!(encoded, format!("\"{}\"", ids[index]));
            let decoded: VisualStyle = serde_json::from_str(&encoded).expect("decode style");
            assert_eq!(decoded, style);
            let padded = format!("  {}  ", ids[index].to_uppercase());
            assert_eq!(VisualStyle::from_id(&padded), Some(style));
            assert_eq!(
                VisualStyle::from_id(&ids[index].to_uppercase()),
                Some(style)
            );
        }
        assert_eq!(VisualStyle::from_id(""), None);
        assert_eq!(VisualStyle::from_id("watercolor"), None);
        assert_eq!(VisualStyle::from_id("clean pencil"), None);
    }

    #[test]
    fn visual_style_effective_and_edge_parameters() {
        assert_eq!(VisualStyle::Clean.effective(false), VisualStyle::Clean);
        assert_eq!(VisualStyle::Clean.effective(true), VisualStyle::Pencil);
        for style in VisualStyle::ALL {
            if style != VisualStyle::Clean {
                assert_eq!(style.effective(false), style);
                assert_eq!(style.effective(true), style);
            }
        }
        let expected_scales = [
            (VisualStyle::Clean, 1.0),
            (VisualStyle::Pencil, 1.0),
            (VisualStyle::Marker, 1.65),
            (VisualStyle::Notebook, 0.95),
            (VisualStyle::Blueprint, 0.95),
            (VisualStyle::Architectural, 0.9),
            (VisualStyle::Comic, 1.45),
        ];
        for (style, expected) in expected_scales {
            assert!((style.edge_stroke_scale() - expected).abs() < 1e-6);
        }
        assert_eq!(
            VisualStyle::Pencil.edge_sketch_roughness(),
            Some((1.0, 0.62))
        );
        assert_eq!(
            VisualStyle::Marker.edge_sketch_roughness(),
            Some((0.72, 0.78))
        );
        assert_eq!(
            VisualStyle::Notebook.edge_sketch_roughness(),
            Some((0.48, 0.35))
        );
        for style in [
            VisualStyle::Clean,
            VisualStyle::Blueprint,
            VisualStyle::Architectural,
            VisualStyle::Comic,
        ] {
            assert_eq!(style.edge_sketch_roughness(), None);
        }
    }

    #[test]
    fn visual_style_resolves_canvas_palettes_for_light_and_dark_themes() {
        let light_bg = 0xf8f8f8;
        let light_grid = 0xd4d4d4;
        let dark_bg = 0x16181d;
        let dark_grid = 0x334155;
        let theme = Paper::default();

        let clean_light = VisualStyle::Clean.resolve_canvas(theme, light_bg, light_grid);
        assert_eq!(
            clean_light,
            ResolvedCanvasStyle {
                bg: light_bg,
                major: light_grid,
                minor: blend_rgb(light_bg, light_grid, 0.45),
                pattern: BackgroundPattern::Dots,
                margin_rule: None,
                edge_ink: None,
                dark_surface: false,
            }
        );
        let clean_dark = VisualStyle::Clean.resolve_canvas(theme, dark_bg, dark_grid);
        assert_eq!(clean_dark.bg, dark_bg);
        assert_eq!(clean_dark.major, dark_grid);
        assert!(clean_dark.dark_surface);
        assert_eq!(clean_dark.pattern, BackgroundPattern::Dots);
        assert_eq!(clean_dark.margin_rule, None);
        assert_eq!(clean_dark.edge_ink, None);

        let pencil_light = VisualStyle::Pencil.resolve_canvas(theme, light_bg, light_grid);
        assert_eq!(
            (pencil_light.bg, pencil_light.major, pencil_light.minor),
            (0xf7f4ec, 0xcbc3b2, 0xded8ca)
        );
        assert_eq!(pencil_light.edge_ink, Some(0x3f4959));
        assert!(!pencil_light.dark_surface);
        assert_eq!(pencil_light.pattern, BackgroundPattern::Dots);
        let pencil_dark = VisualStyle::Pencil.resolve_canvas(theme, dark_bg, dark_grid);
        assert_eq!(
            (pencil_dark.bg, pencil_dark.major, pencil_dark.minor),
            (0x1c1b18, 0x3b3831, 0x2b2924)
        );
        assert_eq!(pencil_dark.edge_ink, Some(0xd1d5db));
        assert!(pencil_dark.dark_surface);

        let marker_light = VisualStyle::Marker.resolve_canvas(theme, light_bg, light_grid);
        assert_eq!(
            (marker_light.bg, marker_light.major, marker_light.minor),
            (0xfcfcfd, 0xd0d6e0, 0xe3e7ee)
        );
        assert_eq!(marker_light.edge_ink, Some(0x111827));
        let marker_dark = VisualStyle::Marker.resolve_canvas(theme, dark_bg, dark_grid);
        assert_eq!(
            (marker_dark.bg, marker_dark.major, marker_dark.minor),
            (0x161920, 0x323947, 0x232833)
        );
        assert_eq!(marker_dark.edge_ink, Some(0xf8fafc));

        let notebook_light = VisualStyle::Notebook.resolve_canvas(theme, light_bg, light_grid);
        assert_eq!(
            (
                notebook_light.bg,
                notebook_light.major,
                notebook_light.minor
            ),
            (0xfbf7ea, 0xb9d3ea, 0xd9e7f3)
        );
        assert_eq!(notebook_light.pattern, BackgroundPattern::Ruled);
        assert_eq!(notebook_light.margin_rule, Some((40.0, 0xe5989b)));
        assert_eq!(notebook_light.edge_ink, Some(0x1e3a6e));
        assert!(!notebook_light.dark_surface);
        let notebook_dark = VisualStyle::Notebook.resolve_canvas(theme, dark_bg, dark_grid);
        assert_eq!(
            (notebook_dark.bg, notebook_dark.major, notebook_dark.minor),
            (0x191d28, 0x2c3954, 0x222b3e)
        );
        assert_eq!(notebook_dark.pattern, BackgroundPattern::Ruled);
        assert_eq!(notebook_dark.margin_rule, Some((40.0, 0x7d3f4a)));
        assert_eq!(notebook_dark.edge_ink, Some(0x9ec5ff));
        assert!(notebook_dark.dark_surface);

        let blueprint_light = VisualStyle::Blueprint.resolve_canvas(theme, light_bg, light_grid);
        assert_eq!(
            (
                blueprint_light.bg,
                blueprint_light.major,
                blueprint_light.minor
            ),
            (0x0d3660, 0x2c6ca8, 0x1a4d7f)
        );
        assert_eq!(blueprint_light.pattern, BackgroundPattern::Cross);
        assert_eq!(blueprint_light.margin_rule, None);
        assert_eq!(blueprint_light.edge_ink, Some(0xe6f4ff));
        assert!(blueprint_light.dark_surface);
        let blueprint_dark = VisualStyle::Blueprint.resolve_canvas(theme, dark_bg, dark_grid);
        assert_eq!(
            (
                blueprint_dark.bg,
                blueprint_dark.major,
                blueprint_dark.minor
            ),
            (0x0a294a, 0x23598c, 0x153e66)
        );
        assert_eq!(blueprint_dark.pattern, BackgroundPattern::Cross);
        assert_eq!(blueprint_dark.edge_ink, Some(0xe6f4ff));
        assert!(blueprint_dark.dark_surface);

        let architectural_light =
            VisualStyle::Architectural.resolve_canvas(theme, light_bg, light_grid);
        assert_eq!(
            (
                architectural_light.bg,
                architectural_light.major,
                architectural_light.minor
            ),
            (0xf4f2ec, 0xc2c0b6, 0xdcdad2)
        );
        assert_eq!(architectural_light.pattern, BackgroundPattern::Cross);
        assert_eq!(architectural_light.edge_ink, Some(0x22272c));
        assert!(!architectural_light.dark_surface);
        let architectural_dark =
            VisualStyle::Architectural.resolve_canvas(theme, dark_bg, dark_grid);
        assert_eq!(
            (
                architectural_dark.bg,
                architectural_dark.major,
                architectural_dark.minor
            ),
            (0x181a1c, 0x343940, 0x25292e)
        );
        assert_eq!(architectural_dark.edge_ink, Some(0xdbe2ea));
        assert!(architectural_dark.dark_surface);

        let comic_light = VisualStyle::Comic.resolve_canvas(theme, light_bg, light_grid);
        assert_eq!(
            (comic_light.bg, comic_light.major, comic_light.minor),
            (0xfffbec, 0xe3d5b2, 0xf0e7cf)
        );
        assert_eq!(comic_light.pattern, BackgroundPattern::Dots);
        assert_eq!(comic_light.edge_ink, Some(0x111827));
        assert!(!comic_light.dark_surface);
        let comic_dark = VisualStyle::Comic.resolve_canvas(theme, dark_bg, dark_grid);
        assert_eq!(
            (comic_dark.bg, comic_dark.major, comic_dark.minor),
            (0x1c1a24, 0x3a354d, 0x292638)
        );
        assert_eq!(comic_dark.edge_ink, Some(0xf8fafc));
        assert!(comic_dark.dark_surface);
    }

    #[test]
    fn visual_style_honors_paper_pattern_and_tone_overrides() {
        let light_bg = 0xf8f8f8;
        let light_grid = 0xd4d4d4;
        let warm = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        };
        let cool = Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Cool,
        };

        // Explicit paper patterns override every style's default pattern.
        let notebook_lines = VisualStyle::Notebook.resolve_canvas(
            Paper {
                pattern: PaperPattern::Lines,
                tone: PaperTone::Theme,
            },
            light_bg,
            light_grid,
        );
        assert_eq!(notebook_lines.pattern, BackgroundPattern::Cross);
        assert_eq!(notebook_lines.margin_rule, None);
        let notebook_plain = VisualStyle::Notebook.resolve_canvas(
            Paper {
                pattern: PaperPattern::Plain,
                tone: PaperTone::Theme,
            },
            light_bg,
            light_grid,
        );
        assert_eq!(notebook_plain.pattern, BackgroundPattern::Plain);
        assert_eq!(notebook_plain.margin_rule, None);

        let comic_plain = VisualStyle::Comic.resolve_canvas(
            Paper {
                pattern: PaperPattern::Plain,
                tone: PaperTone::Theme,
            },
            light_bg,
            light_grid,
        );
        assert_eq!(comic_plain.pattern, BackgroundPattern::Plain);
        let blueprint_plain = VisualStyle::Blueprint.resolve_canvas(
            Paper {
                pattern: PaperPattern::Plain,
                tone: PaperTone::Theme,
            },
            light_bg,
            light_grid,
        );
        assert_eq!(blueprint_plain.pattern, BackgroundPattern::Plain);
        assert_eq!(blueprint_plain.bg, 0x0d3660);

        // Warm and cool papers use the shared paper palette for hand-drawn styles.
        let notebook_warm = VisualStyle::Notebook.resolve_canvas(warm, light_bg, light_grid);
        assert_eq!(
            (notebook_warm.bg, notebook_warm.major, notebook_warm.minor),
            warm.resolve_colors(light_bg, light_grid)
        );
        assert_eq!(notebook_warm.pattern, BackgroundPattern::Ruled);
        assert_eq!(notebook_warm.edge_ink, Some(0x1e3a6e));
        assert_eq!(notebook_warm.margin_rule, Some((40.0, 0xe5989b)));
        let comic_cool = VisualStyle::Comic.resolve_canvas(cool, light_bg, light_grid);
        assert_eq!(
            (comic_cool.bg, comic_cool.major, comic_cool.minor),
            cool.resolve_colors(light_bg, light_grid)
        );
        assert_eq!(comic_cool.edge_ink, Some(0x111827));
        let marker_warm = VisualStyle::Marker.resolve_canvas(warm, light_bg, light_grid);
        assert_eq!(
            (marker_warm.bg, marker_warm.major, marker_warm.minor),
            warm.resolve_colors(light_bg, light_grid)
        );
        let pencil_cool = VisualStyle::Pencil.resolve_canvas(cool, light_bg, light_grid);
        assert_eq!(
            (pencil_cool.bg, pencil_cool.major, pencil_cool.minor),
            cool.resolve_colors(light_bg, light_grid)
        );
        let architectural_warm =
            VisualStyle::Architectural.resolve_canvas(warm, light_bg, light_grid);
        assert_eq!(
            (
                architectural_warm.bg,
                architectural_warm.major,
                architectural_warm.minor
            ),
            warm.resolve_colors(light_bg, light_grid)
        );
        assert_eq!(architectural_warm.pattern, BackgroundPattern::Cross);

        // Blueprint keeps its own cyanotype tones regardless of theme or paper tone.
        let blueprint_warm = VisualStyle::Blueprint.resolve_canvas(warm, light_bg, light_grid);
        assert_eq!(
            (
                blueprint_warm.bg,
                blueprint_warm.major,
                blueprint_warm.minor
            ),
            (0x103557, 0x326a99, 0x1d4d75)
        );
        assert_eq!(blueprint_warm.edge_ink, Some(0xe6f4ff));
        assert!(blueprint_warm.dark_surface);
        let blueprint_cool = VisualStyle::Blueprint.resolve_canvas(cool, 0x16181d, 0x334155);
        assert_eq!(
            (
                blueprint_cool.bg,
                blueprint_cool.major,
                blueprint_cool.minor
            ),
            (0x092c54, 0x2462a1, 0x144375)
        );
        assert!(blueprint_cool.dark_surface);
    }

    #[test]
    fn search_highlight_tracks_matches_active_and_clears() {
        let highlight = SearchHighlight::default();
        assert!(!highlight.is_active());
        assert!(!highlight.matches_node(&"node".into()));
        assert!(!highlight.matches_edge(&"edge".into()));
        assert!(!highlight.is_active_node(&"node".into()));
        assert!(!highlight.is_active_edge(&"edge".into()));

        let node: NodeId = "node".into();
        let edge: EdgeId = "edge".into();
        let active_node: NodeId = "active-node".into();
        let active_edge: EdgeId = "active-edge".into();
        let mut highlight = SearchHighlight {
            active: true,
            nodes: [node.clone()].into_iter().collect(),
            edges: [edge.clone()].into_iter().collect(),
            active_node: Some(active_node.clone()),
            active_edge: Some(active_edge.clone()),
        };
        assert!(highlight.is_active());
        assert!(highlight.matches_node(&node));
        assert!(highlight.matches_node(&active_node));
        assert!(!highlight.matches_node(&"other".into()));
        assert!(highlight.matches_edge(&edge));
        assert!(highlight.matches_edge(&active_edge));
        assert!(!highlight.matches_edge(&"other".into()));
        assert!(highlight.is_active_node(&active_node));
        assert!(!highlight.is_active_node(&node));
        assert!(highlight.is_active_edge(&active_edge));
        assert!(!highlight.is_active_edge(&edge));

        highlight.clear();
        assert_eq!(highlight, SearchHighlight::default());
        assert!(!highlight.is_active());
        assert!(highlight.nodes.is_empty());
        assert!(highlight.edges.is_empty());
        assert!(highlight.active_node.is_none());
        assert!(highlight.active_edge.is_none());
    }

    #[test]
    fn viewport_bookmark_round_trips_rejects_unknown_fields_and_validates_fields() {
        let bookmark = ViewportBookmark {
            id: "bm-1".into(),
            name: "Overview".into(),
            viewport: Viewport {
                x: 12.0,
                y: -34.5,
                zoom: 1.25,
            },
        };
        let json = serde_json::to_string(&bookmark).unwrap();
        let decoded: ViewportBookmark = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, bookmark);
        assert!(
            serde_json::from_str::<ViewportBookmark>(
                r#"{"id":"bm-1","name":"Overview","viewport":{"x":0.0,"y":0.0,"zoom":1.0},"extra":true}"#
            )
            .is_err()
        );

        assert!(bookmark.is_valid());
        let mut candidate = bookmark.clone();
        candidate.id.clear();
        assert!(!candidate.is_valid());
        candidate.id = "x".repeat(81);
        assert!(!candidate.is_valid());
        candidate.id = "x".repeat(80);
        assert!(candidate.is_valid());

        candidate.id = "bm-1".into();
        candidate.name = "   ".into();
        assert!(!candidate.is_valid());
        candidate.name = "bad\nname".into();
        assert!(!candidate.is_valid());
        candidate.name = "x".repeat(MAX_BOOKMARK_NAME);
        assert!(candidate.is_valid());
        candidate.name = "x".repeat(MAX_BOOKMARK_NAME + 1);
        assert!(!candidate.is_valid());
        candidate.name = "é".repeat(MAX_BOOKMARK_NAME);
        assert!(candidate.is_valid());
        candidate.name = "é".repeat(MAX_BOOKMARK_NAME + 1);
        assert!(!candidate.is_valid());

        for (x, y, zoom) in [
            (f32::NAN, 0.0, 1.0),
            (0.0, f32::INFINITY, 1.0),
            (0.0, 0.0, f32::NAN),
            (0.0, 0.0, f32::INFINITY),
            (0.0, 0.0, 0.0),
            (0.0, 0.0, -1.0),
        ] {
            let invalid = ViewportBookmark {
                id: "bm-1".into(),
                name: "Overview".into(),
                viewport: Viewport { x, y, zoom },
            };
            assert!(
                !invalid.is_valid(),
                "expected invalid viewport ({x}, {y}, {zoom})"
            );
        }
    }

    #[test]
    fn collaborator_presence_round_trips_defaults_and_rejects_unknown_fields() {
        let collaborator = CollaboratorPresence {
            id: "collab-1".into(),
            name: "Ada Lovelace".into(),
            color: 0x3b82f6,
            cursor: Some(FlowPoint::new(12.5, -4.0)),
            selection: vec!["node-a".into(), "node-b".into()],
            viewport: Some(Viewport {
                x: 10.0,
                y: 20.0,
                zoom: 1.25,
            }),
        };
        assert!(collaborator.is_valid());
        let json = serde_json::to_string(&collaborator).unwrap();
        let decoded: CollaboratorPresence = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, collaborator);

        let minimal = CollaboratorPresence {
            id: "collab-2".into(),
            name: "Grace".into(),
            color: 0,
            cursor: None,
            selection: Vec::new(),
            viewport: None,
        };
        let json = serde_json::to_string(&minimal).unwrap();
        assert!(!json.contains("cursor"));
        assert!(!json.contains("selection"));
        assert!(!json.contains("viewport"));
        let decoded: CollaboratorPresence =
            serde_json::from_str(r#"{"id":"collab-2","name":"Grace","color":0}"#).unwrap();
        assert_eq!(decoded, minimal);

        assert!(
            serde_json::from_str::<CollaboratorPresence>(
                r#"{"id":"collab-2","name":"Grace","color":0,"extra":true}"#
            )
            .is_err()
        );
    }

    #[test]
    fn collaborator_presence_validates_identity_name_cursor_and_viewport() {
        let valid = CollaboratorPresence {
            id: "collab-1".into(),
            name: "Ada Lovelace".into(),
            color: 0x0f766e,
            cursor: None,
            selection: Vec::new(),
            viewport: None,
        };
        assert!(valid.is_valid());

        let mut candidate = valid.clone();
        candidate.id.clear();
        assert!(!candidate.is_valid());
        candidate.id = "x".repeat(81);
        assert!(!candidate.is_valid());
        candidate.id = "x".repeat(80);
        assert!(candidate.is_valid());
        candidate.id = "bad\nid".into();
        assert!(!candidate.is_valid());

        candidate.id = "collab-1".into();
        candidate.name = "   ".into();
        assert!(!candidate.is_valid());
        candidate.name = "  Ada Lovelace  ".into();
        assert!(candidate.is_valid());
        candidate.name = "bad\nname".into();
        assert!(!candidate.is_valid());
        candidate.name = "x".repeat(64);
        assert!(candidate.is_valid());
        candidate.name = "x".repeat(65);
        assert!(!candidate.is_valid());
        candidate.name = "é".repeat(64);
        assert!(candidate.is_valid());
        candidate.name = "é".repeat(65);
        assert!(!candidate.is_valid());

        candidate.name = "Ada".into();
        for (x, y) in [
            (f32::NAN, 0.0),
            (0.0, f32::INFINITY),
            (f32::NEG_INFINITY, 0.0),
            (0.0, f32::NEG_INFINITY),
        ] {
            candidate.cursor = Some(FlowPoint::new(x, y));
            assert!(!candidate.is_valid());
        }
        candidate.cursor = Some(FlowPoint::new(10.0, -20.0));
        assert!(candidate.is_valid());
        candidate.cursor = None;
        assert!(candidate.is_valid());

        for (x, y, zoom) in [
            (f32::NAN, 0.0, 1.0),
            (0.0, f32::INFINITY, 1.0),
            (0.0, 0.0, f32::NAN),
            (0.0, 0.0, f32::INFINITY),
            (0.0, 0.0, 0.0),
            (0.0, 0.0, -1.0),
        ] {
            candidate.viewport = Some(Viewport { x, y, zoom });
            assert!(
                !candidate.is_valid(),
                "expected invalid collaborator viewport ({x}, {y}, {zoom})"
            );
        }
        candidate.viewport = Some(Viewport {
            x: -12.0,
            y: 8.0,
            zoom: 0.5,
        });
        assert!(candidate.is_valid());
    }

    #[test]
    fn collaborator_presence_initials_use_words_or_single_word_prefix() {
        let with_name = |name: &str| CollaboratorPresence {
            id: "c".into(),
            name: name.into(),
            color: 0,
            cursor: None,
            selection: Vec::new(),
            viewport: None,
        };
        assert_eq!(with_name("Ada Lovelace").initials(), "AL");
        assert_eq!(with_name("  grace   brewster   hopper ").initials(), "GB");
        assert_eq!(with_name("ada").initials(), "AD");
        assert_eq!(with_name("x").initials(), "X");
        assert_eq!(with_name("   ").initials(), "");
        assert_eq!(with_name("éclair").initials(), "ÉC");
    }

    #[test]
    fn detail_level_from_zoom_uses_semantic_thresholds_and_non_finite_fallback() {
        assert_eq!(DetailLevel::from_zoom(0.25), DetailLevel::System);
        assert_eq!(DetailLevel::from_zoom(0.54), DetailLevel::System);
        assert_eq!(DetailLevel::from_zoom(0.55), DetailLevel::Service);
        assert_eq!(DetailLevel::from_zoom(0.89), DetailLevel::Service);
        assert_eq!(DetailLevel::from_zoom(0.90), DetailLevel::Detail);
        assert_eq!(DetailLevel::from_zoom(1.5), DetailLevel::Detail);
        assert_eq!(DetailLevel::from_zoom(f32::NAN), DetailLevel::Detail);
        assert_eq!(DetailLevel::from_zoom(f32::INFINITY), DetailLevel::Detail);
        assert_eq!(
            DetailLevel::from_zoom(f32::NEG_INFINITY),
            DetailLevel::Detail
        );
        assert_eq!(DetailLevel::default(), DetailLevel::Detail);
        assert_eq!(DetailLevel::System.label(), "System");
        assert_eq!(DetailLevel::Service.label(), "Service");
        assert_eq!(DetailLevel::Detail.label(), "Detail");
    }

    #[test]
    fn semantic_zoom_resolves_pins_cycles_and_formats_pill_labels() {
        assert_eq!(SemanticZoom::default(), SemanticZoom::Auto);
        assert_eq!(SemanticZoom::Auto.resolve(0.25), DetailLevel::System);
        assert_eq!(SemanticZoom::Auto.resolve(0.7), DetailLevel::Service);
        assert_eq!(SemanticZoom::Auto.resolve(1.5), DetailLevel::Detail);
        assert_eq!(SemanticZoom::Auto.resolve(f32::NAN), DetailLevel::Detail);
        assert_eq!(SemanticZoom::System.resolve(2.0), DetailLevel::System);
        assert_eq!(SemanticZoom::Service.resolve(0.1), DetailLevel::Service);
        assert_eq!(SemanticZoom::Detail.resolve(0.1), DetailLevel::Detail);

        let mut mode = SemanticZoom::Auto;
        for expected in [
            SemanticZoom::System,
            SemanticZoom::Service,
            SemanticZoom::Detail,
            SemanticZoom::Auto,
        ] {
            mode = mode.next();
            assert_eq!(mode, expected);
        }

        assert_eq!(SemanticZoom::Auto.label(), "Auto");
        assert_eq!(SemanticZoom::System.label(), "System");
        assert_eq!(SemanticZoom::Service.label(), "Service");
        assert_eq!(SemanticZoom::Detail.label(), "Detail");
        assert!(!SemanticZoom::Auto.is_pinned());
        assert!(SemanticZoom::System.is_pinned());
        assert!(SemanticZoom::Service.is_pinned());
        assert!(SemanticZoom::Detail.is_pinned());
        assert_eq!(SemanticZoom::Auto.pill_label(0.25), "Auto · System");
        assert_eq!(SemanticZoom::Auto.pill_label(0.7), "Auto · Service");
        assert_eq!(SemanticZoom::Auto.pill_label(1.5), "Auto · Detail");
        assert_eq!(SemanticZoom::System.pill_label(1.5), "System");
        assert_eq!(SemanticZoom::Service.pill_label(0.1), "Service");
        assert_eq!(SemanticZoom::Detail.pill_label(0.1), "Detail");
    }

    #[test]
    fn layer_flags_default_false_are_omitted_and_round_trip() {
        let node = FlowNode::new("n", 0., 0.);
        assert!(!node.user_hidden);
        assert!(!node.locked);
        let default_json = serde_json::to_string(&node).unwrap();
        assert!(!default_json.contains("user_hidden"));
        assert!(!default_json.contains("locked"));
        let decoded: FlowNode = serde_json::from_str(&default_json).unwrap();
        assert!(!decoded.user_hidden);
        assert!(!decoded.locked);

        let flags = FlowNode::new("flags", 10., 20.)
            .user_hidden(true)
            .locked(true);
        assert!(flags.user_hidden);
        assert!(flags.locked);
        assert!(!flags.can_start_drag_at(0.0));
        assert!(FlowNode::new("default", 0., 0.).can_start_drag_at(0.0));
        let json = serde_json::to_string(&flags).unwrap();
        assert!(json.contains("\"user_hidden\":true"));
        assert!(json.contains("\"locked\":true"));
        let decoded: FlowNode = serde_json::from_str(&json).unwrap();
        assert!(decoded.user_hidden);
        assert!(decoded.locked);
        assert_eq!(decoded, flags);

        let unlocked = FlowNode::new("unlocked", 0., 0.)
            .user_hidden(false)
            .locked(false);
        assert!(unlocked.can_start_drag_at(0.0));
        assert_ne!(LayerOrder::Front, LayerOrder::Back);
        assert_eq!(LayerOrder::Forward, LayerOrder::Forward);
    }

    #[test]
    fn semantic_zoom_types_serde_round_trip_lowercase() {
        for (level, encoded) in [
            (DetailLevel::System, r#""system""#),
            (DetailLevel::Service, r#""service""#),
            (DetailLevel::Detail, r#""detail""#),
        ] {
            let json = serde_json::to_string(&level).unwrap();
            assert_eq!(json, encoded);
            let decoded: DetailLevel = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, level);
        }
        for (mode, encoded) in [
            (SemanticZoom::Auto, r#""auto""#),
            (SemanticZoom::System, r#""system""#),
            (SemanticZoom::Service, r#""service""#),
            (SemanticZoom::Detail, r#""detail""#),
        ] {
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(json, encoded);
            let decoded: SemanticZoom = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, mode);
        }
    }

    #[test]
    fn edge_label_placement_and_extra_labels_omit_defaults_and_round_trip() {
        let edge = FlowEdge::new("e", "a", "b");
        assert_eq!(edge.label_placement, None);
        assert!(edge.extra_labels.is_empty());
        let default_json = serde_json::to_string(&edge).unwrap();
        assert!(!default_json.contains("label_placement"));
        assert!(!default_json.contains("extra_labels"));
        let decoded: FlowEdge = serde_json::from_str(&default_json).unwrap();
        assert_eq!(decoded, edge);

        assert_eq!(
            EdgeLabelPlacement::default(),
            EdgeLabelPlacement {
                t: 0.5,
                offset_x: 0.0,
                offset_y: 0.0,
            }
        );
        assert!(EdgeLabelPlacement::default().is_valid());
        for invalid in [
            EdgeLabelPlacement {
                t: f32::NAN,
                ..Default::default()
            },
            EdgeLabelPlacement {
                t: 1.01,
                ..Default::default()
            },
            EdgeLabelPlacement {
                t: 0.5,
                offset_x: 401.0,
                offset_y: 0.0,
            },
            EdgeLabelPlacement {
                t: 0.5,
                offset_x: 0.0,
                offset_y: f32::INFINITY,
            },
        ] {
            assert!(!invalid.is_valid());
        }

        let extra = EdgeLabel::new("lbl-1", "1:N", 0.3);
        assert!(extra.is_valid());
        assert_eq!(extra.offset_x, 0.0);
        assert_eq!(extra.offset_y, 0.0);
        assert!(!EdgeLabel::new("", "x", 0.5).is_valid());
        assert!(!EdgeLabel::new("lbl-2", "x", 2.0).is_valid());

        let populated = edge
            .label("RPC")
            .label_placement(EdgeLabelPlacement {
                t: 0.25,
                offset_x: 12.0,
                offset_y: -4.0,
            })
            .extra_labels(vec![extra.clone()]);
        let json = serde_json::to_string(&populated).unwrap();
        assert!(json.contains("label_placement"));
        assert!(json.contains("extra_labels"));
        let decoded: FlowEdge = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, populated);
        assert_eq!(decoded.extra_labels, vec![extra]);

        let decoded_label: EdgeLabel = serde_json::from_str(r#"{"id":"x","text":"y"}"#).unwrap();
        assert_eq!(decoded_label.t, 0.5);
        assert_eq!((decoded_label.offset_x, decoded_label.offset_y), (0.0, 0.0));
        assert!(
            !serde_json::to_string(&decoded_label)
                .unwrap()
                .contains("offset_x")
        );
        assert!(serde_json::from_str::<EdgeLabelPlacement>(r#"{"t":0.5,"extra":1}"#).is_err());
        assert!(serde_json::from_str::<EdgeLabel>(r#"{"id":"x","text":"y","extra":1}"#).is_err());
    }

    fn valid_component_def() -> ComponentDef {
        ComponentDef {
            id: "comp-1".into(),
            name: "Card".into(),
            node_type: Some("service".into()),
            shape: Some(NodeShape::RoundedRect),
            label: "Orders".into(),
            fill_color: Some(0x112233),
            stroke_color: Some(0x445566),
            shape_style: ShapeStyle {
                stroke_width: Some(2),
                opacity: 80,
                radius: Some(12),
            },
            text_style: TextStyle {
                font: TextFont::Mono,
                size: TextSize::Large,
                align: TextAlign::Left,
                bold: true,
                italic: false,
            },
            frame_style: FrameStyle {
                padding: 16,
                ..FrameStyle::default()
            },
            semantic_role: None,
            width: 240.0,
            height: 120.0,
            handles: vec![
                HandleDef::target(HandlePosition::Left).id("in"),
                HandleDef::source(HandlePosition::Right).id("out"),
            ],
        }
    }

    #[test]
    fn component_id_and_name_validation_rejects_invalid_inputs() {
        assert!(is_valid_component_id("comp-1"));
        assert!(is_valid_component_id("Card_2"));
        assert!(is_valid_component_id(&"a".repeat(MAX_COMPONENT_ID_LEN)));
        assert!(!is_valid_component_id(""));
        assert!(!is_valid_component_id(" comp"));
        assert!(!is_valid_component_id("comp "));
        assert!(!is_valid_component_id("comp/1"));
        assert!(!is_valid_component_id("comp 1"));
        assert!(!is_valid_component_id("comp\n1"));
        assert!(!is_valid_component_id(
            &"a".repeat(MAX_COMPONENT_ID_LEN + 1)
        ));

        assert!(is_valid_component_name("Service card"));
        assert!(is_valid_component_name(&"é".repeat(MAX_COMPONENT_NAME_LEN)));
        assert!(!is_valid_component_name(""));
        assert!(!is_valid_component_name(" Card"));
        assert!(!is_valid_component_name("Card "));
        assert!(!is_valid_component_name("Ca\trd"));
        assert!(!is_valid_component_name("Ca\nrd"));
        assert!(!is_valid_component_name(
            &"é".repeat(MAX_COMPONENT_NAME_LEN + 1)
        ));
    }

    #[test]
    fn component_overrides_flags_helper_methods_and_serde() {
        let defaults = ComponentOverrides::default();
        assert!(defaults.is_empty());
        assert_eq!(defaults.count(), 0);
        let json = serde_json::to_string(&defaults).unwrap();
        assert_eq!(json, "{}");
        let decoded: ComponentOverrides = serde_json::from_str("{}").unwrap();
        assert_eq!(decoded, defaults);

        let all = ComponentOverrides {
            label: true,
            fill: true,
            stroke: true,
            style: true,
            text: true,
            frame: true,
            size: true,
        };
        assert!(!all.is_empty());
        assert_eq!(all.count(), 7);
        let decoded: ComponentOverrides = serde_json::from_str(
            r#"{"label":true,"fill":true,"stroke":true,"style":true,"text":true,"frame":true,"size":true}"#,
        )
        .unwrap();
        assert_eq!(decoded, all);
        let json = serde_json::to_string(&all).unwrap();
        assert!(json.contains(r#""label":true"#));
        assert!(json.contains(r#""size":true"#));

        let partial: ComponentOverrides =
            serde_json::from_str(r#"{"fill":true,"size":true}"#).unwrap();
        assert!(!partial.is_empty());
        assert_eq!(partial.count(), 2);
        assert!(partial.fill && partial.size);
        assert!(!partial.label && !partial.stroke && !partial.style);
        assert!(!partial.text && !partial.frame);

        let mut cleared = partial;
        cleared.clear();
        assert!(cleared.is_empty());
        assert_eq!(cleared.count(), 0);

        assert!(serde_json::from_str::<ComponentOverrides>(r#"{"label":true,"extra":1}"#).is_err());
        assert!(serde_json::from_str::<ComponentOverrides>(r#"{"extra":true}"#).is_err());
        assert!(serde_json::from_str::<ComponentOverrides>(r#"{"label":"yes"}"#).is_err());
    }

    #[test]
    fn component_def_validates_and_round_trips() {
        let def = valid_component_def();
        assert!(def.is_valid());
        let json = serde_json::to_string(&def).unwrap();
        let decoded: ComponentDef = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, def);

        let minimal = ComponentDef {
            id: "comp-2".into(),
            name: "Minimal".into(),
            node_type: None,
            shape: None,
            label: SharedString::default(),
            fill_color: None,
            stroke_color: None,
            shape_style: ShapeStyle::default(),
            text_style: TextStyle::default(),
            frame_style: FrameStyle::default(),
            semantic_role: None,
            width: 160.0,
            height: 56.0,
            handles: Vec::new(),
        };
        assert!(minimal.is_valid());
        let minimal_json = serde_json::to_string(&minimal).unwrap();
        assert!(!minimal_json.contains("node_type"));
        assert!(!minimal_json.contains("shape_style"));
        assert!(!minimal_json.contains("text_style"));
        assert!(!minimal_json.contains("frame_style"));
        assert!(!minimal_json.contains("handles"));

        for candidate in [
            ComponentDef {
                id: "bad id".into(),
                ..def.clone()
            },
            ComponentDef {
                id: "a".repeat(MAX_COMPONENT_ID_LEN + 1),
                ..def.clone()
            },
            ComponentDef {
                name: " Bad".into(),
                ..def.clone()
            },
            ComponentDef {
                name: "a".repeat(MAX_COMPONENT_NAME_LEN + 1),
                ..def.clone()
            },
            ComponentDef {
                width: 31.9,
                ..def.clone()
            },
            ComponentDef {
                width: 4096.1,
                ..def.clone()
            },
            ComponentDef {
                width: f32::NAN,
                ..def.clone()
            },
            ComponentDef {
                height: 23.9,
                ..def.clone()
            },
            ComponentDef {
                height: 4096.1,
                ..def.clone()
            },
            ComponentDef {
                height: f32::INFINITY,
                ..def.clone()
            },
            ComponentDef {
                frame_style: FrameStyle {
                    padding: MAX_FRAME_PADDING + 1,
                    ..FrameStyle::default()
                },
                ..def.clone()
            },
            ComponentDef {
                handles: vec![HandleDef::source(HandlePosition::Left); MAX_NODE_HANDLES + 1],
                ..def.clone()
            },
            ComponentDef {
                handles: vec![
                    HandleDef::source(HandlePosition::Left).id("dup"),
                    HandleDef::source(HandlePosition::Right).id("dup"),
                ],
                ..def.clone()
            },
            ComponentDef {
                handles: vec![HandleDef::source(HandlePosition::Left).id(" bad")],
                ..def.clone()
            },
        ] {
            assert!(!candidate.is_valid(), "{candidate:?} should be invalid");
        }

        // Unnamed handles are ignored by the duplicate check; same name across
        // different handle types is distinct.
        let valid = ComponentDef {
            handles: vec![
                HandleDef::source(HandlePosition::Left),
                HandleDef::source(HandlePosition::Right),
                HandleDef::target(HandlePosition::Left).id("in"),
                HandleDef::source(HandlePosition::Right).id("in"),
            ],
            ..def.clone()
        };
        assert!(valid.is_valid());

        let unknown = json.replacen('{', r#"{"extra":1,"#, 1);
        assert!(serde_json::from_str::<ComponentDef>(&unknown).is_err());
        assert!(serde_json::from_str::<ComponentDef>(r#"{"id":"comp","name":"N"}"#).is_err());
    }

    #[test]
    fn flow_node_component_fields_omit_defaults_and_round_trip() {
        let default_node = FlowNode::new("n", 10., 20.);
        assert_eq!(default_node.component_id, None);
        assert!(default_node.component_overrides.is_empty());
        let default_json = serde_json::to_string(&default_node).unwrap();
        assert!(!default_json.contains("component_id"));
        assert!(!default_json.contains("component_overrides"));
        let decoded: FlowNode = serde_json::from_str(&default_json).unwrap();
        assert_eq!(decoded.component_id, None);
        assert_eq!(decoded.component_overrides, ComponentOverrides::default());

        let overrides = ComponentOverrides {
            label: true,
            size: true,
            ..ComponentOverrides::default()
        };
        let instance = FlowNode::new("n", 10., 20.)
            .component_id("comp-1")
            .component_overrides(overrides);
        assert_eq!(instance.component_id.as_deref(), Some("comp-1"));
        assert_eq!(instance.component_overrides, overrides);
        let json = serde_json::to_string(&instance).unwrap();
        assert!(json.contains(r#""component_id":"comp-1""#));
        assert!(json.contains(r#""component_overrides":{"label":true,"size":true}"#));
        let decoded: FlowNode = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, instance);

        let locked = FlowNode::new("locked", 0., 0.).locked(true);
        assert!(!locked.can_be_component());
        let hidden = FlowNode::new("hidden", 0., 0.).user_hidden(true);
        assert!(!hidden.can_be_component());
        let mut hidden_flag = FlowNode::new("hidden-flag", 0., 0.);
        hidden_flag.hidden = true;
        assert!(!hidden_flag.can_be_component());
        let mut ink = FlowNode::new("ink", 0., 0.);
        ink.stroke_points.push(FlowPoint::new(0.5, 0.5));
        assert!(!ink.can_be_component());
        assert!(FlowNode::new("plain", 0., 0.).can_be_component());
    }

    #[test]
    fn component_def_captures_computes_and_applies_instance_fields() {
        let mut master = FlowNode::new("master", 0., 0.)
            .node_type("service")
            .label("Orders")
            .shape(NodeShape::RoundedRect)
            .fill_color(0x112233)
            .stroke_color(0x445566)
            .text_style(TextStyle {
                bold: true,
                ..TextStyle::default()
            })
            .frame_style(FrameStyle {
                padding: 16,
                ..FrameStyle::default()
            })
            .handles(vec![HandleDef::target(HandlePosition::Left).id("in")]);
        master.shape_style = ShapeStyle {
            stroke_width: Some(2),
            opacity: 80,
            radius: Some(12),
        };
        master.width = Some(240.0);
        master.height = Some(120.0);
        master.measured_width = Some(gpui::px(999.0));
        master.measured_height = Some(gpui::px(999.0));

        let def = ComponentDef::from_node("comp-1".into(), "Card".into(), &master);
        assert!(def.is_valid());
        assert_eq!(def.node_type.as_deref(), Some("service"));
        assert_eq!(def.shape, Some(NodeShape::RoundedRect));
        assert_eq!(def.label.as_ref(), "Orders");
        assert_eq!(
            (def.fill_color, def.stroke_color),
            (Some(0x112233), Some(0x445566))
        );
        assert_eq!(def.width, 240.0);
        assert_eq!(def.height, 120.0);
        assert_eq!(def.handles, master.handles);

        let mut instance = master.clone();
        assert!(def.compute_overrides(&instance).is_empty());

        instance.label = "Custom".into();
        instance.fill_color = Some(0x000000);
        instance.stroke_color = Some(0xffffff);
        instance.shape_style.opacity = 50;
        instance.text_style.italic = true;
        instance.frame_style.gap = 64;
        instance.width = Some(300.0);
        let overrides = def.compute_overrides(&instance);
        assert_eq!(
            overrides,
            ComponentOverrides {
                label: true,
                fill: true,
                stroke: true,
                style: true,
                text: true,
                frame: true,
                size: true,
            }
        );
        assert_eq!(overrides.count(), 7);

        // Applying with all flags set preserves every instance value.
        let mut overridden = instance.clone();
        def.apply_to_node(&mut overridden, overrides);
        assert_eq!(overridden.label.as_ref(), "Custom");
        assert_eq!(overridden.fill_color, Some(0x000000));
        assert_eq!(overridden.stroke_color, Some(0xffffff));
        assert_eq!(overridden.shape_style.opacity, 50);
        assert!(overridden.text_style.italic);
        assert_eq!(overridden.frame_style.gap, 64);
        assert_eq!(overridden.dimensions(), (300.0, 120.0));

        // Applying with no flags resets every field to master values.
        def.apply_to_node(&mut overridden, ComponentOverrides::default());
        assert_eq!(overridden.label.as_ref(), "Orders");
        assert_eq!(overridden.fill_color, Some(0x112233));
        assert_eq!(overridden.stroke_color, Some(0x445566));
        assert_eq!(overridden.shape_style, def.shape_style);
        assert_eq!(overridden.text_style, def.text_style);
        assert_eq!(overridden.frame_style, def.frame_style);
        assert_eq!(overridden.width, Some(240.0));
        assert_eq!(overridden.height, Some(120.0));
        assert_eq!(overridden.measured_width, None);
        assert_eq!(overridden.measured_height, None);
        assert!(def.compute_overrides(&overridden).is_empty());

        // A partial override keeps only the selected field, including close
        // size differences within half a pixel.
        let mut near = master.clone();
        near.width = Some(240.4);
        assert!(!def.compute_overrides(&near).size);
        near.width = Some(240.6);
        assert!(def.compute_overrides(&near).size);
    }
}
#[cfg(test)]
mod trunk_id_tests {
    use super::*;

    #[test]
    fn trunk_id_validation_rejects_empty_oversized_and_control_characters() {
        assert!(is_valid_trunk_id("trunk::a::b::right::left"));
        assert!(!is_valid_trunk_id(""));
        assert!(!is_valid_trunk_id("trunk\nid"));
        assert!(!is_valid_trunk_id("trunk\u{7}id"));
        assert!(is_valid_trunk_id(&"x".repeat(MAX_TRUNK_ID_LEN)));
        assert!(!is_valid_trunk_id(&"x".repeat(MAX_TRUNK_ID_LEN + 1)));
    }
}

#[cfg(test)]
mod cardinality_port_tests {
    use super::*;

    #[test]
    fn cardinality_validation_and_cycle_cover_presets_and_custom_values() {
        assert_eq!(CARDINALITY_CYCLE, ["", "1", "0..1", "1..*", "0..*", "*"]);
        for value in ["1", "0..1", "1..*", "0..*", "*", "custom"] {
            assert!(is_valid_cardinality(value), "{value} should be valid");
        }
        assert!(is_valid_cardinality(&"x".repeat(MAX_CARDINALITY_LEN)));
        for invalid in [
            String::new(),
            " 1".to_string(),
            "1 ".to_string(),
            "1\n".to_string(),
            "1\u{7}".to_string(),
            "x".repeat(MAX_CARDINALITY_LEN + 1),
        ] {
            assert!(
                !is_valid_cardinality(&invalid),
                "{invalid:?} should be invalid"
            );
        }

        assert_eq!(next_cardinality(None), Some("1"));
        assert_eq!(next_cardinality(Some("1")), Some("0..1"));
        assert_eq!(next_cardinality(Some("0..1")), Some("1..*"));
        assert_eq!(next_cardinality(Some("1..*")), Some("0..*"));
        assert_eq!(next_cardinality(Some("0..*")), Some("*"));
        assert_eq!(next_cardinality(Some("*")), None);
        assert_eq!(next_cardinality(Some("custom")), None);
        assert_eq!(next_cardinality(Some("")), None);
    }

    #[test]
    fn handle_id_validation_and_world_positions_share_slot_math() {
        assert!(is_valid_handle_id("in"));
        assert!(is_valid_handle_id(&"x".repeat(MAX_HANDLE_ID_LEN)));
        for invalid in [
            String::new(),
            " in".to_string(),
            "in ".to_string(),
            "in\n".to_string(),
            "in\u{7}".to_string(),
            "x".repeat(MAX_HANDLE_ID_LEN + 1),
        ] {
            assert!(
                !is_valid_handle_id(&invalid),
                "{invalid:?} should be invalid"
            );
        }

        let mut node = FlowNode::new("n", 100.0, 50.0).size(200.0, 100.0);
        node.handles = vec![
            HandleDef::source(HandlePosition::Right).id("out-a"),
            HandleDef::source(HandlePosition::Right).id("out-b"),
            HandleDef::target(HandlePosition::Top).id("input"),
        ];
        assert_eq!(crate::store::FlowState::handle_slot_fraction(1, 0), 0.5);
        assert_eq!(crate::store::FlowState::handle_slot_fraction(2, 0), 0.14);
        assert_eq!(crate::store::FlowState::handle_slot_fraction(2, 1), 0.86);
        assert_eq!(
            handle_world_position(&node, &node.handles[0], 0, 2),
            FlowPoint::new(300.0, 64.0)
        );
        assert_eq!(
            node_handle_world_position(&node, 1),
            Some(FlowPoint::new(300.0, 136.0))
        );
        assert_eq!(
            node_handle_world_position(&node, 2),
            Some(FlowPoint::new(200.0, 50.0))
        );
        assert_eq!(node_handle_world_position(&node, 3), None);
    }

    #[test]
    fn edge_cardinalities_omit_none_and_round_trip_when_set() {
        let edge = FlowEdge::new("e", "a", "b");
        assert_eq!(edge.source_cardinality, None);
        assert_eq!(edge.target_cardinality, None);
        let json = serde_json::to_string(&edge).unwrap();
        assert!(!json.contains("source_cardinality"));
        assert!(!json.contains("target_cardinality"));
        let decoded: FlowEdge = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, edge);

        let filled = FlowEdge::new("e", "a", "b")
            .source_cardinality("1")
            .target_cardinality("0..*");
        assert_eq!(filled.source_cardinality.as_deref(), Some("1"));
        assert_eq!(filled.target_cardinality.as_deref(), Some("0..*"));
        let json = serde_json::to_string(&filled).unwrap();
        assert!(json.contains(r#""source_cardinality":"1""#));
        assert!(json.contains(r#""target_cardinality":"0..*""#));
        let decoded: FlowEdge = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, filled);
    }
}

#[cfg(test)]
mod layout_constraint_tests {
    use super::*;

    #[test]
    fn flow_node_pinned_flag_omits_default_round_trips_and_stays_draggable() {
        let default_node = FlowNode::new("n", 10., 20.);
        assert!(!default_node.pinned);
        let default_json = serde_json::to_string(&default_node).unwrap();
        assert!(!default_json.contains("pinned"));
        let decoded: FlowNode = serde_json::from_str(&default_json).unwrap();
        assert!(!decoded.pinned);

        let pinned = FlowNode::new("n", 10., 20.).pinned(true);
        assert!(pinned.pinned);
        assert!(!pinned.locked);
        assert!(pinned.draggable);
        assert!(pinned.can_start_drag_at(0.0));
        assert!(pinned.can_start_drag_at(12.0));
        let json = serde_json::to_string(&pinned).unwrap();
        assert!(json.contains(r#""pinned":true"#));
        let decoded: FlowNode = serde_json::from_str(&json).unwrap();
        assert!(decoded.pinned);
        assert_eq!(decoded, pinned);

        let locked_pinned = FlowNode::new("n", 10., 20.).pinned(true).locked(true);
        assert!(locked_pinned.pinned);
        assert!(!locked_pinned.can_start_drag_at(0.0));

        let repinned = FlowNode::new("n", 0., 0.).pinned(true).pinned(false);
        assert!(!repinned.pinned);
        assert!(!serde_json::to_string(&repinned).unwrap().contains("pinned"));
    }

    #[test]
    fn flow_node_link_page_omits_default_and_round_trips_when_set() {
        let default_node = FlowNode::new("n", 10., 20.);
        assert_eq!(default_node.link_page, None);
        let default_json = serde_json::to_string(&default_node).unwrap();
        assert!(!default_json.contains("link_page"));
        let decoded: FlowNode = serde_json::from_str(&default_json).unwrap();
        assert_eq!(decoded.link_page, None);

        let linked = FlowNode::new("n", 10., 20.).link_page("page-payments");
        assert_eq!(linked.link_page.as_deref(), Some("page-payments"));
        let json = serde_json::to_string(&linked).unwrap();
        assert!(json.contains(r#""link_page":"page-payments""#));
        let decoded: FlowNode = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, linked);
    }

    #[test]
    fn text_style_serde_omits_defaults_round_trips_and_rejects_unknown_fields() {
        let default_node = FlowNode::new("n", 10., 20.);
        assert_eq!(default_node.text_style, TextStyle::default());
        assert!(default_node.text_style.is_default());
        let default_json = serde_json::to_string(&default_node).unwrap();
        assert!(!default_json.contains("text_style"));
        let decoded: FlowNode = serde_json::from_str(&default_json).unwrap();
        assert_eq!(decoded.text_style, TextStyle::default());

        let style = TextStyle {
            font: TextFont::Mono,
            size: TextSize::XLarge,
            align: TextAlign::Left,
            bold: true,
            italic: true,
        };
        let styled = FlowNode::new("n", 10., 20.)
            .label("Orders")
            .text_style(style);
        let json = serde_json::to_string(&styled).unwrap();
        assert!(json.contains(
            r#""text_style":{"font":"mono","size":"xlarge","align":"left","bold":true,"italic":true}"#
        ));
        let decoded: FlowNode = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.text_style, style);
        assert_eq!(decoded, styled);

        assert!(serde_json::from_str::<TextStyle>(r#"{"font":"sans"}"#).is_ok());
        assert!(serde_json::from_str::<TextStyle>(r#"{"font":"serif"}"#).is_err());
        assert!(serde_json::from_str::<TextStyle>(r#"{"weight":700}"#).is_err());
        assert!(serde_json::from_str::<TextStyle>(r#"{"align":"justify"}"#).is_err());

        assert_eq!(TextFont::default().label(), "Auto");
        assert_eq!(TextFont::Hand.label(), "Hand");
        assert_eq!(TextSize::Small.scale(), 0.85);
        assert_eq!(TextSize::default().scale(), 1.0);
        assert_eq!(TextSize::Large.short_label(), "L");
        assert_eq!(TextSize::XLarge.short_label(), "XL");
        assert_eq!(TextAlign::default().label(), "Center");
        assert_eq!(TextAlign::Right.label(), "Right");
    }

    #[test]
    fn page_id_and_name_validation_rejects_invalid_inputs() {
        assert!(is_valid_page_id("page-payments"));
        assert!(is_valid_page_id("Page_2"));
        assert!(is_valid_page_id(&"a".repeat(MAX_PAGE_ID_LEN)));
        assert!(!is_valid_page_id(""));
        assert!(!is_valid_page_id(" page"));
        assert!(!is_valid_page_id("page "));
        assert!(!is_valid_page_id("page/payments"));
        assert!(!is_valid_page_id("page payments"));
        assert!(!is_valid_page_id("page\npayments"));
        assert!(!is_valid_page_id(&"a".repeat(MAX_PAGE_ID_LEN + 1)));

        assert!(is_valid_page_name("Payments"));
        assert!(is_valid_page_name("Payment flows"));
        assert!(is_valid_page_name(&"é".repeat(MAX_PAGE_NAME_LEN)));
        assert!(!is_valid_page_name(""));
        assert!(!is_valid_page_name(" Payments"));
        assert!(!is_valid_page_name("Payments "));
        assert!(!is_valid_page_name("Pay\tments"));
        assert!(!is_valid_page_name("Pay\nments"));
        assert!(!is_valid_page_name(&"é".repeat(MAX_PAGE_NAME_LEN + 1)));
    }

    #[test]
    fn constraint_kind_ids_labels_and_from_id_round_trip() {
        assert_eq!(ConstraintKind::ALL.len(), 7);
        let expected = [
            ("left_of", "Left of", "Left of"),
            ("right_of", "Right of", "Right of"),
            ("above", "Above", "Above"),
            ("below", "Below", "Below"),
            ("same_row", "Same row", "Same row"),
            ("same_column", "Same column", "Same col"),
            ("relative_offset", "Keep offset", "Offset"),
        ];
        for (kind, (id, label, short)) in ConstraintKind::ALL.into_iter().zip(expected) {
            assert_eq!(kind.id(), id);
            assert_eq!(kind.label(), label);
            assert_eq!(kind.short_label(), short);
            assert_eq!(ConstraintKind::from_id(id), Some(kind));
            assert_eq!(ConstraintKind::from_id(&id.to_uppercase()), None);
            let json = serde_json::to_string(&kind).unwrap();
            assert_eq!(json, format!("\"{id}\""));
            let decoded: ConstraintKind = serde_json::from_str(&json).unwrap();
            assert_eq!(decoded, kind);
        }
        assert_eq!(ConstraintKind::from_id("unknown"), None);
    }

    #[test]
    fn layout_constraint_serde_round_trips_and_validates() {
        let base = LayoutConstraint::new("lc-1", "a", "b", ConstraintKind::LeftOf);
        assert!(base.is_valid());
        let json = serde_json::to_string(&base).unwrap();
        assert!(json.contains(r#""kind":"left_of""#));
        assert!(!json.contains("offset"));
        let decoded: LayoutConstraint = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, base);

        for kind in ConstraintKind::ALL {
            if kind == ConstraintKind::RelativeOffset {
                continue;
            }
            let constraint = LayoutConstraint::new("lc", "a", "b", kind);
            assert!(constraint.is_valid());
            assert!(
                !constraint
                    .clone()
                    .with_offset(FlowPoint::new(10.0, -5.0))
                    .is_valid()
            );
        }

        let offset = LayoutConstraint::new("lc-2", "a", "b", ConstraintKind::RelativeOffset)
            .with_offset(FlowPoint::new(120.5, -48.0));
        assert!(offset.is_valid());
        let json = serde_json::to_string(&offset).unwrap();
        assert!(json.contains(r#""kind":"relative_offset""#));
        assert!(json.contains(r#""offset":{"x":120.5,"y":-48.0}"#));
        let decoded: LayoutConstraint = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, offset);

        assert!(!LayoutConstraint::new("lc", "a", "b", ConstraintKind::RelativeOffset).is_valid());
        for bad_offset in [
            FlowPoint::new(f32::NAN, 0.0),
            FlowPoint::new(0.0, f32::INFINITY),
            FlowPoint::new(1e6 + 1.0, 0.0),
            FlowPoint::new(0.0, -1e6 - 1.0),
        ] {
            assert!(
                !LayoutConstraint::new("lc", "a", "b", ConstraintKind::RelativeOffset)
                    .with_offset(bad_offset)
                    .is_valid()
            );
        }
        assert!(
            LayoutConstraint::new("lc", "a", "b", ConstraintKind::RelativeOffset)
                .with_offset(FlowPoint::new(1e6, -1e6))
                .is_valid()
        );

        assert!(!LayoutConstraint::new("", "a", "b", ConstraintKind::LeftOf).is_valid());
        assert!(
            !LayoutConstraint::new(
                "x".repeat(MAX_CONSTRAINT_ID_LEN + 1),
                "a",
                "b",
                ConstraintKind::LeftOf
            )
            .is_valid()
        );
        assert!(
            LayoutConstraint::new(
                "x".repeat(MAX_CONSTRAINT_ID_LEN),
                "a",
                "b",
                ConstraintKind::LeftOf
            )
            .is_valid()
        );
        assert!(
            !LayoutConstraint::new(
                "lc
1",
                "a",
                "b",
                ConstraintKind::LeftOf
            )
            .is_valid()
        );
        assert!(!LayoutConstraint::new("lc", "a", "a", ConstraintKind::LeftOf).is_valid());
        assert!(!LayoutConstraint::new("lc", "", "b", ConstraintKind::LeftOf).is_valid());
        assert!(!LayoutConstraint::new("lc", "a", "", ConstraintKind::LeftOf).is_valid());

        assert!(
            serde_json::from_str::<LayoutConstraint>(
                r#"{"id":"lc","subject":"a","anchor":"b","kind":"left_of","extra":1}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<LayoutConstraint>(
                r#"{"id":"lc","subject":"a","anchor":"b","kind":"bogus"}"#
            )
            .is_err()
        );
        let missing_offset: LayoutConstraint = serde_json::from_str(
            r#"{"id":"lc","subject":"a","anchor":"b","kind":"relative_offset"}"#,
        )
        .unwrap();
        assert!(!missing_offset.is_valid());
    }

    #[test]
    fn frame_style_defaults_validate_bounds_and_measure_title_clearance() {
        let default = FrameStyle::default();
        assert_eq!(default.padding, DEFAULT_FRAME_PADDING);
        assert_eq!(default.gap, DEFAULT_FRAME_GAP);
        assert_eq!(default.title, FrameTitleStyle::Inline);
        assert_eq!(default.background, FrameBackground::Tinted);
        assert_eq!(default.reflow, FrameReflow::None);
        assert!(default.is_default());
        assert!(default.is_valid());
        assert_eq!(FRAME_HEADER_HEIGHT, 36.0);
        assert_eq!(MIN_FRAME_WIDTH, 160.0);
        assert_eq!(MIN_FRAME_HEIGHT, 96.0);

        let titles = [
            (FrameTitleStyle::Inline, 32.0),
            (FrameTitleStyle::Banner, 38.0),
            (FrameTitleStyle::Pill, 32.0),
            (FrameTitleStyle::Hidden, 0.0),
        ];
        for (title, clearance) in titles {
            let style = FrameStyle {
                padding: 16,
                title,
                ..default
            };
            assert_eq!(style.header_clearance(), clearance);
            assert_eq!(style.top_inset(), clearance + 16.0);
        }

        assert!(
            FrameStyle {
                padding: MAX_FRAME_PADDING,
                ..default
            }
            .is_valid()
        );
        assert!(
            !FrameStyle {
                padding: MAX_FRAME_PADDING + 1,
                ..default
            }
            .is_valid()
        );
        assert!(
            FrameStyle {
                gap: MIN_FRAME_GAP,
                ..default
            }
            .is_valid()
        );
        assert!(
            FrameStyle {
                gap: MAX_FRAME_GAP,
                ..default
            }
            .is_valid()
        );
        assert!(
            !FrameStyle {
                gap: MIN_FRAME_GAP - 1,
                ..default
            }
            .is_valid()
        );
        assert!(
            !FrameStyle {
                gap: MAX_FRAME_GAP + 1,
                ..default
            }
            .is_valid()
        );
    }

    #[test]
    fn frame_style_serde_round_trips_omits_defaults_and_rejects_unknown_fields() {
        let default_style = FrameStyle::default();
        let style = FrameStyle {
            padding: 32,
            gap: 12,
            title: FrameTitleStyle::Banner,
            background: FrameBackground::Solid,
            reflow: FrameReflow::Grid,
        };
        let json = serde_json::to_string(&style).unwrap();
        assert_eq!(
            json,
            r#"{"padding":32,"gap":12,"title":"banner","background":"solid","reflow":"grid"}"#
        );
        assert_eq!(serde_json::from_str::<FrameStyle>(&json).unwrap(), style);

        let partial: FrameStyle =
            serde_json::from_str(r#"{"title":"pill","reflow":"column"}"#).unwrap();
        assert_eq!(partial.padding, DEFAULT_FRAME_PADDING);
        assert_eq!(partial.gap, DEFAULT_FRAME_GAP);
        assert_eq!(partial.title, FrameTitleStyle::Pill);
        assert_eq!(partial.background, FrameBackground::Tinted);
        assert_eq!(partial.reflow, FrameReflow::Column);

        assert!(serde_json::from_str::<FrameStyle>(r#"{"padding":24,"extra":1}"#).is_err());
        assert_eq!(
            serde_json::from_str::<FrameTitleStyle>(r#""hidden""#).unwrap(),
            FrameTitleStyle::Hidden
        );
        assert_eq!(
            serde_json::from_str::<FrameBackground>(r#""none""#).unwrap(),
            FrameBackground::None
        );
        assert_eq!(
            serde_json::from_str::<FrameReflow>(r#""row""#).unwrap(),
            FrameReflow::Row
        );

        let default_node = FlowNode::new("n", 0.0, 0.0);
        let node_json = serde_json::to_string(&default_node).unwrap();
        assert!(!node_json.contains("frame_style"));
        let decoded: FlowNode = serde_json::from_str(&node_json).unwrap();
        assert_eq!(decoded.frame_style, default_style);

        let styled = FlowNode::new("f", 10.0, 20.0)
            .node_type("Boundary")
            .frame_style(style);
        let styled_json = serde_json::to_string(&styled).unwrap();
        assert!(styled_json.contains("\"frame_style\""));
        let decoded_styled: FlowNode = serde_json::from_str(&styled_json).unwrap();
        assert_eq!(decoded_styled.frame_style, style);

        let mut value: serde_json::Value = serde_json::from_str(&styled_json).unwrap();
        value.as_object_mut().unwrap().remove("frame_style");
        let without_frame: FlowNode = serde_json::from_value(value).unwrap();
        assert_eq!(without_frame.frame_style, default_style);
    }

    fn valid_frame() -> PresentationFrame {
        PresentationFrame {
            id: "slide-1".into(),
            title: "Overview".into(),
            notes: "First frame\nwith notes".into(),
            viewport: Some(Viewport {
                x: 12.0,
                y: -8.0,
                zoom: 1.25,
            }),
            target_node: Some("gateway".into()),
            reveal_nodes: vec!["gateway".into(), "api".into()],
            progressive: true,
            journey_edges: vec!["e1".into(), "e2".into()],
        }
    }

    #[test]
    fn presentation_frame_serde_round_trips_omits_defaults_and_rejects_unknown_fields() {
        let frame = valid_frame();
        let json = serde_json::to_string(&frame).unwrap();
        assert_eq!(
            serde_json::from_str::<PresentationFrame>(&json).unwrap(),
            frame
        );

        let minimal = PresentationFrame {
            id: "slide-2".into(),
            title: "Minimal".into(),
            notes: String::new(),
            viewport: None,
            target_node: None,
            reveal_nodes: Vec::new(),
            progressive: false,
            journey_edges: Vec::new(),
        };
        let minimal_json = serde_json::to_string(&minimal).unwrap();
        assert_eq!(minimal_json, r#"{"id":"slide-2","title":"Minimal"}"#);
        assert_eq!(
            serde_json::from_str::<PresentationFrame>(r#"{"id":"slide-2","title":"Minimal"}"#)
                .unwrap(),
            minimal
        );

        assert!(
            serde_json::from_str::<PresentationFrame>(r#"{"id":"x","title":"X","unknown":true}"#)
                .is_err()
        );
    }

    #[test]
    fn presentation_frame_validation_rejects_out_of_range_values() {
        let frame = valid_frame();
        assert!(frame.is_valid());

        let mut invalid = frame.clone();
        invalid.id = String::new();
        assert!(!invalid.is_valid());
        invalid.id = " bad".into();
        assert!(!invalid.is_valid());
        invalid.id = "bad\nid".into();
        assert!(!invalid.is_valid());
        invalid.id = "x".repeat(81);
        assert!(!invalid.is_valid());

        let mut invalid = frame.clone();
        invalid.title = "   ".into();
        assert!(!invalid.is_valid());
        invalid.title = " Title".into();
        assert!(!invalid.is_valid());
        invalid.title = "Ti\ntle".into();
        assert!(!invalid.is_valid());
        invalid.title = "x".repeat(MAX_PRESENTATION_TITLE_LEN + 1);
        assert!(!invalid.is_valid());

        let mut invalid = frame.clone();
        invalid.notes = "x".repeat(MAX_PRESENTATION_NOTES_LEN + 1);
        assert!(!invalid.is_valid());
        invalid.notes = "ok\nline".into();
        assert!(invalid.is_valid());
        invalid.notes = "bad\ttab".into();
        assert!(!invalid.is_valid());

        let mut invalid = frame.clone();
        invalid.viewport = Some(Viewport {
            x: f32::NAN,
            y: 0.0,
            zoom: 1.0,
        });
        assert!(!invalid.is_valid());
        invalid.viewport = Some(Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 0.0,
        });
        assert!(!invalid.is_valid());
        invalid.viewport = Some(Viewport {
            x: 0.0,
            y: 0.0,
            zoom: f32::INFINITY,
        });
        assert!(!invalid.is_valid());

        let mut invalid = frame.clone();
        invalid.target_node = Some("   ".into());
        assert!(!invalid.is_valid());

        let mut invalid = frame.clone();
        invalid.reveal_nodes = vec!["a".into(), "a".into()];
        assert!(!invalid.is_valid());
        invalid.reveal_nodes = vec!["".into()];
        assert!(!invalid.is_valid());
        invalid.reveal_nodes = (0..=MAX_PRESENTATION_REVEAL_NODES)
            .map(|i| format!("n{i}").into())
            .collect();
        assert!(!invalid.is_valid());

        let mut invalid = frame.clone();
        invalid.journey_edges = vec!["e1".into(), "e1".into()];
        assert!(!invalid.is_valid());
        invalid.journey_edges = vec!["".into()];
        assert!(!invalid.is_valid());
        invalid.journey_edges = (0..=MAX_PRESENTATION_JOURNEY_EDGES)
            .map(|i| format!("e{i}").into())
            .collect();
        assert!(!invalid.is_valid());
    }

    #[test]
    fn presentation_playback_journey_hop_progression_and_loop_pause_are_deterministic() {
        let mut playback = PresentationPlayback::default();
        assert!(!playback.is_active());
        assert!(playback.active_journey_hop_at(0.0).is_none());
        assert!(playback.is_node_revealed("a"));
        assert!(playback.is_edge_revealed("e1"));
        assert!(!playback.is_node_focused("a"));

        playback.active = true;
        playback.dim_unrevealed = true;
        playback.revealed_nodes.insert("a".into());
        playback.revealed_edges.insert("e1".into());
        playback.focus_nodes.insert("a".into());
        playback.journey_edges = vec!["e1".into(), "e2".into()];
        assert!(playback.is_active());
        assert!(playback.is_node_revealed("a"));
        assert!(!playback.is_node_revealed("b"));
        assert!(playback.is_edge_revealed("e1"));
        assert!(!playback.is_edge_revealed("e2"));
        assert!(playback.is_node_focused("a"));
        assert!(!playback.is_node_focused("b"));
        assert_eq!(playback.journey_step("e1"), Some(0));
        assert_eq!(playback.journey_step("e2"), Some(1));
        assert_eq!(playback.journey_step("other"), None);

        let hop = PRESENTATION_HOP_DURATION_SECS;
        let pause = PRESENTATION_LOOP_PAUSE_SECS;
        let cycle = 2.0 * hop + pause;
        let assert_hop = |playback: &PresentationPlayback, secs: f32, idx: usize, t: f32| {
            let (actual_idx, actual_t) = playback.active_journey_hop_at(secs).unwrap();
            assert_eq!(actual_idx, idx, "hop index at {secs}");
            assert!(
                (actual_t - t).abs() < 1e-4,
                "hop progress at {secs}: {actual_t} != {t}"
            );
        };
        assert_hop(&playback, 0.0, 0, 0.0);
        assert_hop(&playback, hop * 0.5, 0, 0.5);
        assert_hop(&playback, hop, 1, 0.0);
        assert_hop(&playback, hop * 1.5, 1, 0.5);
        assert_hop(&playback, 2.0 * hop, 1, 1.0);
        assert_hop(&playback, 2.0 * hop + pause * 0.5, 1, 1.0);
        assert_hop(&playback, cycle, 0, 0.0);
        assert_hop(&playback, cycle + hop * 0.25, 0, 0.25);

        let started = std::time::Instant::now();
        playback.started_at = started;
        let (idx, t) = playback
            .active_journey_hop(started + std::time::Duration::from_millis(575))
            .unwrap();
        assert_eq!(idx, 0);
        assert!((t - 0.5).abs() < 1e-3);

        playback.journey_edges.clear();
        assert!(playback.active_journey_hop_at(0.0).is_none());

        playback.clear();
        assert!(!playback.is_active());
        assert!(playback.revealed_nodes.is_empty());
        assert!(playback.focus_nodes.is_empty());
        assert!(playback.revealed_edges.is_empty());
        assert!(playback.journey_edges.is_empty());
        assert!(!playback.dim_unrevealed);
        assert!(!playback.paused);
    }

    #[test]
    fn semantic_role_lookup_serde_and_kind_inference() {
        assert_eq!(SemanticRole::ALL.len(), 7);
        for role in SemanticRole::ALL {
            assert_eq!(SemanticRole::from_id(role.id()), Some(role));
            assert_eq!(
                SemanticRole::from_id(&format!("  {}  ", role.id().to_uppercase())),
                Some(role)
            );
            let encoded = serde_json::to_string(&role).unwrap();
            assert_eq!(encoded, format!("\"{}\"", role.id()));
            let decoded: SemanticRole = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, role);
            assert_eq!(role.label().to_uppercase(), role.tag());
        }
        assert_eq!(SemanticRole::from_id("unknown"), None);
        assert_eq!(
            SemanticRole::inferred_from_kind("Boundary"),
            Some(SemanticRole::Boundary)
        );
        assert_eq!(
            SemanticRole::inferred_from_kind("diamond"),
            Some(SemanticRole::Decision)
        );
        for kind in ["cylinder", "database", "Database", "store"] {
            assert_eq!(
                SemanticRole::inferred_from_kind(kind),
                Some(SemanticRole::Store),
                "{kind}"
            );
        }
        for kind in ["queue", "ellipse", "Queue"] {
            assert_eq!(
                SemanticRole::inferred_from_kind(kind),
                Some(SemanticRole::Queue),
                "{kind}"
            );
        }
        for kind in ["External", "cloud", "person", "Person", "System"] {
            assert_eq!(
                SemanticRole::inferred_from_kind(kind),
                Some(SemanticRole::External),
                "{kind}"
            );
        }
        for kind in [
            "Container",
            "Component",
            "rectangle",
            "oval",
            "hexagon",
            "parallelogram",
            "document",
            "triangle",
        ] {
            assert_eq!(
                SemanticRole::inferred_from_kind(kind),
                Some(SemanticRole::Service),
                "{kind}"
            );
        }
        assert_eq!(SemanticRole::inferred_from_kind("unknown"), None);
        assert_eq!(SemanticRole::inferred_from_kind("service"), None);
    }

    #[test]
    fn design_system_presets_are_valid_and_lookup_by_id() {
        assert_eq!(DesignSystemPreset::ALL.len(), 5);
        for preset in DesignSystemPreset::ALL {
            assert_eq!(DesignSystemPreset::from_id(preset.id()), Some(preset));
            assert_eq!(
                DesignSystemPreset::from_id(&format!("  {}  ", preset.id().to_uppercase())),
                Some(preset)
            );
            assert!(!preset.label().is_empty());
            assert!(!preset.summary().is_empty());
            assert_eq!(
                serde_json::to_string(&preset).unwrap(),
                format!("\"{}\"", preset.id())
            );
            for role in SemanticRole::ALL {
                assert!(
                    preset.token(role).is_valid(),
                    "{:?} token for {:?} is invalid",
                    preset,
                    role
                );
            }
            let system = DesignSystem::from_preset(preset);
            assert!(system.is_valid());
            assert_eq!(system.display_name(), preset.label());
        }
        assert_eq!(DesignSystemPreset::from_id("missing"), None);
        assert!(DesignSystemPreset::default().is_default());
        assert!(!DesignSystemPreset::CloudNeon.is_default());
        let expected = RoleToken {
            fill: 0x1d4ed8,
            stroke: 0x60a5fa,
            font: TextFont::Mono,
            radius: Some(10),
            stroke_width: None,
        };
        assert_eq!(
            DesignSystemPreset::CloudNeon.token(SemanticRole::Service),
            expected
        );
        let high_contrast = RoleToken {
            fill: 0xffffff,
            stroke: 0x000000,
            font: TextFont::Sans,
            radius: Some(4),
            stroke_width: Some(3),
        };
        assert_eq!(
            DesignSystemPreset::HighContrast.token(SemanticRole::Service),
            high_contrast
        );
    }

    #[test]
    fn design_system_default_omission_round_trip_and_tokens() {
        let default = DesignSystem::default();
        assert!(default.is_default());
        assert_eq!(default.display_name(), "Subspace Default");
        assert_eq!(serde_json::to_string(&default).unwrap(), "{}");
        let decoded: DesignSystem = serde_json::from_str("{}").unwrap();
        assert_eq!(decoded, default);
        assert_eq!(
            serde_json::to_string(&DesignSystem::from_preset(DesignSystemPreset::Default)).unwrap(),
            "{}"
        );
        assert_eq!(default.resolved_tokens().len(), SemanticRole::ALL.len());
        assert_eq!(
            default.token(SemanticRole::Risk),
            DesignSystemPreset::Default.token(SemanticRole::Risk)
        );

        let whitespace_name = DesignSystem {
            name: "   ".to_string(),
            ..DesignSystem::default()
        };
        assert!(whitespace_name.is_default());
        assert_eq!(whitespace_name.display_name(), "Subspace Default");

        let mut system = DesignSystem::from_preset(DesignSystemPreset::ExecutiveSlate);
        assert!(!system.is_default());
        system.name = "Board Deck".to_string();
        let token = RoleToken {
            fill: 0x123456,
            stroke: 0x654321,
            font: TextFont::Hand,
            radius: Some(12),
            stroke_width: Some(4),
        };
        system.set_role_token(SemanticRole::Service, token);
        assert_eq!(system.display_name(), "Board Deck");
        let json = serde_json::to_string(&system).unwrap();
        let decoded: DesignSystem = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, system);
        assert_eq!(decoded.token(SemanticRole::Service), token);
        assert_eq!(
            decoded.token(SemanticRole::Store),
            DesignSystemPreset::ExecutiveSlate.token(SemanticRole::Store)
        );
        let resolved = decoded.resolved_tokens();
        assert_eq!(resolved.len(), 7);
        assert_eq!(resolved.get(&SemanticRole::Service), Some(&token));
    }

    #[test]
    fn design_system_role_token_prunes_preset_matches() {
        let mut system = DesignSystem::from_preset(DesignSystemPreset::HighContrast);
        let custom = RoleToken {
            fill: 0x112233,
            stroke: 0x445566,
            font: TextFont::Hand,
            radius: Some(10),
            stroke_width: Some(3),
        };
        system.set_role_token(SemanticRole::Service, custom);
        assert_eq!(system.overrides.len(), 1);
        system.set_role_token(
            SemanticRole::Service,
            DesignSystemPreset::HighContrast.token(SemanticRole::Service),
        );
        assert!(system.overrides.is_empty());
    }

    #[test]
    fn design_system_json_round_trip_prunes_and_trims() {
        let mut system = DesignSystem::from_preset(DesignSystemPreset::CloudNeon);
        system.name = "  Acme Cloud  ".to_string();
        let token = RoleToken {
            fill: 0x112233,
            stroke: 0x445566,
            font: TextFont::Hand,
            radius: Some(10),
            stroke_width: Some(3),
        };
        system.set_role_token(SemanticRole::Risk, token);
        let json = system.to_json().unwrap();
        assert!(json.contains('\n'));
        let mut expected = system.clone();
        expected.name = "Acme Cloud".to_string();
        assert_eq!(DesignSystem::from_json(&json).unwrap(), expected);

        let store = DesignSystemPreset::CloudNeon.token(SemanticRole::Store);
        let raw = format!(
            r#"{{"preset":"cloud-neon","name":"  Trim Me  ","overrides":{{"store":{{"fill":{},"stroke":{},"font":"mono","radius":10}}}}}}"#,
            store.fill, store.stroke
        );
        let parsed = DesignSystem::from_json(&raw).unwrap();
        assert_eq!(parsed.name, "Trim Me");
        assert!(parsed.overrides.is_empty());
        assert_eq!(parsed.preset, DesignSystemPreset::CloudNeon);
    }

    #[test]
    fn design_system_rejects_invalid_tokens_fields_and_oversized_json() {
        let valid = RoleToken {
            fill: 0xffffff,
            stroke: 0x000000,
            font: TextFont::Auto,
            radius: Some(32),
            stroke_width: Some(8),
        };
        assert!(valid.is_valid());
        assert!(
            RoleToken {
                stroke_width: Some(1),
                ..valid
            }
            .is_valid()
        );
        assert!(
            !RoleToken {
                fill: 0x1000000,
                ..valid
            }
            .is_valid()
        );
        assert!(
            !RoleToken {
                stroke: 0x1000000,
                ..valid
            }
            .is_valid()
        );
        assert!(
            !RoleToken {
                radius: Some(33),
                ..valid
            }
            .is_valid()
        );
        assert!(
            !RoleToken {
                stroke_width: Some(0),
                ..valid
            }
            .is_valid()
        );
        assert!(
            !RoleToken {
                stroke_width: Some(9),
                ..valid
            }
            .is_valid()
        );

        assert!(DesignSystem::from_json("not json").is_err());
        assert!(DesignSystem::from_json(r#"{"unknown":true}"#).is_err());
        assert!(DesignSystem::from_json(r#"{"preset":"missing"}"#).is_err());
        assert!(
            DesignSystem::from_json(
                r#"{"overrides":{"service":{"fill":1,"stroke":2,"unknown":true}}}"#
            )
            .is_err()
        );
        assert!(
            DesignSystem::from_json(r#"{"overrides":{"service":{"fill":16777216,"stroke":2}}}"#)
                .is_err()
        );
        assert!(
            DesignSystem::from_json(r#"{"overrides":{"service":{"fill":1,"stroke":2}}}"#).is_ok()
        );
        assert!(DesignSystem::from_json(r#"{"name":"bad\nname"}"#).is_err());
        let too_long = format!(
            r#"{{"name":"{}"}}"#,
            "x".repeat(MAX_DESIGN_SYSTEM_NAME_LEN + 1)
        );
        assert!(DesignSystem::from_json(&too_long).is_err());
        let max_name = format!(r#"{{"name":"{}"}}"#, "x".repeat(MAX_DESIGN_SYSTEM_NAME_LEN));
        assert!(DesignSystem::from_json(&max_name).is_ok());
        let oversized = " ".repeat(MAX_DESIGN_SYSTEM_JSON_BYTES + 1);
        assert!(DesignSystem::from_json(&oversized).is_err());

        let invalid = DesignSystem {
            name: "bad\nname".to_string(),
            ..DesignSystem::default()
        };
        assert!(!invalid.is_valid());
        assert!(invalid.to_json().is_err());
        let mut invalid_token = DesignSystem::from_preset(DesignSystemPreset::Default);
        invalid_token.set_role_token(
            SemanticRole::Service,
            RoleToken {
                fill: 0x1000000,
                stroke: 0,
                font: TextFont::Auto,
                radius: None,
                stroke_width: None,
            },
        );
        assert!(!invalid_token.is_valid());
        assert!(invalid_token.to_json().is_err());
    }

    #[test]
    fn design_system_resolve_node_token_handles_default_and_inference() {
        let default = DesignSystem::default();
        assert_eq!(default.resolve_node_token(None, "database"), None);
        assert_eq!(
            default.resolve_node_token(Some(SemanticRole::Risk), "database"),
            Some((
                SemanticRole::Risk,
                DesignSystemPreset::Default.token(SemanticRole::Risk)
            ))
        );

        let named = DesignSystem {
            name: "Named Only".to_string(),
            ..DesignSystem::default()
        };
        assert!(!named.is_default());
        assert_eq!(
            named.resolve_node_token(None, "diamond"),
            Some((
                SemanticRole::Decision,
                DesignSystemPreset::Default.token(SemanticRole::Decision)
            ))
        );
        assert_eq!(named.resolve_node_token(None, "unknown-kind"), None);

        let neon = DesignSystem::from_preset(DesignSystemPreset::CloudNeon);
        assert_eq!(
            neon.resolve_node_token(None, "database"),
            Some((
                SemanticRole::Store,
                DesignSystemPreset::CloudNeon.token(SemanticRole::Store)
            ))
        );
        assert_eq!(
            neon.resolve_node_token(Some(SemanticRole::Queue), "database"),
            Some((
                SemanticRole::Queue,
                DesignSystemPreset::CloudNeon.token(SemanticRole::Queue)
            ))
        );

        let token = RoleToken {
            fill: 0x112233,
            stroke: 0x445566,
            font: TextFont::Sans,
            radius: Some(4),
            stroke_width: Some(2),
        };
        let mut overridden = DesignSystem::from_preset(DesignSystemPreset::PrintMono);
        overridden.set_role_token(SemanticRole::Store, token);
        assert_eq!(
            overridden.resolve_node_token(None, "cylinder"),
            Some((SemanticRole::Store, token))
        );
        assert_eq!(overridden.token(SemanticRole::Store), token);
    }

    #[test]
    fn flow_node_semantic_role_defaults_omitted_and_round_trips() {
        let default_node = FlowNode::new("n", 0., 0.);
        assert_eq!(default_node.semantic_role, None);
        let default_json = serde_json::to_string(&default_node).unwrap();
        assert!(!default_json.contains("semantic_role"));
        let decoded: FlowNode = serde_json::from_str(&default_json).unwrap();
        assert_eq!(decoded.semantic_role, None);
        assert_eq!(decoded, default_node);

        let risk_node = FlowNode::new("n", 0., 0.).semantic_role(SemanticRole::Risk);
        assert_eq!(risk_node.semantic_role, Some(SemanticRole::Risk));
        let json = serde_json::to_string(&risk_node).unwrap();
        assert!(json.contains(r#""semantic_role":"risk""#));
        let decoded: FlowNode = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, risk_node);

        let def = ComponentDef::from_node("comp".to_string(), "Risk Card".to_string(), &risk_node);
        assert_eq!(def.semantic_role, Some(SemanticRole::Risk));
        let mut target = FlowNode::new("target", 10., 10.);
        def.apply_to_node(&mut target, ComponentOverrides::default());
        assert_eq!(target.semantic_role, Some(SemanticRole::Risk));
    }
}

#[cfg(test)]
mod version_snapshot_tests {
    use super::*;

    fn valid_snapshot() -> VersionSnapshot {
        VersionSnapshot {
            id: "snap-1".to_string(),
            label: "Checkpoint 1".to_string(),
            created_at: 10,
            trigger: SnapshotTrigger::Checkpoint,
            nodes: vec![FlowNode::new("a", 0.0, 0.0), FlowNode::new("b", 120.0, 0.0)],
            edges: vec![FlowEdge::new("e1", "a", "b")],
            paper: None,
            style: VisualStyle::Clean,
            design_system: DesignSystem::default(),
            bookmarks: vec![ViewportBookmark {
                id: "bm-1".to_string(),
                name: "Overview".to_string(),
                viewport: Viewport {
                    x: 1.0,
                    y: 2.0,
                    zoom: 1.0,
                },
            }],
            expanded_trunks: vec!["trunk::a::right::left".to_string()],
            layout_constraints: vec![LayoutConstraint::new(
                "lc-1",
                "a",
                "b",
                ConstraintKind::LeftOf,
            )],
            presentation_frames: vec![PresentationFrame {
                id: "slide-1".to_string(),
                title: "Intro".to_string(),
                notes: String::new(),
                viewport: None,
                target_node: None,
                reveal_nodes: vec!["a".into()],
                progressive: false,
                journey_edges: Vec::new(),
            }],
            components: vec![ComponentDef::from_node(
                "comp-1".to_string(),
                "Card".to_string(),
                &FlowNode::new("c", 0.0, 0.0),
            )],
            tool_defaults: ToolDefaults::default(),
        }
    }

    #[test]
    fn snapshot_id_and_label_validation_rejects_bad_values() {
        assert!(is_valid_snapshot_id("snap-1"));
        assert!(is_valid_snapshot_id("A_b-9"));
        assert!(is_valid_snapshot_id(&"a".repeat(MAX_SNAPSHOT_ID_LEN)));
        assert!(!is_valid_snapshot_id(""));
        assert!(!is_valid_snapshot_id(&"a".repeat(MAX_SNAPSHOT_ID_LEN + 1)));
        assert!(!is_valid_snapshot_id("snap 1"));
        assert!(!is_valid_snapshot_id("snap/1"));
        assert!(!is_valid_snapshot_id(
            "snap
1"
        ));
        assert!(!is_valid_snapshot_id("snäp"));

        assert!(is_valid_snapshot_label("Checkpoint 1"));
        assert!(is_valid_snapshot_label(&"x".repeat(MAX_SNAPSHOT_LABEL_LEN)));
        assert!(!is_valid_snapshot_label(""));
        assert!(!is_valid_snapshot_label("   "));
        assert!(!is_valid_snapshot_label(" padded "));
        assert!(!is_valid_snapshot_label(
            &"x".repeat(MAX_SNAPSHOT_LABEL_LEN + 1)
        ));
        assert!(!is_valid_snapshot_label(
            "bad
label"
        ));
        assert!(!is_valid_snapshot_label("bad	label"));
    }

    #[test]
    fn snapshot_trigger_and_diff_status_serde_labels() {
        assert_eq!(SnapshotTrigger::default(), SnapshotTrigger::Checkpoint);
        assert_eq!(SnapshotTrigger::Checkpoint.label(), "Checkpoint");
        assert_eq!(SnapshotTrigger::Save.label(), "Saved");
        assert_eq!(SnapshotTrigger::Auto.label(), "Auto");
        assert_eq!(
            serde_json::to_string(&SnapshotTrigger::Checkpoint).unwrap(),
            r#""checkpoint""#
        );
        assert_eq!(
            serde_json::to_string(&SnapshotTrigger::Save).unwrap(),
            r#""save""#
        );
        assert_eq!(
            serde_json::to_string(&SnapshotTrigger::Auto).unwrap(),
            r#""auto""#
        );
        assert_eq!(
            serde_json::from_str::<SnapshotTrigger>(r#""save""#).unwrap(),
            SnapshotTrigger::Save
        );
        assert_eq!(
            serde_json::to_string(&DiffStatus::Deleted).unwrap(),
            r#""deleted""#
        );
        assert_eq!(
            serde_json::from_str::<DiffStatus>(r#""unchanged""#).unwrap(),
            DiffStatus::Unchanged
        );
    }

    #[test]
    fn version_snapshot_serde_omits_defaults_round_trips_and_denies_unknown_fields() {
        let mut minimal = valid_snapshot();
        minimal.created_at = 0;
        minimal.trigger = SnapshotTrigger::Checkpoint;
        minimal.nodes.clear();
        minimal.edges.clear();
        minimal.bookmarks.clear();
        minimal.expanded_trunks.clear();
        minimal.layout_constraints.clear();
        minimal.presentation_frames.clear();
        minimal.components.clear();
        let json = serde_json::to_string(&minimal).unwrap();
        assert!(json.contains(r#""trigger":"checkpoint""#));
        for key in [
            "paper",
            "style",
            "design_system",
            "bookmarks",
            "expanded_trunks",
            "layout_constraints",
            "presentation_frames",
            "components",
        ] {
            assert!(!json.contains(&format!(r#""{key}""#)), "unexpected {key}");
        }
        let decoded: VersionSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, minimal);
        assert!(
            serde_json::from_str::<VersionSnapshot>(
                r#"{"id":"snap-1","label":"Checkpoint 1","extra":1}"#
            )
            .is_err()
        );

        let mut populated = valid_snapshot();
        populated.paper = Some(Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        });
        populated.style = VisualStyle::Pencil;
        populated.design_system = DesignSystem {
            name: "Named".to_string(),
            ..DesignSystem::default()
        };
        let full_json = serde_json::to_string(&populated).unwrap();
        let full_decoded: VersionSnapshot = serde_json::from_str(&full_json).unwrap();
        assert_eq!(full_decoded, populated);
        assert!(full_json.contains(r#""paper""#));
        assert!(full_json.contains(r#""style":"pencil""#));
        assert!(full_json.contains(r#""design_system""#));
        // Default fields deserialize when omitted from partial payloads.
        let partial: VersionSnapshot =
            serde_json::from_str(r#"{"id":"snap-2","label":"Minimal"}"#).unwrap();
        assert_eq!(partial.trigger, SnapshotTrigger::Checkpoint);
        assert_eq!(partial.created_at, 0);
        assert!(partial.nodes.is_empty() && partial.edges.is_empty());
        assert_eq!(partial.style, VisualStyle::Clean);
        assert!(partial.paper.is_none());
        assert!(partial.design_system.is_default());
    }

    #[test]
    fn version_snapshot_validation_checks_structure_and_limits() {
        let valid = valid_snapshot();
        assert!(valid.is_valid());

        let mut candidate = valid.clone();
        candidate.id = "bad id".to_string();
        assert!(!candidate.is_valid());
        candidate.id = "snap-2".to_string();
        candidate.label = " bad ".to_string();
        assert!(!candidate.is_valid());
        candidate.label = "Good".to_string();
        candidate.nodes.push(FlowNode::new("a", 50.0, 50.0));
        assert!(!candidate.is_valid(), "duplicate node ids");
        candidate.nodes.pop();
        candidate.nodes[0].id = "".into();
        assert!(!candidate.is_valid(), "empty node id");
        candidate.nodes[0].id = "a".into();
        candidate.nodes[0].position.x = f32::NAN;
        assert!(!candidate.is_valid(), "non-finite node position");
        candidate.nodes[0].position.x = 0.0;
        candidate.nodes[0].width = Some(f32::INFINITY);
        assert!(!candidate.is_valid(), "non-finite node dimensions");
        candidate.nodes[0].width = None;
        candidate.edges.push(FlowEdge::new("e1", "a", "b"));
        assert!(!candidate.is_valid(), "duplicate edge ids");
        candidate.edges.pop();
        candidate.edges[0].id = "".into();
        assert!(!candidate.is_valid(), "empty edge id");
        candidate.edges[0].id = "e1".into();
        candidate.edges[0].source = "missing".into();
        assert!(!candidate.is_valid(), "dangling edge source");
        candidate.edges[0].source = "a".into();
        candidate.edges[0].target = "missing".into();
        assert!(!candidate.is_valid(), "dangling edge target");
        candidate.edges[0].target = "b".into();

        candidate.design_system.name = "bad
name"
            .to_string();
        assert!(!candidate.is_valid(), "invalid design system");
        candidate.design_system.name.clear();

        candidate.bookmarks.push(ViewportBookmark {
            id: "bm-1".to_string(),
            name: "Duplicate".to_string(),
            viewport: Viewport::default(),
        });
        assert!(!candidate.is_valid(), "duplicate bookmark ids");
        candidate.bookmarks.pop();
        candidate.bookmarks[0].name = String::new();
        assert!(!candidate.is_valid(), "invalid bookmark");
        candidate.bookmarks = (0..=MAX_BOOKMARKS)
            .map(|index| ViewportBookmark {
                id: format!("bm-{index}"),
                name: "View".to_string(),
                viewport: Viewport::default(),
            })
            .collect();
        assert!(!candidate.is_valid(), "too many bookmarks");
        candidate.bookmarks.clear();

        candidate.expanded_trunks = vec![
            "bad
trunk"
                .to_string(),
        ];
        assert!(!candidate.is_valid(), "invalid trunk id");
        candidate.expanded_trunks = (0..=MAX_EXPANDED_TRUNKS)
            .map(|index| format!("trunk::{index}"))
            .collect();
        assert!(!candidate.is_valid(), "too many expanded trunks");
        candidate.expanded_trunks.clear();

        candidate.layout_constraints[0].anchor = "a".into();
        assert!(!candidate.is_valid(), "invalid layout constraint");
        candidate.layout_constraints = (0..=MAX_LAYOUT_CONSTRAINTS)
            .map(|index| {
                LayoutConstraint::new(format!("lc-{index}"), "a", "b", ConstraintKind::LeftOf)
            })
            .collect();
        assert!(!candidate.is_valid(), "too many layout constraints");
        candidate.layout_constraints.clear();

        candidate.presentation_frames[0].title = " padded ".to_string();
        assert!(!candidate.is_valid(), "invalid presentation frame");
        candidate.presentation_frames = (0..=MAX_PRESENTATION_FRAMES)
            .map(|index| PresentationFrame {
                id: format!("slide-{index}"),
                title: "Intro".to_string(),
                notes: String::new(),
                viewport: None,
                target_node: None,
                reveal_nodes: Vec::new(),
                progressive: false,
                journey_edges: Vec::new(),
            })
            .collect();
        assert!(!candidate.is_valid(), "too many presentation frames");
        candidate.presentation_frames.clear();

        candidate.components.push(candidate.components[0].clone());
        assert!(!candidate.is_valid(), "duplicate component ids");
        candidate.components.pop();
        candidate.components[0].id = "bad id".to_string();
        assert!(!candidate.is_valid(), "invalid component");
        candidate.components = (0..=MAX_COMPONENTS)
            .map(|index| {
                ComponentDef::from_node(
                    format!("comp-{index}"),
                    "Card".to_string(),
                    &FlowNode::new("c", 0.0, 0.0),
                )
            })
            .collect();
        assert!(!candidate.is_valid(), "too many components");
        candidate.components.clear();

        candidate.nodes = (0..=MAX_SNAPSHOT_NODES)
            .map(|index| FlowNode::new(format!("n-{index}"), 0.0, 0.0))
            .collect();
        candidate.edges.clear();
        assert!(!candidate.is_valid(), "too many nodes");
        candidate.nodes = vec![FlowNode::new("a", 0.0, 0.0), FlowNode::new("b", 20.0, 0.0)];
        candidate.edges = (0..=MAX_SNAPSHOT_EDGES)
            .map(|index| FlowEdge::new(format!("e-{index}"), "a", "b"))
            .collect();
        assert!(!candidate.is_valid(), "too many edges");
        candidate.edges.clear();
        assert!(candidate.is_valid());
    }

    #[test]
    fn content_matches_ignores_metadata_selection_drag_and_measurement() {
        let snapshot = valid_snapshot();
        let mut equivalent = snapshot.clone();
        equivalent.id = "snap-99".to_string();
        equivalent.label = "Other".to_string();
        equivalent.created_at = 999;
        equivalent.trigger = SnapshotTrigger::Auto;
        equivalent.nodes[0].selected = true;
        equivalent.nodes[0].dragging = true;
        equivalent.nodes[0].measured_width = Some(gpui::px(999.0));
        equivalent.nodes[0].measured_height = Some(gpui::px(999.0));
        equivalent.edges[0].selected = true;
        assert!(snapshot.content_matches(&equivalent));
        assert!(equivalent.content_matches(&snapshot));

        let mut measured = snapshot.clone();
        measured.nodes[1].measured_width = Some(gpui::px(300.0));
        measured.nodes[1].measured_height = Some(gpui::px(80.0));
        assert_eq!(measured.nodes[1].width, None);
        assert!(snapshot.content_matches(&measured));

        let mut changed = snapshot.clone();
        changed.nodes[0].label = "Renamed".into();
        assert!(!snapshot.content_matches(&changed));
        changed = snapshot.clone();
        changed.edges[0].label = Some("edge".into());
        assert!(!snapshot.content_matches(&changed));
        changed = snapshot.clone();
        changed.paper = Some(Paper {
            pattern: PaperPattern::Dots,
            tone: PaperTone::Warm,
        });
        assert!(!snapshot.content_matches(&changed));
        changed = snapshot.clone();
        changed.style = VisualStyle::Pencil;
        assert!(!snapshot.content_matches(&changed));
        changed = snapshot.clone();
        changed.design_system.name = "Named".to_string();
        assert!(!snapshot.content_matches(&changed));
        changed = snapshot.clone();
        changed.bookmarks[0].name = "Changed".to_string();
        assert!(!snapshot.content_matches(&changed));
        changed = snapshot.clone();
        changed.expanded_trunks.clear();
        assert!(!snapshot.content_matches(&changed));
        changed = snapshot.clone();
        changed.layout_constraints.clear();
        assert!(!snapshot.content_matches(&changed));
        changed = snapshot.clone();
        changed.presentation_frames[0].title = "Changed".to_string();
        assert!(!snapshot.content_matches(&changed));
        changed = snapshot.clone();
        changed.components[0].name = "Other".to_string();
        assert!(!snapshot.content_matches(&changed));
    }

    #[test]
    fn diff_overlay_populates_changed_statuses_and_clears() {
        let node = |id: &str, status: DiffStatus| SnapshotNodeDiff {
            id: id.into(),
            label: id.to_string(),
            node_type: String::new(),
            status,
            summary: String::new(),
            connected_edges: 0,
        };
        let edge = |id: &str, status: DiffStatus| SnapshotEdgeDiff {
            id: id.into(),
            source: "a".into(),
            target: "b".into(),
            label: String::new(),
            status,
            summary: String::new(),
        };
        let mut diff = SnapshotDiff {
            snapshot_id: "snap-1".to_string(),
            nodes: vec![
                node("deleted", DiffStatus::Deleted),
                node("modified", DiffStatus::Modified),
                node("added", DiffStatus::Added),
                node("same", DiffStatus::Unchanged),
            ],
            edges: vec![
                edge("ed", DiffStatus::Deleted),
                edge("em", DiffStatus::Modified),
                edge("ea", DiffStatus::Added),
                edge("eu", DiffStatus::Unchanged),
            ],
            deleted_nodes: 1,
            modified_nodes: 1,
            added_nodes: 1,
            unchanged_nodes: 1,
            deleted_edges: 1,
            modified_edges: 1,
            added_edges: 1,
            style_changed: false,
            paper_changed: false,
            design_system_changed: false,
        };
        assert!(diff.has_changes());
        let overlay = VersionDiffOverlay::from_diff(&diff);
        assert!(overlay.active);
        assert_eq!(overlay.snapshot_id.as_deref(), Some("snap-1"));
        assert_eq!(
            overlay.status_for_node(&"deleted".into()),
            Some(DiffStatus::Deleted)
        );
        assert_eq!(
            overlay.status_for_node(&"modified".into()),
            Some(DiffStatus::Modified)
        );
        assert_eq!(
            overlay.status_for_node(&"added".into()),
            Some(DiffStatus::Added)
        );
        assert_eq!(overlay.status_for_node(&"same".into()), None);
        assert_eq!(
            overlay.status_for_edge(&"ed".into()),
            Some(DiffStatus::Deleted)
        );
        assert_eq!(
            overlay.status_for_edge(&"em".into()),
            Some(DiffStatus::Modified)
        );
        assert_eq!(
            overlay.status_for_edge(&"ea".into()),
            Some(DiffStatus::Added)
        );
        assert_eq!(overlay.status_for_edge(&"eu".into()), None);
        let mut overlay = overlay;
        overlay.clear();
        assert_eq!(overlay, VersionDiffOverlay::default());
        assert!(!overlay.active);
        assert_eq!(overlay.status_for_node(&"deleted".into()), None);

        diff.deleted_nodes = 0;
        diff.modified_nodes = 0;
        diff.added_nodes = 0;
        diff.deleted_edges = 0;
        diff.modified_edges = 0;
        diff.added_edges = 0;
        assert!(!diff.has_changes());
        diff.style_changed = true;
        assert!(diff.has_changes());
        diff.style_changed = false;
        diff.paper_changed = true;
        assert!(diff.has_changes());
        diff.paper_changed = false;
        diff.design_system_changed = true;
        assert!(diff.has_changes());
        assert!(RecoveryOutcome::default().recovered_nodes.is_empty());
        assert!(RecoveryOutcome::default().recovered_edges.is_empty());
    }
}

#[cfg(test)]
mod radial_geometry_tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-4,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn directions_order_digits_angles_and_stepping() {
        assert_eq!(RadialDirection::ALL.len(), 8);
        for (index, direction) in RadialDirection::ALL.iter().enumerate() {
            assert_eq!(direction.index(), index);
            assert_eq!(RadialDirection::from_index(index), *direction);
            assert_eq!(RadialDirection::from_index(index + 8), *direction);
            assert_eq!(RadialDirection::from_index(index + 800), *direction);

            let digit = (b'1' + index as u8) as char;
            assert_eq!(direction.key_digit(), digit);
            assert_eq!(RadialDirection::from_key_digit(digit), Some(*direction));

            let (ux, uy) = direction.unit_vector();
            assert_close(ux * ux + uy * uy, 1.0);
            let (ox, oy) = direction.offset(RADIAL_RADIUS_PX);
            assert_close(ox, ux * RADIAL_RADIUS_PX);
            assert_close(oy, uy * RADIAL_RADIUS_PX);
        }
        assert_eq!(
            RadialDirection::ALL.map(RadialDirection::index),
            [0, 1, 2, 3, 4, 5, 6, 7]
        );
        for invalid in ['0', '9', 'a', ' ', '\u{0661}'] {
            assert_eq!(RadialDirection::from_key_digit(invalid), None);
        }
        assert_close(RadialDirection::North.angle_rad(), -FRAC_PI_2);
        assert_close(RadialDirection::NorthEast.angle_rad(), -FRAC_PI_4);
        assert_close(RadialDirection::East.angle_rad(), 0.0);
        assert_close(RadialDirection::SouthEast.angle_rad(), FRAC_PI_4);
        assert_close(RadialDirection::South.angle_rad(), FRAC_PI_2);
        assert_close(RadialDirection::SouthWest.angle_rad(), 3.0 * FRAC_PI_4);
        assert_close(RadialDirection::West.angle_rad(), PI);
        assert_close(RadialDirection::NorthWest.angle_rad(), -3.0 * FRAC_PI_4);
        assert_close(RadialDirection::East.unit_vector().0, 1.0);
        assert_close(RadialDirection::East.unit_vector().1, 0.0);
        assert_close(RadialDirection::South.unit_vector().0, 0.0);
        assert_close(RadialDirection::South.unit_vector().1, 1.0);
        assert_close(RadialDirection::North.unit_vector().0, 0.0);
        assert_close(RadialDirection::North.unit_vector().1, -1.0);

        assert_eq!(RadialDirection::North.step(1), RadialDirection::NorthEast);
        assert_eq!(RadialDirection::North.step(-1), RadialDirection::NorthWest);
        assert_eq!(RadialDirection::North.step(8), RadialDirection::North);
        assert_eq!(RadialDirection::North.step(-8), RadialDirection::North);
        assert_eq!(RadialDirection::NorthWest.step(1), RadialDirection::North);
        assert_eq!(RadialDirection::West.step(3), RadialDirection::NorthEast);
        assert_eq!(
            RadialDirection::SouthWest.step(-2),
            RadialDirection::SouthEast
        );
        assert_eq!(RadialDirection::North.step(25), RadialDirection::NorthEast);
        assert_eq!(RadialDirection::North.step(-25), RadialDirection::NorthWest);
        assert_eq!(RadialDirection::North.step(26), RadialDirection::East);
        assert_eq!(RadialDirection::North.step(-26), RadialDirection::West);
        assert_eq!(RadialDirection::North.step(0), RadialDirection::North);
    }

    #[test]
    fn from_delta_snaps_all_eight_sectors_and_respects_dead_zone() {
        for direction in RadialDirection::ALL {
            let (ux, uy) = direction.unit_vector();
            assert_eq!(
                RadialDirection::from_delta(ux * 30.0, uy * 30.0, RADIAL_DEAD_ZONE_PX),
                Some(direction),
                "unit ray for {direction:?} should snap back to itself"
            );
            assert_eq!(
                RadialDirection::from_delta(ux * 30.0, uy * 30.0, 0.0),
                Some(direction)
            );
            assert_eq!(
                RadialDirection::from_delta(ux * 23.0, uy * 23.0, RADIAL_DEAD_ZONE_PX),
                None
            );
            assert_eq!(
                RadialDirection::from_delta(ux * 25.0, uy * 25.0, RADIAL_DEAD_ZONE_PX),
                Some(direction)
            );
        }
        assert_eq!(
            RadialDirection::from_delta(30.0, 0.0, RADIAL_DEAD_ZONE_PX),
            Some(RadialDirection::East)
        );
        assert_eq!(
            RadialDirection::from_delta(-30.0, 0.0, RADIAL_DEAD_ZONE_PX),
            Some(RadialDirection::West)
        );
        assert_eq!(
            RadialDirection::from_delta(0.0, -30.0, RADIAL_DEAD_ZONE_PX),
            Some(RadialDirection::North)
        );
        assert_eq!(
            RadialDirection::from_delta(0.0, 30.0, RADIAL_DEAD_ZONE_PX),
            Some(RadialDirection::South)
        );
        assert_eq!(
            RadialDirection::from_delta(30.0, -30.0, RADIAL_DEAD_ZONE_PX),
            Some(RadialDirection::NorthEast)
        );
        assert_eq!(
            RadialDirection::from_delta(30.0, 30.0, RADIAL_DEAD_ZONE_PX),
            Some(RadialDirection::SouthEast)
        );
        assert_eq!(
            RadialDirection::from_delta(-30.0, 30.0, RADIAL_DEAD_ZONE_PX),
            Some(RadialDirection::SouthWest)
        );
        assert_eq!(
            RadialDirection::from_delta(-30.0, -30.0, RADIAL_DEAD_ZONE_PX),
            Some(RadialDirection::NorthWest)
        );

        assert_eq!(
            RadialDirection::from_delta(23.9, 0.0, RADIAL_DEAD_ZONE_PX),
            None
        );
        assert_eq!(
            RadialDirection::from_delta(24.0, 0.0, RADIAL_DEAD_ZONE_PX),
            Some(RadialDirection::East)
        );
        assert_eq!(
            RadialDirection::from_delta(10.0, 0.0, -50.0),
            Some(RadialDirection::East)
        );
        assert_eq!(
            RadialDirection::from_delta(0.0, 10.0, -50.0),
            Some(RadialDirection::South)
        );

        for (dx, dy, zone) in [
            (f32::NAN, 30.0, 24.0),
            (30.0, f32::NAN, 24.0),
            (f32::INFINITY, 30.0, 24.0),
            (30.0, f32::NEG_INFINITY, 24.0),
            (f32::NAN, f32::NAN, f32::NAN),
            (30.0, 0.0, f32::NAN),
            (30.0, 0.0, f32::INFINITY),
            (30.0, 0.0, f32::NEG_INFINITY),
        ] {
            assert_eq!(RadialDirection::from_delta(dx, dy, zone), None);
        }
    }

    #[test]
    fn nearest_available_snaps_six_sector_subsets_and_rejects_far_rays() {
        for direction in RadialDirection::ALL {
            let (ux, uy) = direction.unit_vector();
            assert_eq!(
                RadialDirection::nearest_available(ux * 30.0, uy * 30.0, 24.0, &[]),
                None
            );
            assert_eq!(
                RadialDirection::nearest_available(ux * 23.0, uy * 23.0, 24.0, &[direction]),
                None
            );
            assert_eq!(
                RadialDirection::nearest_available(ux * 25.0, uy * 25.0, 24.0, &[direction]),
                Some(direction)
            );
        }
        assert_eq!(
            RadialDirection::nearest_available(f32::NAN, 30.0, 0.0, &[RadialDirection::North]),
            None
        );
        assert_eq!(
            RadialDirection::nearest_available(30.0, f32::INFINITY, 0.0, &[RadialDirection::North]),
            None
        );

        // Six available sectors with the West/NorthWest pair missing.
        let available = [
            RadialDirection::North,
            RadialDirection::NorthEast,
            RadialDirection::East,
            RadialDirection::SouthEast,
            RadialDirection::South,
            RadialDirection::SouthWest,
        ];
        // A diagonal NorthWest flick snaps cleanly to the adjacent North sector.
        assert_eq!(
            RadialDirection::nearest_available(-30.0, -30.0, 24.0, &available),
            Some(RadialDirection::North)
        );
        // An East-SouthEast flick snaps to East rather than SouthEast.
        assert_eq!(
            RadialDirection::nearest_available(40.0, 10.0, 24.0, &available),
            Some(RadialDirection::East)
        );
        // A West flick has a 45-degree neighbor (SouthWest), so it snaps there.
        assert_eq!(
            RadialDirection::nearest_available(-30.0, 0.0, 24.0, &available),
            Some(RadialDirection::SouthWest)
        );

        // A six-sector subset missing the NorthWest/West side still matches its
        // adjacent available sectors, never the opposite side of the ring.
        let eastern = [
            RadialDirection::North,
            RadialDirection::NorthEast,
            RadialDirection::East,
            RadialDirection::SouthEast,
            RadialDirection::South,
        ];
        assert_eq!(
            RadialDirection::nearest_available(-30.0, 0.0, 24.0, &eastern),
            None,
            "a West flick must not match the opposite eastern side"
        );
        // 67 degrees from East is still within the 67.5 degree cutoff.
        let inside = 67.0_f32.to_radians();
        assert_eq!(
            RadialDirection::nearest_available(
                inside.cos() * 30.0,
                inside.sin() * 30.0,
                24.0,
                &[RadialDirection::East]
            ),
            Some(RadialDirection::East)
        );
        // 68 degrees exceeds the cutoff and is rejected.
        let outside = 68.0_f32.to_radians();
        assert_eq!(
            RadialDirection::nearest_available(
                outside.cos() * 30.0,
                outside.sin() * 30.0,
                24.0,
                &[RadialDirection::East]
            ),
            None
        );
        // Zero delta with a zero dead zone must not produce a NaN match.
        assert_eq!(
            RadialDirection::nearest_available(0.0, 0.0, 0.0, &available),
            None
        );
    }

    #[test]
    fn clamp_radial_center_clamps_all_edges_and_narrow_viewports() {
        let canvas = (800.0, 600.0);
        assert_eq!(
            clamp_radial_center((0.0, 0.0), canvas, 120.0, 120.0, 8.0),
            (128.0, 128.0)
        );
        assert_eq!(
            clamp_radial_center((800.0, 600.0), canvas, 120.0, 120.0, 8.0),
            (672.0, 472.0)
        );
        assert_eq!(
            clamp_radial_center((-999.0, -999.0), canvas, 120.0, 120.0, 8.0),
            (128.0, 128.0)
        );
        assert_eq!(
            clamp_radial_center((9999.0, 9999.0), canvas, 120.0, 120.0, 8.0),
            (672.0, 472.0)
        );
        assert_eq!(
            clamp_radial_center((127.0, 300.0), canvas, 120.0, 120.0, 8.0),
            (128.0, 300.0)
        );
        assert_eq!(
            clamp_radial_center((673.0, 300.0), canvas, 120.0, 120.0, 8.0),
            (672.0, 300.0)
        );
        assert_eq!(
            clamp_radial_center((400.0, 127.0), canvas, 120.0, 120.0, 8.0),
            (400.0, 128.0)
        );
        assert_eq!(
            clamp_radial_center((400.0, 473.0), canvas, 120.0, 120.0, 8.0),
            (400.0, 472.0)
        );
        assert_eq!(
            clamp_radial_center((400.0, 300.0), canvas, 120.0, 120.0, 8.0),
            (400.0, 300.0)
        );

        // Narrow 320px viewport: the menu half-width plus margin exceeds half the
        // canvas, so the center locks to the horizontal midpoint.
        assert_eq!(
            clamp_radial_center((0.0, 0.0), (320.0, 600.0), 160.0, 120.0, 8.0),
            (160.0, 128.0)
        );
        assert_eq!(
            clamp_radial_center((320.0, 600.0), (320.0, 600.0), 160.0, 120.0, 8.0),
            (160.0, 472.0)
        );
        assert_eq!(
            clamp_radial_center((15.0, 250.0), (320.0, 600.0), 160.0, 120.0, 8.0),
            (160.0, 250.0)
        );
        assert_eq!(
            clamp_radial_center((80.0, 80.0), (320.0, 600.0), 120.0, 120.0, 8.0),
            (128.0, 128.0)
        );
        // Exact fit boundary returns the canvas midpoint rather than inverting bounds.
        assert_eq!(
            clamp_radial_center((0.0, 0.0), (336.0, 600.0), 160.0, 120.0, 8.0),
            (168.0, 128.0)
        );
        assert_eq!(
            clamp_radial_center((999.0, 999.0), (337.0, 600.0), 160.0, 120.0, 8.0),
            (169.0, 472.0)
        );

        // Non-finite inputs sanitize to finite in-bounds coordinates.
        let non_finite_pos =
            clamp_radial_center((f32::NAN, f32::INFINITY), canvas, 120.0, 120.0, 8.0);
        assert!(non_finite_pos.0.is_finite() && non_finite_pos.1.is_finite());
        assert_eq!(non_finite_pos, (400.0, 300.0));
        let bad_params = clamp_radial_center(
            (f32::INFINITY, f32::NEG_INFINITY),
            (f32::NAN, 600.0),
            f32::NAN,
            120.0,
            f32::NAN,
        );
        assert_eq!(bad_params, (0.0, 300.0));
        assert_eq!(
            clamp_radial_center((50.0, 50.0), (-10.0, -20.0), 100.0, 100.0, 4.0),
            (0.0, 0.0)
        );
        assert_eq!(
            clamp_radial_center((10.0, 10.0), (800.0, 600.0), 100.0, 100.0, -20.0),
            (100.0, 100.0)
        );
    }
}
#[cfg(test)]
mod tool_defaults_tests {
    use super::*;

    #[test]
    fn connector_route_and_scope_metadata() {
        assert_eq!(
            ConnectorRoute::ALL,
            [
                ConnectorRoute::Straight,
                ConnectorRoute::Elbow,
                ConnectorRoute::Curve
            ]
        );
        let expected = [
            (ConnectorRoute::Straight, "straight", "Straight"),
            (ConnectorRoute::Elbow, "elbow", "Elbow"),
            (ConnectorRoute::Curve, "curve", "Curve"),
        ];
        for (route, id, label) in expected {
            assert_eq!(route.id(), id);
            assert_eq!(route.label(), label);
            assert_eq!(ConnectorRoute::from_id(id), Some(route));
            let capitalized = format!("{}{}", &label[..1], label[1..].to_lowercase());
            assert_eq!(ConnectorRoute::from_id(&capitalized), Some(route));
        }
        assert_eq!(ConnectorRoute::from_id("zigzag"), None);
        assert_eq!(ConnectorRoute::default(), ConnectorRoute::Straight);
        assert_eq!(ConnectorRoute::Straight.to_edge_type(), EdgeType::Straight);
        assert_eq!(
            ConnectorRoute::Elbow.to_edge_type(),
            EdgeType::Step { offset: 18.0 }
        );
        assert_eq!(ConnectorRoute::Curve.to_edge_type(), EdgeType::SimpleBezier);
        assert_eq!(DefaultsScope::Baseline.label(), "Default");
        assert_eq!(DefaultsScope::Workspace.label(), "Workspace");
        assert_eq!(DefaultsScope::Document.label(), "Doc");
        assert_eq!(
            serde_json::to_string(&ConnectorRoute::Straight).unwrap(),
            "\"straight\""
        );
        assert_eq!(
            serde_json::to_string(&DefaultsScope::Document).unwrap(),
            "\"document\""
        );
    }

    #[test]
    fn tool_defaults_empty_serializes_to_object_and_round_trips() {
        let empty = ToolDefaults::default();
        assert!(empty.is_empty());
        assert!(empty.is_valid());
        assert_eq!(serde_json::to_string(&empty).unwrap(), "{}");
        assert_eq!(
            serde_json::from_str::<ToolDefaults>("{}").unwrap(),
            ToolDefaults::default()
        );

        let defaults = ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(0x11_2233),
                stroke: Some(0x44_5566),
                stroke_width: Some(4),
            },
            diamond: ShapeToolDefaults {
                stroke_width: Some(1),
                ..Default::default()
            },
            ellipse: ShapeToolDefaults {
                fill: Some(0),
                ..Default::default()
            },
            triangle: ShapeToolDefaults {
                stroke: Some(0x00ff_ffff),
                ..Default::default()
            },
            arrow: ConnectorToolDefaults {
                route: Some(ConnectorRoute::Elbow),
                dashed: Some(true),
                start_marker: Some(MarkerType::Diamond),
                end_marker: Some(MarkerType::ArrowOpen),
            },
            line: ConnectorToolDefaults {
                route: Some(ConnectorRoute::Curve),
                ..Default::default()
            },
            pencil: PencilToolDefaults {
                color: Some(0xabcdef),
                width: Some(MAX_TOOL_STROKE_WIDTH),
                recognize: Some(false),
                taper: Some(false),
                smoothing: Some(true),
                gestures: Some(true),
            },
            eraser: EraserToolDefaults { whole: Some(true) },
            note: NoteToolDefaults {
                font: Some(TextFont::Hand),
                size: Some(TextSize::Large),
            },
            sticky: Some(true),
        };
        assert!(!defaults.is_empty());
        assert!(defaults.is_valid());
        let encoded = serde_json::to_string(&defaults).unwrap();
        let decoded: ToolDefaults = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, defaults);

        // Every individual tool override round-trips on its own.
        let samples: Vec<ToolDefaults> = vec![
            ToolDefaults {
                rectangle: ShapeToolDefaults {
                    fill: Some(1),
                    ..Default::default()
                },
                ..Default::default()
            },
            ToolDefaults {
                diamond: ShapeToolDefaults {
                    stroke: Some(2),
                    ..Default::default()
                },
                ..Default::default()
            },
            ToolDefaults {
                ellipse: ShapeToolDefaults {
                    stroke_width: Some(3),
                    ..Default::default()
                },
                ..Default::default()
            },
            ToolDefaults {
                triangle: ShapeToolDefaults {
                    fill: Some(4),
                    ..Default::default()
                },
                ..Default::default()
            },
            ToolDefaults {
                arrow: ConnectorToolDefaults {
                    route: Some(ConnectorRoute::Curve),
                    ..Default::default()
                },
                ..Default::default()
            },
            ToolDefaults {
                line: ConnectorToolDefaults {
                    dashed: Some(true),
                    ..Default::default()
                },
                ..Default::default()
            },
            ToolDefaults {
                pencil: PencilToolDefaults {
                    width: Some(2),
                    ..Default::default()
                },
                ..Default::default()
            },
            ToolDefaults {
                eraser: EraserToolDefaults { whole: Some(true) },
                ..Default::default()
            },
            ToolDefaults {
                note: NoteToolDefaults {
                    font: Some(TextFont::Sans),
                    ..Default::default()
                },
                ..Default::default()
            },
            ToolDefaults {
                sticky: Some(false),
                ..Default::default()
            },
        ];
        for sample in samples {
            let encoded = serde_json::to_string(&sample).unwrap();
            let decoded: ToolDefaults = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, sample);
        }

        let only_rect = ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(0xff),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&only_rect).unwrap(),
            "{\"rectangle\":{\"fill\":255}}"
        );
    }

    #[test]
    fn tool_defaults_rejects_unknown_fields() {
        assert!(serde_json::from_str::<ToolDefaults>(r#"{"bogus":true}"#).is_err());
        assert!(serde_json::from_str::<ToolDefaults>(r#"{"rectangle":{"tint":1}}"#).is_err());
        assert!(serde_json::from_str::<ToolDefaults>(r#"{"arrow":{"bogus":true}}"#).is_err());
        assert!(serde_json::from_str::<ToolDefaults>(r#"{"pencil":{"extra":1}}"#).is_err());
        assert!(serde_json::from_str::<ToolDefaults>(r#"{"eraser":{"extra":1}}"#).is_err());
        assert!(serde_json::from_str::<ToolDefaults>(r#"{"note":{"extra":1}}"#).is_err());
        assert!(serde_json::from_str::<ShapeToolDefaults>(r#"{"tint":1}"#).is_err());
    }

    #[test]
    fn tool_defaults_validation_checks_colors_and_widths() {
        assert!(ShapeToolDefaults::default().is_valid());
        assert!(
            ShapeToolDefaults {
                fill: Some(0x00ff_ffff),
                stroke: Some(0x00ff_ffff),
                stroke_width: Some(MAX_TOOL_STROKE_WIDTH),
            }
            .is_valid()
        );
        assert!(
            !ShapeToolDefaults {
                fill: Some(0x0100_0000),
                ..Default::default()
            }
            .is_valid()
        );
        assert!(
            !ShapeToolDefaults {
                stroke: Some(0x0100_0000),
                ..Default::default()
            }
            .is_valid()
        );
        for width in [0, MAX_TOOL_STROKE_WIDTH + 1] {
            assert!(
                !ShapeToolDefaults {
                    stroke_width: Some(width),
                    ..Default::default()
                }
                .is_valid()
            );
        }
        assert!(
            ShapeToolDefaults {
                stroke_width: Some(1),
                ..Default::default()
            }
            .is_valid()
        );
        assert!(PencilToolDefaults::default().is_valid());
        assert!(
            !PencilToolDefaults {
                color: Some(0x0100_0000),
                ..Default::default()
            }
            .is_valid()
        );
        for width in [0, 13] {
            assert!(
                !PencilToolDefaults {
                    width: Some(width),
                    ..Default::default()
                }
                .is_valid()
            );
            assert!(
                !ToolDefaults {
                    pencil: PencilToolDefaults {
                        width: Some(width),
                        ..Default::default()
                    },
                    ..Default::default()
                }
                .is_valid()
            );
        }
        assert!(
            !ToolDefaults {
                diamond: ShapeToolDefaults {
                    fill: Some(0x0100_0000),
                    ..Default::default()
                },
                ..Default::default()
            }
            .is_valid()
        );
    }

    #[test]
    fn layered_resolution_prefers_document_then_workspace_then_baseline() {
        let baseline = ResolvedToolDefaults::default();
        let resolved = ToolDefaults::resolve(&ToolDefaults::default(), &ToolDefaults::default());
        assert_eq!(resolved, baseline);
        assert_eq!(
            baseline.shape("rectangle"),
            ResolvedShapeDefaults {
                fill: None,
                stroke: None,
                stroke_width: None
            }
        );
        assert_eq!(
            baseline.connector("arrow"),
            ResolvedConnectorDefaults {
                route: ConnectorRoute::Straight,
                dashed: false,
                start_marker: MarkerType::None,
                end_marker: MarkerType::ArrowClosed,
            }
        );
        assert_eq!(
            baseline.connector("line"),
            ResolvedConnectorDefaults {
                route: ConnectorRoute::Straight,
                dashed: false,
                start_marker: MarkerType::None,
                end_marker: MarkerType::None,
            }
        );
        assert_eq!(
            baseline.pencil,
            ResolvedPencilDefaults {
                color: None,
                width: None,
                recognize: true,
                taper: true,
                smoothing: true,
                gestures: false,
            }
        );
        assert!(!baseline.eraser.whole);
        assert_eq!(baseline.note.font, TextFont::Auto);
        assert_eq!(baseline.note.size, TextSize::Medium);
        assert!(!baseline.sticky);

        let workspace = ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(0x111111),
                stroke_width: Some(2),
                stroke: None,
            },
            diamond: ShapeToolDefaults {
                stroke: Some(0x222222),
                ..Default::default()
            },
            arrow: ConnectorToolDefaults {
                route: Some(ConnectorRoute::Elbow),
                dashed: Some(true),
                start_marker: Some(MarkerType::ArrowOpen),
                ..Default::default()
            },
            pencil: PencilToolDefaults {
                color: Some(0x333333),
                recognize: Some(false),
                ..Default::default()
            },
            eraser: EraserToolDefaults { whole: Some(true) },
            note: NoteToolDefaults {
                font: Some(TextFont::Mono),
                ..Default::default()
            },
            sticky: Some(true),
            ..Default::default()
        };
        let document = ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(0x444444),
                ..Default::default()
            },
            // Explicitly overrides a workspace override back to the baseline value.
            arrow: ConnectorToolDefaults {
                dashed: Some(false),
                ..Default::default()
            },
            sticky: Some(false),
            ..Default::default()
        };

        let resolved = ToolDefaults::resolve(&workspace, &document);
        // Rectangle: document fill overrides workspace fill; workspace width carries through.
        assert_eq!(resolved.rectangle.fill, Some(0x444444));
        assert_eq!(resolved.rectangle.stroke, None);
        assert_eq!(resolved.rectangle.stroke_width, Some(2));
        // Diamond stays independent from rectangle's workspace/document overrides.
        assert_eq!(resolved.diamond.fill, None);
        assert_eq!(resolved.diamond.stroke, Some(0x222222));
        // Arrow: document explicitly overriding workspace back to baseline false.
        assert!(!resolved.arrow.dashed);
        assert_eq!(resolved.arrow.route, ConnectorRoute::Elbow);
        assert_eq!(resolved.arrow.start_marker, MarkerType::ArrowOpen);
        assert_eq!(resolved.arrow.end_marker, MarkerType::ArrowClosed);
        assert_eq!(resolved.pencil.color, Some(0x333333));
        assert_eq!(resolved.pencil.width, None);
        assert!(!resolved.pencil.recognize);
        assert!(resolved.eraser.whole);
        assert_eq!(resolved.note.font, TextFont::Mono);
        assert_eq!(resolved.note.size, TextSize::Medium);
        assert!(!resolved.sticky);

        let merged = ToolDefaults::merge(&workspace, &document);
        assert_eq!(merged.rectangle.fill, Some(0x444444));
        assert_eq!(merged.rectangle.stroke_width, Some(2));
        assert_eq!(merged.arrow.dashed, Some(false));
        assert_eq!(merged.arrow.route, Some(ConnectorRoute::Elbow));
        assert_eq!(merged.sticky, Some(false));

        assert_eq!(
            ToolDefaults::tool_source("rectangle", &workspace, &document),
            DefaultsScope::Document
        );
        assert_eq!(
            ToolDefaults::tool_source("diamond", &workspace, &document),
            DefaultsScope::Workspace
        );
        assert_eq!(
            ToolDefaults::tool_source("ellipse", &workspace, &document),
            DefaultsScope::Baseline
        );
        assert_eq!(
            ToolDefaults::tool_source("sticky", &workspace, &document),
            DefaultsScope::Document
        );
        assert_eq!(
            ToolDefaults::tool_source("bogus", &workspace, &document),
            DefaultsScope::Baseline
        );
    }

    #[test]
    fn copy_tool_from_and_clear_tool_handle_aliases_and_independence() {
        let workspace = ToolDefaults {
            rectangle: ShapeToolDefaults {
                fill: Some(0xabcdef),
                stroke: Some(0x123456),
                stroke_width: Some(5),
            },
            diamond: ShapeToolDefaults {
                fill: Some(0x999999),
                ..Default::default()
            },
            pencil: PencilToolDefaults {
                color: Some(0x333333),
                width: Some(3),
                recognize: Some(false),
                taper: Some(false),
                smoothing: Some(false),
                gestures: Some(true),
            },
            eraser: EraserToolDefaults { whole: Some(true) },
            note: NoteToolDefaults {
                font: Some(TextFont::Hand),
                size: Some(TextSize::XLarge),
            },
            sticky: Some(true),
            ..Default::default()
        };
        let resolved = ToolDefaults::resolve(&workspace, &ToolDefaults::default());
        let mut copy = ToolDefaults::default();
        copy.copy_tool_from("rectangle", &resolved);
        assert_eq!(copy.rectangle.fill, Some(0xabcdef));
        assert_eq!(copy.rectangle.stroke, Some(0x123456));
        assert_eq!(copy.rectangle.stroke_width, Some(5));
        assert_eq!(copy.sticky, Some(true));
        assert!(copy.has_tool("rectangle"));
        assert!(!copy.has_tool("diamond"));

        copy.copy_tool_from("arrow", &resolved);
        assert_eq!(copy.arrow.route, Some(ConnectorRoute::Straight));
        assert_eq!(copy.arrow.dashed, Some(false));
        assert_eq!(copy.arrow.start_marker, Some(MarkerType::None));
        assert_eq!(copy.arrow.end_marker, Some(MarkerType::ArrowClosed));
        assert!(copy.has_tool("arrow"));

        copy.copy_tool_from("line", &resolved);
        assert_eq!(copy.line.end_marker, Some(MarkerType::None));
        assert_eq!(copy.line.dashed, Some(false));

        copy.copy_tool_from("pencil", &resolved);
        assert_eq!(copy.pencil.color, Some(0x333333));
        assert_eq!(copy.pencil.width, Some(3));
        assert_eq!(copy.pencil.recognize, Some(false));
        assert_eq!(copy.pencil.taper, Some(false));
        assert_eq!(copy.pencil.smoothing, Some(false));
        assert_eq!(copy.pencil.gestures, Some(true));

        copy.copy_tool_from("eraser", &resolved);
        assert_eq!(copy.eraser.whole, Some(true));

        copy.copy_tool_from("text", &resolved);
        assert_eq!(copy.note.font, Some(TextFont::Hand));
        assert_eq!(copy.note.size, Some(TextSize::XLarge));
        assert!(copy.has_tool("text"));
        assert!(copy.has_tool("note"));

        // Clearing rectangle leaves diamond untouched.
        assert!(copy.clear_tool("rectangle"));
        assert!(!copy.has_tool("rectangle"));
        assert!(copy.rectangle.is_empty());
        assert_eq!(copy.diamond, ShapeToolDefaults::default());
        assert!(!copy.clear_tool("rectangle"));

        assert!(copy.clear_tool("text"));
        assert!(!copy.has_tool("note"));
        assert!(!copy.clear_tool("note"));

        assert!(copy.clear_tool("sticky"));
        assert!(!copy.has_tool("sticky"));
        assert!(!copy.clear_tool("sticky"));
        assert!(!copy.clear_tool("bogus"));
        assert!(!copy.has_tool("bogus"));

        let mut mutable = ToolDefaults::default();
        mutable.shape_mut("ellipse").unwrap().fill = Some(7);
        assert_eq!(mutable.shape("ellipse").unwrap().fill, Some(7));
        assert!(mutable.shape_mut("bogus").is_none());
        assert!(mutable.shape("bogus").is_none());
        mutable.connector_mut("arrow").unwrap().dashed = Some(true);
        assert_eq!(mutable.connector("arrow").unwrap().dashed, Some(true));
        assert!(mutable.connector_mut("bogus").is_none());
        assert!(mutable.connector("bogus").is_none());
    }

    #[test]
    fn stroke_pressures_serialize_round_trip_and_validate() {
        let empty = FlowNode::new("ink", 0.0, 0.0);
        let encoded = serde_json::to_string(&empty).unwrap();
        assert!(!encoded.contains("stroke_pressures"));
        let decoded: FlowNode = serde_json::from_str(&encoded).unwrap();
        assert!(decoded.stroke_pressures.is_empty());

        let mut ink = FlowNode::new("ink", 0.0, 0.0);
        ink.stroke_points = vec![FlowPoint::new(0.1, 0.2), FlowPoint::new(0.3, 0.4)];
        ink.stroke_pressures = vec![0.25, 0.8];
        let encoded = serde_json::to_string(&ink).unwrap();
        assert!(encoded.contains("\"stroke_pressures\":[0.25,0.8]"));
        let decoded: FlowNode = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.stroke_pressures, vec![0.25, 0.8]);
        assert_eq!(decoded, ink);

        let points = &ink.stroke_points;
        assert!(is_valid_stroke_pressures(points, &[]));
        assert!(is_valid_stroke_pressures(points, &[0.0, 1.0]));
        assert!(is_valid_stroke_pressures(points, &[0.5, 0.5]));
        assert!(!is_valid_stroke_pressures(points, &[0.5]));
        assert!(!is_valid_stroke_pressures(points, &[0.5, 0.5, 0.5]));
        assert!(!is_valid_stroke_pressures(points, &[f32::NAN, 0.5]));
        assert!(!is_valid_stroke_pressures(points, &[0.5, f32::INFINITY]));
        assert!(!is_valid_stroke_pressures(points, &[1.01, 0.5]));
        assert!(!is_valid_stroke_pressures(points, &[-0.01, 0.5]));

        assert_eq!(MIN_STROKE_PRESSURE, 0.05);
        assert_eq!(MAX_STROKE_PRESSURE, 1.0);
        assert_eq!(clamp_stroke_pressure(-1.0), MIN_STROKE_PRESSURE);
        assert_eq!(clamp_stroke_pressure(0.4), 0.4);
        assert_eq!(clamp_stroke_pressure(2.0), MAX_STROKE_PRESSURE);
        assert_eq!(clamp_stroke_pressure(f32::NAN), 0.5);
        assert_eq!(clamp_stroke_pressure(f32::INFINITY), 0.5);
    }

    #[test]
    fn pencil_taper_and_smoothing_defaults_serialize_merge_and_resolve() {
        let sparse = PencilToolDefaults {
            taper: Some(false),
            ..Default::default()
        };
        assert!(!sparse.is_empty());
        assert!(sparse.is_valid());
        let encoded = serde_json::to_string(&sparse).unwrap();
        assert_eq!(encoded, "{\"taper\":false}");
        let decoded: PencilToolDefaults = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, sparse);

        let smooth = PencilToolDefaults {
            smoothing: Some(false),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&smooth).unwrap(),
            "{\"smoothing\":false}"
        );

        let workspace = ToolDefaults {
            pencil: PencilToolDefaults {
                color: Some(0x112233),
                taper: Some(false),
                smoothing: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        let document = ToolDefaults {
            pencil: PencilToolDefaults {
                taper: Some(true),
                ..Default::default()
            },
            ..Default::default()
        };
        let merged = ToolDefaults::merge(&workspace, &document);
        assert_eq!(merged.pencil.color, Some(0x112233));
        assert_eq!(merged.pencil.taper, Some(true));
        assert_eq!(merged.pencil.smoothing, Some(false));
        let resolved = ToolDefaults::resolve(&workspace, &document);
        assert_eq!(resolved.pencil.color, Some(0x112233));
        assert!(resolved.pencil.taper);
        assert!(!resolved.pencil.smoothing);
        assert!(resolved.pencil.recognize);

        // Document overriding a workspace override back to false wins.
        let doc_false = ToolDefaults {
            pencil: PencilToolDefaults {
                taper: Some(false),
                smoothing: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        let resolved = ToolDefaults::resolve(&workspace, &doc_false);
        assert!(!resolved.pencil.taper);
        assert!(!resolved.pencil.smoothing);

        // Copying the pencil tool copies taper and smoothing explicitly.
        let mut copy = ToolDefaults::default();
        copy.copy_tool_from("pencil", &resolved);
        assert_eq!(copy.pencil.taper, Some(false));
        assert_eq!(copy.pencil.smoothing, Some(false));
        assert_eq!(copy.pencil.recognize, Some(true));
    }

    #[test]
    fn pencil_gestures_default_false_omit_none_and_layer_cleanly() {
        let sparse = PencilToolDefaults::default();
        assert_eq!(sparse.gestures, None);
        assert!(sparse.is_empty());
        assert_eq!(serde_json::to_string(&sparse).unwrap(), "{}");

        let enabled = PencilToolDefaults {
            gestures: Some(true),
            ..Default::default()
        };
        assert!(!enabled.is_empty());
        let encoded = serde_json::to_string(&enabled).unwrap();
        assert_eq!(encoded, "{\"gestures\":true}");
        let decoded: PencilToolDefaults = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, enabled);

        let baseline = ToolDefaults::resolve(&ToolDefaults::default(), &ToolDefaults::default());
        assert!(!baseline.pencil.gestures);
        assert!(!ResolvedToolDefaults::default().pencil.gestures);

        let workspace = ToolDefaults {
            pencil: PencilToolDefaults {
                gestures: Some(true),
                ..Default::default()
            },
            ..Default::default()
        };
        let resolved = ToolDefaults::resolve(&workspace, &ToolDefaults::default());
        assert!(resolved.pencil.gestures);

        // Document layer overrides workspace back to false.
        let document = ToolDefaults {
            pencil: PencilToolDefaults {
                gestures: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        let resolved = ToolDefaults::resolve(&workspace, &document);
        assert!(!resolved.pencil.gestures);
        let merged = ToolDefaults::merge(&workspace, &document);
        assert_eq!(merged.pencil.gestures, Some(false));

        // Workspace carries through when document is silent.
        let resolved = ToolDefaults::resolve(&workspace, &ToolDefaults::default());
        assert!(resolved.pencil.gestures);

        // Copying the pencil tool copies gestures explicitly.
        let mut copy = ToolDefaults::default();
        copy.copy_tool_from("pencil", &resolved);
        assert_eq!(copy.pencil.gestures, Some(true));
    }
}

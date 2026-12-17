use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::store::FlowState;
use crate::types::{FlowEdge, FlowNode, HandlePosition, NodeId};

use super::{Endpoints, RoutePoint};

const COLLISION_MARGIN: f32 = 3.0;
const PAD: f32 = 16.0;
const MAX_LOCAL_OBSTACLES: usize = 48;
const MAX_AXIS_COORDS: usize = 80;
const LOCAL_WINDOW_PAD: f32 = 160.0;
const ESCAPE_RAIL_PAD: f32 = 32.0;
const CORRIDOR_MIN_GAP: f32 = 4.0;
const BEND_PENALTY: f32 = 48.0;
const PORT_ALIGNMENT_PENALTY: f32 = 20.0;
const PROXIMITY_DISTANCE: f32 = 8.0;
const PROXIMITY_PENALTY: f32 = 8.0;
const TRAPPED_STUB_PENALTY: f32 = 25_000.0;
const MIN_PORT_STUB: f32 = 4.0;

/// Axis-aligned world-coordinate rectangle used for obstacle avoidance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl Rect {
    pub(crate) fn from_node(node: &FlowNode) -> Self {
        let (w, h) = node.dimensions();
        Self {
            min_x: node.position.x,
            min_y: node.position.y,
            max_x: node.position.x + w,
            max_y: node.position.y + h,
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }

    fn from_points<'a>(points: impl IntoIterator<Item = &'a RoutePoint>) -> Option<Self> {
        let mut iter = points.into_iter();
        let &(mut min_x, mut min_y) = iter.next()?;
        let mut max_x = min_x;
        let mut max_y = min_y;
        for &(x, y) in iter {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
        Some(Self {
            min_x,
            min_y,
            max_x,
            max_y,
        })
    }

    pub(crate) fn inflated(self, pad: f32) -> Self {
        Self {
            min_x: self.min_x - pad,
            min_y: self.min_y - pad,
            max_x: self.max_x + pad,
            max_y: self.max_y + pad,
        }
    }

    pub(crate) fn contains_point(self, x: f32, y: f32) -> bool {
        x > self.min_x && x < self.max_x && y > self.min_y && y < self.max_y
    }

    fn contains_point_inclusive(self, x: f32, y: f32) -> bool {
        x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }

    fn intersects(self, other: Self) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }

    /// Whether the segment `a`-`b` crosses the open interior of `self.inflated(margin)`.
    ///
    /// Grazing along an outer clearance rail is allowed while crossing through the
    /// inflated box is blocked.
    pub(crate) fn segment_intersects_interior(
        self,
        a: RoutePoint,
        b: RoutePoint,
        margin: f32,
    ) -> bool {
        let r = self.inflated(margin);
        if r.min_x >= r.max_x || r.min_y >= r.max_y {
            return false;
        }
        let mut low = 0.0_f32;
        let mut high = 1.0_f32;
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        if dx.abs() < 1e-6 {
            if !(a.0 > r.min_x && a.0 < r.max_x) {
                return false;
            }
        } else {
            let t1 = (r.min_x - a.0) / dx;
            let t2 = (r.max_x - a.0) / dx;
            let (lo, hi) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
            low = low.max(lo);
            high = high.min(hi);
            if low >= high {
                return false;
            }
        }
        if dy.abs() < 1e-6 {
            if !(a.1 > r.min_y && a.1 < r.max_y) {
                return false;
            }
        } else {
            let t1 = (r.min_y - a.1) / dy;
            let t2 = (r.max_y - a.1) / dy;
            let (lo, hi) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
            low = low.max(lo);
            high = high.min(hi);
            if low >= high {
                return false;
            }
        }
        true
    }
}

fn is_obstacle(
    node: &FlowNode,
    src_id: &NodeId,
    tgt_id: &NodeId,
    ignore_obstacle: Option<&NodeId>,
) -> bool {
    if node.hidden || node.user_hidden {
        return false;
    }
    if node.id == *src_id || node.id == *tgt_id {
        return false;
    }
    if ignore_obstacle.is_some_and(|ignored| ignored == &node.id) {
        return false;
    }
    if (node.z_index < 0 || node.node_type.as_deref() == Some("Boundary")) && !node.collapsed {
        return false;
    }
    if !node.stroke_points.is_empty() {
        return false;
    }
    let (w, h) = node.dimensions();
    w > 0.0
        && h > 0.0
        && w.is_finite()
        && h.is_finite()
        && node.position.x.is_finite()
        && node.position.y.is_finite()
}

fn default_path_is_clear(
    points: &[RoutePoint],
    obstacles: &[Rect],
    src_rect: Rect,
    tgt_rect: Rect,
) -> bool {
    if points.len() < 2 {
        return true;
    }
    let n = points.len();
    // Third-party obstacles may intersect any segment of the default path.
    for seg in points.windows(2) {
        if obstacles
            .iter()
            .any(|r| r.segment_intersects_interior(seg[0], seg[1], COLLISION_MARGIN))
        {
            return false;
        }
    }
    // Endpoint rectangles only matter on interior segments (skip the exit/entry
    // stubs that merely touch the source and target outlines).
    let interior = if n <= 3 { 0..n - 1 } else { 1..n - 2 };
    for i in interior {
        let a = points[i];
        let b = points[i + 1];
        if src_rect.segment_intersects_interior(a, b, 0.0)
            || tgt_rect.segment_intersects_interior(a, b, 0.0)
        {
            return false;
        }
    }
    true
}

fn stub_distance(
    point: RoutePoint,
    rect: Rect,
    side: HandlePosition,
    base_offset: f32,
    blockers: &[Rect],
) -> f32 {
    let (x, y) = point;
    let mut nearest: Option<f32> = None;
    for r in blockers {
        let gap = match side {
            HandlePosition::Right => {
                let base = x.max(rect.max_x);
                (r.min_y <= y && y <= r.max_y && r.min_x > base).then_some(r.min_x - base)
            }
            HandlePosition::Left => {
                let base = x.min(rect.min_x);
                (r.min_y <= y && y <= r.max_y && r.max_x < base).then_some(base - r.max_x)
            }
            HandlePosition::Bottom => {
                let base = y.max(rect.max_y);
                (r.min_x <= x && x <= r.max_x && r.min_y > base).then_some(r.min_y - base)
            }
            HandlePosition::Top => {
                let base = y.min(rect.min_y);
                (r.min_x <= x && x <= r.max_x && r.max_y < base).then_some(base - r.max_y)
            }
        };
        if let Some(gap) = gap
            && gap > 0.0
        {
            nearest = Some(nearest.map_or(gap, |current: f32| current.min(gap)));
        }
    }
    match nearest {
        Some(gap) if gap < base_offset => (gap * 0.5).clamp(MIN_PORT_STUB, base_offset),
        _ => base_offset,
    }
}

fn port_stub(
    point: RoutePoint,
    rect: Rect,
    side: HandlePosition,
    base_offset: f32,
    blockers: &[Rect],
) -> RoutePoint {
    let distance = stub_distance(point, rect, side, base_offset, blockers);
    match side {
        HandlePosition::Right => (point.0.max(rect.max_x) + distance, point.1),
        HandlePosition::Left => (point.0.min(rect.min_x) - distance, point.1),
        HandlePosition::Bottom => (point.0, point.1.max(rect.max_y) + distance),
        HandlePosition::Top => (point.0, point.1.min(rect.min_y) - distance),
    }
}

fn rect_point_dist_sq(rect: Rect, point: RoutePoint) -> f32 {
    let dx = if point.0 < rect.min_x {
        rect.min_x - point.0
    } else if point.0 > rect.max_x {
        point.0 - rect.max_x
    } else {
        0.0
    };
    let dy = if point.1 < rect.min_y {
        rect.min_y - point.1
    } else if point.1 > rect.max_y {
        point.1 - rect.max_y
    } else {
        0.0
    };
    dx * dx + dy * dy
}

fn gather_local_obstacles(obstacles: &[Rect], window: Rect, midpoint: RoutePoint) -> Vec<Rect> {
    let mut selected = vec![false; obstacles.len()];
    for (index, rect) in obstacles.iter().enumerate() {
        if rect.intersects(window) {
            selected[index] = true;
        }
    }
    for _ in 0..2 {
        let mut union: Option<Rect> = None;
        for (index, rect) in obstacles.iter().enumerate() {
            if selected[index] {
                union = Some(match union {
                    Some(current) => current.union(*rect),
                    None => *rect,
                });
            }
        }
        let Some(union) = union else {
            break;
        };
        let expanded = union.inflated(LOCAL_WINDOW_PAD);
        let mut added = false;
        for (index, rect) in obstacles.iter().enumerate() {
            if !selected[index] && rect.intersects(expanded) {
                selected[index] = true;
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    let mut local: Vec<Rect> = obstacles
        .iter()
        .zip(&selected)
        .filter_map(|(rect, &is_selected)| is_selected.then_some(*rect))
        .collect();
    if local.len() > MAX_LOCAL_OBSTACLES {
        local.sort_by(|a, b| {
            rect_point_dist_sq(*a, midpoint)
                .total_cmp(&rect_point_dist_sq(*b, midpoint))
                .then_with(|| a.min_x.total_cmp(&b.min_x))
                .then_with(|| a.min_y.total_cmp(&b.min_y))
                .then_with(|| a.max_x.total_cmp(&b.max_x))
                .then_with(|| a.max_y.total_cmp(&b.max_y))
        });
        local.truncate(MAX_LOCAL_OBSTACLES);
        local.sort_by(|a, b| {
            a.min_x
                .total_cmp(&b.min_x)
                .then_with(|| a.min_y.total_cmp(&b.min_y))
                .then_with(|| a.max_x.total_cmp(&b.max_x))
                .then_with(|| a.max_y.total_cmp(&b.max_y))
        });
    }
    local
}

fn corridor_midpoints(rects: &[Rect], horizontal_axis: bool) -> Vec<f32> {
    let mut intervals: Vec<(f32, f32)> = rects
        .iter()
        .map(|r| {
            if horizontal_axis {
                (r.min_x, r.max_x)
            } else {
                (r.min_y, r.max_y)
            }
        })
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let Some(&(_, mut reach)) = intervals.first() else {
        return Vec::new();
    };
    let mut midpoints = Vec::new();
    for &(lo, hi) in &intervals[1..] {
        if lo > reach + CORRIDOR_MIN_GAP {
            midpoints.push((reach + lo) * 0.5);
        }
        if hi > reach {
            reach = hi;
        }
    }
    midpoints
}

fn normalize_axis(
    raw: Vec<f32>,
    required: [f32; 2],
    midpoint: f32,
    anchors: &[f32],
    cap: usize,
) -> Vec<f32> {
    let mut sorted: Vec<f32> = raw.into_iter().filter(|coord| coord.is_finite()).collect();
    sorted.sort_by(f32::total_cmp);

    let mut coords: Vec<f32> = Vec::with_capacity(sorted.len() + required.len());
    for coord in sorted {
        if required.iter().any(|r| (coord - r).abs() <= 1.5) {
            continue;
        }
        if coords.last().is_some_and(|last| coord - *last <= 1.5) {
            continue;
        }
        coords.push(coord);
    }
    for r in required {
        if r.is_finite() && !coords.iter().any(|c| (c - r).abs() < 1e-4) {
            coords.push(r);
        }
    }
    coords.sort_by(f32::total_cmp);
    if coords.len() <= cap {
        return coords;
    }

    let mut keep: Vec<f32> = Vec::with_capacity(cap);
    let add = |value: f32, keep: &mut Vec<f32>| {
        if value.is_finite() && !keep.iter().any(|k| (k - value).abs() < 1e-4) {
            keep.push(value);
        }
    };
    for r in required {
        add(r, &mut keep);
    }
    add(midpoint, &mut keep);
    for &anchor in anchors {
        add(anchor, &mut keep);
    }
    let mut rest = coords;
    rest.sort_by(|a, b| {
        (a - midpoint)
            .abs()
            .total_cmp(&(b - midpoint).abs())
            .then_with(|| a.total_cmp(b))
    });
    for coord in rest {
        if keep.len() >= cap {
            break;
        }
        if keep.iter().any(|k| (*k - coord).abs() < 1e-4) {
            continue;
        }
        keep.push(coord);
    }
    keep.sort_by(f32::total_cmp);
    keep
}

fn find_coord(coords: &[f32], value: f32) -> Option<usize> {
    coords
        .iter()
        .position(|coord| (coord - value).abs() <= 0.01)
}

fn points_close(a: RoutePoint, b: RoutePoint) -> bool {
    (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
}

fn stub_trapped(rect: Rect, point: RoutePoint) -> bool {
    rect.contains_point(point.0, point.1)
        || rect
            .inflated(0.5)
            .contains_point_inclusive(point.0, point.1)
}

struct SearchContext<'a> {
    xs: &'a [f32],
    ys: &'a [f32],
    nx: usize,
    ny: usize,
    local: &'a [Rect],
    src_rect: Rect,
    tgt_rect: Rect,
    start_stub: RoutePoint,
    end_stub: RoutePoint,
    target_dir: u8,
}

impl SearchContext<'_> {
    fn segment_cost(
        &self,
        a: RoutePoint,
        b: RoutePoint,
        prev_dir: u8,
        next_dir: u8,
    ) -> Option<f32> {
        let mut penalty = 0.0_f32;
        let mut trapped = false;
        let stub_start = points_close(a, self.start_stub);
        let stub_end = points_close(b, self.end_stub);

        for rect in self.local {
            if rect.segment_intersects_interior(a, b, 0.5) {
                let escaping =
                    (stub_start && stub_trapped(*rect, a)) || (stub_end && stub_trapped(*rect, b));
                if escaping {
                    if !trapped {
                        penalty += TRAPPED_STUB_PENALTY;
                        trapped = true;
                    }
                } else {
                    return None;
                }
            }
        }
        for rect in [self.src_rect, self.tgt_rect] {
            if rect.segment_intersects_interior(a, b, -0.5) {
                let escaping =
                    (stub_start && stub_trapped(rect, a)) || (stub_end && stub_trapped(rect, b));
                if escaping {
                    if !trapped {
                        penalty += TRAPPED_STUB_PENALTY;
                        trapped = true;
                    }
                } else {
                    return None;
                }
            }
        }
        if next_dir != prev_dir {
            penalty += BEND_PENALTY;
        }
        let hugging = self
            .local
            .iter()
            .any(|rect| rect.segment_intersects_interior(a, b, PROXIMITY_DISTANCE))
            || [self.src_rect, self.tgt_rect]
                .iter()
                .any(|rect| rect.segment_intersects_interior(a, b, PROXIMITY_DISTANCE));
        if hugging {
            penalty += PROXIMITY_PENALTY;
        }
        Some(penalty)
    }

    fn heuristic(&self, point: RoutePoint) -> f32 {
        (point.0 - self.end_stub.0).abs() + (point.1 - self.end_stub.1).abs()
    }
}

#[derive(Clone, Copy)]
struct HeapNode {
    f: f32,
    g: f32,
    bends: u16,
    ix: u16,
    iy: u16,
    dir: u8,
}

impl PartialEq for HeapNode {
    fn eq(&self, other: &Self) -> bool {
        self.f.to_bits() == other.f.to_bits()
            && self.g.to_bits() == other.g.to_bits()
            && self.bends == other.bends
            && self.ix == other.ix
            && self.iy == other.iy
            && self.dir == other.dir
    }
}

impl Eq for HeapNode {}

impl Ord for HeapNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f
            .total_cmp(&self.f)
            .then_with(|| other.bends.cmp(&self.bends))
            .then_with(|| other.ix.cmp(&self.ix))
            .then_with(|| other.iy.cmp(&self.iy))
            .then_with(|| other.dir.cmp(&self.dir))
            .then_with(|| other.g.total_cmp(&self.g))
    }
}

impl PartialOrd for HeapNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn state_index(ix: usize, iy: usize, nx: usize, dir: u8) -> usize {
    (iy * nx + ix) * 2 + usize::from(dir)
}

fn simplify_polyline(points: Vec<RoutePoint>) -> Vec<RoutePoint> {
    let mut deduped: Vec<RoutePoint> = Vec::with_capacity(points.len());
    for point in points {
        if deduped.last().is_none_or(|last| {
            let dx = point.0 - last.0;
            let dy = point.1 - last.1;
            dx.hypot(dy) >= 0.5
        }) {
            deduped.push(point);
        }
    }
    let mut out: Vec<RoutePoint> = Vec::with_capacity(deduped.len());
    for point in deduped {
        while out.len() >= 2 {
            let a = out[out.len() - 2];
            let b = out[out.len() - 1];
            let same_x = (a.0 - b.0).abs() <= 0.5 && (b.0 - point.0).abs() <= 0.5;
            let same_y = (a.1 - b.1).abs() <= 0.5 && (b.1 - point.1).abs() <= 0.5;
            if same_x || same_y {
                out.pop();
            } else {
                break;
            }
        }
        out.push(point);
    }
    out
}

fn grid_path(
    ctx: &SearchContext<'_>,
    start_ix: usize,
    start_iy: usize,
    end_ix: usize,
    end_iy: usize,
    source_horizontal: bool,
) -> Option<Vec<RoutePoint>> {
    let nx = ctx.nx;
    let ny = ctx.ny;
    let state_count = nx * ny * 2;
    let mut dist = vec![f32::INFINITY; state_count];
    let mut bends_table = vec![u16::MAX; state_count];
    let mut parent = vec![u32::MAX; state_count];
    let mut heap = BinaryHeap::new();

    let start_point = (ctx.xs[start_ix], ctx.ys[start_iy]);
    let start_heuristic = ctx.heuristic(start_point);
    let source_dir = if source_horizontal { 0u8 } else { 1u8 };
    for dir in [0u8, 1u8] {
        let g = if dir == source_dir {
            0.0
        } else {
            PORT_ALIGNMENT_PENALTY
        };
        let state = state_index(start_ix, start_iy, nx, dir);
        dist[state] = g;
        bends_table[state] = 0;
        parent[state] = u32::MAX;
        heap.push(HeapNode {
            f: g + start_heuristic,
            g,
            bends: 0,
            ix: start_ix as u16,
            iy: start_iy as u16,
            dir,
        });
    }

    let neighbors: [(isize, isize, u8); 4] = [(1, 0, 0), (-1, 0, 0), (0, 1, 1), (0, -1, 1)];
    let mut goal_state = None;
    while let Some(node) = heap.pop() {
        let ix = usize::from(node.ix);
        let iy = usize::from(node.iy);
        let state = state_index(ix, iy, nx, node.dir);
        if node.g > dist[state] + 1e-4 || node.bends != bends_table[state] {
            continue;
        }
        if ix == end_ix && iy == end_iy {
            goal_state = Some(state);
            break;
        }
        let current = (ctx.xs[ix], ctx.ys[iy]);
        for &(dx, dy, next_dir) in &neighbors {
            let nxi = ix as isize + dx;
            let nyi = iy as isize + dy;
            if nxi < 0 || nyi < 0 || nxi >= nx as isize || nyi >= ny as isize {
                continue;
            }
            let (nix, niy) = (nxi as usize, nyi as usize);
            let next = (ctx.xs[nix], ctx.ys[niy]);
            let Some(mut cost) = ctx.segment_cost(current, next, node.dir, next_dir) else {
                continue;
            };
            cost += (next.0 - current.0).abs() + (next.1 - current.1).abs();
            if nix == end_ix && niy == end_iy && next_dir != ctx.target_dir {
                cost += PORT_ALIGNMENT_PENALTY;
            }
            let bends = node.bends.saturating_add(u16::from(next_dir != node.dir));
            let new_g = node.g + cost;
            let next_state = state_index(nix, niy, nx, next_dir);
            let improved = new_g < dist[next_state] - 1e-4
                || ((new_g - dist[next_state]).abs() <= 1e-4 && bends < bends_table[next_state]);
            if improved {
                dist[next_state] = new_g;
                bends_table[next_state] = bends;
                parent[next_state] = state as u32;
                heap.push(HeapNode {
                    f: new_g + ctx.heuristic(next),
                    g: new_g,
                    bends,
                    ix: nix as u16,
                    iy: niy as u16,
                    dir: next_dir,
                });
            }
        }
    }

    let goal_state = goal_state?;
    let mut cells: Vec<(usize, usize)> = Vec::new();
    let mut cursor = Some(goal_state);
    while let Some(state) = cursor {
        let cell = state / 2;
        let iy = cell / nx;
        let ix = cell % nx;
        cells.push((ix, iy));
        let prev = parent[state];
        cursor = (prev != u32::MAX).then_some(prev as usize);
    }
    cells.reverse();
    Some(
        cells
            .into_iter()
            .map(|(ix, iy)| (ctx.xs[ix], ctx.ys[iy]))
            .collect(),
    )
}

/// Route a SmoothStep/Step edge around nearby cards when the default orthogonal
/// path intersects an obstacle or an endpoint card.
///
/// Returns `None` when the default path is already clear (or no detour can be
/// found), preserving the existing route verbatim.
pub(crate) fn route_around_obstacles(
    state: &FlowState,
    edge: &FlowEdge,
    endpoints: Endpoints,
    default_points: &[RoutePoint],
    offset: f32,
    ignore_obstacle: Option<&NodeId>,
) -> Option<Vec<RoutePoint>> {
    let ((start_x, start_y), source_side, (end_x, end_y), target_side) = endpoints;
    let start = (start_x, start_y);
    let end = (end_x, end_y);
    if !start.0.is_finite() || !start.1.is_finite() || !end.0.is_finite() || !end.1.is_finite() {
        return None;
    }
    let src_id = state.resolved_endpoint_id(&edge.source)?;
    let tgt_id = state.resolved_endpoint_id(&edge.target)?;
    let src_node = state.get_node(&src_id)?;
    let tgt_node = state.get_node(&tgt_id)?;
    let src_rect = Rect::from_node(src_node);
    let tgt_rect = Rect::from_node(tgt_node);

    let obstacles: Vec<Rect> = state
        .nodes
        .iter()
        .filter(|node| is_obstacle(node, &src_id, &tgt_id, ignore_obstacle))
        .map(Rect::from_node)
        .collect();

    if default_path_is_clear(default_points, &obstacles, src_rect, tgt_rect) {
        return None;
    }

    let base_offset = offset.max(16.0);
    let src_blockers: Vec<Rect> = obstacles
        .iter()
        .copied()
        .chain(std::iter::once(tgt_rect))
        .collect();
    let start_stub = port_stub(start, src_rect, source_side, base_offset, &src_blockers);
    let tgt_blockers: Vec<Rect> = obstacles
        .iter()
        .copied()
        .chain(std::iter::once(src_rect))
        .collect();
    let end_stub = port_stub(end, tgt_rect, target_side, base_offset, &tgt_blockers);

    let midpoint = (
        (start_stub.0 + end_stub.0) * 0.5,
        (start_stub.1 + end_stub.1) * 0.5,
    );
    let window =
        Rect::from_points([start, start_stub, end_stub, end].iter())?.inflated(LOCAL_WINDOW_PAD);
    let local = gather_local_obstacles(&obstacles, window, midpoint);

    let mut union = src_rect.union(tgt_rect);
    for rect in &local {
        union = union.union(*rect);
    }
    let all_rects: Vec<Rect> = local.iter().copied().chain([src_rect, tgt_rect]).collect();

    let mut raw_xs = vec![
        start_stub.0,
        end_stub.0,
        midpoint.0,
        union.min_x - ESCAPE_RAIL_PAD,
        union.max_x + ESCAPE_RAIL_PAD,
    ];
    let mut raw_ys = vec![
        start_stub.1,
        end_stub.1,
        midpoint.1,
        union.min_y - ESCAPE_RAIL_PAD,
        union.max_y + ESCAPE_RAIL_PAD,
    ];
    for rect in &all_rects {
        raw_xs.push(rect.min_x - PAD);
        raw_xs.push(rect.max_x + PAD);
        raw_ys.push(rect.min_y - PAD);
        raw_ys.push(rect.max_y + PAD);
    }
    raw_xs.extend(corridor_midpoints(&all_rects, true));
    raw_ys.extend(corridor_midpoints(&all_rects, false));

    let xs = normalize_axis(
        raw_xs,
        [start_stub.0, end_stub.0],
        midpoint.0,
        &[union.min_x - ESCAPE_RAIL_PAD, union.max_x + ESCAPE_RAIL_PAD],
        MAX_AXIS_COORDS,
    );
    let ys = normalize_axis(
        raw_ys,
        [start_stub.1, end_stub.1],
        midpoint.1,
        &[union.min_y - ESCAPE_RAIL_PAD, union.max_y + ESCAPE_RAIL_PAD],
        MAX_AXIS_COORDS,
    );
    let start_ix = find_coord(&xs, start_stub.0)?;
    let start_iy = find_coord(&ys, start_stub.1)?;
    let end_ix = find_coord(&xs, end_stub.0)?;
    let end_iy = find_coord(&ys, end_stub.1)?;

    let source_horizontal = matches!(source_side, HandlePosition::Left | HandlePosition::Right);
    let target_dir = if matches!(target_side, HandlePosition::Left | HandlePosition::Right) {
        0
    } else {
        1
    };
    let ctx = SearchContext {
        xs: &xs,
        ys: &ys,
        nx: xs.len(),
        ny: ys.len(),
        local: &local,
        src_rect,
        tgt_rect,
        start_stub,
        end_stub,
        target_dir,
    };
    let path = grid_path(&ctx, start_ix, start_iy, end_ix, end_iy, source_horizontal)?;
    let mut points = Vec::with_capacity(path.len() + 4);
    points.push(start);
    points.push(start_stub);
    points.extend(path);
    points.push(end_stub);
    points.push(end);
    let simplified = simplify_polyline(points);
    if simplified.len() >= 2 {
        Some(simplified)
    } else {
        None
    }
}

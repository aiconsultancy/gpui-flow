/// Result of straight path computation.
pub struct StraightPath {
    pub source: (f32, f32),
    pub target: (f32, f32),
    pub label_x: f32,
    pub label_y: f32,
}

/// Compute a straight edge path between two points.
pub fn get_straight_path(
    source_x: f32,
    source_y: f32,
    target_x: f32,
    target_y: f32,
) -> StraightPath {
    StraightPath {
        source: (source_x, source_y),
        target: (target_x, target_y),
        label_x: (source_x + target_x) / 2.0,
        label_y: (source_y + target_y) / 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_path_computes_endpoints_and_midpoint() {
        let path = get_straight_path(10.0, 20.0, 50.0, 100.0);
        assert_eq!(path.source, (10.0, 20.0));
        assert_eq!(path.target, (50.0, 100.0));
        assert_eq!((path.label_x, path.label_y), (30.0, 60.0));
    }
}

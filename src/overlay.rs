use crate::{FlowNode, Viewport};

fn luminance(color: u32) -> f32 {
    let channel = |shift| {
        let value = ((color >> shift) & 255u32) as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

/// Choose black or white ink for maximum contrast against an opaque 0xRRGGBB fill.
pub fn readable_ink(background: u32) -> u32 {
    if luminance(background) > 0.179 {
        0x000000
    } else {
        0xffffff
    }
}

/// Contrast ratio of two opaque 0xRRGGBB colors, from 1 to 21.
pub fn contrast_ratio(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn centered((x, y): (f32, f32), (w, h): (f32, f32)) -> Self {
        Self {
            x: x - w / 2.0,
            y: y - h / 2.0,
            w,
            h,
        }
    }

    pub fn intersects(self, other: Self) -> bool {
        self.x < other.x + other.w
            && self.x + self.w > other.x
            && self.y < other.y + other.h
            && self.y + self.h > other.y
    }

    pub fn within(self, (w, h): (f32, f32)) -> bool {
        self.x >= 8.0 && self.y >= 8.0 && self.x + self.w <= w - 8.0 && self.y + self.h <= h - 8.0
    }
}

pub(crate) fn node_rect(node: &FlowNode, viewport: &Viewport, inset: f32) -> Rect {
    let (x, y) = viewport.flow_to_screen(node.position);
    let (w, h) = node.dimensions();
    Rect {
        x: x - inset,
        y: y - inset,
        w: w * viewport.zoom + inset * 2.0,
        h: h * viewport.zoom + inset * 2.0,
    }
}

pub(crate) fn toolbar_position(
    anchor: Rect,
    size: (f32, f32),
    viewport: (f32, f32),
    obstacles: &[Rect],
) -> (f32, f32) {
    let (w, h) = size;
    let clamp = |x: f32, y: f32| Rect {
        x: x.clamp(8.0, (viewport.0 - w - 8.0).max(8.0)),
        y: y.clamp(8.0, (viewport.1 - h - 8.0).max(8.0)),
        w,
        h,
    };
    let x = anchor.x + (anchor.w - w) / 2.0;
    let mut candidates = vec![
        clamp(x, anchor.y - h - 12.0),
        clamp(x, anchor.y + anchor.h + 12.0),
    ];
    // A wire label often blocks only a corner. Slide along the card before
    // sending its actions away from the pointer.
    for step in 1..=5 {
        for dx in [-1., 1.] {
            let left = x + dx * w * step as f32 / 10.;
            candidates.push(clamp(left, anchor.y - h - 12.));
            candidates.push(clamp(left, anchor.y + anchor.h + 12.));
        }
    }
    for step in 1..=8 {
        let gap = 12. + step as f32 * (h * 0.5);
        candidates.push(clamp(x, anchor.y - h - gap));
        candidates.push(clamp(x, anchor.y + anchor.h + gap));
    }
    let y = anchor.y + (anchor.h - h) / 2.;
    candidates.push(clamp(anchor.x - w - 12., y));
    candidates.push(clamp(anchor.x + anchor.w + 12., y));
    // Search the perimeter, keeping controls inside the canvas in every corner.
    for i in 0..=32 {
        let t = i as f32 / 32.0;
        candidates.extend([
            clamp(t * (viewport.0 - w), 8.0),
            clamp(t * (viewport.0 - w), viewport.1 - h - 8.0),
            clamp(8.0, t * (viewport.1 - h)),
            clamp(viewport.0 - w - 8.0, t * (viewport.1 - h)),
        ]);
    }
    let best = candidates
        .iter()
        .find(|candidate| {
            candidate.within(viewport)
                && obstacles
                    .iter()
                    .all(|obstacle| !candidate.intersects(*obstacle))
        })
        .unwrap_or_else(|| {
            candidates
                .iter()
                .min_by_key(|candidate| {
                    obstacles
                        .iter()
                        .filter(|obstacle| candidate.intersects(**obstacle))
                        .count()
                })
                .unwrap()
        });
    (best.x, best.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_label_ink_has_aa_contrast_on_light_dark_and_signal_backgrounds() {
        for background in [0xffffff, 0x111827, 0xfbf8ed, 0x000000, 0x0000ff, 0x3b0000] {
            let ink = readable_ink(background);
            let a = luminance(background);
            let b = luminance(ink);
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
        }
    }

    #[test]
    fn toolbar_tries_below_when_neighbor_blocks_above() {
        let node = Rect {
            x: 100.0,
            y: 100.0,
            w: 120.0,
            h: 60.0,
        };
        let neighbor = Rect {
            x: 80.0,
            y: 40.0,
            w: 180.0,
            h: 45.0,
        };
        let (x, y) = toolbar_position(node, (160.0, 30.0), (500.0, 400.0), &[node, neighbor]);
        let toolbar = Rect {
            x,
            y,
            w: 160.0,
            h: 30.0,
        };
        assert!(toolbar.y > node.y + node.h);
        assert!(!toolbar.intersects(neighbor));
        assert!(toolbar.within((500.0, 400.0)));
    }

    #[test]
    fn toolbar_stays_local_when_labels_cover_both_centered_slots() {
        let node = Rect {
            x: 80.,
            y: 250.,
            w: 200.,
            h: 66.,
        };
        let above = Rect {
            x: 219.,
            y: 204.,
            w: 110.,
            h: 24.,
        };
        let below = Rect {
            x: 115.,
            y: 344.,
            w: 120.,
            h: 24.,
        };
        let (x, y) = toolbar_position(node, (200., 32.), (960., 640.), &[node, above, below]);
        let toolbar = Rect {
            x,
            y,
            w: 200.,
            h: 32.,
        };
        assert_eq!(toolbar.y, node.y - 44.);
        assert!(!toolbar.intersects(above));
    }

    #[test]
    fn toolbar_stays_inside_all_viewport_corners() {
        for (x, y) in [(0.0, 0.0), (400.0, 0.0), (0.0, 340.0), (400.0, 340.0)] {
            let node = Rect {
                x,
                y,
                w: 100.0,
                h: 60.0,
            };
            let (x, y) = toolbar_position(node, (180.0, 32.0), (500.0, 400.0), &[node]);
            let toolbar = Rect {
                x,
                y,
                w: 180.0,
                h: 32.0,
            };
            assert!(toolbar.within((500.0, 400.0)));
            assert!(!toolbar.intersects(node));
        }
    }
}

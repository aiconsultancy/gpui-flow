use gpui::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Accent {
    #[default]
    Inset,
    Flush,
    Outline,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CornerCurve {
    #[default]
    Circular,
    Continuous,
}

/// Logical screen pixels. The rail is decorative; editing it never moves a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardStyle {
    pub accent: Accent,
    pub width: u8,
    /// Equal space before and after an inset rail. Text padding for other styles.
    pub gap: u8,
    pub inset: u8,
    pub rail_radius: u8,
    pub radius: u8,
    pub curve: CornerCurve,
}

impl Default for CardStyle {
    fn default() -> Self {
        Self {
            accent: Accent::Inset,
            width: 3,
            gap: 8,
            inset: 8,
            rail_radius: 2,
            radius: 8,
            curve: CornerCurve::Circular,
        }
    }
}

impl CardStyle {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn text_insets(self) -> (f32, f32) {
        let gap = f32::from(self.gap);
        let width = f32::from(self.width);
        match self.accent {
            Accent::Inset => (gap * 2. + width, gap),
            Accent::Flush => (width + gap, gap),
            Accent::Outline => (width + gap, width + gap),
            Accent::None => (gap, gap),
        }
    }

    /// Draw a complete card behind its content. Pair with `FlowGraph::card_nodes`.
    pub fn render(self, fill: Hsla, border: Hsla, accent: Hsla, body: impl IntoElement) -> Div {
        let (left, right) = self.text_insets();
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .flex()
            .items_center()
            .pl(px(left))
            .pr(px(right))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let w = bounds.size.width.as_f32();
                        let h = bounds.size.height.as_f32();
                        let width = f32::from(self.width).min(w * 0.5).min(h * 0.5);
                        let radius = f32::from(self.radius);
                        let shape = |window: &mut Window, color, stroke| {
                            paint_shape(window, bounds, radius, self.curve, color, stroke);
                        };
                        shape(window, fill, None);
                        if self.accent == Accent::Outline {
                            shape(window, accent, Some(width));
                            return;
                        }
                        shape(window, border, Some(1.));
                        if width == 0. {
                            return;
                        }
                        match self.accent {
                            Accent::Inset => {
                                let x = f32::from(self.gap);
                                if x + width > w {
                                    return;
                                }
                                // The continuous contour lies outside the inscribed
                                // circular arc of the same span. Keep both tips inside.
                                let span = corner_span(radius, self.curve, w.min(h) * 0.5);
                                let dx = (span - x.min(w - x - width)).max(0.);
                                let clearance = span - (span * span - dx * dx).max(0.).sqrt();
                                let y = f32::from(self.inset).min((h - width) * 0.5).max(clearance);
                                if 2. * y >= h {
                                    return;
                                }
                                let rail = Bounds::new(
                                    bounds.origin + point(px(x), px(y)),
                                    size(px(width), px(h - 2. * y)),
                                );
                                window.paint_quad(quad(
                                    rail,
                                    px(f32::from(self.rail_radius).min(width.min(h - 2. * y) / 2.)),
                                    accent,
                                    px(0.),
                                    transparent_black(),
                                    BorderStyle::default(),
                                ));
                            }
                            Accent::Flush => {
                                let clip =
                                    Bounds::new(bounds.origin, size(px(width), bounds.size.height));
                                window.with_content_mask(
                                    Some(ContentMask { bounds: clip }),
                                    |window| shape(window, accent, None),
                                );
                            }
                            Accent::Outline | Accent::None => {}
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(body)
    }

    pub(crate) fn ring(self, inset: f32, width: f32, color: u32) -> Div {
        div().absolute().inset(px(-inset)).child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    paint_shape(
                        window,
                        bounds,
                        f32::from(self.radius) + inset,
                        self.curve,
                        rgb(color).into(),
                        Some(width),
                    );
                },
            )
            .size_full(),
        )
    }
}

fn corner_span(radius: f32, curve: CornerCurve, limit: f32) -> f32 {
    match curve {
        CornerCurve::Circular => radius.min(limit),
        CornerCurve::Continuous => (radius * 1.45).min(limit),
    }
}

fn paint_shape(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius: f32,
    curve: CornerCurve,
    color: Hsla,
    stroke: Option<f32>,
) {
    if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) || stroke == Some(0.) {
        return;
    }
    let limit = bounds.size.width.min(bounds.size.height).as_f32() / 2.;
    let radius = radius.min(limit);
    if curve == CornerCurve::Circular || radius == 0. {
        let fill = if stroke.is_some() {
            transparent_black()
        } else {
            color
        };
        window.paint_quad(quad(
            bounds,
            px(radius),
            fill,
            px(stroke.unwrap_or_default()),
            color,
            BorderStyle::default(),
        ));
        return;
    }
    let inset = stroke.unwrap_or_default() / 2.;
    let r = (corner_span(radius, curve, limit) - inset).max(0.);
    let x = bounds.origin.x.as_f32() + inset;
    let y = bounds.origin.y.as_f32() + inset;
    let right = x + bounds.size.width.as_f32() - 2. * inset;
    let bottom = y + bounds.size.height.as_f32() - 2. * inset;
    let mut path = match stroke {
        Some(width) => PathBuilder::stroke(px(width)),
        None => PathBuilder::fill(),
    };
    path.move_to(point(px(x + r), px(y)));
    // Two mirrored cubics per quadrant. The first two controls lie on the
    // tangent, giving zero curvature at each join with a straight side.
    for (cx, cy, dx, dy) in [
        (right, y, 1., 0.),
        (right, bottom, 0., 1.),
        (x, bottom, -1., 0.),
        (x, y, 0., -1.),
    ] {
        let p = |u: f32, v: f32| {
            point(
                px(cx + r * (dx * (u - 1.) - dy * v)),
                px(cy + r * (dy * (u - 1.) + dx * v)),
            )
        };
        path.line_to(p(0., 0.));
        path.cubic_bezier_to(p(0.78, 0.22), p(0.34, 0.), p(0.56, 0.));
        path.cubic_bezier_to(p(1., 1.), p(1., 0.44), p(1., 0.66));
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

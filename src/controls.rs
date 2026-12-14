use gpui::prelude::FluentBuilder as _;
use gpui::*;

use crate::store::FlowState;

/// A controls panel with zoom +/-, fit-view, and interactivity lock buttons.
///
/// Position this absolutely in a corner of your flow graph container.
pub struct Controls {
    state: Entity<FlowState>,
    container_size: (f32, f32),
    bg_color: u32,
    border_color: u32,
    text_color: u32,
    hover_color: u32,
    active_color: u32,
    subscription: Option<Subscription>,
    initial_fit: std::rc::Rc<std::cell::Cell<Option<f32>>>,
}

impl Controls {
    pub fn new(state: Entity<FlowState>) -> Self {
        Self {
            state,
            container_size: (900.0, 600.0),
            bg_color: 0x18181b,
            border_color: 0x27272a,
            text_color: 0xa1a1aa,
            hover_color: 0x27272a,
            active_color: 0x3b82f6,
            subscription: None,
            initial_fit: std::rc::Rc::new(std::cell::Cell::new(None)),
        }
    }

    /// Set the container size (needed for zoom centering and fit-view).
    pub fn container_size(mut self, width: f32, height: f32) -> Self {
        self.container_size = (width, height);
        self
    }

    /// Fit once after the graph has measured its unobstructed canvas.
    pub fn fit_on_mount(self, padding: f32) -> Self {
        self.initial_fit.set(Some(padding));
        self
    }

    /// Update theme colors at runtime to match the host application's theme.
    pub fn set_theme_colors(&mut self, bg: u32, border: u32, text: u32, hover: u32, active: u32) {
        self.bg_color = bg;
        self.border_color = border;
        self.text_color = text;
        self.hover_color = hover;
        self.active_color = active;
    }
}

impl Render for Controls {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.subscription.is_none() {
            self.subscription = Some(cx.observe(&self.state, |_, _, cx| cx.notify()));
        }
        let state_zoom_in = self.state.clone();
        let state_zoom_out = self.state.clone();
        let state_fit = self.state.clone();
        let state_lock = self.state.clone();
        let is_locked = !self.state.read(cx).interactive;
        let fallback = self.container_size;
        let entity_id = cx.entity_id();

        let bg = self.bg_color;
        let border = self.border_color;
        let text = self.text_color;
        let hover = self.hover_color;
        let active = self.active_color;
        let initial_fit = self.initial_fit.clone();
        let state_for_measure = self.state.clone();

        div()
            .relative()
            .flex()
            .items_center()
            .p_1()
            .bg(gpui::rgb(bg))
            .rounded_md()
            .border_1()
            .border_color(gpui::rgb(border))
            .shadow_sm()
            .child(control_button(
                ControlGlyph::ZoomIn,
                "Zoom in",
                text,
                hover,
                false,
                active,
                {
                    move |_, cx| {
                        state_zoom_in.update(cx, |state, cx| {
                            let (cw, ch) = state.canvas_size.unwrap_or(fallback);
                            state.zoom_in_animated(cw, ch, 220);
                            cx.notify();
                        });
                        cx.notify(entity_id);
                    }
                },
            ))
            .child(control_button(
                ControlGlyph::ZoomOut,
                "Zoom out",
                text,
                hover,
                false,
                active,
                {
                    move |_, cx| {
                        state_zoom_out.update(cx, |state, cx| {
                            let (cw, ch) = state.canvas_size.unwrap_or(fallback);
                            state.zoom_out_animated(cw, ch, 220);
                            cx.notify();
                        });
                        cx.notify(entity_id);
                    }
                },
            ))
            .child(div().w(px(1.0)).h(px(16.0)).bg(gpui::rgb(border)).mx_1())
            .child(control_button(
                ControlGlyph::Fit,
                "Fit graph",
                text,
                hover,
                false,
                active,
                {
                    move |_, cx| {
                        state_fit.update(cx, |state, cx| {
                            let (cw, ch) = state.canvas_size.unwrap_or(fallback);
                            state.fit_view_animated(40.0, cw, ch, 260);
                            cx.notify();
                        });
                        cx.notify(entity_id);
                    }
                },
            ))
            .child(div().w(px(1.0)).h(px(16.0)).bg(gpui::rgb(border)).mx_1())
            .child(control_button(
                ControlGlyph::Lock(is_locked),
                if is_locked {
                    "Unlock canvas · currently locked"
                } else {
                    "Lock canvas · currently unlocked"
                },
                text,
                hover,
                is_locked,
                active,
                {
                    move |_, cx| {
                        state_lock.update(cx, |state, cx| {
                            state.interactive = !state.interactive;
                            cx.notify();
                        });
                        cx.notify(entity_id);
                    }
                },
            ))
            .child(
                canvas(
                    |_, _, _| {},
                    move |_, (), _, cx| {
                        let Some(padding) = initial_fit.get() else {
                            return;
                        };
                        let Some((width, height)) = state_for_measure.read(cx).canvas_size else {
                            return;
                        };
                        initial_fit.set(None);
                        state_for_measure.update(cx, |state, cx| {
                            state.fit_view(padding, width, height);
                            cx.notify();
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

fn control_button(
    glyph: ControlGlyph,
    label: &'static str,
    text_color: u32,
    hover_color: u32,
    latched: bool,
    active_color: u32,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let ink = text_color;
    let id = match glyph {
        ControlGlyph::ZoomIn => "flow-zoom-in",
        ControlGlyph::ZoomOut => "flow-zoom-out",
        ControlGlyph::Fit => "flow-fit",
        ControlGlyph::Lock(_) => "flow-lock",
    };
    let is_toggle = match glyph {
        ControlGlyph::Lock(_) => true,
        ControlGlyph::ZoomIn | ControlGlyph::ZoomOut | ControlGlyph::Fit => false,
    };
    let mut btn = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .when(is_toggle, |button| {
            button.aria_toggled(if latched {
                Toggled::True
            } else {
                Toggled::False
            })
        })
        .focusable()
        .tab_stop(true)
        .focus_visible(move |style| style.bg(gpui::rgb(hover_color)))
        .w(px(28.0))
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .cursor(CursorStyle::PointingHand)
        .text_sm()
        .hover(move |style| style.bg(gpui::rgb(hover_color)))
        .active(move |style| style.bg(gpui::rgb(hover_color)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| on_click(window, cx))
        .tooltip(move |_, cx| {
            cx.new(|_| ControlTooltip {
                label,
                text: text_color,
                background: hover_color,
            })
            .into()
        })
        .child(control_glyph(glyph, ink));

    if latched {
        btn = btn
            .bg(gpui::rgb(hover_color))
            .border_1()
            .border_color(gpui::rgb(active_color))
            .text_color(gpui::rgb(text_color));
    } else {
        btn = btn.text_color(gpui::rgb(text_color));
    }
    btn
}

struct ControlTooltip {
    label: &'static str,
    text: u32,
    background: u32,
}

impl Render for ControlTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .text_xs()
            .bg(rgb(self.background))
            .text_color(rgb(self.text))
            .child(self.label)
    }
}

#[derive(Clone, Copy)]
enum ControlGlyph {
    ZoomIn,
    ZoomOut,
    Fit,
    Lock(bool),
}

fn control_glyph(glyph: ControlGlyph, color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let mut path = PathBuilder::stroke(px(1.5));
            let point = |x, y| bounds.origin + gpui::point(px(x), px(y));
            let mut segment = |points: &[(f32, f32)]| {
                path.move_to(point(points[0].0, points[0].1));
                for &(x, y) in &points[1..] {
                    path.line_to(point(x, y));
                }
            };
            match glyph {
                ControlGlyph::ZoomIn => {
                    segment(&[(3., 8.), (13., 8.)]);
                    segment(&[(8., 3.), (8., 13.)]);
                }
                ControlGlyph::ZoomOut => segment(&[(3., 8.), (13., 8.)]),
                ControlGlyph::Fit => {
                    segment(&[(6., 2.), (2., 2.), (2., 6.)]);
                    segment(&[(10., 2.), (14., 2.), (14., 6.)]);
                    segment(&[(2., 10.), (2., 14.), (6., 14.)]);
                    segment(&[(10., 14.), (14., 14.), (14., 10.)]);
                }
                ControlGlyph::Lock(locked) => {
                    segment(&[(3., 7.), (13., 7.), (13., 14.), (3., 14.), (3., 7.)]);
                    if locked {
                        segment(&[
                            (5., 7.),
                            (5., 4.),
                            (6., 2.),
                            (10., 2.),
                            (11., 4.),
                            (11., 7.),
                        ]);
                    } else {
                        segment(&[(5., 7.), (5., 4.), (6., 2.), (10., 2.), (12., 4.)]);
                    }
                    segment(&[(8., 10.), (8., 12.)]);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, gpui::rgb(color));
            }
        },
    )
    .size(px(16.0))
}

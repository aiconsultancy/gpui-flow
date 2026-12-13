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
        }
    }

    /// Set the container size (needed for zoom centering and fit-view).
    pub fn container_size(mut self, width: f32, height: f32) -> Self {
        self.container_size = (width, height);
        self
    }

    /// Update theme colors at runtime to match the host application's theme.
    pub fn set_theme_colors(
        &mut self,
        bg: u32,
        border: u32,
        text: u32,
        hover: u32,
        active: u32,
    ) {
        self.bg_color = bg;
        self.border_color = border;
        self.text_color = text;
        self.hover_color = hover;
        self.active_color = active;
    }
}

impl Render for Controls {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .bg(gpui::rgb(bg))
            .rounded_md()
            .border_1()
            .border_color(gpui::rgb(border))
            .shadow_sm()
            .child(control_button("+", text, hover, false, active, {
                move |_, _, cx| {
                    state_zoom_in.update(cx, |state, cx| {
                        let (cw, ch) = state.canvas_size.unwrap_or(fallback);
                        state.zoom_in_animated(cw, ch, 220);
                        cx.notify();
                    });
                    cx.notify(entity_id);
                }
            }))
            .child(control_button("\u{2212}", text, hover, false, active, {
                move |_, _, cx| {
                    state_zoom_out.update(cx, |state, cx| {
                        let (cw, ch) = state.canvas_size.unwrap_or(fallback);
                        state.zoom_out_animated(cw, ch, 220);
                        cx.notify();
                    });
                    cx.notify(entity_id);
                }
            }))
            .child(div().h(px(1.0)).bg(gpui::rgb(border)).mx_1())
            .child(control_button("\u{2922}", text, hover, false, active, {
                move |_, _, cx| {
                    state_fit.update(cx, |state, cx| {
                        let (cw, ch) = state.canvas_size.unwrap_or(fallback);
                        state.fit_view_animated(40.0, cw, ch, 260);
                        cx.notify();
                    });
                    cx.notify(entity_id);
                }
            }))
            .child(div().h(px(1.0)).bg(gpui::rgb(border)).mx_1())
            .child(control_button(
                if is_locked { "L" } else { "U" },
                text,
                hover,
                is_locked,
                active,
                {
                    move |_, _, cx| {
                        state_lock.update(cx, |state, _| {
                            state.interactive = !state.interactive;
                        });
                        cx.notify(entity_id);
                    }
                },
            ))
    }
}

fn control_button(
    label: &'static str,
    text_color: u32,
    hover_color: u32,
    latched: bool,
    active_color: u32,
    on_click: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut btn = div()
        .id(SharedString::from(label))
        .w(px(28.0))
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .cursor(CursorStyle::PointingHand)
        .text_sm()
        .hover(move |style| style.bg(gpui::rgb(hover_color)))
        .on_mouse_down(MouseButton::Left, on_click)
        .child(label);

    if latched {
        btn = btn
            .bg(gpui::rgb(active_color))
            .text_color(gpui::rgb(0xffffff));
    } else {
        btn = btn.text_color(gpui::rgb(text_color));
    }
    btn
}

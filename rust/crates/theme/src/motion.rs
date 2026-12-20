//! Animations and shadows of the old CSS, as helpers for egui (rust/DESIGN.md section "Motion").
//! All durations are the ones of the old stylesheet; with `reduced` set (system "reduce motion") every state change is instant.

use crate::Tokens;
use egui::{Color32, Context, Id, Shadow};

/// Hover/press transition of buttons and fields (`transition: background .1s`).
pub const HOVER_S: f32 = 0.1;
/// Appearing of menus and dialogs (`pop` keyframes).
pub const POP_S: f32 = 0.12;
/// One turn of a spinner (`spin .8s linear infinite`).
pub const SPIN_S: f32 = 0.8;
/// One period of the pulsing "connecting" dot (`pulse 1s`).
pub const PULSE_S: f32 = 1.0;
/// One period of the sliding progress bar (`slide 1s`).
pub const SLIDE_S: f32 = 1.0;

/// Smooth change of a number towards `target` (0.1 s by default); instant when motion is reduced.
pub fn value(ctx: &Context, id: Id, target: f32, seconds: f32, reduced: bool) -> f32 {
    ctx.animate_value_with_time(id, target, if reduced { 0.0 } else { seconds })
}

/// Colour that fades between `from` and `to` while `on` changes (hover and pressed states).
pub fn fade(ctx: &Context, id: Id, on: bool, from: Color32, to: Color32, reduced: bool) -> Color32 {
    let k = ctx.animate_bool_with_time(id, on, if reduced { 0.0 } else { HOVER_S });
    lerp(from, to, k)
}

/// Linear interpolation of two colours (per channel, premultiplied like egui).
pub fn lerp(a: Color32, b: Color32, k: f32) -> Color32 {
    a.lerp_to_gamma(b, k.clamp(0.0, 1.0))
}

/// `pop`: scale 0.97 -> 1 and opacity 0 -> 1 over [`POP_S`]; returns (scale, opacity) for an element shown since `shown`.
pub fn pop(ctx: &Context, id: Id, shown: bool, reduced: bool) -> (f32, f32) {
    let k = ctx.animate_bool_with_time(id, shown, if reduced { 0.0 } else { POP_S });
    (0.97 + 0.03 * k, k)
}

/// Angle in turns (0..1) of a spinner now; asks for repaints while it spins.
pub fn spin(ctx: &Context, reduced: bool) -> f32 {
    cycle(ctx, SPIN_S, reduced)
}

/// Phase 0..1 of a looping animation of period `seconds`; keeps the repaint running. Constant 0 when motion is reduced.
pub fn cycle(ctx: &Context, seconds: f32, reduced: bool) -> f32 {
    if reduced {
        return 0.0;
    }
    ctx.request_repaint();
    (ctx.input(|i| i.time) as f32 / seconds).fract()
}

/// Opacity of the pulsing dot: 1 -> 0.35 -> 1 over [`PULSE_S`].
pub fn pulse(ctx: &Context, reduced: bool) -> f32 {
    let p = cycle(ctx, PULSE_S, reduced);
    1.0 - 0.65 * (1.0 - (p * std::f32::consts::TAU).cos()) / 2.0
}

/// Shadow of dialogs: `0 12px 32px rgba(0,0,0,.55)`.
pub fn shadow_modal() -> Shadow {
    shadow(12, 32, 0.55)
}

/// Shadow of menus and popups: `0 8px 24px rgba(0,0,0,.5)`.
pub fn shadow_menu() -> Shadow {
    shadow(8, 24, 0.5)
}

/// Shadow of toasts: `0 6px 20px rgba(0,0,0,.45)`.
pub fn shadow_toast() -> Shadow {
    shadow(6, 20, 0.45)
}

fn shadow(dy: i8, blur: u8, alpha: f32) -> Shadow {
    Shadow {
        offset: [0, dy],
        blur,
        spread: 0,
        color: Color32::from_black_alpha((alpha * 255.0).round() as u8),
    }
}

/// Frame of a dialog / menu in the colours of `t` with the shadow of the old CSS.
pub fn popup_frame(t: &Tokens, shadow: Shadow, radius: f32) -> egui::Frame {
    egui::Frame::NONE
        .fill(t.chrome)
        .stroke(egui::Stroke::new(1.0, t.line))
        .corner_radius(egui::CornerRadius::same(radius as u8))
        .shadow(shadow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadows_have_the_css_values() {
        let m = shadow_modal();
        assert_eq!((m.offset, m.blur, m.color.a()), ([0, 12], 32, 140));
        assert_eq!(shadow_menu().blur, 24);
        assert_eq!(shadow_toast().offset, [0, 6]);
    }

    #[test]
    fn reduced_motion_is_instant() {
        let ctx = Context::default();
        assert_eq!(value(&ctx, Id::unique("v"), 5.0, 1.0, true), 5.0);
        assert_eq!(cycle(&ctx, 1.0, true), 0.0);
        let (scale, op) = pop(&ctx, Id::unique("p"), true, true);
        assert_eq!((scale, op), (1.0, 1.0));
    }
}

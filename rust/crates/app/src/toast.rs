//! `toast` of the old UI: a short message at the bottom of the window.

use crate::state::AppState;
use crate::widgets::text;
use d256_theme::sizes;
use egui::{Align2, CornerRadius, Frame, Margin, Stroke, vec2};
use std::time::{Duration, Instant};

/// How long a message stays.
const SHOWN: Duration = Duration::from_secs(8);

/// Draw the current message, drop it when its time is over.
pub fn show(ctx: &egui::Context, st: &mut AppState, now: Instant) {
    let Some((msg, since)) = &st.toast else { return };
    let left = SHOWN.saturating_sub(now.saturating_duration_since(*since));
    if left.is_zero() {
        st.toast = None;
        return;
    }
    let t = st.tokens;
    egui::Area::new(egui::Id::unique("d256-toast"))
        .anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -36.0))
        .interactable(false)
        .show(ctx, |ui| {
            let rect = Frame::NONE
                .fill(t.chrome_2)
                .stroke(Stroke::new(1.0, t.line))
                .corner_radius(CornerRadius::same(sizes::R_S as u8))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.label(text(msg, sizes::text::BASE, t.fg, false));
                })
                .response
                .rect;
            // `border-left: 3px solid var(--accent)`
            ui.painter().rect_filled(
                egui::Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
                CornerRadius {
                    nw: 4,
                    sw: 4,
                    ne: 0,
                    se: 0,
                },
                t.accent,
            );
        });
    ctx.request_repaint_after(left);
}

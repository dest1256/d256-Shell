//! The modal dialog of the old UI (`.modal-back` + `.modal`): a dim backdrop that blocks the window, a 460 px card on
//! `chrome-2` with a title, the content and a row of buttons at the right. Esc and a click outside close it (`should_close`).

use crate::widgets::{button, button_danger, text};
use d256_theme::{Tokens, sizes};
use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, Stroke, Ui};

/// What the user did in the dialog this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// Nothing.
    None,
    /// The primary button (or Enter in a field).
    Ok,
    /// The left button (Cancel).
    Cancel,
    /// Esc or a click on the backdrop.
    Dismiss,
}

/// Show a modal with `title`; `content` draws the body (fields, text). The buttons are `cancel` and `ok` (the primary one,
/// right-most); `ok_enabled` greys the primary button out.
pub fn show(
    ctx: &egui::Context,
    t: &Tokens,
    id: &str,
    title: &str,
    width: f32,
    buttons: (&str, &str),
    content: impl FnOnce(&mut Ui),
) -> Pressed {
    show_styled(ctx, t, id, title, width, buttons, Style::default(), content)
}

/// Looks of a dialog beyond the plain one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    /// The right (primary) button is red: a destructive answer.
    pub danger: bool,
    /// The left button is the primary one (blue), as the safe answer of a warning.
    pub cancel_primary: bool,
    /// A 3 px bar of this colour on the left edge of the card (the warning of a changed host key).
    pub left_bar: Option<Color32>,
}

/// [`show`] with a [`Style`].
#[allow(clippy::too_many_arguments)]
pub fn show_styled(
    ctx: &egui::Context,
    t: &Tokens,
    id: &str,
    title: &str,
    width: f32,
    (cancel, ok): (&str, &str),
    style: Style,
    content: impl FnOnce(&mut Ui),
) -> Pressed {
    let mut pressed = Pressed::None;
    let frame = Frame::NONE
        .fill(t.chrome_2)
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(sizes::R_M as u8))
        .inner_margin(Margin::same(22))
        .shadow(egui::Shadow {
            offset: [0, 24],
            blur: 56,
            spread: 0,
            color: Color32::from_black_alpha(70),
        });
    let m = egui::Modal::new(egui::Id::unique(("d256-modal", id)))
        .backdrop_color(Color32::from_black_alpha(128))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(width.min(ctx.content_rect().width() - 32.0) - 44.0 - 2.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(text(title, sizes::text::H2 + 1.0, t.fg, true));
            content(ui);
            ui.add_space(7.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let ok_resp = if style.danger {
                    button_danger(ui, t, ok)
                } else {
                    button(ui, t, None, ok, true)
                };
                if ok_resp.clicked() {
                    pressed = Pressed::Ok;
                }
                if button(ui, t, None, cancel, style.cancel_primary).clicked() {
                    pressed = Pressed::Cancel;
                }
            });
            if let Some(c) = style.left_bar {
                let r = ui.min_rect().expand(22.0);
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(r.left_top(), egui::pos2(r.left() + 3.0, r.bottom())),
                    CornerRadius {
                        nw: sizes::R_M as u8,
                        sw: sizes::R_M as u8,
                        ne: 0,
                        se: 0,
                    },
                    c,
                );
            }
        });
    if pressed == Pressed::None && m.should_close() {
        pressed = Pressed::Dismiss;
    }
    pressed
}

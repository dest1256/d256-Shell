//! Pieces around the terminal grid (Stage 5 c): the search bar, the confirmation of a big paste and the scrollbar.
//! The look follows the old version: `.term-search` (top right, 200 px field, up / down / close), the `paste-confirm` dialog
//! (editable text, a warning, `Ctrl+Enter pastes`) and a 12 px scrollbar with a 6 px thumb.

use d256_core::i18n::{t, tf};
use d256_theme::{Tokens, icons, sizes};
use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Color32, Context, CornerRadius, FontId, Id, Key, Layout, Margin, Pos2, Rect, Sense, Stroke, Ui, vec2,
};

/// Width of the scrollbar strip on the right of the terminal (px), like the 12 px `::-webkit-scrollbar` of the old UI.
pub const SCROLLBAR: f32 = 12.0;

/// The search bar state.
#[derive(Default, Debug)]
pub struct Search {
    /// The bar is shown.
    pub open: bool,
    /// What to look for.
    pub query: String,
    /// Take the keyboard focus (and select the text) on the next frame.
    pub focus: bool,
}

/// What the user asked of the search bar this frame.
#[derive(Debug, PartialEq, Eq)]
pub enum SearchAct {
    /// Nothing.
    None,
    /// The text changed: look from the current match (incremental).
    Changed,
    /// Enter: the next match.
    Next,
    /// Shift+Enter / the up button: the previous match.
    Prev,
    /// Esc / the close button.
    Close,
}

fn icon_button(ui: &mut Ui, tk: &Tokens, name: &str, tip: &str, icon: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(sizes::R_S as u8), tk.button_hover);
    }
    let col = if resp.hovered() { tk.fg } else { tk.muted };
    icons::paint(ui, Rect::from_center_size(rect.center(), vec2(icon, icon)), name, col);
    resp.on_hover_text(tip)
}

/// The search bar, floating at the top right of the terminal. `anchor` is its top right corner.
pub fn search_bar(ctx: &Context, id: Id, anchor: Pos2, tk: &Tokens, s: &mut Search) -> SearchAct {
    let mut act = SearchAct::None;
    egui::Area::new(id.with("search"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(anchor)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(tk.chrome)
                .stroke(Stroke::new(1.0, tk.line))
                .corner_radius(CornerRadius::same(sizes::R_M as u8))
                .inner_margin(Margin::same(6))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(128),
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let edit_id = id.with("search-edit");
                        let te = ui.add(
                            egui::TextEdit::singleline(&mut s.query)
                                .id(edit_id)
                                .hint_text(t("Search in the output"))
                                .desired_width(200.0)
                                .margin(Margin::symmetric(8, 4)),
                        );
                        if s.focus {
                            s.focus = false;
                            te.request_focus();
                            if let Some(mut st) = egui::TextEdit::load_state(ctx, edit_id) {
                                let n = s.query.chars().count();
                                st.cursor
                                    .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(n))));
                                st.store(ctx, edit_id);
                            }
                        }
                        let (enter, esc, shift) =
                            ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape), i.modifiers.shift));
                        if te.changed() {
                            act = SearchAct::Changed;
                        }
                        if te.lost_focus() && enter {
                            act = if shift { SearchAct::Prev } else { SearchAct::Next };
                            te.request_focus();
                        }
                        if (te.has_focus() || te.lost_focus()) && esc {
                            act = SearchAct::Close;
                        }
                        if icon_button(ui, tk, "up", &t("Previous (Shift+Enter)"), 14.0).clicked() {
                            act = SearchAct::Prev;
                        }
                        if icon_button(ui, tk, "down", &t("Next (Enter)"), 14.0).clicked() {
                            act = SearchAct::Next;
                        }
                        if icon_button(ui, tk, "close", &t("Close (Esc)"), 12.0).clicked() {
                            act = SearchAct::Close;
                        }
                    });
                });
        });
    act
}

/// A multi-line or big paste waiting for the user's decision.
#[derive(Debug)]
pub struct PasteDialog {
    /// The text, editable in the dialog.
    pub text: String,
    first: bool,
}

impl PasteDialog {
    /// A dialog for `text`.
    pub fn new(text: String) -> Self {
        Self { text, first: true }
    }
}

/// Outcome of the paste dialog.
#[derive(Debug, PartialEq, Eq)]
pub enum PasteResult {
    /// Still open.
    Pending,
    /// Cancelled (or the text was emptied).
    Cancel,
    /// Paste this text.
    Paste(String),
}

fn lines_of(s: &str) -> usize {
    s.replace("\r\n", "\n").split(['\n', '\r']).count()
}

fn size_text(s: &str) -> String {
    let n = s.encode_utf16().count();
    if n > 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        tf("{0} chars", &[&n])
    }
}

/// The confirmation of a paste that may run as several commands (`confirmPaste` of the old version).
pub fn paste_dialog(ctx: &Context, id: Id, tk: &Tokens, d: &mut PasteDialog) -> PasteResult {
    let mut result = PasteResult::Pending;
    let width = (ctx.content_rect().width() * 0.7).clamp(320.0, 900.0);
    let modal = egui::Modal::new(id.with("paste")).show(ctx, |ui| {
        ui.set_width(width - 48.0);
        let n = lines_of(&d.text);
        let title = if n > 1 {
            tf("Paste {0} lines?", &[&n])
        } else {
            t("Paste text?").into_owned()
        };
        ui.label(
            egui::RichText::new(title)
                .size(sizes::text::BASE + 3.0)
                .strong()
                .color(tk.fg),
        );
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(tf(
                "The pasted text may run as commands ({0}). It can be edited.",
                &[&size_text(&d.text)],
            ))
            .color(tk.warn)
            .size(sizes::text::BASE),
        );
        ui.add_space(6.0);
        let rows = n.clamp(4, 13) + 1;
        let te_id = id.with("paste-edit");
        let te = ui.add(
            egui::TextEdit::multiline(&mut d.text)
                .id(te_id)
                .font(FontId::monospace(12.5))
                .text_color(tk.paste_fg)
                .desired_width(f32::INFINITY)
                .desired_rows(rows)
                .lock_focus(true),
        );
        te.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, t("Pasted text")));
        if d.first {
            d.first = false;
            te.request_focus();
            if let Some(mut st) = egui::TextEdit::load_state(ctx, te_id) {
                let end = d.text.chars().count();
                st.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(end))));
                st.store(ctx, te_id);
            }
        }
        ui.add_space(8.0);
        let ctrl_enter = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Enter));
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Ctrl+Enter pastes")
                    .size(sizes::text::SMALL)
                    .color(tk.muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if crate::widgets::button(ui, tk, None, &t("Paste"), true).clicked() || ctrl_enter {
                    result = PasteResult::Paste(d.text.clone());
                }
                if crate::widgets::button(ui, tk, None, &t("Cancel"), false).clicked() {
                    result = PasteResult::Cancel;
                }
            });
        });
    });
    if modal.should_close() && result == PasteResult::Pending {
        result = PasteResult::Cancel;
    }
    if let PasteResult::Paste(s) = &result
        && s.is_empty()
    {
        result = PasteResult::Cancel;
    }
    result
}

/// The scrollbar in `rect` (the strip at the right edge). Returns the new scroll offset when the user dragged or clicked.
pub fn scrollbar(ui: &mut Ui, rect: Rect, id: Id, history: usize, rows: usize, offset: usize) -> Option<usize> {
    if history == 0 {
        return None;
    }
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let h = rect.height();
    let total = (history + rows) as f32;
    let thumb_h = (rows as f32 / total * h).clamp(24.0_f32.min(h), h);
    let top = rect.top() + (history - offset.min(history)) as f32 / history as f32 * (h - thumb_h);
    let thumb = Rect::from_min_size(Pos2::new(rect.center().x - 3.0, top), vec2(6.0, thumb_h));
    let colour = if resp.hovered() || resp.dragged() {
        Color32::from_gray(0x66)
    } else {
        Color32::from_gray(0x4a)
    };
    ui.painter().rect_filled(thumb, CornerRadius::same(3), colour);
    if (resp.dragged() || resp.clicked())
        && let Some(p) = resp.interact_pointer_pos()
        && h > thumb_h
    {
        let f = ((p.y - rect.top() - thumb_h / 2.0) / (h - thumb_h)).clamp(0.0, 1.0);
        return Some(((1.0 - f) * history as f32).round() as usize);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_and_size_text() {
        assert_eq!(lines_of("a\nb\r\nc"), 3);
        assert_eq!(lines_of("one"), 1);
        assert_eq!(size_text(&"x".repeat(2048)), "2.0 KB");
    }
}

//! Small painted widgets shared by the panels: toolbar buttons, buttons, fields.

use d256_theme::motion;
use d256_theme::{Tokens, fonts, icons, sizes};
use egui::{Align2, Color32, CornerRadius, FontId, Margin, Rect, Response, RichText, Sense, Stroke, Ui, pos2, vec2};

/// Text with the UI font at `size`, optionally semibold.
pub fn text(s: &str, size: f32, color: Color32, bold: bool) -> RichText {
    let r = RichText::new(s).size(size).color(color);
    if bold { r.family(fonts::bold()) } else { r }
}

/// Whether the user asked for reduced motion (set once by the application; see `lib.rs`).
pub fn reduced_motion(ui: &Ui) -> bool {
    ui.data(|d| d.get_temp::<bool>(egui::Id::unique("d256-reduced-motion")))
        .unwrap_or(false)
}

/// Upper-case caption with the letter spacing of the old CSS (`text-transform: uppercase; letter-spacing: .04em`).
pub fn caption(ui: &mut Ui, s: &str, size: f32, color: Color32) -> Response {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &s.to_uppercase(),
        0.0,
        egui::TextFormat {
            font_id: FontId::new(size, fonts::bold()),
            color,
            extra_letter_spacing: size * 0.04,
            ..Default::default()
        },
    );
    ui.label(job)
}

/// Width of a toolbar button with this caption.
pub fn tool_width(ui: &Ui, label: &str) -> f32 {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::proportional(sizes::text::SMALL),
        Color32::WHITE,
    );
    (g.size().x + 24.0 + 2.0).max(sizes::TOOL_MIN_W)
}

/// A toolbar button: glyph above a caption (`.tool`).
pub fn tool_button(ui: &mut Ui, t: &Tokens, glyph: &str, label: &str) -> Response {
    let font = FontId::proportional(sizes::text::SMALL);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, t.muted);
    let w = (galley.size().x + 24.0 + 2.0).max(sizes::TOOL_MIN_W);
    let h = 1.0 + 5.0 + sizes::TOOL_ICON + 3.0 + galley.size().y.ceil() + 5.0 + 1.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let hovered = resp.hovered();
    let red = reduced_motion(ui);
    let k = motion::value(
        ui.ctx(),
        resp.id.with("hover"),
        f32::from(hovered),
        motion::HOVER_S,
        red,
    );
    if k > 0.0 {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(sizes::R_S as u8), t.hover.gamma_multiply(k));
    }
    let icon_rect = Rect::from_center_size(
        pos2(rect.center().x, rect.top() + 6.0 + sizes::TOOL_ICON / 2.0),
        vec2(sizes::TOOL_ICON, sizes::TOOL_ICON),
    );
    icons::paint(ui, icon_rect, glyph, t.accent);
    let color = motion::lerp(t.muted, t.fg, k);
    ui.painter().text(
        pos2(rect.center().x, rect.top() + 6.0 + sizes::TOOL_ICON + 3.0),
        Align2::CENTER_TOP,
        label,
        FontId::proportional(sizes::text::SMALL),
        color,
    );
    resp
}

/// A normal or primary button with an optional glyph (`button`, `button.primary`).
pub fn button(ui: &mut Ui, t: &Tokens, glyph: Option<&str>, label: &str, primary: bool) -> Response {
    button_impl(ui, t, glyph, label, primary, false, false)
}

/// A destructive primary button (red), for "replace the key", "restart".
pub fn button_danger(ui: &mut Ui, t: &Tokens, label: &str) -> Response {
    button_impl(ui, t, None, label, true, false, true)
}

/// [`button`] as wide as the space left (`width: 100%` of the start screens).
pub fn button_full(ui: &mut Ui, t: &Tokens, label: &str, primary: bool) -> Response {
    button_impl(ui, t, None, label, primary, true, false)
}

fn button_impl(
    ui: &mut Ui,
    t: &Tokens,
    glyph: Option<&str>,
    label: &str,
    primary: bool,
    full: bool,
    danger: bool,
) -> Response {
    let (fg, family) = if primary && !danger {
        (t.accent_fg, fonts::bold())
    } else {
        (t.fg, egui::FontFamily::Proportional)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::new(sizes::text::BASE, family), fg);
    let icon_w = if glyph.is_some() { 14.0 + 8.0 } else { 0.0 };
    let size = vec2(
        if full {
            ui.available_width()
        } else {
            14.0 * 2.0 + icon_w + galley.size().x + 2.0
        },
        6.0 * 2.0 + galley.size().y.ceil().max(16.0) + 2.0,
    );
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let red = reduced_motion(ui);
    let (base, hov, down) = if primary {
        {
            let c = if danger { t.danger_bg } else { t.accent };
            (c, scale(c, 1.08), scale(c, 0.9))
        }
    } else {
        (t.chrome_2, t.button_hover, t.button_active)
    };
    let target = if resp.is_pointer_button_down_on() {
        down
    } else if resp.hovered() {
        hov
    } else {
        base
    };
    let fill = animated_color(ui, resp.id.with("fill"), target, red);
    let stroke = if primary {
        Stroke::NONE
    } else {
        Stroke::new(1.0, t.line)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(sizes::R_S as u8),
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    let mut x = rect.center().x - (icon_w + galley.size().x) / 2.0;
    if let Some(g) = glyph {
        icons::paint(
            ui,
            Rect::from_center_size(pos2(x + 7.0, rect.center().y), vec2(14.0, 14.0)),
            g,
            fg,
        );
        x += icon_w;
    }
    ui.painter()
        .galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, fg);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    resp
}

/// Colour that glides to `target` over the hover transition time.
fn animated_color(ui: &Ui, id: egui::Id, target: Color32, reduced: bool) -> Color32 {
    let ch = |i: usize, v: u8| {
        motion::value(ui.ctx(), id.with(i), f32::from(v), motion::HOVER_S, reduced)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(ch(0, target.r()), ch(1, target.g()), ch(2, target.b()))
}

fn scale(c: Color32, k: f32) -> Color32 {
    let f = |v: u8| (f32::from(v) * k).round().min(255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

/// A single-line field with a glyph on the left (`.search input`).
pub fn search_field(ui: &mut Ui, t: &Tokens, glyph: &str, hint: &str, value: &mut String) -> Response {
    field(ui, t, glyph, hint, value, false)
}

/// [`search_field`], optionally hiding what is typed (master password); an empty `glyph` draws none.
pub fn field(ui: &mut Ui, t: &Tokens, glyph: &str, hint: &str, value: &mut String, password: bool) -> Response {
    let width = ui.available_width();
    let height = 36.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let edit_id = ui.scope_id().with(("field", hint));
    let focused = ui.memory(|m| m.has_focus(edit_id));
    let hovered = ui.rect_contains_pointer(rect);
    let target = if focused {
        t.field_focus
    } else if hovered {
        t.field_hover
    } else {
        t.chrome_2
    };
    let fill = animated_color(ui, edit_id.with("fill"), target, reduced_motion(ui));
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(sizes::R_S as u8),
        fill,
        Stroke::new(1.0, t.line),
        egui::StrokeKind::Inside,
    );
    let under = if focused {
        Stroke::new(2.0, t.accent)
    } else {
        Stroke::new(1.0, t.field_underline)
    };
    p.line_segment(
        [
            pos2(rect.left() + 2.0, rect.bottom() - under.width / 2.0),
            pos2(rect.right() - 2.0, rect.bottom() - under.width / 2.0),
        ],
        under,
    );
    if !glyph.is_empty() {
        icons::paint(
            ui,
            Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(14.0, 14.0)),
            glyph,
            t.faint,
        );
    }
    let inner = Rect::from_min_max(
        pos2(
            rect.left() + if glyph.is_empty() { 10.0 } else { 30.0 },
            rect.top() + 1.0,
        ),
        pos2(rect.right() - 8.0, rect.bottom() - 1.0),
    );
    let mut builder = egui::UiBuilder::new().max_rect(inner);
    if glyph.is_empty() {
        // the fields of the start screens have no glyph: the text sits in the middle of the field
        builder = builder.layout(egui::Layout::left_to_right(egui::Align::Center));
    }
    let mut child = ui.new_child(builder);
    // the hint (placeholder) is `--faint`: egui paints it with the weak text colour unless told
    child.visuals_mut().weak_text_color = Some(t.faint);
    let resp = child.add(
        egui::TextEdit::singleline(value)
            .id(edit_id)
            .hint_text(RichText::new(hint).color(t.faint).size(sizes::text::BASE))
            .password(password)
            .font(FontId::proportional(sizes::text::BASE))
            .frame(egui::Frame::NONE)
            .margin(Margin::symmetric(0, if glyph.is_empty() { 3 } else { 7 }))
            .desired_width(inner.width()),
    );
    // the hint is painted inside the field and is no label for screen readers: name the field by it
    let role = if password {
        egui::Role::PasswordInput
    } else {
        egui::Role::TextInput
    };
    resp.widget_info(|| egui::WidgetInfo::labeled(role, true, hint));
    resp
}

/// A context menu in the colours of `.ctx-menu` of the old UI: the second chrome colour (`extreme_bg_color` of the theme), not the
/// window colour that egui's menus use.
pub fn context_menu(resp: &Response, add: impl FnOnce(&mut Ui)) {
    let style = resp.ctx.global_style();
    let frame = egui::Frame::menu(&style).fill(style.visuals.extreme_bg_color);
    let _ = egui::Popup::context_menu(resp).frame(frame).show(add);
}

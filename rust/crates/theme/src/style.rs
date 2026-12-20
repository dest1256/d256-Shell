use crate::{Tokens, sizes};
use egui::{Color32, Context, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, Vec2};

fn solid(c: Color32) -> Stroke {
    Stroke::new(1.0, c)
}

/// Put the theme on the egui context: visuals (colours, radii, strokes), text styles and spacing.
pub fn apply(ctx: &Context, t: &Tokens) {
    let mut v = if t.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let r_s = CornerRadius::same(sizes::R_S as u8);
    v.panel_fill = t.term_bg;
    v.window_fill = t.chrome;
    v.extreme_bg_color = t.chrome_2;
    v.faint_bg_color = t.press;
    v.override_text_color = Some(t.fg);
    v.hyperlink_color = t.accent;
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.danger;
    v.selection.bg_fill = t.accent_mid;
    v.selection.stroke = solid(t.accent);
    v.window_corner_radius = CornerRadius::same(sizes::R_M as u8);
    v.window_stroke = solid(t.line);
    v.menu_corner_radius = CornerRadius::same(sizes::R_S as u8);
    v.window_shadow = egui::Shadow {
        offset: [0, 12],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    v.popup_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(128),
    };

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.chrome;
    w.noninteractive.bg_stroke = solid(t.line);
    w.noninteractive.fg_stroke = solid(t.fg);
    w.noninteractive.corner_radius = r_s;
    w.inactive.bg_fill = t.chrome_2;
    w.inactive.weak_bg_fill = t.chrome_2;
    w.inactive.bg_stroke = solid(t.line);
    w.inactive.fg_stroke = solid(t.fg);
    w.inactive.corner_radius = r_s;
    w.hovered.bg_fill = t.button_hover;
    w.hovered.weak_bg_fill = t.button_hover;
    w.hovered.bg_stroke = solid(t.line);
    w.hovered.fg_stroke = solid(t.fg);
    w.hovered.corner_radius = r_s;
    w.active.bg_fill = t.button_active;
    w.active.weak_bg_fill = t.button_active;
    w.active.bg_stroke = solid(t.line);
    w.active.fg_stroke = solid(t.muted);
    w.active.corner_radius = r_s;
    w.open.bg_fill = t.button_active;
    w.open.weak_bg_fill = t.button_active;
    w.open.corner_radius = r_s;
    ctx.set_visuals(v);

    ctx.all_styles_mut(|s| {
        let prop = |size: f32| FontId::new(size, FontFamily::Proportional);
        s.text_styles = [
            (TextStyle::Small, prop(sizes::text::SMALL)),
            (TextStyle::Body, prop(sizes::text::UI)),
            (TextStyle::Button, prop(sizes::text::UI)),
            (TextStyle::Heading, prop(sizes::text::H1)),
            (
                TextStyle::Monospace,
                FontId::new(sizes::text::UI, FontFamily::Monospace),
            ),
            (TextStyle::Name("base".into()), prop(sizes::text::BASE)),
            (TextStyle::Name("h2".into()), prop(sizes::text::H2)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(14.0, 6.0);
        s.spacing.window_margin = Margin::same(0);
        s.spacing.interact_size = Vec2::new(24.0, 24.0);
        s.interaction.selectable_labels = false;
        s.animation_time = 0.1;
    });
}

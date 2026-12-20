//! The panels of the main window. Heights, widths, paddings and colours follow ui/src/style.css (rust/DESIGN.md).

use crate::state::{AppState, Section};
use crate::widgets::{button, caption, search_field, text, tool_button, tool_width};
use d256_core::{APP_NAME, APP_VERSION, i18n};
use d256_theme::{Tokens, icons, sizes};
use egui::{
    Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Mesh, Panel, Rect, Sense, Shape, Stroke, Ui, pos2,
    vec2,
};

/// Draw the whole window into `ui` (the root ui of the viewport).
pub fn show(ui: &mut Ui, st: &mut AppState) {
    let t = st.tokens;
    // the root ui may carry a margin (egui_kittest wraps it in a central panel): lay out in the whole window instead
    let full = ui.ctx().content_rect();
    let mut root = ui.new_child(egui::UiBuilder::new().max_rect(full));
    let ui = &mut root;
    Panel::top("titlebar")
        .exact_size(sizes::TITLEBAR_H)
        .frame(Frame::NONE.fill(t.chrome))
        .show(ui, |ui| titlebar(ui, st));
    Panel::top("toolbar")
        .min_size(toolbar_height(ui))
        .frame(Frame::NONE.fill(t.term_bg).inner_margin(Margin::symmetric(8, 4)))
        .show(ui, |ui| toolbar(ui, st));
    Panel::bottom("status")
        .exact_size(sizes::STATUS_H)
        .frame(Frame::NONE.fill(t.chrome))
        .show(ui, |ui| statusbar(ui, st));
    Panel::left("rail")
        .exact_size(sizes::RAIL_W)
        .frame(Frame::NONE.fill(t.chrome))
        .show(ui, |ui| rail(ui, st));
    if st.sidebar_visible {
        Panel::left("sidebar")
            .exact_size(st.sidebar_w)
            .frame(Frame::NONE.fill(t.side))
            .show(ui, |ui| sidebar(ui, st));
    }
    egui::CentralPanel::default()
        .frame(Frame::NONE.fill(t.term_bg))
        .show(ui, |ui| home(ui, st));
}

fn toolbar_height(ui: &Ui) -> f32 {
    let _ = ui;
    // 4 padding + 1 border + (1 + 5 + 20 + 3 + label line + 5 + 1) + 4 padding + 1 bottom border
    4.0 + 1.0 + 6.0 + sizes::TOOL_ICON + 3.0 + 15.0 + 6.0 + 4.0 + 1.0
}

fn hline(ui: &Ui, rect: Rect, y: f32, color: Color32) {
    ui.painter()
        .line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, color));
}

// ---------------------------------------------------------------------------------------------------- title bar
fn titlebar(ui: &mut Ui, st: &mut AppState) {
    let t = st.tokens;
    let full = ui.max_rect();
    // empty area drags the window, double click maximises
    let drag = ui.interact(full, ui.scope_id().with("drag"), Sense::click_and_drag());
    if drag.drag_started() {
        ui.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        ui.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    }
    let mut x = full.left() + 10.0 + 4.0;
    // brand: glyph + name
    let brand_y = full.top() + sizes::TITLEBAR_H / 2.0;
    icons::paint(
        ui,
        Rect::from_center_size(pos2(x + 8.0, brand_y), vec2(16.0, 16.0)),
        "terminal",
        t.accent,
    );
    x += 16.0 + 8.0;
    let galley = ui.painter().layout_no_wrap(
        APP_NAME.to_owned(),
        egui::FontId::new(sizes::text::UI, d256_theme::fonts::bold()),
        t.fg,
    );
    ui.painter()
        .galley(pos2(x, brand_y - galley.size().y / 2.0), galley.clone(), t.fg);
    x += galley.size().x + 12.0;

    // the Home tab (active): background of the page, rounded top, inverted "ears"
    let tab_bottom = full.bottom();
    let title = i18n::t("Home");
    let tg = ui
        .painter()
        .layout_no_wrap(title.to_string(), egui::FontId::proportional(sizes::text::BASE), t.fg);
    let tab_w = (14.0 + 14.0 + 8.0 + tg.size().x + 8.0 + 2.0).min(sizes::TAB_MAX_W);
    let tab = Rect::from_min_size(pos2(x, tab_bottom - sizes::TAB_H), vec2(tab_w, sizes::TAB_H));
    ui.painter().rect_filled(
        tab,
        CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        t.term_bg,
    );
    ear(ui, pos2(tab.left(), tab.bottom()), true, &t);
    ear(ui, pos2(tab.right(), tab.bottom()), false, &t);
    icons::paint(
        ui,
        Rect::from_center_size(pos2(tab.left() + 14.0 + 7.0, tab.center().y), vec2(14.0, 14.0)),
        "home",
        t.fg,
    );
    ui.painter().galley(
        pos2(tab.left() + 14.0 + 14.0 + 8.0, tab.center().y - tg.size().y / 2.0),
        tg,
        t.fg,
    );
    x = tab.right() + 4.0 + 8.0;
    // "+" new tab
    let plus = Rect::from_min_size(pos2(x, tab_bottom - 3.0 - 30.0), vec2(34.0, 30.0));
    let r = ui.interact(plus, ui.scope_id().with("tab-add"), Sense::click());
    if r.hovered() {
        ui.painter()
            .rect_filled(plus, CornerRadius::same(sizes::R_S as u8), t.hover);
    }
    icons::paint(
        ui,
        Rect::from_center_size(plus.center(), vec2(16.0, 16.0)),
        "plus",
        t.fg,
    );

    if st.show_caption {
        caption_buttons(ui, st, full);
    }
}

/// The concave corner (`.tab.active::before/::after`): an 8 px square minus a circle of radius 8 in the page colour. The circle is
/// centred 8 px beside and 8 px above the tab's bottom corner; what lies outside it is filled as a fan from that corner.
fn ear(ui: &Ui, corner: egui::Pos2, left: bool, t: &Tokens) {
    use std::f32::consts::FRAC_PI_2;
    let dir = if left { -1.0 } else { 1.0 };
    let c = pos2(corner.x + dir * 8.0, corner.y - 8.0);
    let steps = 12u32;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(corner, t.term_bg);
    for i in 0..=steps {
        let f = i as f32 / steps as f32;
        // from the circle's point on the tab edge (angle 0 / pi) to its lowest point (pi/2)
        let ang = if left {
            FRAC_PI_2 * (1.0 - f)
        } else {
            FRAC_PI_2 * (1.0 + f)
        };
        mesh.colored_vertex(pos2(c.x + 8.0 * ang.cos(), c.y + 8.0 * ang.sin()), t.term_bg);
    }
    for i in 0..steps {
        mesh.add_triangle(0, 1 + i, 2 + i);
    }
    ui.painter().add(Shape::mesh(mesh));
}

fn caption_buttons(ui: &mut Ui, st: &AppState, full: Rect) {
    let t = st.tokens;
    let (w, h) = sizes::CAPTION_BTN;
    let glyphs = ["min", "max", "close"];
    let mut x = full.right() - 3.0 * w;
    for g in glyphs {
        let rect = Rect::from_min_size(pos2(x, full.top()), vec2(w, h));
        let r = ui.interact(rect, ui.scope_id().with(("cap", g)), Sense::click());
        if r.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::ZERO,
                if g == "close" { t.danger_bg } else { t.hover },
            );
        }
        icons::paint(ui, Rect::from_center_size(rect.center(), vec2(14.0, 14.0)), g, t.fg);
        if r.clicked() {
            match g {
                "min" => ui.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                "max" => {
                    let m = ui.input(|i| i.viewport().maximized.unwrap_or(false));
                    ui.send_viewport_cmd(egui::ViewportCommand::Maximized(!m));
                }
                _ => ui.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
        x += w;
    }
}

// ---------------------------------------------------------------------------------------------------- toolbar
fn toolbar(ui: &mut Ui, st: &mut AppState) {
    let t = st.tokens;
    hline(ui, ui.clip_rect(), ui.clip_rect().bottom() - 0.5, t.line);
    // the row wraps when the window is narrow (`flex-wrap: wrap` of the old toolbar); Lock goes to the right edge
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
        let clicked = |label: &str, glyph: &str, ui: &mut Ui| tool_button(ui, &t, glyph, &i18n::t(label)).clicked();
        let _ = clicked("Session", "plus", ui); // wired in Stage 6
        let _ = clicked("Connect", "plug", ui); // wired in Stage 6
        if clicked("Panel", "sidebar", ui) {
            st.sidebar_visible = !st.sidebar_visible;
        }
        let _ = clicked("Duplicate", "copy", ui); // wired in Stage 6
        let _ = clicked("SFTP", "upload", ui); // wired in Stage 6
        // separator: 1 px, margin 6 px
        ui.add_space(6.0);
        let (sep, _) = ui.allocate_exact_size(vec2(1.0, sizes::TOOL_H), Sense::hover());
        ui.painter().rect_filled(
            Rect::from_min_max(pos2(sep.left(), sep.top() + 6.0), pos2(sep.right(), sep.bottom() - 6.0)),
            CornerRadius::ZERO,
            t.line,
        );
        ui.add_space(6.0);
        let _ = clicked("Master password", "key", ui); // wired in Stage 6
        let _ = clicked("Settings", "settings", ui); // wired in Stage 6
        let lock_w = tool_width(ui, &i18n::t("Lock"));
        // at the right edge of the row when it fits there, otherwise it wraps to the next row
        let cur = ui.cursor().min;
        let right = ui.max_rect().right();
        if cur.x + 2.0 + lock_w <= right {
            let r = Rect::from_min_size(pos2(right - lock_w, cur.y), vec2(lock_w, sizes::TOOL_H));
            let _ = ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| clicked("Lock", "lock", ui)); // wired in Stage 6
        } else {
            let _ = clicked("Lock", "lock", ui); // wired in Stage 6
        }
    });
}

// ---------------------------------------------------------------------------------------------------- rail + sidebar
fn rail(ui: &mut Ui, st: &mut AppState) {
    let t = st.tokens;
    let full = ui.max_rect();
    ui.painter().line_segment(
        [
            pos2(full.right() - 0.5, full.top()),
            pos2(full.right() - 0.5, full.bottom()),
        ],
        Stroke::new(1.0, t.line),
    );
    let mut y = full.top() + 6.0;
    for s in Section::ALL {
        let rect = Rect::from_min_size(pos2(full.left() + 4.0, y), vec2(sizes::RAIL_BTN, sizes::RAIL_BTN));
        let r = ui
            .interact(rect, ui.scope_id().with(("rail", s.title())), Sense::click())
            .on_hover_text(s.title());
        let active = st.section == s;
        if r.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(sizes::R_S as u8), t.hover);
        }
        if active && st.sidebar_visible {
            ui.painter().rect_filled(
                Rect::from_min_max(
                    pos2(full.left(), rect.top() + 9.0),
                    pos2(full.left() + 3.0, rect.bottom() - 9.0),
                ),
                CornerRadius::same(2),
                t.accent,
            );
        }
        icons::paint(
            ui,
            Rect::from_center_size(rect.center(), vec2(20.0, 20.0)),
            s.glyph(),
            if active || r.hovered() { t.fg } else { t.muted },
        );
        if r.clicked() {
            if active {
                st.sidebar_visible = !st.sidebar_visible;
            } else {
                st.section = s;
                st.sidebar_visible = true;
            }
        }
        y += sizes::RAIL_BTN + 4.0;
    }
}

/// The 5 px grip on the sidebar's right edge (`.splitter`): drag to resize between 200 and 560 px, accent at 50 % while hot.
fn splitter(ui: &mut Ui, st: &mut AppState, full: Rect) {
    let grip = Rect::from_min_max(
        pos2(full.right() - 2.0, full.top()),
        pos2(full.right() + 3.0, full.bottom()),
    );
    let r = ui
        .interact(grip, ui.scope_id().with("splitter"), Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    if r.hovered() || r.dragged() {
        ui.painter()
            .rect_filled(grip, CornerRadius::ZERO, st.tokens.accent.gamma_multiply(0.5));
    }
    if r.dragged() {
        st.sidebar_w = (st.sidebar_w + r.drag_delta().x).clamp(sizes::SIDEBAR_MIN, sizes::SIDEBAR_MAX);
    }
}

fn sidebar(ui: &mut Ui, st: &mut AppState) {
    let t = st.tokens;
    let full = ui.max_rect();
    ui.painter().line_segment(
        [
            pos2(full.right() - 0.5, full.top()),
            pos2(full.right() - 0.5, full.bottom()),
        ],
        Stroke::new(1.0, t.line),
    );
    splitter(ui, st, full);
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        caption(ui, &i18n::t(st.section.title()), sizes::text::UI, t.muted);
    });
    ui.spacing_mut().item_spacing.y = 0.0;
    if st.section == Section::Sessions {
        ui.add_space(2.0);
        for (glyph, hint, value) in [
            ("plug", i18n::t("user@host:port: quick connect"), true),
            ("search", i18n::t("Search sessions"), false),
        ] {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.scope(|ui| {
                    ui.set_width(ui.available_width() - 10.0);
                    let field = if value { &mut st.quick } else { &mut st.search };
                    search_field(ui, &t, glyph, &hint, field);
                });
            });
            ui.add_space(7.0);
        }
        if st.sessions == 0 {
            ui.add_space(1.0 + 24.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.scope(|ui| {
                    ui.set_width(ui.available_width() - 12.0);
                    ui.with_layout(Layout::top_down(Align::Center), |ui| {
                        ui.label(text(
                            &i18n::t("No sessions yet. Click Session on the toolbar."),
                            sizes::text::NOTE,
                            t.muted,
                            false,
                        ));
                    });
                });
            });
        }
    }
    // a hairline 7 px above the bottom edge (the footer of the sessions panel in the old UI)
    let y = full.bottom() - 7.0;
    ui.painter()
        .line_segment([pos2(full.left(), y), pos2(full.right(), y)], Stroke::new(1.0, t.line));
}

// ---------------------------------------------------------------------------------------------------- home tab
fn home(ui: &mut Ui, st: &mut AppState) {
    let t = st.tokens;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(36.0);
        let content_w = ui.available_width().min(980.0) - 80.0;
        ui.horizontal_top(|ui| {
            ui.add_space(40.0);
            ui.vertical(|ui| {
                ui.set_max_width(content_w);
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.label(text(&i18n::t("Welcome to d256 Shell"), sizes::text::H1, t.fg, true));
                ui.label(text(&i18n::t("Portable SSH client: terminal, file explorer and editor in one window."), sizes::text::BASE, t.muted, false));
                let _ = button(ui, &t, Some("plus"), &i18n::t("New session"), true).clicked(); // wired in Stage 6
                ui.add_space(26.0);
                caption(ui, &i18n::t("Sessions"), sizes::text::UI, t.muted);
                ui.add_space(8.0);
                empty_box(ui, &t, &i18n::t("Your servers will appear here. Add the first one: its password will be kept in the encrypted vault."));
            });
        });
    });
}

fn empty_box(ui: &mut Ui, t: &Tokens, msg: &str) {
    let width = ui.available_width();
    let galley = ui.painter().layout(
        msg.to_owned(),
        egui::FontId::proportional(sizes::text::BASE),
        t.muted,
        width - 44.0 - 2.0,
    );
    let size = vec2(width, galley.size().y + 44.0 + 2.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let stroke = Stroke::new(1.0, t.line);
    for edge in rect_edges(rect.shrink(0.5)) {
        ui.painter().extend(Shape::dashed_line(&edge, stroke, 4.0, 3.0));
    }
    ui.painter()
        .galley(pos2(rect.left() + 23.0, rect.top() + 23.0), galley, t.muted);
}

fn rect_edges(r: Rect) -> [[egui::Pos2; 2]; 4] {
    [
        [r.left_top(), r.right_top()],
        [r.right_top(), r.right_bottom()],
        [r.right_bottom(), r.left_bottom()],
        [r.left_bottom(), r.left_top()],
    ]
}

// ---------------------------------------------------------------------------------------------------- status bar
fn statusbar(ui: &mut Ui, st: &mut AppState) {
    let t = st.tokens;
    let full = ui.max_rect();
    hline(ui, full, full.top() + 0.5, t.line);
    let cy = full.center().y + 0.5;
    let font = egui::FontId::proportional(sizes::text::UI);
    let mut x = full.left() + 12.0;
    icons::paint(
        ui,
        Rect::from_center_size(pos2(x + 6.0, cy), vec2(12.0, 12.0)),
        "unlock",
        t.ok,
    );
    x += 12.0 + 6.0;
    let g = ui
        .painter()
        .layout_no_wrap(i18n::t("Vault unlocked").into_owned(), font.clone(), t.muted);
    ui.painter().galley(pos2(x, cy - g.size().y / 2.0), g.clone(), t.muted);
    x += g.size().x + 18.0;
    let g = ui
        .painter()
        .layout_no_wrap(i18n::tf("Sessions: {0}", &[&st.sessions]), font.clone(), t.muted);
    ui.painter().galley(pos2(x, cy - g.size().y / 2.0), g, t.muted);
    ui.painter().text(
        pos2(full.right() - 12.0, cy),
        Align2::RIGHT_CENTER,
        format!("{APP_NAME} {APP_VERSION}"),
        font,
        t.muted,
    );
}

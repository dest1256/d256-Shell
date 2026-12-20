//! Drawing of the tabs (6(b)): the strip in the title bar (or the list on the left), the pages of a tab (Home with the
//! hosts, the terminal, the progress and the failure of a start) and the dialogs of a start (new host key, password and
//! code, wrong password, changed key). Look and texts follow `titlebar.ts`, `shell.ts` and `connect.ts` of the old version.

use crate::connect::{Ask, Failure};
use crate::state::{Action, AppState, Confirm, HomeEntry};
use crate::tabs::{LinkState, Page, Tab, TabId, TerminalTab};
use crate::terminal_view::{CursorKind, TermStyle};
use crate::widgets::{button, field, text};
use d256_core::i18n::{self, t, tf};
use d256_theme::{Tokens, fonts, icons, sizes};
use egui::{Align, CornerRadius, Layout, Mesh, Rect, Sense, Shape, Ui, pos2, vec2};
use zeroize::Zeroize;

/// Width of a tab that has room.
fn want_width(ui: &Ui, tab: &Tab) -> f32 {
    let g = ui.painter().layout_no_wrap(
        tab.title.clone(),
        egui::FontId::proportional(sizes::text::BASE),
        egui::Color32::WHITE,
    );
    let dot = if matches!(tab.page, Page::Terminal(_) | Page::Lazy(_)) {
        8.0 + 8.0
    } else {
        0.0
    };
    // padding 14 + icon 14 + gap 8 + dot + title + gap 8 + close 20 + padding 8 (+ 2 border)
    // Home has no close button: just the right padding
    let tail = if tab.id == 0 { 8.0 } else { 8.0 + 20.0 + 8.0 + 2.0 };
    (14.0 + 14.0 + 8.0 + dot + g.size().x + tail).min(sizes::TAB_MAX_W)
}

/// The short badge of the engine ("OpenSSH 8.1", "Built-in").
pub fn badge(engine: &str) -> &str {
    engine.split(" \u{2014} ").next().unwrap_or(engine)
}

fn dot_color(link: &LinkState, tk: &Tokens) -> egui::Color32 {
    match link {
        LinkState::Connecting => tk.warn,
        LinkState::Live => tk.ok,
        _ => tk.danger_bg,
    }
}

/// The narrowest a tab gets (`.tab { min-width: 104px }`): the dot, a bit of the title and the close button stay.
pub const TAB_MIN_W: f32 = 104.0;
/// The gap between two tabs (`.tabs { gap: 1px }`).
const TAB_GAP: f32 = 1.0;
/// The "+" button with its left margin, and the drag area that is always left free (`.drag { flex: 1 0 48px }`).
const ADD_W: f32 = 4.0 + 34.0;
const DRAG_MIN_W: f32 = 48.0;
/// The scroll arrows at the edges of an overflowing strip (`.tab-arrow`) and the room kept around the active tab.
const ARROW_W: f32 = 22.0;
const REVEAL_PAD: f32 = 10.0;

/// Widths of the tabs when the strip has `room` px: every tab keeps its own width while all fit, otherwise they shrink in
/// proportion to their widths (CSS `flex: 0 1 auto`) but not below [`TAB_MIN_W`]; then the strip scrolls.
pub fn tab_widths(natural: &[f32], room: f32) -> Vec<f32> {
    let n = natural.len();
    let mut w: Vec<f32> = natural.iter().map(|b| b.max(TAB_MIN_W)).collect();
    if n == 0 {
        return w;
    }
    let free = room - TAB_GAP * (n - 1) as f32;
    if w.iter().sum::<f32>() <= free {
        return w;
    }
    // a tab narrower than the minimum is already at its size; the others share the shortage in proportion to their widths
    let mut frozen: Vec<bool> = natural.iter().map(|b| *b <= TAB_MIN_W).collect();
    loop {
        let fixed: f32 = (0..n).filter(|&i| frozen[i]).map(|i| w[i]).sum();
        let base: f32 = (0..n).filter(|&i| !frozen[i]).map(|i| natural[i]).sum();
        if base <= 0.0 {
            break;
        }
        let rest = free - fixed;
        let mut clamped = false;
        let open: Vec<usize> = (0..n).filter(|&i| !frozen[i]).collect();
        for &i in &open {
            w[i] = natural[i] * rest / base;
        }
        for &i in &open {
            if w[i] < TAB_MIN_W {
                w[i] = TAB_MIN_W;
                frozen[i] = true;
                clamped = true;
            }
        }
        if !clamped {
            break;
        }
    }
    w
}

/// Scroll state of the strip, kept between frames.
#[derive(Clone, Default)]
struct StripScroll {
    /// Where the strip is now, and where it is going (an arrow scrolls smoothly).
    pos: f32,
    goal: f32,
    /// What the last frame showed: a change of the active tab or of the number of tabs brings the active tab into view.
    active: Option<TabId>,
    count: usize,
}

/// Where the strip of the title bar goes for a window of this size: the strip starts at `x`, `right` is where the caption
/// buttons start. The logo, "+" and a free area to drag the window are always kept; what is left is the strip's width.
pub fn strip_room(x: f32, right: f32) -> f32 {
    (right - x - ADD_W - DRAG_MIN_W).max(60.0)
}

/// What the strip showed in the last frame (for the tests and the layout of "+").
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct StripGeometry {
    /// Left and right edge of the visible part of the strip (the tabs may reach beyond it by the arrows' room).
    pub left: f32,
    pub right: f32,
    pub scroll: f32,
    pub max_scroll: f32,
    pub arrow_left: bool,
    pub arrow_right: bool,
}

/// The tabs in the title bar, from `x` to `right`; returns where the next element ("+") goes.
///
/// Same behaviour as the old title bar (1.9.1): tabs narrow to [`TAB_MIN_W`], then the strip scrolls with the wheel (no scroll bar)
/// and shows an arrow at an edge that has more to scroll to; the active tab is brought into view when it changes or a tab is
/// opened; "+" follows the end of the strip.
pub fn strip(ui: &mut Ui, st: &mut AppState, x: f32, bottom: f32, right: f32) -> f32 {
    let tk = st.tokens;
    let n = st.tabs.list().len();
    let wants: Vec<f32> = st.tabs.list().iter().map(|tab| want_width(ui, tab)).collect();
    let room = strip_room(x, right);
    let widths = tab_widths(&wants, room);
    let content = widths.iter().sum::<f32>() + TAB_GAP * n.saturating_sub(1) as f32;
    let view_w = content.min(room);
    let max_scroll = (content - view_w).max(0.0);
    let active = st.tabs.active();
    let ids: Vec<TabId> = st.tabs.list().iter().map(|t| t.id).collect();
    let mut lefts = Vec::with_capacity(n);
    let mut run = 0.0;
    for w in &widths {
        lefts.push(run);
        run += w + TAB_GAP;
    }

    // scroll: wheel, arrows, the active tab in view
    let mem_id = ui.scope_id().with("tab-strip-scroll");
    let mut mem: StripScroll = ui.data(|d| d.get_temp(mem_id)).unwrap_or_default();
    let view = Rect::from_min_size(pos2(x, bottom - sizes::TITLEBAR_H), vec2(view_w, sizes::TITLEBAR_H));
    if max_scroll > 0.0 && ui.rect_contains_pointer(view) {
        // wheel down = further right; a sideways wheel as well
        let d = ui.input(|i| {
            let s = i.smooth_scroll_delta;
            if s.x.abs() > s.y.abs() { -s.x } else { -s.y }
        });
        if d != 0.0 {
            mem.pos = (mem.pos + d).clamp(0.0, max_scroll);
            mem.goal = mem.pos;
        }
    }
    if (mem.active, mem.count) != (Some(active), n) {
        if let Some(i) = ids.iter().position(|id| *id == active) {
            // the old strip scrolls a box that starts 8 px before the first tab and ends 8 px after the last
            let (l, r) = (lefts[i] + 8.0, lefts[i] + 8.0 + widths[i]);
            if l - REVEAL_PAD < mem.pos {
                mem.pos = (l - REVEAL_PAD).max(0.0);
            } else if r + REVEAL_PAD > mem.pos + view_w + 16.0 {
                mem.pos = r + REVEAL_PAD - view_w - 16.0;
            }
            mem.goal = mem.pos;
        }
        mem.active = Some(active);
        mem.count = n;
    }
    if (mem.goal - mem.pos).abs() > 0.5 {
        mem.pos += (mem.goal - mem.pos) * 0.35;
        ui.request_repaint();
    } else {
        mem.pos = mem.goal;
    }
    mem.pos = mem.pos.clamp(0.0, max_scroll);
    mem.goal = mem.goal.clamp(0.0, max_scroll);
    let scroll = mem.pos;

    let mut act: Vec<Action> = Vec::new();
    let mut select = None;
    // the strip clips its tabs; the concave corners of the active tab reach 8 px beyond it (`.tabs { padding: 0 8px }`)
    let clip = Rect::from_min_max(
        pos2(x - 8.0, bottom - sizes::TITLEBAR_H),
        pos2(x + view_w + 8.0, bottom),
    )
    .intersect(ui.clip_rect());
    let outer = ui;
    let mut inner = outer.new_child(egui::UiBuilder::new().max_rect(clip));
    inner.set_clip_rect(clip);
    let ui = &mut inner;
    for (i, id) in ids.iter().enumerate() {
        let w = widths[i];
        let rect = Rect::from_min_size(
            pos2(x + lefts[i] - scroll, bottom - sizes::TAB_H),
            vec2(w, sizes::TAB_H),
        );
        if rect.right() < clip.left() || rect.left() > clip.right() {
            continue; // out of the strip: nothing to draw or hit
        }
        let is_active = *id == active;
        let Some(tab) = st.tabs.get(*id) else { continue };
        let resp = ui.interact(rect, ui.scope_id().with(("tab", id)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, &tab.title));
        if is_active {
            ui.painter().rect_filled(
                rect,
                CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                },
                tk.term_bg,
            );
            ear(ui, pos2(rect.left(), rect.bottom()), true, &tk);
            ear(ui, pos2(rect.right(), rect.bottom()), false, &tk);
        } else if resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius {
                    nw: 8,
                    ne: 8,
                    sw: 0,
                    se: 0,
                },
                tk.hover,
            );
        }
        let fg = if is_active { tk.fg } else { tk.muted };
        let mut cx = rect.left() + 14.0;
        let (glyph, terminal) = match &tab.page {
            Page::Home => ("home", None),
            Page::Terminal(tt) => ("terminal", Some(tt)),
            Page::Lazy(_) => ("terminal", None),
        };
        icons::paint(
            ui,
            Rect::from_center_size(pos2(cx + 7.0, rect.center().y), vec2(14.0, 14.0)),
            glyph,
            fg,
        );
        cx += 14.0 + 8.0;
        if let Some(tt) = terminal {
            ui.painter()
                .circle_filled(pos2(cx + 4.0, rect.center().y), 4.0, dot_color(&tt.link, &tk));
            cx += 8.0 + 8.0;
        } else if matches!(tab.page, Page::Lazy(_)) {
            // a grey tab is "off" (red dot of the old UI)
            ui.painter()
                .circle_filled(pos2(cx + 4.0, rect.center().y), 4.0, tk.danger_bg);
            cx += 8.0 + 8.0;
        }
        let right_pad = if tab.id == 0 { 8.0 } else { 8.0 + 20.0 + 8.0 };
        let title_w = (rect.right() - right_pad - cx).max(0.0);
        let mut job = egui::text::LayoutJob::single_section(
            if tab.id == 0 {
                i18n::t("Home").into_owned()
            } else {
                tab.title.clone()
            },
            egui::TextFormat::simple(egui::FontId::proportional(sizes::text::BASE), fg),
        );
        job.wrap = egui::text::TextWrapping {
            max_width: title_w,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('\u{2026}'),
        };
        let g = ui.painter().layout_job(job);
        let title_used = g.size().x;
        ui.painter().galley(pos2(cx, rect.center().y - g.size().y / 2.0), g, fg);
        if let Some(tt) = terminal
            && !tt.engine.is_empty()
        {
            // the engine badge, when there is room for it after the title
            let bg = ui.painter().layout_no_wrap(
                badge(&tt.engine).to_owned(),
                egui::FontId::proportional(sizes::text::SMALL),
                tk.faint,
            );
            if title_used + 8.0 + bg.size().x <= title_w {
                let bx = cx + title_w - bg.size().x;
                ui.painter()
                    .galley(pos2(bx, rect.center().y - bg.size().y / 2.0), bg, tk.faint);
            }
            resp.clone().on_hover_text(format!("{}\n{}", tab.title, tt.engine));
        } else {
            resp.clone().on_hover_text(tab.title.clone());
        }
        // close button
        let mut close_hit = false;
        if tab.id != 0 {
            let c = Rect::from_center_size(pos2(rect.right() - 8.0 - 10.0, rect.center().y), vec2(20.0, 20.0));
            let cr = ui
                .interact(c, ui.scope_id().with(("tab-close", id)), Sense::click())
                .on_hover_text(i18n::t("Close tab (Ctrl+W)"));
            cr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Close tab {}", tab.title)));
            if cr.hovered() {
                ui.painter().rect_filled(c, CornerRadius::same(4), tk.hover);
            }
            icons::paint(
                ui,
                Rect::from_center_size(c.center(), vec2(10.0, 10.0)),
                "close",
                if cr.hovered() { tk.fg } else { tk.muted },
            );
            if cr.clicked() {
                close_hit = true;
            }
        }
        if resp.double_clicked() && tab.id != 0 && !close_hit {
            act.push(Action::Rename(*id));
        }
        if close_hit || (resp.middle_clicked() && tab.id != 0) {
            act.push(request_close(tab));
        } else if resp.clicked() {
            select = Some(*id);
        }
        if tab.id != 0 {
            let (others, right, close) = (st.tabs.others(*id), st.tabs.right_of(*id), request_close(tab));
            let (is_term, can_dup) = (terminal.is_some(), terminal.is_some_and(|t| t.session.is_some()));
            let tid = *id;
            crate::widgets::context_menu(&resp, |ui| {
                tab_menu(ui, &tk, tid, is_term, can_dup, &others, &right, &close, &mut act)
            });
        }
    }
    let ui = outer;
    // arrows at the edges of an overflowing strip (`.tab-arrow`): shown only while there is more to scroll to
    let (arrow_left, arrow_right) = (scroll > 1.0, scroll < max_scroll - 1.0);
    for (left, on) in [(true, arrow_left), (false, arrow_right)] {
        if !on {
            continue;
        }
        let ax = if left { x } else { x + view_w - ARROW_W };
        let r = Rect::from_min_size(pos2(ax, bottom - 3.0 - 30.0), vec2(ARROW_W, 30.0));
        // `box-shadow: 0 0 6px 4px chrome`: a soft edge on the side facing the tabs
        let (fade_from, dir) = if left { (r.right(), 1.0) } else { (r.left(), -1.0) };
        let mut glow = Mesh::default();
        let (c0, c1) = (tk.chrome, tk.chrome.gamma_multiply(0.0));
        let (y0, y1) = (r.top() - 4.0, r.bottom() + 4.0);
        for (px, c) in [(fade_from, c0), (fade_from + dir * 10.0, c1)] {
            glow.colored_vertex(pos2(px, y0), c);
            glow.colored_vertex(pos2(px, y1), c);
        }
        glow.add_triangle(0, 1, 2);
        glow.add_triangle(1, 2, 3);
        ui.painter().add(Shape::mesh(glow));
        let resp = ui.interact(r, ui.scope_id().with(("tab-arrow", left)), Sense::click());
        ui.painter().rect_filled(
            r,
            CornerRadius::same(sizes::R_S as u8),
            if resp.hovered() { tk.hover } else { tk.chrome },
        );
        icons::paint(
            ui,
            Rect::from_center_size(r.center(), vec2(12.0, 12.0)),
            if left { "chevron-left" } else { "chevron-right" },
            tk.fg,
        );
        if resp.clicked() {
            mem.goal = (mem.goal + if left { -200.0 } else { 200.0 }).clamp(0.0, max_scroll);
            ui.request_repaint();
        }
    }
    ui.data_mut(|d| d.insert_temp(mem_id, mem));
    ui.data_mut(|d| {
        d.insert_temp(
            ui_id_geometry(),
            StripGeometry {
                left: x,
                right: x + view_w,
                scroll,
                max_scroll,
                arrow_left,
                arrow_right,
            },
        )
    });
    if let Some(id) = select {
        st.tabs.activate(id);
    }
    st.actions.append(&mut act);
    x + view_w
}

fn ui_id_geometry() -> egui::Id {
    egui::Id::unique("d256-tab-strip-geometry")
}

/// The geometry of the strip in the last frame (for the tests).
pub fn strip_geometry(ctx: &egui::Context) -> StripGeometry {
    ctx.data(|d| d.get_temp(ui_id_geometry())).unwrap_or_default()
}

/// "Close tab": a running terminal asks first (Close the session?), others close at once.
pub fn request_close(tab: &Tab) -> Action {
    Action::Close(vec![tab.id])
}

/// The question before closing `ids`, or `None` when nothing running is lost.
pub fn close_question(st: &AppState, ids: &[TabId]) -> Option<Confirm> {
    let running: Vec<&TerminalTab> = ids
        .iter()
        .filter_map(|id| st.tabs.get(*id))
        .filter_map(|t| match &t.page {
            Page::Terminal(tt) if matches!(tt.link, LinkState::Live | LinkState::Connecting) => Some(&**tt),
            _ => None,
        })
        .collect();
    let first = running.first()?;
    let name = &first.server.name;
    Some(Confirm {
        action: Action::CloseNow(ids.to_vec()),
        title: t("Close the session?").into_owned(),
        body: tf(
            "Connection to \u{201c}{0}\u{201d} will be closed and the programs running in it will be interrupted.{1}",
            &[name, &""],
        ),
        ok: t("Close").into_owned(),
        never: None,
    })
}

/// The concave corner of the active tab (same drawing as the old CSS pseudo-elements).
fn ear(ui: &Ui, corner: egui::Pos2, left: bool, tk: &Tokens) {
    use std::f32::consts::FRAC_PI_2;
    let dir = if left { -1.0 } else { 1.0 };
    let c = pos2(corner.x + dir * 8.0, corner.y - 8.0);
    let steps = 12u32;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(corner, tk.term_bg);
    for i in 0..=steps {
        let f = i as f32 / steps as f32;
        let ang = if left {
            FRAC_PI_2 * (1.0 - f)
        } else {
            FRAC_PI_2 * (1.0 + f)
        };
        mesh.colored_vertex(pos2(c.x + 8.0 * ang.cos(), c.y + 8.0 * ang.sin()), tk.term_bg);
    }
    for i in 0..steps {
        mesh.add_triangle(0, 1 + i, 2 + i);
    }
    ui.painter().add(Shape::mesh(mesh));
}

/// Height of one row of "Open tabs" (`.vtab`: padding 6, the close button of 26 px; Home has none).
fn vtab_h(closable: bool) -> f32 {
    12.0 + if closable { 26.0 } else { 19.0 }
}

/// The height of the "Open tabs" block of the sidebar: border, heading, the rows, 6 px below; at most 40 % of `side_h`.
pub fn open_tabs_height(st: &AppState, side_h: f32) -> f32 {
    let rows: f32 = st.tabs.list().iter().map(|t| vtab_h(t.id != 0)).sum();
    (34.0 + rows + 6.0).min(side_h * 0.4)
}

/// "Open tabs" at the bottom of the sidebar (`tabs_position` = `left`): a row per tab, the active one with the accent bar.
pub fn open_tabs(ui: &mut Ui, st: &mut AppState, rect: Rect) {
    let tk = st.tokens;
    ui.painter().line_segment(
        [rect.left_top() + vec2(0.0, 0.5), rect.right_top() + vec2(0.0, 0.5)],
        egui::Stroke::new(1.0, tk.line),
    );
    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
    ui.add_space(1.0 + 11.0);
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            crate::widgets::caption(ui, &i18n::t("Open tabs"), sizes::text::UI, tk.muted);
        });
    });
    ui.add_space(6.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let ids: Vec<TabId> = st.tabs.list().iter().map(|t| t.id).collect();
    let active = st.tabs.active();
    let mut select = None;
    let mut act = Vec::new();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .id_salt("open-tabs")
        .show(ui, |ui| {
            for id in ids {
                let Some(tab) = st.tabs.get(id) else { continue };
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), vtab_h(id != 0)), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, &tab.title));
                if id == active {
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, tk.accent_soft);
                    ui.painter().rect_filled(
                        Rect::from_min_size(rect.min, vec2(3.0, rect.height())),
                        CornerRadius::ZERO,
                        tk.accent,
                    );
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, tk.hover);
                }
                // dot (8), icon (14), title, close button (26) with 8 px gaps and 12 px padding
                let mut x = rect.left() + 12.0;
                let (glyph, dot) = match &tab.page {
                    Page::Home => ("home", None),
                    Page::Terminal(tt) => ("terminal", Some(dot_color(&tt.link, &tk))),
                    Page::Lazy(_) => ("terminal", Some(tk.danger_bg)),
                };
                if let Some(c) = dot {
                    ui.painter().circle_filled(pos2(x + 4.0, rect.center().y), 4.0, c);
                    x += 8.0 + 8.0;
                }
                icons::paint(
                    ui,
                    Rect::from_center_size(pos2(x + 7.0, rect.center().y), vec2(14.0, 14.0)),
                    glyph,
                    tk.fg,
                );
                x += 14.0 + 8.0;
                let title = if id == 0 {
                    i18n::t("Home").into_owned()
                } else {
                    tab.title.clone()
                };
                let close_w = if id != 0 { 26.0 + 8.0 + 12.0 } else { 12.0 };
                let mut job = egui::text::LayoutJob::single_section(
                    title,
                    egui::TextFormat::simple(egui::FontId::proportional(sizes::text::BASE), tk.fg),
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: (rect.right() - close_w - x).max(0.0),
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('\u{2026}'),
                };
                let g = ui.painter().layout_job(job);
                ui.painter()
                    .galley(pos2(x, rect.center().y - g.size().y / 2.0), g, tk.fg);
                let mut closed = false;
                if id != 0 {
                    let c = Rect::from_center_size(pos2(rect.right() - 12.0 - 13.0, rect.center().y), vec2(26.0, 26.0));
                    let cr = ui.interact(c, ui.scope_id().with(("vtab-close", id)), Sense::click());
                    cr.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Close tab {}", tab.title))
                    });
                    if cr.hovered() {
                        ui.painter().rect_filled(c, CornerRadius::ZERO, tk.hover);
                    }
                    icons::paint(
                        ui,
                        Rect::from_center_size(c.center(), vec2(12.0, 12.0)),
                        "close",
                        if cr.hovered() { tk.fg } else { tk.muted },
                    );
                    closed = cr.clicked();
                }
                let resp = resp.on_hover_text(tab.title.clone());
                if closed {
                    act.push(request_close(tab));
                } else if resp.clicked() {
                    select = Some(id);
                }
                if id != 0 {
                    let (can_dup, is_term) = match &tab.page {
                        Page::Terminal(tt) => (tt.session.is_some(), true),
                        _ => (false, false),
                    };
                    let (others, right, close) = (st.tabs.others(id), st.tabs.right_of(id), request_close(tab));
                    crate::widgets::context_menu(&resp, |ui| {
                        tab_menu(ui, &tk, id, is_term, can_dup, &others, &right, &close, &mut act)
                    });
                }
            }
        });
    if let Some(id) = select {
        st.tabs.activate(id);
    }
    st.actions.append(&mut act);
}

/// The menu of a tab (right click), as `tabMenu` of the old UI: Restart, Duplicate, Rename, SFTP manager | Close tab, Close
/// other tabs, Close tabs to the right. Home has no menu.
#[allow(clippy::too_many_arguments)]
fn tab_menu(
    ui: &mut Ui,
    tk: &Tokens,
    tid: TabId,
    is_term: bool,
    can_dup: bool,
    others: &[TabId],
    right: &[TabId],
    close: &Action,
    act: &mut Vec<Action>,
) {
    // `.ctx-menu { min-width: 230px }` is the whole box: the frame (6 px margins and a 1 px line on each side) comes on top of this
    ui.set_min_width(230.0 - 13.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.spacing_mut().button_padding = vec2(12.0, 7.0);
    // `.ctx-item`: grid 18 px | text | shortcut, gap 8, padding 6 8, 13 px text, 11 px muted shortcut, disabled at 40 %
    let item = |ui: &mut Ui, enabled: bool, label: &str, hint: &str| -> bool {
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(
            vec2(w, 6.0 + 18.0 + 6.0),
            if enabled { Sense::click() } else { Sense::hover() },
        );
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, i18n::t(label)));
        if enabled && resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(sizes::R_S as u8), tk.hover);
        }
        let fade = |c: egui::Color32| if enabled { c } else { c.gamma_multiply(0.4) };
        let g = ui.painter().layout_no_wrap(
            i18n::t(label).into_owned(),
            egui::FontId::proportional(sizes::text::NOTE),
            fade(tk.fg),
        );
        ui.painter().galley(
            pos2(rect.left() + 8.0 + 18.0 + 8.0, rect.center().y - g.size().y / 2.0),
            g,
            fade(tk.fg),
        );
        if !hint.is_empty() {
            let k = ui.painter().layout_no_wrap(
                hint.to_owned(),
                egui::FontId::proportional(sizes::text::SMALL),
                fade(tk.muted),
            );
            ui.painter().galley(
                pos2(rect.right() - 8.0 - k.size().x, rect.center().y - k.size().y / 2.0),
                k,
                fade(tk.muted),
            );
        }
        enabled && resp.clicked()
    };
    if item(ui, is_term, "Restart", "Ctrl+Shift+R") {
        act.push(Action::Restart(tid));
        ui.close();
    }
    if item(ui, can_dup, "Duplicate", "Ctrl+Shift+D") {
        act.push(Action::Duplicate(tid));
        ui.close();
    }
    if item(ui, true, "Rename", "") {
        act.push(Action::Rename(tid));
        ui.close();
    }
    // the SFTP manager of the tab comes with Stage 7
    let _ = item(ui, false, "SFTP manager", "");
    ui.separator();
    if item(ui, true, "Close tab", "Ctrl+Shift+W") {
        act.push(close.clone());
        ui.close();
    }
    if item(ui, !others.is_empty(), "Close other tabs", "") {
        act.push(Action::Close(others.to_vec()));
        ui.close();
    }
    if item(ui, !right.is_empty(), "Close tabs to the right", "") {
        act.push(Action::Close(right.to_vec()));
        ui.close();
    }
}

// ------------------------------------------------------------------------------------------------------- pages

/// The page of the shown tab.
pub fn page(ui: &mut Ui, st: &mut AppState) {
    let active = st.tabs.active();
    let tk = st.tokens;
    let Some(tab) = st.tabs.get_mut(active) else { return };
    match &mut tab.page {
        Page::Home => crate::ui::home_page(ui, st),
        Page::Lazy(rec) => {
            let title = tab.title.clone();
            let _ = rec;
            let mut acts = Vec::new();
            lazy_page(ui, &tk, active, &title, &mut acts);
            st.actions.append(&mut acts);
        }
        Page::Terminal(tt) => {
            let mut acts = Vec::new();
            terminal_page(ui, &tk, active, tt, &mut acts);
            st.actions.append(&mut acts);
        }
    }
}

fn terminal_page(ui: &mut Ui, tk: &Tokens, id: TabId, tt: &mut TerminalTab, acts: &mut Vec<Action>) {
    match tt.link.clone() {
        LinkState::Live | LinkState::Ended(_) | LinkState::Lost(_) if tt.session.is_some() => {
            let Some(session) = tt.session.clone() else { return };
            let scheme = d256_theme::scheme_by_id(&tt.settings.scheme);
            let mut style = TermStyle::new(
                scheme,
                tk,
                tt.settings.font_size as f32,
                CursorKind::from_setting(&tt.settings.cursor_style),
            );
            style.right_click_copy_paste = tt.settings.right_click == "copy-paste";
            style.paste_warn_lines = tt.settings.paste_warn_lines as usize;
            style.paste_warn_bytes = tt.settings.paste_warn_bytes as usize;
            let out = crate::terminal_view::show(ui, &session.screen, &style, &mut tt.view);
            if let Some(sz) = out.size {
                tt.size = sz;
                session.resize(sz);
            }
            let ended = !matches!(tt.link, LinkState::Live);
            if !out.input.is_empty() {
                if ended {
                    // Enter reconnects, Esc closes the tab (the line printed at the end says so)
                    if out.input == b"\r" {
                        acts.push(Action::Restart(id));
                    } else if out.input == b"\x1b" {
                        acts.push(Action::Close(vec![id]));
                    }
                } else {
                    session.send(out.input);
                }
            }
            if let Some(url) = out.open_url
                && let Err(e) = crate::links::open_link(&url)
            {
                tracing_note(&e);
            }
        }
        LinkState::Connecting => progress_page(ui, tk, id, tt, acts),
        _ => failure_page(ui, tk, id, tt, acts),
    }
}

fn tracing_note(_msg: &str) {}

/// A grey tab of the last run (`lazy-tab`): it connects when it is shown, or by the button.
fn lazy_page(ui: &mut Ui, tk: &Tokens, id: TabId, title: &str, acts: &mut Vec<Action>) {
    let full = ui.max_rect();
    let area = Rect::from_center_size(full.center(), vec2(full.width().min(520.0), 140.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.label(text(
                &tf("{0} is not connected yet", &[&title]),
                sizes::text::H2,
                tk.fg,
                true,
            ));
            ui.label(text(
                &i18n::t("It was open when the program was closed. It connects when you open it."),
                sizes::text::BASE,
                tk.muted,
                false,
            ));
            if button(ui, tk, None, &i18n::t("Connect now"), true).clicked() {
                acts.push(Action::Wake(id));
            }
        });
    });
}

fn card(ui: &mut Ui, tk: &Tokens, add: impl FnOnce(&mut Ui)) {
    let full = ui.max_rect();
    let w = 460.0_f32.min(full.width() - 32.0);
    let area = Rect::from_center_size(full.center(), vec2(w, 200.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        egui::Frame::NONE
            .fill(tk.chrome_2)
            .stroke(egui::Stroke::new(1.0, tk.line))
            .corner_radius(CornerRadius::same(sizes::R_M as u8))
            .inner_margin(egui::Margin::same(22))
            .show(ui, |ui| {
                ui.set_width(w - 46.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                add(ui);
            });
    });
}

fn progress_page(ui: &mut Ui, tk: &Tokens, id: TabId, tt: &mut TerminalTab, acts: &mut Vec<Action>) {
    let _ = id;
    card(ui, tk, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(text(
                &tf("Connecting to {0}\u{2026}", &[&tt.server.name]),
                sizes::text::BASE,
                tk.fg,
                false,
            ));
        });
        if !tt.engine.is_empty() {
            ui.label(text(&tt.engine, sizes::text::UI, tk.muted, false));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button(ui, tk, None, &i18n::t("Cancel"), false).clicked() {
                tt.cancel();
            }
        });
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    let _ = acts;
}

fn failure_page(ui: &mut Ui, tk: &Tokens, id: TabId, tt: &mut TerminalTab, acts: &mut Vec<Action>) {
    let msg = match &tt.failure {
        Some(Failure::Message(m)) => m.clone(),
        Some(Failure::Cancelled) | None => i18n::t("Connection cancelled.").into_owned(),
        Some(Failure::WrongPassword { .. }) => i18n::t("Wrong password").into_owned(),
        Some(Failure::HostKeyChanged(_)) => i18n::t("The server key has changed!").into_owned(),
    };
    let title = match &tt.link {
        LinkState::Lost(m) => m.clone(),
        _ => i18n::t("Could not connect").into_owned(),
    };
    card(ui, tk, |ui| {
        ui.label(text(&title, sizes::text::H2, tk.fg, true));
        ui.add(egui::Label::new(text(&msg, sizes::text::BASE, tk.danger, false)).selectable(true));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if button(ui, tk, None, &i18n::t("Reconnect"), true).clicked() {
                acts.push(Action::Restart(id));
            }
        });
    });
}

/// The Home list of hosts: a row per host, a click opens a terminal.
pub fn host_rows(ui: &mut Ui, tk: &Tokens, servers: &[HomeEntry], acts: &mut Vec<Action>) {
    for s in servers {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
        ui.painter().rect(
            rect,
            CornerRadius::same(sizes::R_S as u8),
            if resp.hovered() { tk.hover } else { tk.chrome_2 },
            egui::Stroke::new(1.0, tk.line),
            egui::StrokeKind::Inside,
        );
        icons::paint(
            ui,
            Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(18.0, 18.0)),
            if s.sftp_only { "upload" } else { "server" },
            tk.accent,
        );
        let g = ui.painter().layout_no_wrap(
            s.name.clone(),
            egui::FontId::new(sizes::text::BASE, fonts::bold()),
            tk.fg,
        );
        ui.painter()
            .galley(pos2(rect.left() + 44.0, rect.top() + 6.0), g, tk.fg);
        let g = ui
            .painter()
            .layout_no_wrap(s.detail.clone(), egui::FontId::proportional(sizes::text::UI), tk.muted);
        ui.painter()
            .galley(pos2(rect.left() + 44.0, rect.top() + 24.0), g, tk.muted);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &s.name));
        if resp.clicked() && !s.sftp_only {
            acts.push(Action::Open(s.id.clone()));
        }
        ui.add_space(6.0);
    }
}

// ------------------------------------------------------------------------------------------------------ dialogs

/// The dialogs of the shown tab (questions of the start, a refusal of the login, a changed host key) and the confirmation
/// that waits in `st.confirm`. Returns nothing: answers go to the tab or into `st.actions`.
pub fn dialogs(ctx: &egui::Context, st: &mut AppState) {
    let tk = st.tokens;
    if let Some(c) = st.confirm.clone() {
        let mut never = c.never;
        let r = crate::modal::show_styled(
            ctx,
            &tk,
            "confirm",
            &c.title,
            sizes::MODAL_W,
            (&t("Cancel"), &c.ok),
            crate::modal::Style {
                danger: true,
                ..Default::default()
            },
            |ui| {
                ui.add(egui::Label::new(text(&c.body, sizes::text::BASE, tk.fg, false)));
                if let Some(n) = &mut never {
                    ui.checkbox(n, t("Don't ask again"));
                }
            },
        );
        match r {
            crate::modal::Pressed::Ok => {
                st.confirm = None;
                if never == Some(true) {
                    st.actions.push(Action::NeverAskRestart);
                }
                st.actions.push(c.action);
            }
            crate::modal::Pressed::Cancel | crate::modal::Pressed::Dismiss => st.confirm = None,
            crate::modal::Pressed::None => st.confirm = Some(Confirm { never, ..c }),
        }
        return; // one question at a time
    }
    rename_dialog(ctx, st);
    let active = st.tabs.active();
    let Some(tab) = st.tabs.get_mut(active) else { return };
    let Page::Terminal(tt) = &mut tab.page else { return };
    if !tt.asks.is_empty() {
        ask_dialog(ctx, &tk, tt);
    } else if tt.link == LinkState::Failed {
        match tt.failure.clone() {
            Some(Failure::WrongPassword { .. }) => wrong_password(ctx, &tk, tt),
            Some(Failure::HostKeyChanged(info)) => changed_key(ctx, &tk, active, tt, &info, &mut st.actions),
            _ => {}
        }
    }
}

/// "Rename tab": a name field; an empty name keeps the old one (`renameTab` of the old UI).
fn rename_dialog(ctx: &egui::Context, st: &mut AppState) {
    use crate::modal::Pressed;
    let tk = st.tokens;
    let Some(mut r) = st.rename.take() else { return };
    let mut enter = false;
    let pressed = crate::modal::show(
        ctx,
        &tk,
        "rename-tab",
        &t("Rename tab"),
        sizes::MODAL_W,
        (&t("Cancel"), &t("OK")),
        |ui| {
            let f = field(ui, &tk, "", &t("Name"), &mut r.text, false);
            if std::mem::take(&mut r.fresh) {
                f.request_focus();
            }
            enter = f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        },
    );
    match pressed {
        Pressed::Ok => apply_rename(st, &r),
        Pressed::Cancel | Pressed::Dismiss => {}
        Pressed::None if enter => apply_rename(st, &r),
        Pressed::None => st.rename = Some(r),
    }
}

fn apply_rename(st: &mut AppState, r: &crate::state::Rename) {
    let name = r.text.trim();
    if !name.is_empty()
        && let Some(tab) = st.tabs.get_mut(r.id)
    {
        tab.title = name.to_owned();
    }
}

fn ask_dialog(ctx: &egui::Context, tk: &Tokens, tt: &mut TerminalTab) {
    let can_update = !tt.server.password.is_empty();
    let Some(ask) = tt.asks.pop_front() else { return };
    let mut keep: Option<Ask> = None;
    match ask {
        Ask::HostKey(info, reply) => {
            let r = crate::modal::show(
                ctx,
                tk,
                "hostkey",
                &t("New server: check the key"),
                sizes::MODAL_W,
                (&t("Cancel"), &t("Trust and connect")),
                |ui| {
                    ui.add(egui::Label::new(text(
                        &tf(
                            "You are connecting to {0}:{1} for the first time. Compare the key fingerprint with the one the server administrator gave you.",
                            &[&info.host, &info.port],
                        ),
                        sizes::text::BASE,
                        tk.fg,
                        false,
                    )));
                    kv(ui, tk, &t("Key type"), &info.key_type, false);
                    kv(ui, tk, &t("Fingerprint"), &info.fingerprint, true);
                },
            );
            match r {
                crate::modal::Pressed::Ok => {
                    let _ = reply.send(true);
                }
                crate::modal::Pressed::Cancel | crate::modal::Pressed::Dismiss => {
                    let _ = reply.send(false);
                }
                crate::modal::Pressed::None => keep = Some(Ask::HostKey(info, reply)),
            }
        }
        Ask::Prompt(p, reply) => {
            let passphrase = p.text.to_lowercase().contains("passphrase");
            let is_pw = matches!(p.kind, d256_core::prompt::PromptKind::Password);
            let offer_update = can_update && is_pw && p.saved_password_rejected && !passphrase;
            let title = if passphrase {
                t("Key passphrase")
            } else if is_pw {
                t("Password required")
            } else {
                t("Input required")
            };
            let mut enter = false;
            let state = &mut tt.ask_state;
            let r = crate::modal::show(
                ctx,
                tk,
                "prompt",
                &title,
                sizes::MODAL_W,
                (&t("Cancel"), &t("Continue")),
                |ui| {
                    if p.saved_password_rejected {
                        let m = if passphrase {
                            t("The saved passphrase was not accepted.")
                        } else {
                            t("The saved password was not accepted. Repeated attempts are not made automatically.")
                        };
                        ui.label(text(&m, sizes::text::NOTE, tk.warn, false));
                    }
                    ui.add(egui::Label::new(text(&p.text, sizes::text::BASE, tk.fg, false)).selectable(true));
                    let r = field(ui, tk, "", &p.text, &mut state.input, !p.echo);
                    if std::mem::take(&mut state.fresh) {
                        r.request_focus();
                    }
                    enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if offer_update {
                        ui.checkbox(&mut state.check, t("Update the saved server password"));
                    }
                },
            );
            if r == crate::modal::Pressed::Ok || enter {
                let v = state.input.to_string();
                if offer_update && state.check {
                    tt.typed = Some(zeroize::Zeroizing::new(v.clone()));
                    tt.save_typed = true;
                }
                tt.ask_state.input.zeroize();
                let _ = reply.send(Some(v));
            } else if matches!(r, crate::modal::Pressed::Cancel | crate::modal::Pressed::Dismiss) {
                tt.ask_state.input.zeroize();
                let _ = reply.send(None);
            } else {
                keep = Some(Ask::Prompt(p, reply));
            }
        }
    }
    if let Some(a) = keep {
        tt.asks.push_front(a);
    } else if let Some(next) = tt.asks.front() {
        tt.ask_state = crate::tabs::AskState {
            fresh: true,
            check: matches!(next, Ask::Prompt(p, _) if p.saved_password_rejected),
            ..Default::default()
        };
    }
}

fn kv(ui: &mut Ui, tk: &Tokens, k: &str, v: &str, green: bool) {
    ui.add(egui::Label::new(text(k, sizes::text::NOTE, tk.muted, false)));
    egui::Frame::NONE
        .fill(tk.term_bg)
        .stroke(egui::Stroke::new(1.0, tk.line))
        .corner_radius(egui::CornerRadius::same(sizes::R_S as u8))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    egui::RichText::new(v)
                        .monospace()
                        .size(sizes::text::NOTE)
                        .color(if green { tk.ok } else { tk.fg }),
                )
                .selectable(true),
            );
        });
}

fn wrong_password(ctx: &egui::Context, tk: &Tokens, tt: &mut TerminalTab) {
    let can_save = true;
    let mut enter = false;
    let state = &mut tt.ask_state;
    let r = crate::modal::show(
        ctx,
        tk,
        "wrong-password",
        &t("Wrong password"),
        sizes::MODAL_W,
        (&t("Cancel"), &t("Connect")),
        |ui| {
            ui.add(egui::Label::new(text(
            &t("The server rejected the saved password. To avoid locking the account, it was not retried automatically. Enter the password manually."),
            sizes::text::BASE,
            tk.fg,
            false,
        )));
            let r = field(ui, tk, "", &t("Password"), &mut state.input, true);
            if std::mem::take(&mut state.fresh) {
                r.request_focus();
            }
            enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if can_save {
                ui.checkbox(&mut state.check, t("Save this password after a successful login"));
            }
        },
    );
    if r == crate::modal::Pressed::Ok || enter {
        let pw = zeroize::Zeroizing::new(state.input.to_string());
        state.input.zeroize();
        tt.save_typed = state.check;
        tt.typed = Some(pw);
        tt.connect();
        tt.ask_state = crate::tabs::AskState::default();
    } else if matches!(r, crate::modal::Pressed::Cancel | crate::modal::Pressed::Dismiss) {
        state.input.zeroize();
        tt.failure = Some(Failure::Cancelled);
    }
}

fn changed_key(
    ctx: &egui::Context,
    tk: &Tokens,
    id: TabId,
    tt: &mut TerminalTab,
    info: &d256_ssh::HostKeyInfo,
    acts: &mut Vec<Action>,
) {
    use crate::modal::Pressed;
    let declined =
        || Failure::Message(t("The server key was not accepted. The connection was cancelled.").into_owned());
    if tt.ask_state.check {
        // the second question: "Replace the saved server key?"
        let r = crate::modal::show_styled(
            ctx,
            tk,
            "hostkey-replace",
            &t("Replace the saved server key?"),
            sizes::MODAL_W,
            (&t("Cancel"), &t("Yes, replace the key")),
            crate::modal::Style {
                danger: true,
                ..Default::default()
            },
            |ui| {
                ui.add(egui::Label::new(text(
                    &tf(
                        "Old key for {0}:{1} will be removed from known_hosts and the new one ({2}) will become trusted. This action cannot be undone.",
                        &[&info.host, &info.port, &info.fingerprint],
                    ),
                    sizes::text::BASE,
                    tk.fg,
                    false,
                )));
            },
        );
        match r {
            Pressed::Ok => {
                tt.ask_state.check = false;
                acts.push(Action::ReplaceHostKey(id));
            }
            Pressed::Cancel | Pressed::Dismiss => {
                tt.ask_state.check = false;
                tt.failure = Some(declined());
            }
            Pressed::None => {}
        }
        return;
    }
    let r = crate::modal::show_styled(
        ctx,
        tk,
        "hostkey-changed",
        &t("\u{26a0} The server key has changed!"),
        sizes::MODAL_W,
        (&t("Close"), &t("Replace key\u{2026}")),
        crate::modal::Style {
            danger: true,
            cancel_primary: true,
            left_bar: Some(tk.danger_bg),
        },
        |ui| {
            ui.add(egui::Label::new(text(
                &t("A man-in-the-middle attack is possible. The connection was NOT made, the password was not sent."),
                sizes::text::BASE,
                tk.danger,
                true,
            )));
            kv(ui, tk, &t("Server"), &format!("{}:{}", info.host, info.port), false);
            kv(
                ui,
                tk,
                &t("New key"),
                &format!("{} {}", info.key_type, info.fingerprint),
                true,
            );
            kv(
                ui,
                tk,
                &t("Previously known types"),
                &info.known_types.join(", "),
                false,
            );
            ui.add(egui::Label::new(text(
                &t("If you are sure the server key was changed on purpose (reinstall, migration), you can replace it. Otherwise close the window and contact the administrator."),
                sizes::text::BASE,
                tk.muted,
                false,
            )));
        },
    );
    match r {
        // "Replace key…" asks once more; "Close" and Esc leave the key alone
        Pressed::Ok => tt.ask_state.check = true,
        Pressed::Cancel | Pressed::Dismiss => tt.failure = Some(declined()),
        Pressed::None => {}
    }
}

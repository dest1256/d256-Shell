//! The terminal widget: draws the grid of an `alacritty_terminal` screen with the colours of a scheme and turns keyboard
//! input into bytes for the shell. Stage 5 part (a): output, colours, cursor, basic input, size -> columns/rows.

use crate::terminal_ui::{PasteDialog, PasteResult, SCROLLBAR, Search, SearchAct, paste_dialog, scrollbar, search_bar};
use d256_core::i18n::t;
use d256_term::alacritty::term::cell::Flags;
use d256_term::alacritty::term::{RenderableCursor, TermMode};
use d256_term::alacritty::vte::ansi::{Color, CursorShape};
use d256_term::{
    Link, Mods, MouseAction, MouseModes, Screen, SelectKind, Size, TermKey, encode_chord, encode_key, encode_mouse,
};
use d256_theme::{Scheme, Tokens, fonts};
use egui::{Color32, Event, EventFilter, FontId, Key, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use std::sync::Mutex;
use std::time::Duration;

/// Cursor look from the `cursor_style` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorKind {
    /// Vertical bar (the default).
    Bar,
    /// Filled block.
    Block,
    /// Underline.
    Underline,
}

impl CursorKind {
    /// The shape the emulator starts with (programs may change it with escape sequences).
    pub fn shape(self) -> CursorShape {
        match self {
            Self::Bar => CursorShape::Beam,
            Self::Block => CursorShape::Block,
            Self::Underline => CursorShape::Underline,
        }
    }

    /// From the setting value (`bar`, `block`, `underline`).
    pub fn from_setting(s: &str) -> Self {
        match s {
            "block" => Self::Block,
            "underline" => Self::Underline,
            _ => Self::Bar,
        }
    }
}

/// How to draw and how the pointer and the clipboard behave.
#[derive(Clone, Copy)]
pub struct TermStyle<'a> {
    /// Colours of the terminal.
    pub scheme: &'a Scheme,
    /// Colours of the application (search bar, dialogs).
    pub tokens: &'a Tokens,
    /// Font size in px (`font_size`).
    pub font_size: f32,
    /// Cursor look.
    pub cursor: CursorKind,
    /// `right_click` = `copy-paste`: the right button copies the selection (and clears it) or pastes; otherwise a menu.
    pub right_click_copy_paste: bool,
    /// `paste_warn_lines`: a paste of this many lines or more asks for confirmation.
    pub paste_warn_lines: usize,
    /// `paste_warn_bytes`: a longer paste asks for confirmation.
    pub paste_warn_bytes: usize,
}

impl<'a> TermStyle<'a> {
    /// The defaults of the settings (`right_click` copy-paste, warn from 2 lines or 5 KB).
    pub fn new(scheme: &'a Scheme, tokens: &'a Tokens, font_size: f32, cursor: CursorKind) -> Self {
        Self {
            scheme,
            tokens,
            font_size,
            cursor,
            right_click_copy_paste: true,
            paste_warn_lines: 2,
            paste_warn_bytes: 5 * 1024,
        }
    }
}

/// What the user did in the widget during this frame.
#[derive(Default, Debug)]
pub struct TermOutput {
    /// Bytes to send to the shell.
    pub input: Vec<u8>,
    /// The widget size in cells changed: resize the screen and tell the server.
    pub size: Option<Size>,
    /// A link was clicked: open it in the browser.
    pub open_url: Option<String>,
}

/// State of one terminal view that lives between frames: the search bar, a paste waiting for confirmation, the pointer.
#[derive(Default)]
pub struct TermView {
    search: Search,
    paste: Option<PasteDialog>,
    drag: Option<Drag>,
    clicks: Clicks,
    hover_link: Option<Link>,
    /// Take the keyboard focus back on the next frame (a modal layer refuses it while it is still shown).
    refocus: bool,
}

impl TermView {
    /// Is the search bar open?
    pub fn search_open(&self) -> bool {
        self.search.open
    }

    /// Is a paste confirmation open?
    pub fn paste_pending(&self) -> bool {
        self.paste.is_some()
    }
}

struct Drag {
    moved: bool,
    start: (usize, usize),
    count: u8,
}

#[derive(Default)]
struct Clicks {
    time: f64,
    cell: (usize, usize),
    count: u8,
}

/// Padding inside the widget (px).
const PAD: f32 = 4.0;
/// Cursor blink half period (xterm.js uses about 600 ms).
const BLINK: Duration = Duration::from_millis(530);
/// Lines per notch of the mouse wheel (xterm.js of the old version: 3).
const WHEEL_LINES: i32 = 3;

/// Width and height of one cell for `font_size`.
pub fn cell_size(ui: &Ui, font_size: f32) -> egui::Vec2 {
    let g = ui
        .painter()
        .layout_no_wrap("M".repeat(16), FontId::monospace(font_size), Color32::WHITE);
    vec2((g.size().x / 16.0).max(1.0), g.size().y.ceil().max(1.0))
}

/// Where the cells are on the screen.
#[derive(Clone, Copy)]
struct Grid {
    /// The area of the text (without the scrollbar strip).
    text_rect: Rect,
    /// Top-left corner of cell (0, 0).
    origin: Pos2,
    cell: egui::Vec2,
    size: Size,
}

impl Grid {
    /// The cell under `p` and whether `p` is in its right half.
    fn cell_at(&self, p: Pos2) -> (usize, usize, bool) {
        let fx = (p.x - self.origin.x) / self.cell.x;
        let fy = (p.y - self.origin.y) / self.cell.y;
        let c = (fx.floor().max(0.0) as usize).min(self.size.cols.saturating_sub(1));
        let r = (fy.floor().max(0.0) as usize).min(self.size.rows.saturating_sub(1));
        (c, r, fx - fx.floor() >= 0.5)
    }
}

/// Things the keyboard asked for besides bytes.
#[derive(Debug)]
enum Act {
    Copy,
    RequestPaste,
    Paste(String),
    OpenSearch,
    Page(i32),
}

/// Text of a paste as the terminal sends it: line breaks are Enter (`\r`), bracketed when the program asked for it.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let t = text.replace("\r\n", "\r").replace('\n', "\r");
    let mut out = Vec::with_capacity(t.len() + 12);
    if bracketed {
        out.extend_from_slice(b"\x1b[200~");
    }
    out.extend_from_slice(t.as_bytes());
    if bracketed {
        out.extend_from_slice(b"\x1b[201~");
    }
    out
}

/// A paste: ask first when it is long (several commands may run), otherwise send it.
fn paste(text: String, mode: TermMode, style: &TermStyle<'_>, view: &mut TermView, out: &mut TermOutput) -> bool {
    if text.is_empty() {
        return false;
    }
    let lines = text.replace("\r\n", "\n").split(['\n', '\r']).count();
    if lines >= style.paste_warn_lines || text.encode_utf16().count() > style.paste_warn_bytes {
        view.paste = Some(PasteDialog::new(text));
        return false;
    }
    out.input
        .extend(paste_bytes(&text, mode.contains(TermMode::BRACKETED_PASTE)));
    true
}

/// Draw the terminal into the remaining space of `ui` and collect input.
pub fn show(ui: &mut Ui, screen: &Mutex<Screen>, style: &TermStyle<'_>, view: &mut TermView) -> TermOutput {
    let rect = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    if resp.clicked() || resp.drag_started() {
        resp.request_focus();
    }
    if view.refocus && view.paste.is_none() {
        view.refocus = false;
        resp.request_focus();
    }
    let focused = resp.has_focus() && view.paste.is_none();
    let mut out = TermOutput::default();
    let cell = cell_size(ui, style.font_size);
    let text_rect = Rect::from_min_max(rect.min, pos2(rect.right() - SCROLLBAR, rect.bottom()));
    let inner = text_rect.shrink(PAD);
    let size = Size {
        cols: ((inner.width() / cell.x).floor() as usize).max(2),
        rows: ((inner.height() / cell.y).floor() as usize).max(1),
    };
    let grid = Grid {
        text_rect,
        origin: inner.min,
        cell,
        size,
    };

    let mut guard = screen.lock().unwrap_or_else(|e| e.into_inner());
    guard.frame_started();
    if guard.size() != size {
        out.size = Some(size);
    }
    let mut acts = Vec::new();
    if focused {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                resp.id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
        out.input = keyboard_bytes(ui, guard.term().mode().contains(TermMode::APP_CURSOR), &mut acts);
    }
    let mut user_input = !out.input.is_empty();
    let mode = *guard.term().mode();
    let mouse = mouse_bytes(ui, &resp, mode, &grid, focused);
    out.input.extend(mouse.bytes);
    if mouse.scroll != 0 {
        guard.scroll_lines(mouse.scroll);
    }
    pointer_selection(ui, &resp, &mut guard, view, &grid, style, mode, &mut out, &mut acts);

    for act in acts {
        match act {
            Act::Copy => {
                if let Some(t) = guard.selection_text() {
                    ui.ctx().copy_text(t);
                }
            }
            Act::RequestPaste => ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            Act::Paste(t) => user_input |= paste(t, mode, style, view, &mut out),
            Act::OpenSearch => {
                view.search.open = true;
                view.search.focus = true;
            }
            Act::Page(dir) => guard.scroll_lines(dir * (size.rows as i32 - 1).max(1)),
        }
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, style.scheme.bg);
    let origin = inner.min;
    let font = FontId::monospace(style.font_size);
    let bold_font = FontId::new(style.font_size, fonts::mono_bold());

    let term = guard.term();
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let cursor: RenderableCursor = content.cursor;
    let selection = content.selection;
    let mut runs = Runs::default();
    for indexed in content.display_iter {
        let row = indexed.point.line.0 + offset;
        if row < 0 {
            continue;
        }
        let col = indexed.point.column.0;
        let c = indexed.cell;
        if c.flags.contains(Flags::WIDE_CHAR_SPACER) || c.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let (mut fg, mut bg) = (
            resolve(&c.fg, style.scheme, true, c.flags),
            resolve(&c.bg, style.scheme, false, c.flags),
        );
        if c.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if c.flags.contains(Flags::HIDDEN) {
            fg = bg;
        }
        let wide = c.flags.contains(Flags::WIDE_CHAR);
        let x = origin.x + col as f32 * cell.x;
        let y = origin.y + row as f32 * cell.y;
        let cell_rect = Rect::from_min_size(pos2(x, y), vec2(cell.x * if wide { 2.0 } else { 1.0 }, cell.y));
        if bg != style.scheme.bg || c.flags.contains(Flags::INVERSE) {
            painter.rect_filled(cell_rect, 0.0, bg);
        }
        if selection.is_some_and(|r| r.contains(indexed.point)) {
            painter.rect_filled(cell_rect, 0.0, style.scheme.selection);
        }
        if c.flags.intersects(Flags::ALL_UNDERLINES) {
            let ly = y + cell.y - 1.5;
            painter.line_segment([pos2(x, ly), pos2(cell_rect.right(), ly)], Stroke::new(1.0, fg));
        }
        if c.flags.contains(Flags::STRIKEOUT) {
            let ly = y + cell.y * 0.5;
            painter.line_segment([pos2(x, ly), pos2(x + cell.x, ly)], Stroke::new(1.0, fg));
        }
        let ch = c.c;
        if ch == ' ' || ch == '\0' {
            runs.flush();
            continue;
        }
        let bold = c.flags.contains(Flags::BOLD);
        if crate::box_glyphs::draw(&painter, ch, Rect::from_min_size(pos2(x, y), cell), fg, style.font_size) {
            runs.flush();
            continue;
        }
        let marks = c.zerowidth().filter(|z| !z.is_empty());
        if wide || marks.is_some() {
            // a wide character or a base with combining marks (NFD): its own layout at the cell, so that the
            // zero-width marks cannot shift the columns of the text after it
            runs.flush();
            let mut text = ch.to_string();
            if let Some(z) = marks {
                text.extend(z);
            }
            let g = painter.layout_no_wrap(text, if bold { bold_font.clone() } else { font.clone() }, fg);
            painter.galley(pos2(x, y), g, fg);
        } else {
            runs.push(row, col, x, y, fg, bold, ch);
        }
    }
    runs.paint(&painter, &font, &bold_font);
    drop(term); // the emulator is locked only while its content is read (the methods below lock it themselves)

    if let Some(l) = &view.hover_link {
        let ly = origin.y + (l.row + 1) as f32 * cell.y - 1.5;
        let x0 = origin.x + l.col as f32 * cell.x;
        painter.line_segment(
            [pos2(x0, ly), pos2(x0 + l.len as f32 * cell.x, ly)],
            Stroke::new(1.0, style.scheme.fg),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    draw_cursor(ui, &painter, &cursor, Geometry { offset, origin, cell }, style, focused);

    // the scrollbar
    let (history, offset_now) = (guard.history_size(), guard.display_offset());
    let sb = Rect::from_min_max(pos2(text_rect.right(), rect.top()), rect.max);
    if let Some(off) = scrollbar(ui, sb, resp.id.with("scrollbar"), history, size.rows, offset_now) {
        guard.scroll_to_offset(off);
    }

    // the search bar
    if view.search.open {
        let anchor = pos2(rect.right() - 22.0, rect.top() + 8.0);
        let act = search_bar(ui.ctx(), resp.id, anchor, style.tokens, &mut view.search);
        let q = view.search.query.clone();
        let sel = guard.selection_bounds();
        let top = -(guard.display_offset() as i32);
        let found = match act {
            SearchAct::Changed => {
                let from = sel.map_or((top, 0), |(s, _)| s);
                guard.find_next(&q, false, from, true)
            }
            SearchAct::Next => {
                let from = sel.map_or((top, 0), |(_, e)| (e.0, e.1 + 1));
                guard.find_next(&q, false, from, true)
            }
            SearchAct::Prev => {
                let from = sel.map_or((top + size.rows as i32, 0), |(s, _)| s);
                guard.find_next(&q, false, from, false)
            }
            SearchAct::Close => {
                view.search.open = false;
                resp.request_focus();
                None
            }
            SearchAct::None => None,
        };
        if let Some(span) = found {
            guard.select_span(span);
            guard.reveal(span.line);
        }
    }

    // the confirmation of a big paste
    if let Some(dialog) = view.paste.as_mut() {
        match paste_dialog(ui.ctx(), resp.id, style.tokens, dialog) {
            PasteResult::Pending => {}
            PasteResult::Cancel => {
                view.paste = None;
                view.refocus = true;
            }
            PasteResult::Paste(text) => {
                view.paste = None;
                out.input
                    .extend(paste_bytes(&text, mode.contains(TermMode::BRACKETED_PASTE)));
                user_input = true;
                view.refocus = true;
            }
        }
    }

    if user_input {
        // typing or pasting: the view goes back to the end of the output and the selection is dropped (xterm.js)
        guard.select_clear();
        guard.scroll_to_bottom();
    }
    out
}

/// Selection with the mouse, links, the right button. Works while the program does not ask for mouse reports (or Shift is held).
#[allow(clippy::too_many_arguments)]
fn pointer_selection(
    ui: &mut Ui,
    resp: &egui::Response,
    guard: &mut Screen,
    view: &mut TermView,
    g: &Grid,
    style: &TermStyle<'_>,
    mode: TermMode,
    out: &mut TermOutput,
    acts: &mut Vec<Act>,
) {
    let reporting = mode.intersects(TermMode::MOUSE_MODE);
    let (events, now) = ui.input(|i| (i.events.clone(), i.time));
    let mut pointer_moved = false;
    for e in &events {
        match e {
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            } if g.text_rect.contains(*pos) && (!reporting || modifiers.shift) && view.paste.is_none() => {
                let (c, r, right) = g.cell_at(*pos);
                let k = &mut view.clicks;
                let same = now - k.time < 0.5 && k.cell == (c, r) && k.count > 0;
                k.count = if !same || k.count >= 3 { 1 } else { k.count + 1 };
                k.time = now;
                k.cell = (c, r);
                let count = k.count;
                if count == 1 && modifiers.shift && guard.has_selection() {
                    guard.select_update(c, r, right);
                } else {
                    let kind = match count {
                        1 if modifiers.alt => SelectKind::Block,
                        1 => SelectKind::Simple,
                        2 => SelectKind::Word,
                        _ => SelectKind::Line,
                    };
                    guard.select_start(c, r, right, kind);
                }
                view.drag = Some(Drag {
                    moved: false,
                    start: (c, r),
                    count,
                });
            }
            Event::PointerMoved(pos) => {
                if let Some(d) = view.drag.as_mut() {
                    let (c, r, right) = g.cell_at(*pos);
                    if (c, r) != d.start {
                        d.moved = true;
                    }
                    guard.select_update(c, r, right);
                } else {
                    pointer_moved = true;
                    let over =
                        resp.hovered() && g.text_rect.contains(*pos) && (!reporting || ui.input(|i| i.modifiers.shift));
                    view.hover_link = if over {
                        let (c, r, _) = g.cell_at(*pos);
                        guard.link_at(c, r)
                    } else {
                        None
                    };
                }
            }
            Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => {
                if let Some(d) = view.drag.take()
                    && d.count == 1
                    && !d.moved
                {
                    guard.select_clear();
                    if let Some(l) = guard.link_at(d.start.0, d.start.1) {
                        out.open_url = Some(l.url);
                    }
                }
            }
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Secondary,
                pressed: true,
                modifiers,
            } if style.right_click_copy_paste
                && g.text_rect.contains(*pos)
                && (!reporting || modifiers.shift)
                && view.paste.is_none() =>
            {
                if let Some(t) = guard.selection_text() {
                    ui.ctx().copy_text(t);
                    guard.select_clear();
                } else {
                    acts.push(Act::RequestPaste);
                }
            }
            _ => {}
        }
    }
    if !pointer_moved && !resp.hovered() && view.drag.is_none() {
        view.hover_link = None;
    }
    // dragging above or below the text scrolls it
    if view.drag.is_some()
        && let Some(p) = ui.input(|i| i.pointer.latest_pos())
        && ui.input(|i| i.pointer.primary_down())
    {
        let bottom = g.origin.y + g.size.rows as f32 * g.cell.y;
        let (c, _, right) = g.cell_at(p);
        if p.y < g.origin.y {
            guard.scroll_lines(1);
            guard.select_update(c, 0, right);
            ui.ctx().request_repaint();
        } else if p.y > bottom {
            guard.scroll_lines(-1);
            guard.select_update(c, g.size.rows - 1, right);
            ui.ctx().request_repaint();
        }
    }
    if !style.right_click_copy_paste && !reporting {
        crate::widgets::context_menu(resp, |ui| {
            if ui
                .add_enabled(guard.has_selection(), egui::Button::new(t("Copy")))
                .clicked()
                && let Some(text) = guard.selection_text()
            {
                ui.ctx().copy_text(text);
                ui.close();
            }
            if ui.button(t("Paste")).clicked() {
                acts.push(Act::RequestPaste);
                ui.close();
            }
            if ui.button(t("Select all")).clicked() {
                guard.select_all();
                ui.close();
            }
        });
    }
}

/// Where the grid is on the screen.
#[derive(Clone, Copy)]
struct Geometry {
    /// Scrollback offset (lines scrolled up).
    offset: i32,
    /// Top-left corner of cell (0, 0).
    origin: Pos2,
    /// Size of a cell.
    cell: egui::Vec2,
}

fn draw_cursor(
    ui: &Ui,
    painter: &egui::Painter,
    cur: &RenderableCursor,
    geo: Geometry,
    style: &TermStyle<'_>,
    focused: bool,
) {
    if cur.shape == CursorShape::Hidden {
        return;
    }
    let Geometry { offset, origin, cell } = geo;
    let row = cur.point.line.0 + offset;
    if row < 0 {
        return;
    }
    let (x, y) = (
        origin.x + cur.point.column.0 as f32 * cell.x,
        origin.y + row as f32 * cell.y,
    );
    let r = Rect::from_min_size(pos2(x, y), cell);
    let col = style.scheme.cursor;
    if !focused {
        painter.rect_stroke(r.shrink(0.5), 0.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
        return;
    }
    let t = ui.input(|i| i.time);
    let on = ((t * 1000.0 / BLINK.as_millis() as f64) as u64).is_multiple_of(2);
    ui.ctx().request_repaint_after(BLINK);
    if !on {
        return;
    }
    match cur.shape {
        CursorShape::Block => {
            painter.rect_filled(r, 0.0, col.gamma_multiply(0.85));
        }
        CursorShape::Underline => {
            painter.rect_filled(
                Rect::from_min_size(pos2(x, y + cell.y - 2.0), vec2(cell.x, 2.0)),
                0.0,
                col,
            );
        }
        CursorShape::HollowBlock => {
            painter.rect_stroke(r.shrink(0.5), 0.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
        }
        _ => {
            painter.rect_filled(Rect::from_min_size(pos2(x, y), vec2(1.5, r.height())), 0.0, col);
        }
    }
}

/// Text pieces of one row with one colour and weight; each is drawn with one layout.
#[derive(Default)]
struct Runs {
    done: Vec<Piece>,
    cur: Option<Piece>,
    row: i32,
    next_col: usize,
}

struct Piece {
    x: f32,
    y: f32,
    fg: Color32,
    bold: bool,
    text: String,
}

impl Runs {
    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, row: i32, col: usize, x: f32, y: f32, fg: Color32, bold: bool, ch: char) {
        let same = self
            .cur
            .as_ref()
            .is_some_and(|p| self.row == row && self.next_col == col && p.fg == fg && p.bold == bold);
        if !same {
            self.flush();
            self.cur = Some(Piece {
                x,
                y,
                fg,
                bold,
                text: String::new(),
            });
            self.row = row;
        }
        if let Some(p) = &mut self.cur {
            p.text.push(ch);
        }
        self.next_col = col + 1;
    }

    /// End the current piece (a gap, a wide character).
    fn flush(&mut self) {
        if let Some(p) = self.cur.take() {
            self.done.push(p);
        }
    }

    fn paint(mut self, painter: &egui::Painter, font: &FontId, bold_font: &FontId) {
        self.flush();
        for p in self.done {
            let g = painter.layout_no_wrap(p.text, if p.bold { bold_font.clone() } else { font.clone() }, p.fg);
            painter.galley(pos2(p.x, p.y), g, p.fg);
        }
    }
}

/// Colour of a cell attribute in the scheme.
fn resolve(c: &Color, s: &Scheme, fg: bool, flags: Flags) -> Color32 {
    let dim = |c: Color32| c.gamma_multiply(0.66);
    let rgb = |r: u8, g: u8, b: u8| Color32::from_rgb(r, g, b);
    let mut out = match c {
        Color::Spec(v) => rgb(v.r, v.g, v.b),
        Color::Indexed(i) => indexed(*i, s),
        Color::Named(n) => match *n as usize {
            i @ 0..=15 => s.ansi[i],
            256 | 267 => s.fg,
            257 => s.bg,
            258 => s.cursor,
            i @ 259..=266 => dim(s.ansi[i - 259]),
            268 => dim(s.fg),
            _ => {
                if fg {
                    s.fg
                } else {
                    s.bg
                }
            }
        },
    };
    if fg && flags.contains(Flags::DIM) {
        out = dim(out);
    }
    out
}

fn indexed(i: u8, s: &Scheme) -> Color32 {
    match i {
        0..=15 => s.ansi[i as usize],
        16..=231 => {
            let n = i - 16;
            let lv = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            Color32::from_rgb(lv(n / 36), lv((n / 6) % 6), lv(n % 6))
        }
        _ => {
            let g = 8 + 10 * (i - 232);
            Color32::from_rgb(g, g, g)
        }
    }
}

/// Keyboard events of this frame as bytes for the shell: text, cursor/editing/function keys with modifiers, Ctrl and Alt
/// chords. Ctrl+Shift+C / V / F and Shift+PageUp / PageDown are not sent: they copy, paste, search and scroll (`acts`);
/// Ctrl+C is the interrupt (as in the old version, also with a selection), Ctrl+V pastes (egui reports it as Paste).
fn keyboard_bytes(ui: &Ui, app_cursor: bool, acts: &mut Vec<Act>) -> Vec<u8> {
    let mut out = Vec::new();
    ui.input(|i| {
        let cur = i.modifiers;
        // AltGr arrives as Ctrl+Alt and produces text: pass it through
        let alt_gr = cur.ctrl && cur.alt;
        let chord_held = (cur.ctrl || cur.alt) && !alt_gr;
        for e in &i.events {
            match e {
                Event::Text(t) if !chord_held => out.extend_from_slice(t.as_bytes()),
                // egui turns Ctrl+C / Ctrl+X into Copy / Cut events: in a terminal they are the control characters
                // (copying a selection is Ctrl+Shift+C / the selection rules of part (c))
                Event::Paste(text) => acts.push(Act::Paste(text.clone())),
                Event::Copy => out.push(0x03),
                Event::Cut => out.push(0x18),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let mods = Mods {
                        shift: modifiers.shift,
                        alt: modifiers.alt && !alt_gr,
                        ctrl: modifiers.ctrl && !alt_gr,
                    };
                    if modifiers.ctrl && modifiers.shift && !alt_gr {
                        match key {
                            Key::C => acts.push(Act::Copy),
                            Key::V => acts.push(Act::RequestPaste),
                            Key::F => acts.push(Act::OpenSearch),
                            _ => {}
                        }
                        continue;
                    }
                    if modifiers.shift
                        && !modifiers.ctrl
                        && !modifiers.alt
                        && matches!(key, Key::PageUp | Key::PageDown)
                    {
                        acts.push(Act::Page(if *key == Key::PageUp { 1 } else { -1 }));
                        continue;
                    }
                    if let Some(k) = named_key(*key) {
                        out.extend(encode_key(k, mods, app_cursor));
                    } else if (mods.ctrl || mods.alt)
                        && let Some(c) = key_char(*key, modifiers.shift)
                        && let Some(b) = encode_chord(c, mods)
                    {
                        out.extend(b);
                    }
                }
                _ => {}
            }
        }
    });
    out
}

fn named_key(key: Key) -> Option<TermKey> {
    Some(match key {
        Key::Enter => TermKey::Enter,
        Key::Backspace => TermKey::Backspace,
        Key::Tab => TermKey::Tab,
        Key::Escape => TermKey::Escape,
        Key::ArrowUp => TermKey::Up,
        Key::ArrowDown => TermKey::Down,
        Key::ArrowLeft => TermKey::Left,
        Key::ArrowRight => TermKey::Right,
        Key::Home => TermKey::Home,
        Key::End => TermKey::End,
        Key::PageUp => TermKey::PageUp,
        Key::PageDown => TermKey::PageDown,
        Key::Delete => TermKey::Delete,
        Key::Insert => TermKey::Insert,
        Key::F1 => TermKey::F(1),
        Key::F2 => TermKey::F(2),
        Key::F3 => TermKey::F(3),
        Key::F4 => TermKey::F(4),
        Key::F5 => TermKey::F(5),
        Key::F6 => TermKey::F(6),
        Key::F7 => TermKey::F(7),
        Key::F8 => TermKey::F(8),
        Key::F9 => TermKey::F(9),
        Key::F10 => TermKey::F(10),
        Key::F11 => TermKey::F(11),
        Key::F12 => TermKey::F(12),
        _ => return None,
    })
}

/// The character of a printable key, for Ctrl/Alt chords.
fn key_char(key: Key, shift: bool) -> Option<char> {
    let name = key.symbol_or_name();
    let mut it = name.chars();
    let c = it.next()?;
    if it.next().is_some() {
        return if key == Key::Space { Some(' ') } else { None };
    }
    Some(if shift {
        c.to_ascii_uppercase()
    } else {
        c.to_ascii_lowercase()
    })
}

/// Bytes and scrolling that came from the mouse.
struct MouseOut {
    bytes: Vec<u8>,
    /// Lines to scroll the view (positive = up into the history).
    scroll: i32,
}

/// Mouse reports (when the application asked for them and Shift is not held), the wheel (in the alternate screen as arrow
/// keys, on the normal screen it scrolls the history) and focus reports.
fn mouse_bytes(ui: &Ui, resp: &egui::Response, mode: TermMode, g: &Grid, focused: bool) -> MouseOut {
    let (origin, cell, size) = (g.origin, g.cell, g.size);
    let mut out = Vec::new();
    let mut scroll = 0;
    let id = resp.id;
    // focus in / out
    let was = ui.data(|d| d.get_temp::<bool>(id.with("focus"))).unwrap_or(false);
    if was != focused {
        ui.data_mut(|d| d.insert_temp(id.with("focus"), focused));
        if mode.contains(TermMode::FOCUS_IN_OUT) {
            out.extend_from_slice(if focused { b"\x1b[I" } else { b"\x1b[O" });
        }
    }
    let modes = MouseModes {
        click: mode.contains(TermMode::MOUSE_REPORT_CLICK),
        drag: mode.contains(TermMode::MOUSE_DRAG),
        motion: mode.contains(TermMode::MOUSE_MOTION),
        sgr: mode.contains(TermMode::SGR_MOUSE),
    };
    let cell_at = |p: Pos2| -> (usize, usize) {
        let c = ((p.x - origin.x) / cell.x).floor().max(0.0) as usize;
        let r = ((p.y - origin.y) / cell.y).floor().max(0.0) as usize;
        (c.min(size.cols.saturating_sub(1)), r.min(size.rows.saturating_sub(1)))
    };
    let hovered = resp.hovered() || resp.dragged();
    let held_id = id.with("held");
    let last_id = id.with("last-cell");
    let wheel_id = id.with("wheel");
    // copy what is needed: ui.data / ui.data_mut must not be called inside ui.input (the context lock)
    let (events, cur_mods, hover_pos) = ui.input(|i| (i.events.clone(), i.modifiers, i.pointer.hover_pos()));
    {
        for e in &events {
            let mods_of = |m: &egui::Modifiers| Mods {
                shift: m.shift,
                alt: m.alt,
                ctrl: m.ctrl,
            };
            match e {
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } if modes.any() && !modifiers.shift && (!*pressed || g.text_rect.contains(*pos)) => {
                    let b = match button {
                        egui::PointerButton::Primary => 0,
                        egui::PointerButton::Middle => 1,
                        egui::PointerButton::Secondary => 2,
                        _ => continue,
                    };
                    let (c, r) = cell_at(*pos);
                    let act = if *pressed {
                        MouseAction::Press(b)
                    } else {
                        MouseAction::Release(b)
                    };
                    if *pressed {
                        ui.data_mut(|d| d.insert_temp(held_id, b));
                    } else {
                        ui.data_mut(|d| d.remove_temp::<u8>(held_id));
                    }
                    ui.data_mut(|d| d.insert_temp(last_id, (c, r)));
                    if let Some(bytes) = encode_mouse(modes, act, c, r, mods_of(modifiers)) {
                        out.extend(bytes);
                    }
                }
                Event::PointerMoved(pos) if modes.any() && hovered => {
                    let held = ui.data(|d| d.get_temp::<u8>(held_id));
                    let cellpos = cell_at(*pos);
                    if ui.data(|d| d.get_temp::<(usize, usize)>(last_id)) == Some(cellpos) {
                        continue;
                    }
                    ui.data_mut(|d| d.insert_temp(last_id, cellpos));
                    if let Some(bytes) =
                        encode_mouse(modes, MouseAction::Move(held), cellpos.0, cellpos.1, mods_of(&cur_mods))
                    {
                        out.extend(bytes);
                    }
                }
                Event::MouseWheel {
                    unit, delta, modifiers, ..
                } if hovered && !modifiers.shift => {
                    // notches: one per line of a "line" wheel, one per cell height of a smooth (touchpad) scroll
                    let per = match unit {
                        egui::MouseWheelUnit::Line => 1.0,
                        egui::MouseWheelUnit::Page => size.rows as f32,
                        egui::MouseWheelUnit::Point => 1.0 / cell.y,
                    };
                    let acc = ui.data(|d| d.get_temp::<f32>(wheel_id)).unwrap_or(0.0) + delta.y * per;
                    let n = acc.trunc();
                    ui.data_mut(|d| d.insert_temp(wheel_id, acc - n));
                    let up = n > 0.0;
                    for _ in 0..(n.abs() as usize).min(20) {
                        if modes.any() {
                            let p = hover_pos.unwrap_or(origin);
                            let (c, r) = cell_at(p);
                            let act = if up {
                                MouseAction::WheelUp
                            } else {
                                MouseAction::WheelDown
                            };
                            if let Some(bytes) = encode_mouse(modes, act, c, r, mods_of(modifiers)) {
                                out.extend(bytes);
                            }
                        } else if !mode.contains(TermMode::ALT_SCREEN) {
                            scroll += if up { WHEEL_LINES } else { -WHEEL_LINES };
                        } else if mode.contains(TermMode::ALTERNATE_SCROLL) {
                            // full-screen program without mouse mode (less, man): the wheel moves the cursor, 3 lines a notch
                            let app = mode.contains(TermMode::APP_CURSOR);
                            let k = if up { TermKey::Up } else { TermKey::Down };
                            for _ in 0..3 {
                                out.extend(encode_key(k, Mods::default(), app));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    MouseOut { bytes: out, scroll }
}

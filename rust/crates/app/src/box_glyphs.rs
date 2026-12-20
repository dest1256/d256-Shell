//! Box-drawing and block characters drawn by the widget itself, exactly to the cell (like `customGlyphs` of xterm.js):
//! no gaps between rows, double lines with correct corners and tees, rounded corners, dashes, diagonals, blocks, quadrants.
//! The table of arms is generated from the Unicode names (`rust/tools/gen_box.py`).

use crate::box_table::BOX;
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

/// Draw `ch` into the cell `r` if it is one of ours; false means "use the font".
pub fn draw(painter: &Painter, ch: char, r: Rect, color: Color32, font_size: f32) -> bool {
    let cp = ch as u32;
    // pixel unit: thickness of a light line
    let u = (font_size / 14.0).round().max(1.0);
    match cp {
        0x2500..=0x257F => {
            let (arms, kind, dash) = BOX[(cp - 0x2500) as usize];
            match kind {
                0 => lines(painter, arms, r, color, u),
                1 => arc(painter, arms, r, color, u),
                2 => dashes(painter, arms, dash, r, color, u),
                _ => diagonal(painter, cp, r, color, u),
            }
            true
        }
        0x2580..=0x259F => blocks(painter, cp, r, color),
        _ => false,
    }
}

/// Thickness of a heavy line in light-line units: 3 px against 1 px in xterm.js (`Style.BOLD = 3`).
const HEAVY_WIDTH: f32 = 3.0;
const NONE: u8 = 0;
const HEAVY: u8 = 2;
const DOUBLE: u8 = 3;

/// Half of the extent a perpendicular arm takes across the line.
fn half(style: u8, u: f32) -> f32 {
    match style {
        NONE => 0.0,
        1 => u / 2.0,
        HEAVY => 1.5 * u,
        _ => 2.0 * u,
    }
}

fn fill(painter: &Painter, r: Rect, color: Color32) {
    painter.rect_filled(r, 0.0, color);
}

fn lines(painter: &Painter, arms: [u8; 4], r: Rect, color: Color32, u: f32) {
    // geometric centre of a light line: on a pixel boundary for even thickness, in the middle of a pixel for odd
    let off = if (u as i32) % 2 == 1 { 0.5 } else { 0.0 };
    let (cx, cy) = (r.center().x.round() + off, r.center().y.round() + off);
    // arm order: 0 left, 1 right, 2 up, 3 down
    for (i, &style) in arms.iter().enumerate() {
        if style == NONE {
            continue;
        }
        let horizontal = i < 2;
        let sign = if i % 2 == 0 { -1.0 } else { 1.0 };
        let (opp, perp_a, perp_b) = if horizontal {
            (arms[1 - i], arms[2], arms[3])
        } else {
            (arms[5 - i], arms[0], arms[1])
        };
        let (c_along, c_perp, edge) = if horizontal {
            (cx, cy, if sign < 0.0 { r.left() } else { r.right() })
        } else {
            (cy, cx, if sign < 0.0 { r.top() } else { r.bottom() })
        };
        let band = |start_out: f32, perp_lo: f32, perp_hi: f32| {
            let a0 = c_along + sign * start_out;
            let (lo, hi) = if a0 < edge { (a0, edge) } else { (edge, a0) };
            let rect = if horizontal {
                Rect::from_min_max(pos2(lo, perp_lo), pos2(hi, perp_hi))
            } else {
                Rect::from_min_max(pos2(perp_lo, lo), pos2(perp_hi, hi))
            };
            fill(painter, rect, color);
        };
        if style == DOUBLE {
            for side in [-1.0f32, 1.0] {
                // perpendicular arm on this side (up/left = -1) and on the other one
                let (p, q) = if side < 0.0 { (perp_a, perp_b) } else { (perp_b, perp_a) };
                let start = if opp != NONE {
                    0.0
                } else if p == DOUBLE {
                    u
                } else if p != NONE {
                    -half(p, u)
                } else {
                    -half(q, u)
                };
                let centre = c_perp + side * 1.5 * u;
                band(start, centre - u / 2.0, centre + u / 2.0);
            }
        } else {
            let t = if style == HEAVY { HEAVY_WIDTH * u } else { u };
            let start = if opp != NONE {
                0.0
            } else {
                -half(perp_a, u).max(half(perp_b, u))
            };
            band(start, c_perp - t / 2.0, c_perp + t / 2.0);
        }
    }
}

/// Rounded corner: two straight arms and a quarter curve between them.
fn arc(painter: &Painter, arms: [u8; 4], r: Rect, color: Color32, u: f32) {
    let off = if (u as i32) % 2 == 1 { 0.5 } else { 0.0 };
    let (cx, cy) = (r.center().x.round() + off, r.center().y.round() + off);
    // like xterm.js: the curve is `C p1,p1,corner,p3` (a cubic whose first two points coincide) and its radius is half the
    // cell width in both directions (`yp` of xterm.js is scaled by the cell aspect)
    let rad = r.width().min(r.height()) / 2.0;
    let horiz_x = if arms[0] != NONE { r.left() } else { r.right() };
    let vert_y = if arms[2] != NONE { r.top() } else { r.bottom() };
    let sx = if arms[0] != NONE { -1.0 } else { 1.0 };
    let sy = if arms[2] != NONE { -1.0 } else { 1.0 };
    // from the vertical edge to the start of the curve, the curve, to the horizontal edge
    let p0 = pos2(cx, vert_y);
    let p1 = pos2(cx, cy + sy * rad);
    let p3 = pos2(cx + sx * rad, cy);
    let p4 = pos2(horiz_x, cy);
    let mut pts: Vec<Pos2> = vec![p0, p1];
    for k in 1..12 {
        let t = k as f32 / 12.0;
        let a = (1.0 - t).powi(3) + 3.0 * (1.0 - t).powi(2) * t;
        let b = 3.0 * (1.0 - t) * t * t;
        let c = t * t * t;
        pts.push(pos2(a * p1.x + b * cx + c * p3.x, a * p1.y + b * cy + c * p3.y));
    }
    pts.push(p3);
    pts.push(p4);
    painter.add(Shape::line(pts, Stroke::new(u, color)));
}

fn dashes(painter: &Painter, arms: [u8; 4], n: u8, r: Rect, color: Color32, u: f32) {
    let off = if (u as i32) % 2 == 1 { 0.5 } else { 0.0 };
    let (cx, cy) = (r.center().x.round() + off, r.center().y.round() + off);
    let heavy = arms.contains(&HEAVY);
    let t = if heavy { HEAVY_WIDTH * u } else { u };
    let horizontal = arms[0] != NONE;
    let len = if horizontal { r.width() } else { r.height() };
    let n = f32::from(n.max(2));
    let cycle = len / n;
    let dash = (cycle * 0.6).max(1.0);
    for k in 0..n as usize {
        let s = k as f32 * cycle + (cycle - dash) / 2.0;
        let rect = if horizontal {
            Rect::from_min_max(
                pos2(r.left() + s, cy - t / 2.0),
                pos2(r.left() + s + dash, cy + t / 2.0),
            )
        } else {
            Rect::from_min_max(pos2(cx - t / 2.0, r.top() + s), pos2(cx + t / 2.0, r.top() + s + dash))
        };
        fill(painter, rect, color);
    }
}

fn diagonal(painter: &Painter, cp: u32, r: Rect, color: Color32, u: f32) {
    let s = Stroke::new(u, color);
    if cp == 0x2571 || cp == 0x2573 {
        painter.line_segment([r.left_bottom(), r.right_top()], s);
    }
    if cp == 0x2572 || cp == 0x2573 {
        painter.line_segment([r.left_top(), r.right_bottom()], s);
    }
}

/// Block elements U+2580..U+259F.
fn blocks(painter: &Painter, cp: u32, r: Rect, color: Color32) -> bool {
    let (w, h) = (r.width(), r.height());
    let part = |x0: f32, y0: f32, x1: f32, y1: f32| {
        Rect::from_min_max(
            pos2((r.left() + w * x0).round(), (r.top() + h * y0).round()),
            pos2((r.left() + w * x1).round(), (r.top() + h * y1).round()),
        )
    };
    let rects: Vec<Rect> = match cp {
        0x2580 => vec![part(0.0, 0.0, 1.0, 0.5)],
        0x2581..=0x2587 => vec![part(0.0, 1.0 - (cp - 0x2580) as f32 / 8.0, 1.0, 1.0)],
        0x2588 => vec![r],
        0x2589..=0x258F => vec![part(0.0, 0.0, (0x2590 - cp) as f32 / 8.0, 1.0)],
        0x2590 => vec![part(0.5, 0.0, 1.0, 1.0)],
        0x2591..=0x2593 => {
            painter.rect_filled(r, 0.0, color.gamma_multiply((cp - 0x2590) as f32 / 4.0));
            return true;
        }
        0x2594 => vec![part(0.0, 0.0, 1.0, 0.125)],
        0x2595 => vec![part(0.875, 0.0, 1.0, 1.0)],
        // quadrants: bit 0 upper left, 1 upper right, 2 lower left, 3 lower right
        0x2596..=0x259F => {
            let mask = [
                0b0100, 0b1000, 0b0001, 0b1101, 0b1001, 0b0111, 0b1011, 0b0010, 0b0110, 0b1110,
            ][(cp - 0x2596) as usize];
            let mut v = Vec::new();
            for (bit, (x0, y0)) in [(1, (0.0, 0.0)), (2, (0.5, 0.0)), (4, (0.0, 0.5)), (8, (0.5, 0.5))] {
                if mask & bit != 0 {
                    v.push(part(x0, y0, x0 + 0.5, y0 + 0.5));
                }
            }
            v
        }
        _ => return false,
    };
    for rect in rects {
        painter.rect_filled(rect, 0.0, color);
    }
    true
}

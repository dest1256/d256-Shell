//! What the user does with the content of the screen (Stage 5 c): selection, scrolling through the history, search, links.
//! Coordinates here are viewport cells: `row` 0 is the top visible line, whatever the scroll position is.

use crate::screen::Screen;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;

/// Kind of selection (what a drag, a double and a triple click make).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectKind {
    /// Characters from the press to the current point.
    Simple,
    /// Whole words (double click).
    Word,
    /// Whole lines (triple click).
    Line,
    /// A rectangle of cells (Alt + drag, like xterm.js).
    Block,
}

/// A found piece of text: absolute grid line (negative = history), first column and length in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Grid line: 0 is the first line of the screen, -1 the last line of the history.
    pub line: i32,
    /// First column.
    pub col: usize,
    /// Length in cells.
    pub len: usize,
}

/// A link found in the output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Where it is (viewport row, first column, length in cells).
    pub row: usize,
    /// First column.
    pub col: usize,
    /// Length in cells.
    pub len: usize,
    /// The address.
    pub url: String,
}

/// Search results are limited, so that a huge history and a one-letter query stay cheap to draw.
pub const MAX_MATCHES: usize = 5000;

impl Screen {
    fn point(&self, col: usize, row: usize) -> Point {
        let off = self.term().grid().display_offset() as i32;
        Point::new(
            Line(row as i32 - off),
            Column(col.min(self.term().columns().saturating_sub(1))),
        )
    }

    /// Start a selection at the cell under the pointer; `right_half` = the pointer is in the right half of the cell.
    pub fn select_start(&mut self, col: usize, row: usize, right_half: bool, kind: SelectKind) {
        let ty = match kind {
            SelectKind::Simple => SelectionType::Simple,
            SelectKind::Word => SelectionType::Semantic,
            SelectKind::Line => SelectionType::Lines,
            SelectKind::Block => SelectionType::Block,
        };
        let side = if right_half { Side::Right } else { Side::Left };
        self.term().selection = Some(Selection::new(ty, self.point(col, row), side));
    }

    /// Extend the selection to the cell under the pointer.
    pub fn select_update(&mut self, col: usize, row: usize, right_half: bool) {
        let p = self.point(col, row);
        let side = if right_half { Side::Right } else { Side::Left };
        if let Some(s) = self.term().selection.as_mut() {
            s.update(p, side);
        }
    }

    /// Select the whole history and screen.
    pub fn select_all(&mut self) {
        let top = Line(-(self.term().history_size() as i32));
        let bottom = Line(self.term().screen_lines() as i32 - 1);
        let mut s = Selection::new(SelectionType::Simple, Point::new(top, Column(0)), Side::Left);
        s.update(
            Point::new(bottom, Column(self.term().columns().saturating_sub(1))),
            Side::Right,
        );
        self.term().selection = Some(s);
    }

    /// Drop the selection.
    pub fn select_clear(&mut self) {
        self.term().selection = None;
    }

    /// Is there a non-empty selection?
    pub fn has_selection(&self) -> bool {
        self.term().selection.as_ref().is_some_and(|s| !s.is_empty())
    }

    /// The selected text (lines joined with `\n`, trailing spaces of each line cut).
    pub fn selection_text(&self) -> Option<String> {
        if !self.has_selection() {
            return None;
        }
        self.term().selection_to_string().filter(|s| !s.is_empty())
    }

    /// How many lines the view is scrolled up from the bottom.
    pub fn display_offset(&self) -> usize {
        self.term().grid().display_offset()
    }

    /// Lines of history.
    pub fn history_size(&self) -> usize {
        self.term().history_size()
    }

    /// Scroll the view; positive = up into the history.
    pub fn scroll_lines(&mut self, lines: i32) {
        self.term().scroll_display(Scroll::Delta(lines));
    }

    /// Scroll by a page up.
    pub fn scroll_page_up(&mut self) {
        self.term().scroll_display(Scroll::PageUp);
    }

    /// Scroll by a page down.
    pub fn scroll_page_down(&mut self) {
        self.term().scroll_display(Scroll::PageDown);
    }

    /// Back to the live bottom.
    pub fn scroll_to_bottom(&mut self) {
        self.term().scroll_display(Scroll::Bottom);
    }

    /// Set the view so that `offset` lines are hidden below (0 = bottom).
    pub fn scroll_to_offset(&mut self, offset: usize) {
        let want = offset.min(self.history_size()) as i32;
        let now = self.display_offset() as i32;
        self.term().scroll_display(Scroll::Delta(want - now));
    }

    /// Scroll so that the grid line `line` is visible (roughly in the middle when it was outside).
    pub fn reveal(&mut self, line: i32) {
        let off = self.display_offset() as i32;
        let rows = self.term().screen_lines() as i32;
        let top = -off;
        if line >= top && line < top + rows {
            return;
        }
        let want = (rows / 2 - line).clamp(0, self.history_size() as i32);
        self.term().scroll_display(Scroll::Delta(want - off));
    }

    /// Chars of the grid line with the column and width (1 or 2 cells) of each; wide-char spacers are skipped.
    fn line_chars(&self, line: i32) -> Vec<(char, usize, usize)> {
        let term = self.term();
        let grid = term.grid();
        let mut v = Vec::with_capacity(grid.columns());
        for col in 0..grid.columns() {
            let cell = &grid[Point::new(Line(line), Column(col))];
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            v.push((cell.c, col, if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 }));
        }
        v
    }

    /// Matches of the folded pattern in one grid line, left to right, not overlapping.
    fn line_matches(&self, line: i32, pat: &[char], case: bool) -> Vec<Span> {
        let mut out = Vec::new();
        let chars = self.line_chars(line);
        if chars.len() < pat.len() {
            return out;
        }
        let folded: Vec<char> = chars.iter().map(|(c, _, _)| fold(*c, case)).collect();
        let mut i = 0;
        while i + pat.len() <= folded.len() {
            if folded[i..i + pat.len()] == *pat {
                let col = chars[i].1;
                let (end, w) = (chars[i + pat.len() - 1].1, chars[i + pat.len() - 1].2);
                out.push(Span {
                    line,
                    col,
                    len: end + w - col,
                });
                i += pat.len();
            } else {
                i += 1;
            }
        }
        out
    }

    /// All places of `needle` in the history and on the screen, oldest first (plain text; `case` = case sensitive).
    /// At most [`MAX_MATCHES`] are returned.
    pub fn find_all(&self, needle: &str, case: bool) -> Vec<Span> {
        let pat = fold_all(needle, case);
        let mut out = Vec::new();
        if pat.is_empty() {
            return out;
        }
        let first = -(self.term().history_size() as i32);
        let last = self.term().screen_lines() as i32 - 1;
        for line in first..=last {
            out.extend(self.line_matches(line, &pat, case));
            if out.len() >= MAX_MATCHES {
                out.truncate(MAX_MATCHES);
                break;
            }
        }
        out
    }

    /// The next (or previous) match of `needle` from the position `from` = (grid line, column), wrapping around the ends.
    /// Forward: the first match starting at or after `from`; backward: the last one starting before it.
    pub fn find_next(&self, needle: &str, case: bool, from: (i32, usize), forward: bool) -> Option<Span> {
        let pat = fold_all(needle, case);
        if pat.is_empty() {
            return None;
        }
        let first = -(self.term().history_size() as i32);
        let last = self.term().screen_lines() as i32 - 1;
        let from_line = from.0.clamp(first, last);
        let key = |s: &Span| (s.line, s.col);
        if forward {
            for line in from_line..=last {
                if let Some(m) = self.line_matches(line, &pat, case).into_iter().find(|m| key(m) >= from) {
                    return Some(m);
                }
            }
            (first..=from_line).find_map(|l| self.line_matches(l, &pat, case).into_iter().next())
        } else {
            for line in (first..=from_line).rev() {
                if let Some(m) = self
                    .line_matches(line, &pat, case)
                    .into_iter()
                    .rev()
                    .find(|m| key(m) < from)
                {
                    return Some(m);
                }
            }
            (from_line..=last)
                .rev()
                .find_map(|l| self.line_matches(l, &pat, case).into_iter().next_back())
        }
    }

    /// Select exactly this span (a found match).
    pub fn select_span(&mut self, s: Span) {
        let a = Point::new(Line(s.line), Column(s.col));
        let b = Point::new(Line(s.line), Column((s.col + s.len).saturating_sub(1)));
        let mut sel = Selection::new(SelectionType::Simple, a, Side::Left);
        sel.update(b, Side::Right);
        self.term().selection = Some(sel);
    }

    /// Start and end (inclusive) of the selection as (grid line, column).
    pub fn selection_bounds(&self) -> Option<((i32, usize), (i32, usize))> {
        let term = self.term();
        let r = term.selection.as_ref()?.to_range(&term)?;
        Some(((r.start.line.0, r.start.column.0), (r.end.line.0, r.end.column.0)))
    }

    /// Links (http, https) in visible row `row`.
    pub fn links_in_row(&self, row: usize) -> Vec<Link> {
        let off = self.display_offset() as i32;
        let chars = self.line_chars(row as i32 - off);
        let text: Vec<char> = chars.iter().map(|(c, _, _)| *c).collect();
        find_urls(&text)
            .into_iter()
            .map(|(a, b)| {
                let col = chars[a].1;
                Link {
                    row,
                    col,
                    len: chars[b - 1].1 + chars[b - 1].2 - col,
                    url: text[a..b].iter().collect(),
                }
            })
            .collect()
    }

    /// Links in the visible rows.
    pub fn links(&self) -> Vec<Link> {
        let rows = self.term().screen_lines(); // not inside the iterator: the guard would live until its end
        (0..rows).flat_map(|r| self.links_in_row(r)).collect()
    }

    /// The link under the cell (`col`, `row`) of the view.
    pub fn link_at(&self, col: usize, row: usize) -> Option<Link> {
        self.links_in_row(row)
            .into_iter()
            .find(|l| col >= l.col && col < l.col + l.len)
    }
}

fn fold(c: char, case: bool) -> char {
    if case { c } else { c.to_lowercase().next().unwrap_or(c) }
}

fn fold_all(s: &str, case: bool) -> Vec<char> {
    s.chars().map(|c| fold(c, case)).collect()
}

/// Characters that end an address (the pattern of the old version: the WebLinksAddon of xterm.js).
fn stops(c: char) -> bool {
    c.is_whitespace() || "\"'!*(){}|\\^<>`".contains(c)
}

/// Characters an address cannot end with.
fn not_last(c: char) -> bool {
    c.is_whitespace() || "\"':,.!?{}|\\^~[]`()<>".contains(c)
}

/// Positions `[start, end)` of the `http://` / `https://` addresses in `text`.
pub fn find_urls(text: &[char]) -> Vec<(usize, usize)> {
    let lower = |c: char| c.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let scheme = if rest.len() >= 7 && rest[..7].iter().map(|c| lower(*c)).eq("http://".chars()) {
            7
        } else if rest.len() >= 8 && rest[..8].iter().map(|c| lower(*c)).eq("https://".chars()) {
            8
        } else {
            i += 1;
            continue;
        };
        let mut end = i + scheme;
        while end < text.len() && !stops(text[end]) {
            end += 1;
        }
        while end > i + scheme && not_last(text[end - 1]) {
            end -= 1;
        }
        if end > i + scheme {
            out.push((i, end));
            i = end;
        } else {
            i += scheme;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::{Proxy, Shared, Size};
    use alacritty_terminal::vte::ansi::CursorShape;

    fn screen(cols: usize, rows: usize) -> Screen {
        let proxy = Proxy::new(Shared::new(|| {}), |_| {});
        Screen::new(Size { cols, rows }, 1000, CursorShape::Beam, proxy)
    }

    fn urls(s: &str) -> Vec<String> {
        let c: Vec<char> = s.chars().collect();
        find_urls(&c)
            .into_iter()
            .map(|(a, b)| c[a..b].iter().collect())
            .collect()
    }

    #[test]
    fn urls_like_the_old_web_links_addon() {
        assert_eq!(
            urls("see https://example.com/a?b=1&c=2, ok"),
            ["https://example.com/a?b=1&c=2"]
        );
        assert_eq!(urls("(http://x.org/p)."), ["http://x.org/p"]);
        assert_eq!(urls("a http://a.b b https://c.d."), ["http://a.b", "https://c.d"]);
        assert_eq!(urls("http:// nothing"), Vec::<String>::new());
        assert_eq!(urls("HTTPS://EXAMPLE.COM/Path"), ["HTTPS://EXAMPLE.COM/Path"]);
        assert_eq!(urls("ftp://x.y"), Vec::<String>::new());
    }

    #[test]
    fn selection_copy_word_line_and_all() {
        let mut s = screen(30, 5);
        s.feed(b"hello world foo\r\nsecond line\r\n");
        s.select_start(6, 0, false, SelectKind::Simple);
        s.select_update(10, 0, true);
        assert_eq!(s.selection_text().as_deref(), Some("world"));
        s.select_start(7, 0, false, SelectKind::Word);
        assert_eq!(s.selection_text().as_deref(), Some("world"));
        s.select_start(3, 1, false, SelectKind::Line);
        assert_eq!(s.selection_text().as_deref(), Some("second line\n"));
        s.select_all();
        assert!(
            s.selection_text()
                .unwrap_or_default()
                .starts_with("hello world foo\nsecond line")
        );
        s.select_clear();
        assert!(s.selection_text().is_none());
    }

    #[test]
    fn block_selection_takes_a_rectangle() {
        let mut s = screen(30, 5);
        s.feed(b"abcdef\r\nghijkl\r\nmnopqr\r\n");
        s.select_start(1, 0, false, SelectKind::Block);
        s.select_update(3, 2, true);
        assert_eq!(s.selection_text().as_deref(), Some("bcd\nhij\nnop"));
    }

    #[test]
    fn selection_of_cyrillic_and_wide_chars() {
        let mut s = screen(30, 3);
        s.feed("Привет мир 😀 ok".as_bytes());
        s.select_start(0, 0, false, SelectKind::Simple);
        s.select_update(5, 0, true);
        assert_eq!(s.selection_text().as_deref(), Some("Привет"));
        s.select_start(11, 0, false, SelectKind::Simple);
        s.select_update(12, 0, true);
        assert_eq!(s.selection_text().as_deref(), Some("😀"));
    }

    #[test]
    fn scrollback_and_scrolling() {
        let mut s = screen(20, 4);
        for i in 0..50 {
            s.feed(format!("line {i}\r\n").as_bytes());
        }
        assert!(s.history_size() >= 40);
        assert_eq!(s.display_offset(), 0);
        s.scroll_lines(10);
        assert_eq!(s.display_offset(), 10);
        s.scroll_page_up();
        assert_eq!(s.display_offset(), 14); // a page = the screen height
        s.scroll_page_down();
        s.scroll_to_bottom();
        assert_eq!(s.display_offset(), 0);
        s.scroll_to_offset(7);
        assert_eq!(s.display_offset(), 7);
        s.scroll_lines(10_000);
        assert_eq!(s.display_offset(), s.history_size());
    }

    #[test]
    fn search_finds_in_history_and_reveals() {
        let mut s = screen(30, 4);
        for i in 0..50 {
            s.feed(format!("Line {i} Привет\r\n").as_bytes());
        }
        let m = s.find_all("line 7 ", false);
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].col, m[0].len), (0, 7));
        assert!(m[0].line < 0, "the match is in the history");
        assert_eq!(s.find_all("line 7 ", true).len(), 0);
        assert_eq!(s.find_all("привет", false).len(), 50);
        s.reveal(m[0].line);
        let off = s.display_offset() as i32;
        assert!(m[0].line >= -off && m[0].line < -off + 4);
        assert!(s.find_all("", false).is_empty());
    }

    #[test]
    fn find_next_and_previous_wrap_and_select() {
        let mut s = screen(30, 4);
        for i in 0..20 {
            s.feed(format!("row {i} abc abc\r\n").as_bytes());
        }
        let first = s.find_next("abc", false, (-100, 0), true).expect("first");
        assert_eq!((first.col, first.len), (6, 3));
        let second = s
            .find_next("abc", false, (first.line, first.col + first.len), true)
            .expect("second");
        assert_eq!((second.line, second.col), (first.line, 10));
        let third = s
            .find_next("abc", false, (second.line, second.col + 3), true)
            .expect("third");
        assert_eq!(third.line, first.line + 1);
        let back = s.find_next("abc", false, (third.line, third.col), false).expect("back");
        assert_eq!((back.line, back.col), (second.line, second.col));
        // wraps around at both ends
        let wrap = s.find_next("abc", false, (10, 0), true).expect("wrap");
        assert!(wrap.line < 10);
        let wrap_back = s.find_next("abc", false, (first.line, 0), false).expect("wrap back");
        assert!(wrap_back.line > first.line);
        assert!(s.find_next("nothing", false, (0, 0), true).is_none());
        s.select_span(second);
        assert_eq!(s.selection_text().as_deref(), Some("abc"));
        assert_eq!(s.selection_bounds(), Some(((second.line, 10), (second.line, 12))));
    }

    #[test]
    fn links_are_found_with_columns() {
        let mut s = screen(60, 3);
        s.feed("Привет http://a.example/x, and https://b.example.\r\n".as_bytes());
        let l = s.links();
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].row, l[0].col, l[0].url.as_str()), (0, 7, "http://a.example/x"));
        assert_eq!(l[0].len, 18);
        assert_eq!(l[1].url, "https://b.example");
    }
}

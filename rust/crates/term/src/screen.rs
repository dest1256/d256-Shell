//! The screen: an `alacritty_terminal` grid with its escape sequence parser, plus what the terminal reports back.

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags as CellFlags;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{Color, CursorShape, CursorStyle, NamedColor, Processor};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Size of the grid in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    /// Columns.
    pub cols: usize,
    /// Visible lines.
    pub rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// State shared between the parser (SSH reader task) and the window.
pub struct Shared {
    /// Window title set by the program (OSC 0/2).
    pub title: Mutex<Option<String>>,
    /// The bell rang since the window last looked.
    pub bell: AtomicBool,
    /// New content is available.
    pub dirty: AtomicBool,
    /// How many times the emulator reported new output on its own (a local process is parsed by its own thread).
    pub wakeups: AtomicU64,
    /// A local process ended: `Some(exit code)` (the code is `None` when it was killed by a signal).
    pub exit: Mutex<Option<Option<i32>>>,
    /// Things that must live as long as the local process (generated config, askpass bridge); released when it ends.
    pub keep: Mutex<Vec<Box<dyn std::any::Any + Send>>>,
    /// A repaint was requested and the window has not started that frame yet (so no second request is made).
    pending: AtomicBool,
    repaint: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    /// `repaint` is called (from the reader task) when the screen changed; it must be cheap (`Context::request_repaint`).
    pub fn new(repaint: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            title: Mutex::new(None),
            bell: AtomicBool::new(false),
            dirty: AtomicBool::new(false),
            wakeups: AtomicU64::new(0),
            exit: Mutex::new(None),
            keep: Mutex::new(Vec::new()),
            pending: AtomicBool::new(false),
            repaint: Box::new(repaint),
        })
    }
}

impl Shared {
    /// Ask the window to redraw.
    /// At most one request per frame: until [`Shared::frame_started`] the further calls only mark the content dirty.
    pub fn request_repaint(&self) {
        self.dirty.store(true, Ordering::Relaxed);
        if !self.pending.swap(true, Ordering::AcqRel) {
            (self.repaint)();
        }
    }

    /// A local process ended (the first report wins: `ChildExit` carries the code, `Exit` follows it).
    fn process_ended(&self, code: Option<i32>) {
        {
            let mut e = self.exit.lock().unwrap_or_else(|e| e.into_inner());
            if e.is_none() {
                *e = Some(code);
            }
        }
        // what it needed (generated config, askpass socket) is not needed any more
        let keep = std::mem::take(&mut *self.keep.lock().unwrap_or_else(|e| e.into_inner()));
        drop(keep);
        self.request_repaint();
    }

    /// The window starts drawing: the next change asks for a new frame again.
    pub fn frame_started(&self) {
        self.pending.store(false, Ordering::Release);
    }
}

/// Receives the events of the emulator: answers that must go back to the server, title, bell, redraw requests.
#[derive(Clone)]
pub struct Proxy {
    shared: Arc<Shared>,
    /// Bytes to send to the server (answers to terminal queries).
    reply: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
}

impl Proxy {
    /// The shared state (title, bell, repaint throttle).
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// `reply` sends bytes to the PTY.
    pub fn new(shared: Arc<Shared>, reply: impl Fn(Vec<u8>) + Send + Sync + 'static) -> Self {
        Self {
            shared,
            reply: Arc::new(reply),
        }
    }
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(s) => (self.reply)(s.into_bytes()),
            Event::Title(t) => *self.shared.title.lock().unwrap_or_else(|e| e.into_inner()) = Some(t),
            Event::ResetTitle => *self.shared.title.lock().unwrap_or_else(|e| e.into_inner()) = None,
            Event::Bell => self.shared.bell.store(true, Ordering::Relaxed),
            Event::Wakeup => {
                self.shared.wakeups.fetch_add(1, Ordering::Relaxed);
                self.shared.request_repaint();
            }
            Event::ChildExit(status) => self.shared.process_ended(status.code()),
            // sent when the loop of a process ends (also when the exit status could not be read)
            Event::Exit => self.shared.process_ended(None),
            _ => {}
        }
    }
}

/// Grid + parser.
pub struct Screen {
    /// The emulator (grid, scrollback, modes, cursor). Shared with the PTY reader of a local `ssh` process, which parses
    /// its output into it by itself (the output of an SSH channel is fed by [`Screen::feed`]).
    term: Arc<FairMutex<Term<Proxy>>>,
    parser: Processor,
    shared: Arc<Shared>,
    generation: u64,
}

impl Screen {
    /// A blank screen of `size` with `scrollback` lines of history.
    pub fn new(size: Size, scrollback: usize, cursor: CursorShape, proxy: Proxy) -> Self {
        let config = Config {
            scrolling_history: scrollback,
            // double click selects a word: the separators of xterm.js (the old version)
            semantic_escape_chars: " ()[]{}',\"`".into(),
            default_cursor_style: CursorStyle {
                shape: cursor,
                blinking: true,
            },
            ..Config::default()
        };
        let shared = proxy.shared().clone();
        Self {
            term: Arc::new(FairMutex::new(Term::new(config, &size, proxy))),
            parser: Processor::default(),
            shared,
            generation: 0,
        }
    }

    /// Lock the emulator (the PTY reader of a local process waits at most one chunk of its output).
    pub fn term(&self) -> impl std::ops::DerefMut<Target = Term<Proxy>> + '_ {
        self.term.lock()
    }

    /// The emulator itself, for a PTY reader that has to parse into it.
    pub fn term_arc(&self) -> Arc<FairMutex<Term<Proxy>>> {
        self.term.clone()
    }

    /// The window starts drawing this screen (see [`Shared::frame_started`]).
    pub fn frame_started(&self) {
        self.shared.frame_started();
    }

    /// Feed output of the server.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.generation = self.generation.wrapping_add(1);
        self.parser.advance(&mut *self.term.lock(), bytes);
    }

    /// Changes with every output chunk and resize (to refresh what was computed from the content, e.g. search results).
    pub fn generation(&self) -> u64 {
        self.generation
            .wrapping_add(self.shared.wakeups.load(Ordering::Relaxed))
    }

    /// Change the size of the grid.
    pub fn resize(&mut self, size: Size) {
        self.generation = self.generation.wrapping_add(1);
        self.term.lock().resize(size);
    }

    /// Current size.
    pub fn size(&self) -> Size {
        let term = self.term();
        Size {
            cols: term.columns(),
            rows: term.screen_lines(),
        }
    }

    /// Text of visible line `row` (0 = top), trailing spaces cut. For tests and for search later.
    pub fn line_text(&self, row: usize) -> String {
        use alacritty_terminal::index::{Column, Line, Point};
        let term = self.term();
        let grid = term.grid();
        let mut s = String::new();
        for col in 0..grid.columns() {
            let c = &grid[Point::new(Line(row as i32), Column(col))];
            if !c
                .flags
                .contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER)
            {
                s.push(c.c);
            }
        }
        s.trim_end().to_owned()
    }

    /// Text of the line the cursor is on (trailing spaces cut): where a prompt that waits for an answer is.
    pub fn cursor_line_text(&self) -> String {
        let row = self.term().grid().cursor.point.line.0.max(0) as usize;
        self.line_text(row)
    }

    /// Scrollback and screen of the MAIN buffer as escape sequences (colours and attributes kept) to pre-fill a copy of
    /// this terminal. Lines that were wrapped by the terminal stay joined, so the copy wraps them at its own width.
    ///
    /// While a full-screen program runs on the alternate screen (vim, htop ...), the main buffer is the one the shell
    /// drew before it, and that is what is returned (as the old version did). It is read under the same lock the output
    /// is parsed under, so it makes no difference how the output came (SSH channel or local `ssh` process) or where a
    /// `ESC [ ? 1049 h` was cut between two chunks: the emulator has already swapped the buffers. `alacritty_terminal`
    /// hides the inactive buffer, so it is reached by swapping the two for the time of reading ([`Term::swap_alt`]; the
    /// alternate screen is copied before and put back after, because the second swap clears it).
    pub fn snapshot_ansi(&self) -> Vec<u8> {
        use alacritty_terminal::term::TermMode;
        let mut term = self.term();
        if !term.mode().contains(TermMode::ALT_SCREEN) {
            return render_main(term.grid());
        }
        let alt = term.grid().clone();
        let selection = term.selection.take(); // `swap_alt` drops it; it belongs to the alternate screen
        term.swap_alt(); // the main buffer is the active grid now
        let out = render_main(term.grid());
        term.swap_alt(); // back on the alternate screen, whose cells this call has cleared ...
        *term.grid_mut() = alt; // ... and restored here (cursor and saved cursor are part of the grid)
        term.selection = selection;
        out
    }
}

/// The text of a grid (history + screen) with its colours, see [`Screen::snapshot_ansi`].
fn render_main(grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>) -> Vec<u8> {
    use alacritty_terminal::index::{Column, Line, Point};
    use alacritty_terminal::term::cell::{Cell, Flags};
    {
        let (cols, rows) = (grid.columns(), grid.screen_lines());
        let first = -((grid.total_lines() - rows) as i32);
        let cursor_row = grid.cursor.point.line.0;
        let blank =
            |c: &Cell| c.c == ' ' && c.bg == Color::Named(NamedColor::Background) && !c.flags.contains(Flags::INVERSE);
        // the last line with something on it (or the cursor line)
        let mut last = cursor_row.max(first - 1);
        for l in (first..rows as i32).rev() {
            if l <= last {
                break;
            }
            if (0..cols).any(|c| !blank(&grid[Point::new(Line(l), Column(c))])) {
                last = l;
                break;
            }
        }
        let mut out = String::new();
        let mut style = (
            Color::Named(NamedColor::Foreground),
            Color::Named(NamedColor::Background),
            Flags::empty(),
        );
        for l in first..=last {
            let row = &grid[Line(l)];
            let mut end = cols;
            while end > 0 && blank(&row[Column(end - 1)]) {
                end -= 1;
            }
            let wrapped = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
            if wrapped {
                end = cols;
            }
            for c in 0..end {
                let cell = &row[Column(c)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let want = (cell.fg, cell.bg, cell.flags & ATTRS);
                if want != style {
                    out.push_str(&sgr(&want));
                    style = want;
                }
                out.push(cell.c);
            }
            if !wrapped && l < last {
                out.push_str("\r\n");
            }
        }
        if style
            != (
                Color::Named(NamedColor::Foreground),
                Color::Named(NamedColor::Background),
                Flags::empty(),
            )
        {
            out.push_str("\x1b[0m");
        }
        out.into_bytes()
    }
}

impl Screen {
    /// All visible lines joined with newlines.
    pub fn screen_text(&self) -> String {
        let rows = self.term().screen_lines(); // not inside the iterator: the guard would live until its end
        (0..rows).map(|r| self.line_text(r)).collect::<Vec<_>>().join("\n")
    }
}

/// The attributes a snapshot keeps.
const ATTRS: CellFlags = CellFlags::INVERSE
    .union(CellFlags::BOLD)
    .union(CellFlags::ITALIC)
    .union(CellFlags::DIM)
    .union(CellFlags::HIDDEN)
    .union(CellFlags::STRIKEOUT)
    .union(CellFlags::ALL_UNDERLINES);

/// `ESC [ 0 ; … m` for a complete style (always starts from "reset", so runs need no history).
fn sgr(&(fg, bg, flags): &(Color, Color, CellFlags)) -> String {
    let mut p: Vec<String> = vec!["0".into()];
    for (f, name) in [
        (CellFlags::BOLD, "1"),
        (CellFlags::DIM, "2"),
        (CellFlags::ITALIC, "3"),
        (CellFlags::INVERSE, "7"),
        (CellFlags::HIDDEN, "8"),
        (CellFlags::STRIKEOUT, "9"),
    ] {
        if flags.contains(f) {
            p.push(name.into());
        }
    }
    if flags.intersects(CellFlags::ALL_UNDERLINES) {
        p.push("4".into());
    }
    let named = |c: NamedColor, base: u8| -> Option<String> {
        let n = c as usize;
        match n {
            0..=7 => Some((base + n as u8).to_string()),
            8..=15 => Some((base + 60 + (n as u8 - 8)).to_string()),
            259..=266 => Some((base + (n - 259) as u8).to_string()), // the dim variants
            _ => None,                                               // default / cursor colours
        }
    };
    for (c, fgbg) in [(fg, true), (bg, false)] {
        let base = if fgbg { 30 } else { 40 };
        match c {
            Color::Named(n) => p.extend(named(n, base)),
            Color::Indexed(i) => p.push(format!("{};5;{i}", base + 8)),
            Color::Spec(rgb) => p.push(format!("{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b)),
        }
    }
    format!("\x1b[{}m", p.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(cols: usize, rows: usize) -> (Screen, Arc<Mutex<Vec<u8>>>) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let s2 = sent.clone();
        let shared = Shared::new(|| {});
        let proxy = Proxy::new(shared, move |b| s2.lock().unwrap_or_else(|e| e.into_inner()).extend(b));
        (Screen::new(Size { cols, rows }, 100, CursorShape::Beam, proxy), sent)
    }

    #[test]
    fn text_colours_and_wrapping() {
        let (mut s, _) = screen(12, 3);
        s.feed(b"hello\r\n\x1b[31mred\x1b[0m");
        assert_eq!(s.line_text(0), "hello");
        assert_eq!(s.line_text(1), "red");
        s.feed("\r\nПривет мир!".as_bytes());
        assert_eq!(s.line_text(2), "Привет мир!");
    }

    #[test]
    fn queries_are_answered_to_the_server() {
        let (mut s, sent) = screen(80, 24);
        s.feed(b"\x1b[6n"); // cursor position report
        assert_eq!(&*sent.lock().unwrap_or_else(|e| e.into_inner()), b"\x1b[1;1R");
    }

    #[test]
    fn repaint_is_requested_once_per_frame() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c2 = calls.clone();
        let shared = Shared::new(move || {
            c2.fetch_add(1, Ordering::SeqCst);
        });
        for _ in 0..1000 {
            shared.request_repaint();
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        shared.frame_started();
        shared.request_repaint();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn resize_changes_the_grid() {
        let (mut s, _) = screen(80, 24);
        s.resize(Size { cols: 100, rows: 30 });
        assert_eq!(s.size(), Size { cols: 100, rows: 30 });
    }

    #[test]
    fn a_snapshot_replays_text_colours_and_wrapping_at_another_width() {
        let (mut a, _) = screen(10, 3);
        a.feed(b"one\r\n\x1b[1;31mred bold\x1b[0m\r\nabcdefghijklmnopqrstu\r\n\x1b[38;2;1;2;3mtrue\x1b[48;5;9mx\x1b[0m\r\nlast");
        let snap = a.snapshot_ansi();
        let text = String::from_utf8_lossy(&snap).into_owned();
        assert!(text.contains("\x1b[0;1;31m"), "{text:?}");
        assert!(text.contains("38;2;1;2;3") && text.contains("48;5;9"), "{text:?}");
        assert!(text.ends_with("\x1b[0m") || text.ends_with("last"), "{text:?}");
        // the long line was wrapped by the terminal: it is one line again, and wraps at the new width
        let (mut b, _) = screen(24, 8);
        b.feed(&snap);
        assert_eq!(b.line_text(0), "one");
        assert_eq!(b.line_text(1), "red bold");
        assert_eq!(b.line_text(2), "abcdefghijklmnopqrstu");
        assert_eq!(b.line_text(3), "truex");
        assert_eq!(b.line_text(4), "last");
    }

    #[test]
    fn a_snapshot_of_an_empty_screen_is_nothing() {
        let (a, _) = screen(10, 3);
        assert_eq!(a.snapshot_ansi(), b"");
    }

    fn alt_text(a: &Screen) -> Vec<String> {
        (0..3).map(|r| a.line_text(r)).collect()
    }

    #[test]
    fn on_the_alternate_screen_the_snapshot_is_the_main_buffer_and_the_program_is_untouched() {
        let (mut a, _) = screen(10, 3);
        a.feed(b"\x1b[32mgreen\x1b[0m\r\nprompt$ \x1b[?1049h\x1b[2J\x1b[Hfull screen\x1b[3;1Hbottom");
        assert!(a.term().mode().contains(alacritty_terminal::term::TermMode::ALT_SCREEN));
        let snap = String::from_utf8(a.snapshot_ansi()).unwrap();
        assert!(
            snap.contains("green") && snap.contains("\x1b[0;32m") && snap.ends_with("prompt$"),
            "{snap:?}"
        );
        assert!(!snap.contains("full screen") && !snap.contains("bottom"), "{snap:?}");
        // the program still has its screen, cursor and mode, and the snapshot can be taken again
        assert_eq!(alt_text(&a), ["full scree", "n", "bottom"].map(String::from));
        assert!(a.term().mode().contains(alacritty_terminal::term::TermMode::ALT_SCREEN));
        assert_eq!(a.snapshot_ansi(), snap.as_bytes());
        a.feed(b"!");
        assert_eq!(a.line_text(2), "bottom!");
        // leaving the program brings the main buffer back as it was
        a.feed(b"\x1b[?1049l");
        assert_eq!(a.line_text(0), "green");
        assert_eq!(a.line_text(1), "prompt$");
    }

    #[test]
    fn a_sequence_cut_between_two_chunks_makes_no_difference() {
        for cut in 1..8 {
            let seq = b"\x1b[?1049h";
            let (mut a, _) = screen(10, 3);
            a.feed(b"main text\r\n");
            a.feed(&seq[..cut]);
            if cut < seq.len() {
                // still the main buffer
                assert_eq!(String::from_utf8(a.snapshot_ansi()).unwrap(), "main text\r\n");
            }
            a.feed(&seq[cut..]);
            a.feed(b"vim screen");
            assert_eq!(
                String::from_utf8(a.snapshot_ansi()).unwrap(),
                "main text\r\n",
                "cut at {cut}"
            );
            assert_eq!(a.line_text(1), "vim screen");
            // the same for leaving: cut ESC [ ? 1049 l
            let off = b"\x1b[?1049l";
            a.feed(&off[..cut]);
            a.feed(&off[cut..]);
            assert_eq!(a.line_text(0), "main text");
        }
    }

    #[test]
    fn a_snapshot_of_a_full_scrollback_is_quick() {
        let proxy = Proxy::new(Shared::new(|| {}), |_| {});
        let mut a = Screen::new(Size { cols: 120, rows: 40 }, 10_000, CursorShape::Beam, proxy);
        let mut big = Vec::new();
        for i in 0..9_000 {
            big.extend_from_slice(format!("\x1b[3{}mline {i} ", i % 8).as_bytes());
            big.extend_from_slice("x".repeat(90).as_bytes());
            big.extend_from_slice(b"\x1b[0m\r\n");
        }
        a.feed(&big);
        let t0 = std::time::Instant::now();
        let snap = a.snapshot_ansi();
        let took = t0.elapsed();
        eprintln!(
            "snapshot of {} bytes (full 10 000-line scrollback) took {took:?}",
            snap.len()
        );
        assert!(took < std::time::Duration::from_millis(500), "{took:?}");
    }

    #[test]
    fn a_selection_on_the_alternate_screen_survives_the_snapshot() {
        use alacritty_terminal::index::{Column, Line, Point, Side};
        use alacritty_terminal::selection::{Selection, SelectionType};
        let (mut a, _) = screen(12, 3);
        a.feed(b"main\r\n\x1b[?1049h\x1b[2J\x1b[Halt screen text");
        {
            let mut term = a.term();
            let mut sel = Selection::new(SelectionType::Simple, Point::new(Line(0), Column(4)), Side::Left);
            sel.update(Point::new(Line(0), Column(9)), Side::Right);
            term.selection = Some(sel);
        }
        let before = a.term().selection_to_string();
        assert_eq!(before.as_deref(), Some("screen"));
        let snap = a.snapshot_ansi();
        assert!(String::from_utf8_lossy(&snap).starts_with("main"));
        assert_eq!(a.term().selection_to_string(), before, "the selection is still there");
        assert!(a.term().mode().contains(alacritty_terminal::term::TermMode::ALT_SCREEN));
    }
}

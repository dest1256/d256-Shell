//! The screen: an `alacritty_terminal` grid with its escape sequence parser, plus what the terminal reports back.

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Processor};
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

    /// All visible lines joined with newlines.
    pub fn screen_text(&self) -> String {
        let rows = self.term().screen_lines(); // not inside the iterator: the guard would live until its end
        (0..rows).map(|r| self.line_text(r)).collect::<Vec<_>>().join("\n")
    }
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
}

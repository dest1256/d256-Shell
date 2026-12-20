//! Terminal of d256 Shell (Stage 5): an `alacritty_terminal` screen fed by the PTY channel of an SSH connection (russh).
//! No drawing here: the egui widget is in the app crate. Every terminal has its own SSH connection (decision of Stage 1).

mod input;
mod nav;
mod screen;
mod session;

pub use input::{Mods, MouseAction, MouseModes, TermKey, encode_chord, encode_key, encode_mouse};
pub use nav::{Link, MAX_MATCHES, SelectKind, Span, find_urls};
pub use screen::{Proxy, Screen, Shared, Size};
pub use session::{ExpectSource, ProcessSpec, SessionState, TermOptions, TermSession};

pub use alacritty_terminal as alacritty;

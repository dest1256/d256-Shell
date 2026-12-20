//! Design tokens of d256 Shell taken from the old CSS (see rust/DESIGN.md): colours of the 15 program themes and the
//! 28 terminal schemes, derived variables, sizes, fonts, SVG icons and the egui style built from them.

mod data;
pub mod fonts;
pub mod icons;
pub mod motion;
pub mod sizes;
mod style;
mod tokens;

pub use data::{APP_THEMES, ICON_PATHS, PICKER_ICONS, SCHEMES};
pub use style::apply;
pub use tokens::{AppTheme, Scheme, ThemeChoice, Tokens, mix, scheme_by_id, theme_by_id};

use egui::Color32;

/// A program theme: `[bg, chrome, chrome2, side, fg, muted, accent, accent-fg]` (ui/src/themes.ts).
#[derive(Clone, Copy, Debug)]
pub struct AppTheme {
    /// Settings id (`app_theme`).
    pub id: &'static str,
    /// English display name (the translation key).
    pub name: &'static str,
    /// Dark or light.
    pub dark: bool,
    /// The eight base colours.
    pub c: [Color32; 8],
}

/// A terminal colour scheme (Windows Terminal values, ui/src/schemes.ts).
#[derive(Clone, Copy, Debug)]
pub struct Scheme {
    /// Settings id (`scheme`).
    pub id: &'static str,
    /// Display name.
    pub name: &'static str,
    /// Background.
    pub bg: Color32,
    /// Foreground.
    pub fg: Color32,
    /// Cursor colour.
    pub cursor: Color32,
    /// Selection background (translucent).
    pub selection: Color32,
    /// ANSI colours 0-7 (black..white) and 8-15 (bright).
    pub ansi: [Color32; 16],
}

/// Which theme is in effect (the same inputs as `effectiveTheme` of the old UI).
#[derive(Clone, Copy, Debug)]
pub struct ThemeChoice<'a> {
    /// `app_theme` setting.
    pub app_theme: &'a str,
    /// `app_theme_auto`: light by day, dark by night.
    pub auto: bool,
    /// `app_theme_match`: take the colours from the terminal scheme.
    pub match_scheme: bool,
    /// `scheme` setting.
    pub scheme: &'a str,
    /// The system uses the light mode.
    pub system_light: bool,
}

impl Default for ThemeChoice<'_> {
    fn default() -> Self {
        Self {
            app_theme: "dark",
            auto: false,
            match_scheme: false,
            scheme: "campbell",
            system_light: false,
        }
    }
}

/// All CSS variables of a theme as colours (`themeVars` of the old UI plus the fixed button / field shades).
#[derive(Clone, Copy, Debug)]
pub struct Tokens {
    /// Dark theme?
    pub dark: bool,
    /// `--term-bg`: page background.
    pub term_bg: Color32,
    /// `--chrome`: title bar, tab strip, rail, status bar.
    pub chrome: Color32,
    /// `--chrome-2`: raised surfaces, buttons, cards, fields.
    pub chrome_2: Color32,
    /// `--side`: side panel.
    pub side: Color32,
    /// `--fg`.
    pub fg: Color32,
    /// `--muted`.
    pub muted: Color32,
    /// `--faint`.
    pub faint: Color32,
    /// `--accent`.
    pub accent: Color32,
    /// `--accent-fg`.
    pub accent_fg: Color32,
    /// `--accent-soft`.
    pub accent_soft: Color32,
    /// `--accent-mid`.
    pub accent_mid: Color32,
    /// `--line`.
    pub line: Color32,
    /// `--hover`.
    pub hover: Color32,
    /// `--press`.
    pub press: Color32,
    /// `--danger` (text).
    pub danger: Color32,
    /// `--danger-bg` (button).
    pub danger_bg: Color32,
    /// `--ok`.
    pub ok: Color32,
    /// `--warn`.
    pub warn: Color32,
    /// Button hover fill (`#343434` in the CSS).
    pub button_hover: Color32,
    /// Button pressed fill (`#262626`).
    pub button_active: Color32,
    /// Field hover fill (`#313131`).
    pub field_hover: Color32,
    /// Focused field fill (`#1f1f1f`).
    pub field_focus: Color32,
    /// Bottom border of a field (`rgba(255,255,255,.35)`).
    pub field_underline: Color32,
    /// Text colour in the paste-edit window.
    pub paste_fg: Color32,
}

/// Linear per-channel mix `a*(1-k) + b*k`, rounded like `Math.round` (`mix` of the old themes.ts).
pub fn mix(a: Color32, b: Color32, k: f64) -> Color32 {
    // f64 like JavaScript numbers, so that the rounding of .5 cases is the same
    let m = |x: u8, y: u8| (f64::from(x) * (1.0 - k) + f64::from(y) * k).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn lum(c: Color32) -> f32 {
    (0.2126 * f32::from(c.r()) + 0.7152 * f32::from(c.g()) + 0.0722 * f32::from(c.b())) / 255.0
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a * 255.0).round() as u8)
}

/// Program theme by settings id.
pub fn theme_by_id(id: &str) -> Option<&'static AppTheme> {
    crate::APP_THEMES.iter().find(|t| t.id == id)
}

/// Terminal scheme by settings id (the first one when unknown, like `schemeById`).
pub fn scheme_by_id(id: &str) -> &'static Scheme {
    crate::SCHEMES.iter().find(|s| s.id == id).unwrap_or(&crate::SCHEMES[0])
}

impl Tokens {
    /// Variables from the eight base colours (`themeVars`).
    pub fn from_base(c: [Color32; 8], dark: bool) -> Self {
        let [bg, chrome, chrome2, side, fg, muted, accent, accent_fg] = c;
        let (ar, ag, ab) = (accent.r(), accent.g(), accent.b());
        let pick = |d: Color32, l: Color32| if dark { d } else { l };
        Self {
            dark,
            term_bg: bg,
            chrome,
            chrome_2: chrome2,
            side,
            fg,
            muted,
            faint: mix(fg, bg, 0.55),
            accent,
            accent_fg,
            accent_soft: rgba(ar, ag, ab, if dark { 0.16 } else { 0.12 }),
            accent_mid: rgba(ar, ag, ab, if dark { 0.28 } else { 0.2 }),
            line: pick(rgba(255, 255, 255, 0.09), rgba(0, 0, 0, 0.13)),
            hover: pick(rgba(255, 255, 255, 0.07), rgba(0, 0, 0, 0.06)),
            press: pick(rgba(255, 255, 255, 0.04), rgba(0, 0, 0, 0.1)),
            danger: pick(Color32::from_rgb(0xff, 0x99, 0xa4), Color32::from_rgb(0xc4, 0x2b, 0x1c)),
            danger_bg: Color32::from_rgb(0xc4, 0x2b, 0x1c),
            ok: pick(Color32::from_rgb(0x6c, 0xcb, 0x5f), Color32::from_rgb(0x1a, 0x7f, 0x37)),
            warn: pick(Color32::from_rgb(0xfc, 0xe1, 0x00), Color32::from_rgb(0x9a, 0x67, 0x00)),
            // dark: exactly the fixed shades of the old CSS. Light: derived from the theme (the old CSS used the same dark
            // shades there, so a focused field turned near-black on a white page - fixed on purpose, see FEATURES.md)
            button_hover: pick(Color32::from_rgb(0x34, 0x34, 0x34), mix(chrome2, fg, 0.08)),
            button_active: pick(Color32::from_rgb(0x26, 0x26, 0x26), mix(chrome2, fg, 0.14)),
            field_hover: pick(Color32::from_rgb(0x31, 0x31, 0x31), mix(chrome2, fg, 0.05)),
            field_focus: pick(Color32::from_rgb(0x1f, 0x1f, 0x1f), bg),
            field_underline: pick(rgba(255, 255, 255, 0.35), rgba(0, 0, 0, 0.45)),
            // text typed in the paste-edit window (the old CSS forced #e6e6e6 on every theme: unreadable on light)
            paste_fg: pick(Color32::from_rgb(0xe6, 0xe6, 0xe6), fg),
        }
    }

    /// The theme in effect (`effectiveTheme`).
    pub fn effective(choice: &ThemeChoice<'_>) -> Self {
        if choice.match_scheme {
            let s = scheme_by_id(choice.scheme);
            let (bg, fg) = (s.bg, s.fg);
            let dark = lum(bg) < 0.5;
            let blue = s.ansi[4];
            return Self::from_base(
                [
                    bg,
                    mix(bg, fg, 0.09),
                    mix(bg, fg, 0.16),
                    mix(bg, fg, 0.04),
                    fg,
                    mix(fg, bg, 0.4),
                    blue,
                    bg,
                ],
                dark,
            );
        }
        let mut theme = theme_by_id(choice.app_theme).unwrap_or(&crate::APP_THEMES[0]);
        if choice.auto {
            theme = if choice.system_light {
                theme_by_id("light").unwrap_or(&crate::APP_THEMES[0])
            } else if theme.dark {
                theme
            } else {
                &crate::APP_THEMES[0]
            };
        }
        Self::from_base(theme.c, theme.dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_theme_has_no_dark_leftovers() {
        let t = Tokens::effective(&ThemeChoice {
            app_theme: "light",
            ..ThemeChoice::default()
        });
        assert!(!t.dark);
        assert_eq!(
            t.field_focus, t.term_bg,
            "a focused field is not near-black on a light page"
        );
        assert_eq!(t.paste_fg, t.fg, "paste text is readable on the light page");
        assert!(lum(t.button_hover) > 0.5 && lum(t.field_hover) > 0.5 && lum(t.button_active) > 0.5);
        let d = Tokens::effective(&ThemeChoice::default());
        assert_eq!(d.field_focus, Color32::from_rgb(0x1f, 0x1f, 0x1f));
        assert_eq!(d.paste_fg, Color32::from_rgb(0xe6, 0xe6, 0xe6));
    }

    #[test]
    fn dark_theme_matches_the_css_root() {
        let t = Tokens::effective(&ThemeChoice::default());
        assert_eq!(t.term_bg, Color32::from_rgb(0x0c, 0x0c, 0x0c));
        assert_eq!(t.chrome, Color32::from_rgb(0x20, 0x20, 0x20));
        assert_eq!(t.accent, Color32::from_rgb(0x60, 0xcd, 0xff));
        // --faint = mix(fg, bg, 0.55): in IEEE doubles 242*0.45 + 12*0.55 = 115.49999999999999, so JavaScript's Math.round gives 115 (0x73)
        assert_eq!(t.faint, Color32::from_rgb(0x73, 0x73, 0x73));
        assert_eq!(t.accent_soft, Color32::from_rgba_unmultiplied(0x60, 0xcd, 0xff, 41));
    }

    #[test]
    fn counts_match_the_old_ui() {
        assert_eq!(crate::APP_THEMES.len(), 15);
        assert_eq!(crate::SCHEMES.len(), 28);
        assert_eq!(crate::ICON_PATHS.len(), 50);
        assert_eq!(crate::PICKER_ICONS.len(), 20);
    }

    #[test]
    fn light_theme_uses_the_light_variables() {
        let t = Tokens::effective(&ThemeChoice {
            app_theme: "light",
            ..ThemeChoice::default()
        });
        assert!(!t.dark);
        assert_eq!(t.danger, Color32::from_rgb(0xc4, 0x2b, 0x1c));
        assert_eq!(t.line, Color32::from_rgba_unmultiplied(0, 0, 0, 33));
    }

    #[test]
    fn auto_follows_the_system() {
        let t = Tokens::effective(&ThemeChoice {
            auto: true,
            system_light: true,
            ..ThemeChoice::default()
        });
        assert!(!t.dark);
        let t = Tokens::effective(&ThemeChoice {
            app_theme: "light",
            auto: true,
            ..ThemeChoice::default()
        });
        assert!(t.dark, "a light theme on a dark system falls back to Windows Dark");
    }

    #[test]
    fn match_scheme_takes_the_scheme_colours() {
        let t = Tokens::effective(&ThemeChoice {
            match_scheme: true,
            scheme: "onehalflight",
            ..ThemeChoice::default()
        });
        assert!(!t.dark);
        assert_eq!(t.term_bg, Color32::from_rgb(0xfa, 0xfa, 0xfa));
        assert_eq!(t.accent, Color32::from_rgb(0x01, 0x84, 0xbc));
    }
}

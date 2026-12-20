//! Fonts: the system Segoe UI / Cascadia Mono when present (Windows), else the embedded Noto Sans / JetBrains Mono (SIL OFL 1.1,
//! see assets/fonts/*-LICENSE.txt), Noto Emoji as the emoji fallback. egui's default fonts (Ubuntu, Hack) are not compiled in.

use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

const NOTO_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");
const NOTO_BOLD: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Bold.ttf");
const MONO_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");
const MONO_BOLD: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.ttf");
const EMOJI: &[u8] = include_bytes!("../../../assets/fonts/NotoEmoji.ttf");

/// Family of bold UI text (`font-weight: 600`).
pub const BOLD: &str = "ui-bold";

/// Where a system font could live. Only fixed, well-known locations are tried; nothing is searched or executed.
fn system_font(candidates: &[&str]) -> Option<Vec<u8>> {
    let dirs: &[&str] = if cfg!(windows) { &["C:\\Windows\\Fonts"] } else { &[] };
    dirs.iter()
        .flat_map(|d| candidates.iter().map(move |f| std::path::Path::new(d).join(f)))
        .find_map(|p| std::fs::read(p).ok())
}

/// Font definitions with the interface and monospace families.
pub fn definitions(use_system: bool) -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    let add = |fonts: &mut FontDefinitions, name: &str, data: Vec<u8>| {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_owned(data)));
    };
    add(&mut fonts, "noto-regular", NOTO_REGULAR.to_vec());
    add(&mut fonts, "noto-bold", NOTO_BOLD.to_vec());
    add(&mut fonts, "jb-regular", MONO_REGULAR.to_vec());
    add(&mut fonts, "jb-bold", MONO_BOLD.to_vec());
    add(&mut fonts, "noto-emoji", EMOJI.to_vec());

    let mut prop: Vec<String> = Vec::new();
    let mut mono: Vec<String> = Vec::new();
    if use_system {
        if let Some(d) = system_font(&["SegoeUIVariable.ttf", "segoeui.ttf"]) {
            add(&mut fonts, "system-ui", d);
            prop.push("system-ui".into());
        }
        if let Some(d) = system_font(&["CascadiaMono.ttf", "consola.ttf"]) {
            add(&mut fonts, "system-mono", d);
            mono.push("system-mono".into());
        }
    }
    prop.push("noto-regular".into());
    mono.push("jb-regular".into());
    // monochrome Noto Emoji (OFL) is the last resort for emoji and symbols; egui's own Ubuntu/Hack fonts are not used
    prop.push("noto-emoji".into());
    mono.push("noto-emoji".into());
    fonts.families.insert(FontFamily::Proportional, prop);
    fonts.families.insert(FontFamily::Monospace, mono);
    fonts.families.insert(
        FontFamily::Name(BOLD.into()),
        vec!["noto-bold".into(), "noto-regular".into(), "noto-emoji".into()],
    );
    fonts.families.insert(
        FontFamily::Name("mono-bold".into()),
        vec!["jb-bold".into(), "jb-regular".into(), "noto-emoji".into()],
    );
    fonts
}

/// Install the fonts into the context.
pub fn install(ctx: &egui::Context, use_system: bool) {
    ctx.set_fonts(definitions(use_system));
}

/// Bold monospace family (terminal, editor).
pub fn mono_bold() -> FontFamily {
    FontFamily::Name("mono-bold".into())
}

/// Bold UI family for `RichText::family`.
pub fn bold() -> FontFamily {
    FontFamily::Name(BOLD.into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_fonts_are_present_and_first_choice_without_system_fonts() {
        let d = super::definitions(false);
        let prop = &d.families[&egui::FontFamily::Proportional];
        assert_eq!(prop[0], "noto-regular");
        assert_eq!(d.families[&egui::FontFamily::Monospace][0], "jb-regular");
        assert!(d.font_data.len() >= 5);
        assert_eq!(prop.last().map(String::as_str), Some("noto-emoji"));
    }
}

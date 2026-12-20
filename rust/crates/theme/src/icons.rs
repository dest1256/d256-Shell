//! SVG glyphs of the interface (ui/src/icons.ts: 24x24, stroke 1.8, round caps). They are rasterised with resvg (through
//! `egui_extras`) at the current scale, cached per (name, pixel size) and tinted when painted (decision 9 of Stage 1).

use crate::data::ICON_PATHS;
use egui::{ColorImage, Context, Id, SizeHint, TextureHandle, TextureOptions};
use egui_extras::image::load_svg_bytes_with_size;

/// Path data of a glyph.
pub fn path_data(name: &str) -> Option<&'static str> {
    ICON_PATHS.iter().find(|(n, _)| *n == name).map(|(_, d)| *d)
}

/// White glyph as an SVG document; the colour is applied when painting (`currentColor` of the old UI).
pub fn svg(name: &str) -> Option<String> {
    let d = path_data(name)?;
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"1.8\" \
         stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"{d}\"/></svg>"
    ))
}

/// Rasterise a glyph to `px` x `px` pixels.
pub fn rasterize(name: &str, px: u32) -> Option<ColorImage> {
    let doc = svg(name)?;
    let hint = SizeHint::Size {
        width: px,
        height: px,
        maintain_aspect_ratio: true,
    };
    load_svg_bytes_with_size(doc.as_bytes(), hint, &Default::default()).ok()
}

/// A glyph texture of `size` logical pixels at the context's current pixels-per-point (cached in the context memory).
pub fn texture(ctx: &Context, name: &str, size: f32) -> Option<TextureHandle> {
    let px = (size * ctx.pixels_per_point()).round().max(1.0) as u32;
    let id = Id::unique(("d256-icon", name, px));
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(t);
    }
    let img = rasterize(name, px)?;
    let t = ctx.load_texture(format!("icon:{name}:{px}"), img, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    Some(t)
}

/// Paint a glyph into `rect` with the given colour.
pub fn paint(ui: &egui::Ui, rect: egui::Rect, name: &str, color: egui::Color32) {
    if let Some(t) = texture(ui.ctx(), name, rect.width()) {
        ui.painter().image(
            t.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_glyph_rasterises() {
        for (name, _) in super::ICON_PATHS {
            let img = super::rasterize(name, 20).unwrap_or_else(|| panic!("glyph {name} did not rasterise"));
            assert!(img.pixels().iter().any(|p| p.a() > 0), "glyph {name} is empty");
        }
    }
}

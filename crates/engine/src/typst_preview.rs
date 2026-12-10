//! Typage: the live preview of a Typst annotation while its code is typed.

use std::sync::Arc;

use pdfcraft_render::{PageRenderer, RenderConfig, RenderRequest, RenderedPage};

use crate::guard;

/// The code compiled and drawn: what the Typst window shows under the editor.
pub struct TypstPreview {
    /// The drawing at the requested scale, on a transparent background (premultiplied RGBA).
    pub image: RenderedPage,
    /// Its size in points.
    pub size: (f64, f64),
    /// The same drawing as SVG, for Export as SVG.
    pub svg: String,
    /// The compiler's warnings (the drawing was made anyway).
    pub warnings: Vec<String>,
}

/// Compile `code` and draw it at `scale` pixels per point; wider than `max_width` points, its
/// lines wrap to that width. The error lists the compiler's messages, placed in the code (line
/// and column) when they can be. Slow code is the caller's to run off the UI thread.
pub fn typst_preview(code: &str, scale: f32, max_width: Option<f64>) -> Result<TypstPreview, String> {
    if !scale.is_finite() || scale <= 0.0 {
        return Err("preview scale must be finite and positive".into());
    }
    let compile = || pdfcraft_typst::fit_width(code, max_width).and_then(|width| pdfcraft_typst::compile_wrapped(code, width));
    let drawn = guard(compile).map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let config = RenderConfig { transparent: true, ..RenderConfig::default() };
    let pdf = Arc::new(drawn.pdf);
    let image = guard(|| PageRenderer::new(pdf, config).render(RenderRequest { page: 0, scale, ..Default::default() })).map_err(|e| e.to_string())?;
    if let Some(e) = &image.error {
        return Err(e.clone());
    }
    Ok(TypstPreview { image, size: drawn.size, svg: drawn.svg, warnings: drawn.warnings.iter().map(ToString::to_string).collect() })
}

/// Typage: the rectangle (user space) of a Typst annotation `size` big (its width and height as
/// it reads) whose top-left corner, as the page is shown, is `at`, on a page turned `rotation`
/// degrees clockwise. On a turned page the drawing is turned with it, so it reads upright.
pub fn typst_rect(rotation: i64, at: [f64; 2], size: (f64, f64)) -> [f64; 4] {
    let ([x, y], (w, h)) = (at, size);
    match rotation.rem_euclid(360) {
        90 => [x, y, x + h, y + w],
        180 => [x - w, y, x, y + h],
        270 => [x - h, y - w, x, y],
        _ => [x, y - h, x + w, y],
    }
}

/// Typage: [`typst_rect`] read back: the top-left corner as the page is shown, and the width
/// and height as the annotation reads.
pub fn typst_corner(rotation: i64, rect: [f64; 4]) -> ([f64; 2], (f64, f64)) {
    let [x0, y0, x1, y1] = [rect[0].min(rect[2]), rect[1].min(rect[3]), rect[0].max(rect[2]), rect[1].max(rect[3])];
    let (w, h) = (x1 - x0, y1 - y0);
    match rotation.rem_euclid(360) {
        90 => ([x0, y0], (h, w)),
        180 => ([x1, y0], (w, h)),
        270 => ([x1, y1], (h, w)),
        _ => ([x0, y1], (w, h)),
    }
}

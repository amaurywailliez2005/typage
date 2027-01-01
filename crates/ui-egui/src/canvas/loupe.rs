//! Typage: the magnifier. Holding the primary button still on a page, with the Select or the Hand
//! tool, enlarges what is under the pointer in a round glass that follows it until the button is
//! up. View ▸ Magnifier on long press turns it off.
//!
//! The press is then taken from the pages as Escape takes it: nothing is selected, moved or opened
//! by it. A press that moves first stays the tool's.

use egui::{Color32, Pos2, Rect, Stroke, pos2, vec2};

use super::cache::{scale_tag, tile_side};
use super::{DocView, PageEnv, PageXform, Tile, device_pixels};
use crate::QuickTool;
use crate::page_pointer::PagePointer;

/// How long the button is held before the glass opens, in seconds.
const HOLD: f64 = 0.35;
/// The glass's diameter, in points.
const SIZE: f32 = 300.0;
/// How much larger it shows the page.
const FACTOR: f32 = 2.4;
/// A press that moved this far is not a long press.
const SLIP: f32 = 6.0;
/// The glass is drawn as a polygon of this many sides.
const SIDES: usize = 72;

#[derive(Default)]
pub(crate) struct Loupe {
    /// Turned off in the View menu.
    pub off: bool,
    /// The press that may become a long one: where and when.
    press: Option<(Pos2, f64)>,
    /// Where the open glass is.
    pub(crate) at: Option<Pos2>,
}

/// Opens, moves or closes the glass from this frame's pointer.
pub(super) fn update(ui: &egui::Ui, view: &mut DocView, ptr: &PagePointer, env: &PageEnv<'_>) {
    if view.loupe.at.is_some() {
        view.loupe.at = ptr.pos.filter(|_| ptr.primary_down && env.unobstructed);
        return;
    }
    let now = ui.input(|i| i.time);
    if let Some(p) = ptr.pressed() {
        view.loupe.press = Some((p, now));
    }
    let may = !view.loupe.off
        && env.unobstructed
        && matches!(env.tool, QuickTool::Select | QuickTool::Hand)
        && !(env.preparing || env.editing_content || env.placing || view.touch.pressed || view.press_cancelled || view.presentation.is_some())
        && ptr.primary_down
        && ptr.modifiers.is_none();
    let Some((from, since)) = view.loupe.press.filter(|_| may) else {
        view.loupe.press = None;
        return;
    };
    let Some(at) = ptr.pos.filter(|p| p.distance(from) <= SLIP) else {
        view.loupe.press = None;
        return;
    };
    // A field keeps its press: a button or a list may be held down.
    if matches!(view.router.held(), Some((_, Some(crate::page_router::Owner::Field { .. }), _))) {
        view.loupe.press = None;
        return;
    }
    let left = HOLD - (now - since);
    if left > 0.0 {
        ui.ctx().request_repaint_after_secs(left as f32);
        return;
    }
    // Where the last frame drew the pages: this one hasn't laid them out yet.
    if !view.screen_xforms.iter().any(|(_, xf)| xf.rect.contains(at)) {
        return;
    }
    view.loupe.press = None;
    if view.selection_drag {
        view.clear_selection();
    }
    view.cancel_pointer_gestures();
    view.press_cancelled = true;
    view.loupe.at = Some(at);
}

/// Draws the open glass over the pages, and asks for the page's sharp pixels at its scale.
pub(super) fn show(ui: &egui::Ui, view: &DocView, env: &PageEnv<'_>, wanted: &mut Vec<(usize, f32, u64, Option<Tile>)>) {
    let Some(at) = view.loupe.at else { return };
    let painter = ui.painter();
    let r = SIZE / 2.0;
    painter.add(
        egui::epaint::Shadow { offset: [0, 4], blur: 18, spread: 0, color: env.t.page_shadow }
            .as_shape(Rect::from_center_size(at, vec2(SIZE, SIZE)), r),
    );
    painter.circle_filled(at, r, env.t.pasteboard);
    let glass: Vec<Pos2> = (0..SIDES)
        .map(|i| {
            let a = i as f32 / SIDES as f32 * std::f32::consts::TAU;
            at + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    for (page, xf) in &view.screen_xforms {
        let big = PageXform { rect: Rect::from_min_max(at + (xf.rect.min - at) * FACTOR, at + (xf.rect.max - at) * FACTOR), ..*xf };
        let paper = clipped(&glass, big.rect);
        if paper.len() < 3 {
            continue;
        }
        painter.add(egui::Shape::convex_polygon(paper.clone(), env.paper, Stroke::NONE));
        if let Some(p) = view.pages.get(page) {
            textured(painter, p.tex.id(), &paper, |q| {
                let (u, v) = big.screen_to_norm(q);
                pos2(u, v)
            });
        }
        // The page's sharp pixels where the glass looks, in tiles as a zoomed page is drawn.
        let max_side = ui.input(|i| i.max_texture_side) as u32;
        let scale = env.scale * FACTOR;
        let tag = scale_tag(scale);
        let (dw, dh) = (device_pixels(xf.pw, scale), device_pixels(xf.ph, scale));
        let side = tile_side(scale, dw.max(dh)).min(max_side).max(64);
        let seen = paper.iter().map(|q| big.screen_to_norm(*q));
        let (u0, v0, u1, v1) = seen.fold((1.0f32, 1.0f32, 0.0f32, 0.0f32), |s, (u, v)| (s.0.min(u), s.1.min(v), s.2.max(u), s.3.max(v)));
        let tiles = |lo: f32, hi: f32, px: u32| {
            let px = px.max(1);
            let at = |v: f32| ((v.clamp(0.0, 1.0) * px as f32) as u32).min(px - 1) / side;
            at(lo)..=at(hi)
        };
        for ty in tiles(v0, v1, dh) {
            for tx in tiles(u0, u1, dw) {
                let (x, y) = (tx * side, ty * side);
                let (w, h) = (side.min(dw.saturating_sub(x)), side.min(dh.saturating_sub(y)));
                if w == 0 || h == 0 {
                    continue;
                }
                wanted.push((*page, scale, tag, Some(Tile { x, y, w, h })));
                let Some(tex) = view.tiles.get(&(*page, tag, x, y)) else { continue };
                let (fw, fh) = (dw as f32, dh as f32);
                let (a, b) = (big.norm_to_screen(x as f32 / fw, y as f32 / fh), big.norm_to_screen((x + w) as f32 / fw, (y + h) as f32 / fh));
                textured(painter, tex.id(), &clipped(&paper, Rect::from_two_pos(a, b)), |q| {
                    let (u, v) = big.screen_to_norm(q);
                    pos2((u * fw - x as f32) / w as f32, (v * fh - y as f32) / h as f32)
                });
            }
        }
    }
    painter.circle_stroke(at, r, Stroke::new(2.0, env.t.accent));
}

/// A convex polygon filled with the texture `tex`, each corner at the place `uv` gives it.
fn textured(painter: &egui::Painter, tex: egui::TextureId, polygon: &[Pos2], uv: impl Fn(Pos2) -> Pos2) {
    let mut mesh = egui::Mesh::with_texture(tex);
    mesh.vertices.extend(polygon.iter().map(|p| egui::epaint::Vertex { pos: *p, uv: uv(*p), color: Color32::WHITE }));
    for i in 2..polygon.len() as u32 {
        mesh.add_triangle(0, i - 1, i);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The part of a convex polygon inside `r`.
fn clipped(polygon: &[Pos2], r: Rect) -> Vec<Pos2> {
    let mut out = polygon.to_vec();
    for (axis, limit, sign) in [(0, r.min.x, 1.0), (0, r.max.x, -1.0), (1, r.min.y, 1.0), (1, r.max.y, -1.0)] {
        let inside = |p: Pos2| (p[axis] - limit) * sign;
        let all = std::mem::take(&mut out);
        for (i, &b) in all.iter().enumerate() {
            let a = all[if i == 0 { all.len() - 1 } else { i - 1 }];
            let (da, db) = (inside(a), inside(b));
            if (da < 0.0) != (db < 0.0) {
                out.push(a + (b - a) * (da / (da - db)));
            }
            if db >= 0.0 {
                out.push(b);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_polygon_is_cut_to_a_rectangle() {
        let square = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(0.0, 10.0)];
        let cut = clipped(&square, Rect::from_min_max(pos2(5.0, -5.0), pos2(20.0, 4.0)));
        assert_eq!(Rect::from_points(&cut), Rect::from_min_max(pos2(5.0, 0.0), pos2(10.0, 4.0)));
        assert!(clipped(&square, Rect::from_min_max(pos2(11.0, 0.0), pos2(20.0, 4.0))).is_empty());
    }
}

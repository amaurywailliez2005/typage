//! Typage: alignment guides. While something is dragged on a page (text, a picture, a comment, a
//! Typst annotation), its edges and middle catch on those of what lies around it and on the page's
//! middle, and lines show what it is lined up with. Alt lets it go; Edit a PDF has the setting.
//!
//! The pointer the pages read is moved by the few points that line the drag up, so each tool draws
//! and applies its drag as it always does.

use std::sync::Arc;

use egui::{Color32, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use pdfcraft_engine::{Document, ObjectKind, ObjectTarget};
use pdfcraft_render::DocInfo;

use super::DocView;
use crate::page_pointer::PagePointer;

/// How near a line catches, in points on screen.
const REACH: f32 = 6.0;
/// A drag shorter than this may still be a click.
const START: f32 = 3.0;
/// A frame or background the page draws is lined up with only when it is at least this wide and
/// high on the page (points): a drawing's small strokes would catch everywhere.
const MIN_SHAPE: f64 = 24.0;
const GRID: Color32 = Color32::from_rgb(0x3B, 0x82, 0xD6);
const GUIDE: Color32 = Color32::from_rgb(0xE0, 0x2F, 0x8A);

type Places = Vec<(ObjectTarget, [f64; 4])>;

#[derive(Default)]
pub(crate) struct Magnet {
    /// Turned off in Edit a PDF's panel.
    pub off: bool,
    /// The step of the grid shown over the pages, in millimetres; `None` while it is hidden.
    pub grid_mm: Option<f32>,
    /// The guides of this frame's drag, on screen, and their page.
    lines: Option<(usize, Vec<[Pos2; 2]>)>,
    /// What lies on the page last asked about: its document generation, the page, the objects.
    cache: Option<(u64, usize, Arc<Places>)>,
}

impl Magnet {
    /// What lies on `page` that a drag can line up with, by its box in user space.
    fn places(&mut self, doc: &Document, page: usize) -> Arc<Places> {
        let generation = doc.edit_generation();
        if let Some((g, p, places)) = &self.cache
            && (*g, *p) == (generation, page)
        {
            return Arc::clone(places);
        }
        // A page whose objects can't be listed has no guides.
        let places: Places = doc
            .editable_objects(page)
            .unwrap_or_default()
            .into_iter()
            .filter(|o| match o.target.kind {
                ObjectKind::Shape => o.rect[2] - o.rect[0] >= MIN_SHAPE && o.rect[3] - o.rect[1] >= MIN_SHAPE,
                ObjectKind::Text => o.text.as_deref().is_none_or(|t| !t.trim().is_empty()),
                _ => true,
            })
            .map(|o| (o.target, o.rect))
            .collect();
        let places = Arc::new(places);
        self.cache = Some((generation, page, Arc::clone(&places)));
        places
    }
}

/// What a drag on the pages moves: its page, where the drag began, and either objects of the page
/// or a box on screen (the drawing of the open Typst editor).
struct Moving {
    page: usize,
    start: Pos2,
    objects: Vec<ObjectTarget>,
    drawing: Option<Rect>,
}

fn moving(view: &DocView, info: &DocInfo, ptr: &PagePointer) -> Option<Moving> {
    let one = |page, start, kind, index| Some(Moving { page, start, objects: vec![ObjectTarget { kind, index }], drawing: None });
    if let Some((page, start, objects)) = view.objects.moving() {
        return Some(Moving { page, start, objects, drawing: None });
    }
    if let Some((page, block, start)) = view.block_drag.and_then(|d| d.moving()) {
        return one(page, start, ObjectKind::Text, block);
    }
    if let Some((page, index, start)) = view.image_selection.as_ref().and_then(crate::edit_text_ui::ImageSelection::moving) {
        return one(page, start, ObjectKind::Image, index);
    }
    if let Some((page, index, start)) = view.content.moving() {
        return one(page, start, ObjectKind::Added, index);
    }
    if let Some((page, start, indexes)) = view.comments.moving() {
        let objects = indexes.into_iter().map(|index| ObjectTarget { kind: ObjectKind::Annotation, index }).collect();
        return Some(Moving { page, start, objects, drawing: None });
    }
    let (page, r) = crate::typst_ui::live_moving(view, info)?;
    Some(Moving { page, start: ptr.origin?, objects: Vec::new(), drawing: Some(r) })
}

/// Line this frame's drag up: move the pointer `ptr` the pages read, and keep the guides to draw.
pub(super) fn pull(view: &mut DocView, doc: &Document, info: &DocInfo, ptr: &mut PagePointer) {
    view.magnet.lines = None;
    let grid = view.magnet.grid_mm;
    if (view.magnet.off && grid.is_none()) || ptr.modifiers.alt {
        return;
    }
    let Some(at) = ptr.released.or(ptr.pos) else { return };
    let Some(m) = moving(view, info, ptr).filter(|m| m.start.distance(at) > START) else { return };
    let Some(xf) = view.page_xform(m.page) else { return };
    let places = view.magnet.places(doc, m.page);
    let turned = info.pages.get(m.page).map_or(0, |p| p.rotation);
    let screen = |target: &ObjectTarget, r: &[f64; 4]| {
        // A comment kept upright on a turned page shows beside its box.
        let comment = (target.kind == ObjectKind::Annotation)
            .then(|| info.annotations.iter().find(|a| (a.page, a.index) == (m.page, target.index)))
            .flatten();
        xf.user_rect(info, m.page, comment.map_or(r.map(|v| v as f32), |a| a.shown_rect(turned)))
    };
    let (mut own, mut others) = (m.drawing.unwrap_or(Rect::NOTHING), Vec::new());
    for (target, r) in places.iter() {
        let r = screen(target, r);
        if m.objects.contains(target) {
            own = own.union(r);
        } else if !view.magnet.off && m.drawing.is_none_or(|d| target.kind != ObjectKind::Annotation || d.min.distance(r.min) > 2.0) {
            // (An annotation being edited is under its own drawing.)
            others.push(r);
        }
    }
    if !own.is_positive() {
        return;
    }
    let moved = own.translate(at - m.start);
    let (mut by, lines) = if view.magnet.off { (Vec2::ZERO, Vec::new()) } else { line_up(moved, &others, xf.rect) };
    if let Some(mm) = grid {
        let caught = [0, 1].map(|axis| lines.iter().any(|[a, b]| a[axis] == b[axis]));
        by += to_grid(moved, xf.rect.min, grid_step(mm, xf.zoom()), caught);
    }
    for p in [&mut ptr.pos, &mut ptr.released].into_iter().flatten() {
        *p += by;
    }
    view.magnet.lines = Some((m.page, lines));
}

/// The grid's step on screen, at `zoom` screen points per page point.
fn grid_step(mm: f32, zoom: f32) -> f32 {
    mm * 72.0 / 25.4 * zoom
}

/// The movement that puts the left and top edges of `r` on the grid of `step` from `origin`, but
/// for the axes `caught` on something else.
fn to_grid(r: Rect, origin: Pos2, step: f32, caught: [bool; 2]) -> Vec2 {
    let mut by = Vec2::ZERO;
    if step.is_finite() && step > 0.0 {
        for axis in [0, 1].into_iter().filter(|a| !caught[*a]) {
            let from = r.min[axis] - origin[axis];
            by[axis] = (from / step).round() * step - from;
        }
    }
    by
}

/// The grid over the page shown at `xf`: every fifth line is stronger, and lines too close to
/// tell apart are left out.
pub(super) fn paint_grid(painter: &egui::Painter, view: &DocView, xf: &super::PageXform) {
    let Some(step) = view.magnet.grid_mm.map(|mm| grid_step(mm, xf.zoom())) else { return };
    let seen = xf.rect.intersect(painter.clip_rect());
    if step.is_nan() || step < 0.2 || !seen.is_positive() {
        return;
    }
    for axis in [0, 1] {
        let first = ((seen.min[axis] - xf.rect.min[axis]) / step).ceil().max(0.0) as i64;
        let last = ((seen.max[axis] - xf.rect.min[axis]) / step).floor() as i64;
        for i in first..=last {
            let strong = i % 5 == 0;
            if !strong && step < 5.0 || step * 5.0 < 5.0 {
                continue;
            }
            let at = xf.rect.min[axis] + i as f32 * step;
            let stroke = Stroke::new(if strong { 1.0 } else { 0.5 }, GRID.gamma_multiply(if strong { 0.55 } else { 0.35 }));
            if axis == 0 { painter.vline(at, seen.y_range(), stroke) } else { painter.hline(seen.x_range(), at, stroke) };
        }
    }
}

/// The guides on `page`.
pub(super) fn paint(painter: &egui::Painter, view: &DocView, page: usize) {
    if let Some((_, lines)) = view.magnet.lines.as_ref().filter(|(p, _)| *p == page) {
        for line in lines {
            painter.line_segment(*line, Stroke::new(1.0, GUIDE));
        }
    }
}

/// The least movement that lines the box `r` up with one of `others` or with the middle of `page`,
/// across and down on their own, and the lines it is then on. An edge catches on an edge, a middle
/// on a middle.
fn line_up(r: Rect, others: &[Rect], page: Rect) -> (Vec2, Vec<[Pos2; 2]>) {
    let (mut by, mut lines) = (Vec2::ZERO, Vec::new());
    let edges = |r: Rect, axis: usize| [r.min[axis], r.max[axis]];
    for axis in [0, 1] {
        let mut best: Option<f32> = None;
        let mut near = |from: f32, to: f32| {
            let d = to - from;
            if d.abs() <= REACH && best.is_none_or(|b| d.abs() < b.abs()) {
                best = Some(d);
            }
        };
        for o in others {
            for to in edges(*o, axis) {
                edges(r, axis).into_iter().for_each(|from| near(from, to));
            }
            near(r.center()[axis], o.center()[axis]);
        }
        near(r.center()[axis], page.center()[axis]);
        by[axis] = best.unwrap_or(0.0);
    }
    let r = r.translate(by);
    for axis in [0, 1] {
        let across = 1 - axis;
        // One line for each place caught on, as long as what is on it.
        let mut found: Vec<(f32, f32, f32)> = Vec::new();
        let mut on = |from: f32, to: f32, o: Rect| {
            if (from - to).abs() > 0.25 {
                return;
            }
            let (lo, hi) = (r.min[across].min(o.min[across]), r.max[across].max(o.max[across]));
            match found.iter_mut().find(|(at, ..)| (*at - to).abs() <= 0.5) {
                Some((_, a, b)) => (*a, *b) = (a.min(lo), b.max(hi)),
                None => found.push((to, lo, hi)),
            }
        };
        for o in others {
            for to in edges(*o, axis) {
                edges(r, axis).into_iter().for_each(|from| on(from, to, *o));
            }
            on(r.center()[axis], o.center()[axis], *o);
        }
        on(r.center()[axis], page.center()[axis], page);
        lines.extend(found.into_iter().map(|(at, lo, hi)| if axis == 0 { [pos2(at, lo), pos2(at, hi)] } else { [pos2(lo, at), pos2(hi, at)] }));
    }
    (vec2(by.x, by.y), lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(w, h))
    }

    #[test]
    fn a_box_settles_on_the_grid_where_nothing_else_caught_it() {
        let (origin, step) = (pos2(7.0, 3.0), 10.0);
        let on = |v: f32, o: f32| ((v - o) / step - ((v - o) / step).round()).abs() < 1e-4;
        let b = r(41.0, 58.0, 33.0, 12.0);
        let free = b.translate(to_grid(b, origin, step, [false, false]));
        assert!(on(free.left(), origin.x) && on(free.top(), origin.y), "{free:?}");
        assert!((free.min - b.min).abs().max_elem() <= step / 2.0);
        assert_eq!(to_grid(b, origin, step, [true, false]).x, 0.0);
    }

    #[test]
    fn a_box_catches_on_the_nearest_edge_or_middle_and_only_when_near() {
        let page = r(0.0, 0.0, 600.0, 800.0);
        let other = r(100.0, 100.0, 80.0, 20.0);
        // Its left edge a little off, its top far from any other's.
        let (by, lines) = line_up(r(103.0, 300.0, 50.0, 30.0), &[other], page);
        assert_eq!(by, vec2(-3.0, 0.0));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0][0].y <= other.top() && lines[0][1].y >= 330.0, "it joins both: {lines:?}");
        // The page's middle.
        assert_eq!(line_up(r(273.0, 500.0, 50.0, 30.0), &[], page).0, vec2(2.0, 0.0));
        // Nothing near.
        assert_eq!(line_up(r(300.0, 600.0, 51.0, 30.0), &[other], page), (Vec2::ZERO, Vec::new()));
    }
}

//! Prepare a form (Acrobat's Prepare Form, execution plan M6.6): add fields with the field
//! tools (click for the default size, or drag a rectangle), select, move and resize them, see
//! their name tags, delete them, and edit them in Field Properties.
//!
//! While the Prepare a form panel is open the page shows every field with a light-blue fill and
//! its name; clicks select fields instead of filling them in, as in Acrobat.

use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, vec2};
use pdfcraft_engine::form_scripts::{CalcOp, Calculate, DATE_PRESETS, Format, TIME_PRESETS, Validate, format_value};
use pdfcraft_engine::{BorderStyle, Document, Edit, FieldFont, FieldLook, FieldProps, FormField, FormFieldKind, NewField, field_flags};
use pdfcraft_render::DocInfo;

use crate::canvas::{DocView, PageToolContext, PageXform};
use crate::comments;
use crate::page_cursor::Layer;
use crate::page_keys::PageKeys;
use crate::page_router::{Hit, Owner, PagePress};
use crate::theme;
use crate::widgets;

mod clip;
mod draft;
mod side;
mod properties;
mod tabs;

pub use clip::FieldClip;
pub use side::Side;
pub(crate) use side::panel as side_panel;
pub use draft::{ACTION_KINDS, ActionDraft, FieldDraft, FieldTab};
pub(crate) use draft::{da_font, da_size};
pub(crate) use properties::body;

const SELECT_BLUE: Color32 = Color32::from_rgb(0x14, 0x73, 0xE6);
/// Acrobat's field fill in Prepare Form (light blue).
pub(crate) const FIELD_FILL: Color32 = Color32::from_rgba_premultiplied(0x1B, 0x34, 0x54, 0x59);

/// The Add form components tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldTool {
    Text,
    /// Rows and columns of text fields in the area drawn, set up in a window first.
    TextTable,
    CheckBox,
    Radio,
    Combo,
    List,
    Button,
    Image,
    File,
    Date,
    Signature,
}

pub const FIELD_TOOLS: [FieldTool; 11] = [
    FieldTool::Text,
    FieldTool::TextTable,
    FieldTool::CheckBox,
    FieldTool::Radio,
    FieldTool::Combo,
    FieldTool::List,
    FieldTool::Button,
    FieldTool::Image,
    FieldTool::File,
    FieldTool::Date,
    FieldTool::Signature,
];

impl FieldTool {
    pub fn command(self) -> &'static str {
        match self {
            FieldTool::Text => "form.add.text",
            FieldTool::TextTable => "form.add.text_table",
            FieldTool::CheckBox => "form.add.checkbox",
            FieldTool::Radio => "form.add.radio",
            FieldTool::Combo => "form.add.combo",
            FieldTool::List => "form.add.list",
            FieldTool::Button => "form.add.button",
            FieldTool::Image => "form.add.image",
            FieldTool::File => "form.add.file",
            FieldTool::Date => "form.add.date",
            FieldTool::Signature => "form.add.signature",
        }
    }

    pub fn from_command(id: &str) -> Option<Self> {
        FIELD_TOOLS.into_iter().find(|t| t.command() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            FieldTool::Text => "Text field",
            FieldTool::TextTable => "Text field table",
            FieldTool::CheckBox => "Checkbox",
            FieldTool::Radio => "Radio button",
            FieldTool::Combo => "Drop-down list",
            FieldTool::List => "List box",
            FieldTool::Button => "Button",
            FieldTool::Image => "Image field",
            FieldTool::File => "File field",
            FieldTool::Date => "Date field",
            FieldTool::Signature => "Digital signature",
        }
    }

    /// The field a click or drag creates. Radio buttons dropped next to a selected radio group
    /// join it with the next free choice.
    pub fn new_field(self, join: Option<&FormField>) -> NewField {
        match self {
            // A table's cells are text fields.
            FieldTool::Text | FieldTool::TextTable => NewField::Text { multiline: false },
            FieldTool::CheckBox => NewField::CheckBox,
            FieldTool::Radio => match join.filter(|f| f.kind == FormFieldKind::Radio) {
                Some(g) => {
                    let taken: Vec<&str> = g.widgets.iter().filter_map(|w| w.on_state.as_deref()).collect();
                    let export =
                        (1..=u64::MAX).map(|i| format!("Choice{i}")).find(|c| !taken.contains(&c.as_str())).unwrap_or_else(|| "Choice".into());
                    NewField::Radio { group: Some(g.name.clone()), export }
                }
                None => NewField::Radio { group: None, export: "Choice1".into() },
            },
            FieldTool::Combo => NewField::Combo { options: Vec::new(), editable: false },
            FieldTool::List => NewField::List { options: Vec::new(), multi: false },
            FieldTool::Button => NewField::Button { caption: String::new() },
            FieldTool::Image => NewField::Image,
            FieldTool::File => NewField::File { caption: tl!("Attach a file…").to_string() },
            FieldTool::Date => NewField::Date,
            FieldTool::Signature => NewField::Signature,
        }
    }

    /// Width and height in points of a field placed with a single click.
    pub fn default_size(self) -> (f64, f64) {
        match self {
            FieldTool::TextTable => (180.0, 110.0),
            FieldTool::CheckBox | FieldTool::Radio => (14.0, 14.0),
            FieldTool::List => (144.0, 54.0),
            FieldTool::Button => (72.0, 22.0),
            FieldTool::Image => (144.0, 108.0),
            FieldTool::Signature => (180.0, 36.0),
            FieldTool::Date => (108.0, 22.0),
            FieldTool::Text | FieldTool::Combo | FieldTool::File => (144.0, 22.0),
        }
    }
}

/// What the pointer is doing to a field.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// Drawing a new field from this screen point.
    Draw(Pos2),
    /// Selecting fields inside a dragged rectangle.
    Select(Pos2),
    /// Moving the selected field; with Shift held, the axis the move keeps to once [`lock_axis`] chose it.
    Move(Option<Axis>),
    /// Resizing by a corner: (moves left edge, moves top edge) in screen terms.
    Corner(bool, bool),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrepareView {
    /// Show each fillable widget's position in the same order used by Tab and Shift+Tab.
    pub show_tab_numbers: bool,
    /// The selected field and which of its widgets (the anchor of Align and Match Size).
    pub selected: Option<(String, usize)>,
    /// More fields selected with Shift- or ⌘-click.
    pub also: Vec<(String, usize)>,
    /// Select the field an Add field edit creates (the form's length before it).
    pub select_added: Option<usize>,
    grab: Option<(usize, Grab, Pos2)>,
    marquee_before: Option<Vec<(String, usize)>>,
    /// Escape ends egui's drag too; ignore its release until the mouse is up.
    ignore_release: bool,
    /// Typage: where a moved field settles (Fields panel ▸ Magnetic grid).
    pub snap: Snap,
    /// Typage: each page's lines of text (user space), for fields to line up with, and the
    /// address of the text they were read from.
    text_lines: std::collections::HashMap<usize, (usize, Vec<[f64; 4]>)>,
}

/// Typage: a field being moved settles on a grid of `grid_mm` millimetres from the page's
/// top-left corner, and lines up with an edge or the middle of a field near it, shown by a guide.
/// Alt held while moving turns both off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    pub grid: bool,
    pub grid_mm: f64,
    pub neighbours: bool,
}

impl Default for Snap {
    fn default() -> Self {
        Self { grid: true, grid_mm: 5.0, neighbours: true }
    }
}

/// Typage: `r` (user space) moved onto the grid, the fields `others` near it and the page's text
/// `lines`, as [`Snap`] says; `tol` is how near, in points. `axis`: the one direction a
/// Shift-move keeps to (the other is left alone). Returns the rect and where guides go: across
/// (x) and down (y).
///
/// Edges line up with the same edges (left with left, middles with middles) before touching
/// another's opposite edge, so small fields such as radio buttons fall into a column rather than
/// beside each other. A field also takes the gap the fields of its column or row already have
/// between them, sits on a line of text (same middle, top or bottom) and starts where a line ends.
pub fn snap_rect(r: [f64; 4], others: &[[f64; 4]], lines: &[[f64; 4]], crop: [f64; 4], snap: Snap, tol: f64, axis: Option<Axis>) -> ([f64; 4], Option<f64>, Option<f64>) {
    let grid = (snap.grid && snap.grid_mm.is_finite() && snap.grid_mm >= 0.5).then(|| snap.grid_mm * PT_PER_MM);
    // One direction: the field's low edge, high edge and middle (0, 1, 2) against targets, each
    // meant for one of them; any other pairing counts as farther. Else its start edge on the grid.
    let settle = |lo: f64, hi: f64, targets: &[(f64, usize)], origin: f64, sign: f64, start: f64| -> (f64, Option<f64>) {
        let mine = [lo, hi, (lo + hi) / 2.0];
        let mut best: Option<(f64, f64, f64)> = None;
        if snap.neighbours {
            for &(t, meant) in targets {
                for (k, e) in mine.iter().enumerate() {
                    let d = t - e;
                    let score = d.abs() * if k == meant { 1.0 } else { 1.6 };
                    if d.abs() <= tol && best.is_none_or(|(b, ..)| score < b) {
                        best = Some((score, d, t));
                    }
                }
            }
        }
        if let Some((_, d, t)) = best {
            return (d, Some(t));
        }
        match grid {
            Some(g) => (origin + sign * ((start - origin) * sign / g).round() * g - start, None),
            None => (0.0, None),
        }
    };
    let edges = |o: &[f64; 4], lo: usize, hi: usize| [(o[lo], 0), (o[hi], 1), ((o[lo] + o[hi]) / 2.0, 2)];
    let (mut dx, mut gx, mut dy, mut gy) = (0.0, None, 0.0, None);
    if axis != Some(Axis::Vertical) {
        let mut targets: Vec<(f64, usize)> = others.iter().flat_map(|o| edges(o, 0, 2)).collect();
        // A field starts where a line of text ends, or lines up with the line's start.
        targets.extend(lines.iter().flat_map(|l| [(l[0], 0), (l[2], 0)]));
        targets.extend(even_gaps(r, others, 0));
        (dx, gx) = settle(r[0], r[2], &targets, crop[0], 1.0, r[0]);
    }
    if axis != Some(Axis::Horizontal) {
        let mut targets: Vec<(f64, usize)> = others.iter().flat_map(|o| edges(o, 1, 3)).collect();
        targets.extend(lines.iter().flat_map(|l| edges(l, 1, 3)));
        targets.extend(even_gaps(r, others, 1));
        (dy, gy) = settle(r[1], r[3], &targets, crop[3], -1.0, r[3]);
    }
    ([r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy], gx, gy)
}

/// Typage: where `r` keeps the same gap as the fields `others` beside it already have between
/// them, along x (`dir` 0) or y (1): fields that overlap `r` the other way, and the nearest one
/// before and after its middle. Targets as [`snap_rect`] takes them (0: low edge, 1: high edge).
fn even_gaps(r: [f64; 4], others: &[[f64; 4]], dir: usize) -> Vec<(f64, usize)> {
    let (lo, hi, a, b) = if dir == 0 { (0, 2, 1, 3) } else { (1, 3, 0, 2) };
    let mut row: Vec<[f64; 4]> = others.iter().filter(|o| o[a] < r[b] && o[b] > r[a]).copied().collect();
    row.sort_by(|x, y| x[lo].total_cmp(&y[lo]));
    let gaps: Vec<f64> = row.windows(2).map(|w| w[1][lo] - w[0][hi]).filter(|g| *g > 0.5).collect();
    let mid = (r[lo] + r[hi]) / 2.0;
    let before = row.iter().filter(|o| o[hi] <= mid).max_by(|x, y| x[hi].total_cmp(&y[hi]));
    let after = row.iter().filter(|o| o[lo] >= mid).min_by(|x, y| x[lo].total_cmp(&y[lo]));
    let mut out = Vec::new();
    for g in gaps {
        if let Some(o) = before {
            out.push((o[hi] + g, 0));
        }
        if let Some(o) = after {
            out.push((o[lo] - g, 1));
        }
    }
    out
}

/// Typage: the lines of text of a page, one box per line (user space), for fields to line up
/// with. Blank glyphs don't count.
pub(crate) fn text_lines(text: &pdfcraft_render::PageText, page: &pdfcraft_render::PageInfo) -> Vec<[f64; 4]> {
    let mut lines: std::collections::BTreeMap<u32, [f32; 4]> = std::collections::BTreeMap::new();
    for (g, line) in text.glyphs.iter().zip(&text.line_of) {
        if g.text.trim().is_empty() {
            continue;
        }
        let r = g.rect;
        lines.entry(*line).and_modify(|u| *u = [u[0].min(r[0]), u[1].min(r[1]), u[2].max(r[2]), u[3].max(r[3])]).or_insert(r);
    }
    lines
        .values()
        .map(|v| {
            let (p, q) = (page.view_to_user(v[0], v[1]), page.view_to_user(v[2], v[3]));
            [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])].map(f64::from)
        })
        .filter(|l| l.iter().all(|v| v.is_finite()) && l[2] > l[0] && l[3] > l[1])
        .collect()
}

/// Typage: a field placed by a click at `at` (its top-left, user space) with the tool's size
/// `w` × `h`: next to a line of text, it takes the line's height (square for a box or a
/// button to tick) and the same middle, so it sits on the line.
fn fit_to_line(tool: FieldTool, at: [f64; 2], w: f64, h: f64, lines: &[[f64; 4]]) -> [f64; 4] {
    let plain = [at[0], at[1] - h, at[0] + w, at[1]];
    let line = lines
        .iter()
        .filter(|l| {
            let lh = l[3] - l[1];
            lh > 2.0 && lh < 60.0 && at[1] - h / 2.0 > l[1] - lh && at[1] - h / 2.0 < l[3] + lh && at[0] > l[0] - 2.0 * w && at[0] < l[2] + 2.0 * w
        })
        .min_by(|a, b| ((a[1] + a[3]) / 2.0 - (at[1] - h / 2.0)).abs().total_cmp(&((b[1] + b[3]) / 2.0 - (at[1] - h / 2.0)).abs()));
    let Some(l) = line else { return plain };
    let mid = (l[1] + l[3]) / 2.0;
    let lh = l[3] - l[1];
    let (w, h) = match tool {
        FieldTool::CheckBox | FieldTool::Radio => (lh * 1.1, lh * 1.1),
        FieldTool::Text | FieldTool::Date | FieldTool::Combo | FieldTool::Button => (w, (lh * 1.4).max(MIN_SIDE)),
        _ => return plain,
    };
    [at[0], mid - h / 2.0, at[0] + w, mid + h / 2.0]
}

/// The smallest side a field placed on a line of text gets, in points.
const MIN_SIDE: f64 = 8.0;

/// Typage: a field resized by a corner: the two edges that corner moves settle on the grid or on
/// an edge of a field near them (a guide shows it); the other two stay. `left`/`top`: the
/// corner, in screen terms (top is the larger y in user space).
pub fn snap_corner(r: [f64; 4], others: &[[f64; 4]], lines: &[[f64; 4]], crop: [f64; 4], snap: Snap, tol: f64, left: bool, top: bool) -> ([f64; 4], Option<f64>, Option<f64>) {
    let grid = (snap.grid && snap.grid_mm.is_finite() && snap.grid_mm >= 0.5).then(|| snap.grid_mm * PT_PER_MM);
    let settle = |v: f64, lines: &mut dyn Iterator<Item = f64>, origin: f64, sign: f64| -> (f64, Option<f64>) {
        let near = if snap.neighbours { lines.filter(|t| (t - v).abs() <= tol).min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())) } else { None };
        match (near, grid) {
            (Some(t), _) => (t, Some(t)),
            (None, Some(g)) => (origin + sign * ((v - origin) * sign / g).round() * g, None),
            (None, None) => (v, None),
        }
    };
    let (xi, yi) = (if left { 0 } else { 2 }, if top { 3 } else { 1 });
    let (x, gx) = settle(r[xi], &mut others.iter().chain(lines).flat_map(|o| [o[0], o[2]]), crop[0], 1.0);
    let (y, gy) = settle(r[yi], &mut others.iter().chain(lines).flat_map(|o| [o[1], o[3]]), crop[3], -1.0);
    let mut out = r;
    out[xi] = x;
    out[yi] = y;
    // Never thinner than 2 points, nor turned inside out.
    if out[2] - out[0] < 2.0 || out[3] - out[1] < 2.0 {
        return (r, None, None);
    }
    (out, gx, gy)
}

/// A move or resize in progress: the grab, how far it went (screen) and the keys held.
#[derive(Clone, Copy)]
struct Drag {
    grab: Grab,
    delta: egui::Vec2,
    shift: bool,
    alt: bool,
}

/// Where the selected widget goes while moved by `delta` (screen), snapped unless Alt is held:
/// its screen rect and the guides (user space).
fn moved(xf: &PageXform, info: &DocInfo, page: usize, form: &[FormField], prep: &PrepareView, rect: [f64; 4], drag: Drag) -> (Rect, Option<f64>, Option<f64>) {
    let Drag { grab, delta, shift, alt } = drag;
    let r = dragged(screen_rect(xf, info, page, rect), grab, delta, shift);
    // A corner held with Shift keeps the field's proportions: nothing to settle.
    let corner = match grab {
        Grab::Move(_) => None,
        Grab::Corner(left, top) if !shift => Some((left, top)),
        _ => return (r, None, None),
    };
    let snap = prep.snap;
    let Some(crop) = info.pages.get(page).map(|p| p.crop.map(f64::from)) else { return (r, None, None) };
    if alt || (!snap.grid && !snap.neighbours) {
        return (r, None, None);
    }
    let on_screen = screen_rect(xf, info, page, crop);
    let area = ((crop[2] - crop[0]) * (crop[3] - crop[1])).abs();
    let scale = if area > 0.0 { (f64::from(on_screen.area()) / area).sqrt() } else { 1.0 };
    // How near, on screen, a field must come to another to line up with it.
    let tol = 12.0 / scale.max(1e-3);
    let axis = match grab {
        Grab::Move(axis) if shift => Some(axis.unwrap_or_else(|| Axis::of(delta))),
        _ => None,
    };
    let selected = prep.selected.as_ref();
    let others: Vec<[f64; 4]> = form
        .iter()
        .flat_map(|f| f.widgets.iter().enumerate().map(move |(wi, w)| (f, wi, w)))
        .filter(|(f, wi, w)| w.page == Some(page) && selected.is_none_or(|(n, i)| !(n == &f.name && i == wi)))
        .map(|(_, _, w)| w.rect)
        .collect();
    let (u, gx, gy) = match corner {
        Some((left, top)) => snap_corner(user_rect(xf, info, page, r), &others, prep.lines(page), crop, snap, tol, left, top),
        None => snap_rect(user_rect(xf, info, page, r), &others, prep.lines(page), crop, snap, tol, axis),
    };
    (screen_rect(xf, info, page, u), gx, gy)
}

impl PrepareView {
    /// Typage: the lines of text of `page` that fields line up with (none until its text is read).
    pub(crate) fn lines(&self, page: usize) -> &[[f64; 4]] {
        self.text_lines.get(&page).map_or(&[], |(_, l)| l.as_slice())
    }

    /// Typage: read the lines of `page` from its text, once per text.
    fn read_lines(&mut self, page: usize, text: Option<&std::sync::Arc<pdfcraft_render::PageText>>, info: &DocInfo) {
        let Some(text) = text else { return };
        let address = std::sync::Arc::as_ptr(text) as usize;
        if self.text_lines.get(&page).is_some_and(|(a, _)| *a == address) {
            return;
        }
        let Some(p) = info.pages.get(page) else { return };
        self.text_lines.insert(page, (address, text_lines(text, p)));
    }

    /// Cancel a preparation marquee without injecting the terminal pointer release that Escape does.
    pub(crate) fn cancel_pointer_gesture(&mut self) {
        cancel_marquee(self);
        // Unlike Escape, control cancellation never injects a terminal pointer release.
        self.ignore_release = false;
    }

    /// Unique field names: selecting several widgets of one radio group still edits one field.
    pub fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for (name, _) in self.selected.iter().chain(self.also.iter()) {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }

    pub(crate) fn select(&mut self, key: (String, usize), extend: bool) {
        if !extend || self.selected.is_none() {
            self.selected = Some(key);
            self.also.clear();
        } else if self.selected.as_ref() == Some(&key) {
            self.selected = if self.also.is_empty() { None } else { Some(self.also.remove(0)) };
        } else if let Some(index) = self.also.iter().position(|k| *k == key) {
            self.also.remove(index);
        } else {
            self.also.push(key);
        }
    }
}

fn screen_rect(xf: &PageXform, info: &DocInfo, page: usize, r: [f64; 4]) -> Rect {
    xf.user_rect(info, page, [r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32])
}

fn to_user(xf: &PageXform, info: &DocInfo, page: usize, p: Pos2) -> [f64; 2] {
    let (vx, vy) = xf.screen_to_view(p);
    let u = info.pages[page].view_to_user(vx, vy);
    [u[0] as f64, u[1] as f64]
}

/// Where a table goes, in view space, for a screen rect drawn with the table tool: a click (a rect
/// under 4 pixels either way) puts the default size's top-left corner at the pointer, moved in from
/// the page's edges as far as it takes to stay on the page.
fn table_rect(xf: &PageXform, r: Rect) -> [f64; 4] {
    let (x0, y0) = xf.screen_to_view(r.min);
    if r.width() < 4.0 || r.height() < 4.0 {
        let (pw, ph) = (f64::from(xf.pw), f64::from(xf.ph));
        let (dw, dh) = FieldTool::TextTable.default_size();
        // Smaller than the default only on a page smaller than it.
        let (w, h) = (dw.min(pw), dh.min(ph));
        let (x, y) = (f64::from(x0).min(pw - w).max(0.0), f64::from(y0).min(ph - h).max(0.0));
        return [x, y, x + w, y + h];
    }
    let (x1, y1) = xf.screen_to_view(r.max);
    [x0, y0, x1, y1].map(f64::from)
}

/// A screen rect → a normalised user-space rect.
fn user_rect(xf: &PageXform, info: &DocInfo, page: usize, r: Rect) -> [f64; 4] {
    let (a, b) = (to_user(xf, info, page, r.min), to_user(xf, info, page, r.max));
    [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]
}

fn handles(r: Rect) -> [(Pos2, bool, bool); 4] {
    [(r.left_top(), true, true), (r.right_top(), false, true), (r.left_bottom(), true, false), (r.right_bottom(), false, false)]
}

/// The direction a Shift-constrained move keeps to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    /// The axis `delta` has gone further along; horizontal on a tie.
    fn of(delta: egui::Vec2) -> Self {
        if delta.x.abs() >= delta.y.abs() { Axis::Horizontal } else { Axis::Vertical }
    }
}

/// How far, in screen pixels, a Shift-move goes before its axis is chosen, so the first pixel of
/// hand jitter does not pick it.
const AXIS_LOCK: f32 = 4.0;

/// The axis a move keeps to with `shift` held: chosen once the drag has gone [`AXIS_LOCK`] pixels,
/// from the direction it has gone furthest, and then kept while Shift stays down, so a drag that
/// turns and crosses the diagonal does not flip it and make the field jump. Releasing Shift frees
/// the move, and pressing it again chooses afresh.
fn lock_axis(axis: Option<Axis>, delta: egui::Vec2, shift: bool) -> Option<Axis> {
    if !shift {
        return None;
    }
    axis.or_else(|| (delta.length() >= AXIS_LOCK).then(|| Axis::of(delta)))
}

/// The rect while a move or resize is in progress. With `shift` held a move keeps to one axis,
/// horizontal or vertical, as Acrobat's Prepare Form does ("To constrain the vertical or horizontal
/// movement as you drag, press and hold Shift"): the one [`lock_axis`] chose, or until it has
/// chosen, the one the drag has gone furthest along. A corner keeps the field's proportions, as it
/// does for comments and stamps.
fn dragged(r: Rect, grab: Grab, delta: egui::Vec2, shift: bool) -> Rect {
    match grab {
        Grab::Move(axis) if shift => r.translate(match axis.unwrap_or_else(|| Axis::of(delta)) {
            Axis::Horizontal => vec2(delta.x, 0.0),
            Axis::Vertical => vec2(0.0, delta.y),
        }),
        Grab::Move(_) => r.translate(delta),
        Grab::Corner(left, top) => {
            let handle = (if left { -1 } else { 1 }, if top { -1 } else { 1 });
            comments::resized(r, handle, delta, comments::corner_ratio(r, None, shift))
        }
        Grab::Draw(_) | Grab::Select(_) => r,
    }
}

fn tab_badge_rect(widget: Rect, page: Rect, size: egui::Vec2) -> Option<Rect> {
    if !page.is_positive() || !size.is_finite() || size.x < 0.0 || size.y < 0.0 || size.x > page.width() || size.y > page.height() {
        return None;
    }
    let max_x = page.right() - size.x;
    let max_y = page.bottom() - size.y;
    let min = egui::pos2((widget.left() + 3.0).clamp(page.left(), max_x), (widget.top() + 3.0).clamp(page.top(), max_y));
    Some(Rect::from_min_size(min, size))
}

fn place_tab_badge(widget: Rect, page: Rect, size: egui::Vec2, placed: &[Rect]) -> Option<Rect> {
    let preferred = tab_badge_rect(widget, page, size)?;
    if placed.iter().all(|badge| !badge.intersects(preferred)) {
        return Some(preferred);
    }

    let gap = 2.0;
    let step = size + vec2(gap, gap);
    let columns = (((page.width() - size.x) / step.x).floor().max(0.0) as usize).saturating_add(1);
    let rows = (((page.height() - size.y) / step.y).floor().max(0.0) as usize).saturating_add(1);
    let attempts = columns.saturating_mul(rows).min(placed.len().saturating_add(1));
    for slot in 0..attempts {
        let col = slot % columns;
        let row = slot / columns;
        let min = page.min + vec2(col as f32 * step.x, row as f32 * step.y);
        let candidate = Rect::from_min_size(min, size);
        if placed.iter().all(|badge| !badge.intersects(candidate)) {
            return Some(candidate);
        }
    }
    None
}

pub(crate) struct Outcome {
    /// The click or drag belonged to Prepare a form.
    pub consumed: bool,
    /// Open Field Properties for the selected field.
    pub properties: bool,
    /// A field was placed: go back to the Select tool.
    pub placed: bool,
    /// A table of text fields was drawn: open its window for this page and area (view space).
    pub table: Option<(usize, [f64; 4])>,
}

/// What Prepare Form's Select tool has under `p` on `page`: the selected field's corner handles,
/// then a field. A field being moved is placed on the page over the comments; nothing with a field
/// tool, which draws anywhere.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hit(
    xf: &PageXform,
    info: &DocInfo,
    page: usize,
    form: &[FormField],
    tool: Option<FieldTool>,
    allowed: bool,
    prep: &PrepareView,
    p: Pos2,
) -> Option<Hit> {
    if tool.is_some() || !allowed || !xf.rect.contains(p) {
        return None;
    }
    let selected_rect = prep
        .selected
        .as_ref()
        .and_then(|(n, wi)| form.iter().find(|f| &f.name == n)?.widgets.get(*wi).filter(|w| w.page == Some(page)))
        .map(|w| screen_rect(xf, info, page, w.rect));
    if let Some((_, left, top)) = selected_rect.and_then(|r| handles(r).into_iter().find(|(c, ..)| c.distance(p) <= 6.0)) {
        let icon = if left == top { egui::CursorIcon::ResizeNwSe } else { egui::CursorIcon::ResizeNeSw };
        return Some(Hit::new(Owner::PrepareCorner { left, top }, Layer::Handle, icon));
    }
    let (field, widget) = form.iter().enumerate().find_map(|(fi, f)| {
        f.widgets.iter().enumerate().find(|(_, w)| w.page == Some(page) && screen_rect(xf, info, page, w.rect).contains(p)).map(|(wi, _)| (fi, wi))
    })?;
    Some(Hit::new(Owner::PrepareField { field, widget }, Layer::Placed, egui::CursorIcon::Move))
}

/// Pointer input on one page while preparing a form: `press` says whether the press is a field's
/// or a corner's ([`hit`]), nobody's (a field tool draws, the Select tool draws a selection
/// rectangle), or another page's.
pub(crate) fn page_input(
    cx: PageToolContext<'_>,
    form: &[FormField],
    tool: Option<FieldTool>,
    allowed: bool,
    press: PagePress,
    view: &mut DocView,
) -> Outcome {
    let PageToolContext { ui, resp, xf, ptr, page, info, keys, .. } = cx;
    let mut out = Outcome { consumed: false, properties: false, placed: false, table: None };
    let pointer = ptr.pos;
    view.prepare.read_lines(page, view.texts.get(&page), info);
    let prep = &mut view.prepare;

    if prep.marquee_before.is_some() && keys.take(ui.ctx(), egui::Key::Escape) {
        cancel_marquee(prep);
        out.consumed = true;
        return out;
    }
    if prep.ignore_release {
        if !ptr.primary_down {
            prep.ignore_release = false;
        }
        out.consumed = true;
        return out;
    }

    // A grab in progress on this page.
    if let Some((gp, mut grab, start)) = prep.grab
        && gp == page
    {
        out.consumed = true;
        if let (Grab::Move(axis), Some(p)) = (grab, pointer) {
            grab = Grab::Move(lock_axis(axis, p - start, ui.input(|i| i.modifiers.shift)));
            prep.grab = Some((gp, grab, start));
        }
        if resp.drag_stopped() || !ptr.primary_down {
            prep.grab = None;
            let end = pointer.unwrap_or(start);
            match grab {
                Grab::Select(from) => {
                    prep.marquee_before = None;
                    let rect = Rect::from_two_pos(from, end).intersect(xf.rect);
                    for f in form {
                        for (wi, w) in f.widgets.iter().enumerate().filter(|(_, w)| w.page == Some(page)) {
                            if screen_rect(xf, info, page, w.rect).intersects(rect) {
                                let key = (f.name.clone(), wi);
                                if prep.selected.is_none() {
                                    prep.selected = Some(key);
                                } else if prep.selected.as_ref() != Some(&key) && !prep.also.contains(&key) {
                                    prep.also.push(key);
                                }
                            }
                        }
                    }
                }
                Grab::Draw(from) => {
                    let Some(tool) = tool else { return out };
                    if tool == FieldTool::TextTable {
                        out.table = Some((page, table_rect(xf, Rect::from_two_pos(from, end).intersect(xf.rect))));
                        out.placed = true;
                        return out;
                    }
                    let r = Rect::from_two_pos(from, end).intersect(xf.rect);
                    let rect = user_rect(xf, info, page, r);
                    let rect = if r.width() < 4.0 || r.height() < 4.0 {
                        // A click: the default size, top-left at the pointer.
                        let at = to_user(xf, info, page, from);
                        let (w, h) = tool.default_size();
                        fit_to_line(tool, at, w, h, prep.lines(page))
                    } else {
                        rect
                    };
                    let join = prep.selected.as_ref().and_then(|(n, _)| form.iter().find(|f| &f.name == n));
                    prep.select_added = Some(form.len());
                    view.pending_edit = Some(Edit::AddField { page, rect, kind: tool.new_field(join), name: None });
                    out.placed = true;
                }
                Grab::Move(_) | Grab::Corner(..) => {
                    let Some((name, wi)) = prep.selected.clone() else { return out };
                    let Some(w) = form.iter().find(|f| f.name == name).and_then(|f| f.widgets.get(wi)) else { return out };
                    let delta = end - start;
                    if delta.length() >= 1.0 {
                        let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
                        let (r, ..) = moved(xf, info, page, form, prep, w.rect, Drag { grab, delta, shift, alt });
                        let rect = user_rect(xf, info, page, r);
                        let mut edits = vec![Edit::SetFieldProps { name, props: Box::new(FieldProps { rect: Some((wi, rect)), ..Default::default() }) }];
                        if matches!(grab, Grab::Move(_)) {
                            edits.extend(carried(form, &prep.also, [rect[0] - w.rect[0], rect[1] - w.rect[1]], |_| true));
                        }
                        view.pending_edit = one_or_batch("Move fields", edits);
                    }
                }
            }
        }
        return out;
    }

    // The Select tool: what the press is on ([`hit`]), a corner handle or a field; a press nobody
    // holds draws a selection rectangle, or a field with a field tool. A press held by something
    // drawn over the fields (a comment) is not Prepare's, though its drag is once that something
    // lets it go (a highlight's, `PageRouter::drag_began`).
    let free = press == PagePress::Free;
    let held = matches!(press, PagePress::Mine(Owner::PrepareField { .. } | Owner::PrepareCorner { .. }));
    let hit = match press {
        PagePress::Mine(Owner::PrepareField { field, widget }) => form.get(field).map(|f| (f, widget)),
        _ => None,
    };
    // A drag starts from where its press began on this page: egui may see it only once the pointer
    // is past the page's edge.
    if allowed
        && ptr.drag_started
        && (held || free)
        && let Some(origin) = ptr.origin.filter(|o| xf.rect.contains(*o))
    {
        out.consumed = true;
        if tool.is_some() {
            prep.grab = Some((page, Grab::Draw(origin), origin));
        } else if let PagePress::Mine(Owner::PrepareCorner { left, top }) = press {
            prep.grab = Some((page, Grab::Corner(left, top), origin));
        } else if let Some((f, wi)) = hit {
            // Typage: a field of the selection carries the others along; another field moves alone.
            let key = (f.name.clone(), wi);
            if prep.selected.as_ref() != Some(&key) {
                if let Some(i) = prep.also.iter().position(|k| *k == key) {
                    prep.also.remove(i);
                    prep.also.extend(prep.selected.take());
                } else {
                    prep.also.clear();
                }
            }
            prep.selected = Some(key);
            prep.grab = Some((page, Grab::Move(None), origin));
        } else {
            prep.marquee_before = Some(prep.selected.iter().chain(prep.also.iter()).cloned().collect());
            if !ui.input(|i| i.modifiers.shift || i.modifiers.command) {
                prep.selected = None;
                prep.also.clear();
            }
            prep.grab = Some((page, Grab::Select(origin), origin));
        }
        return out;
    }
    let Some(p) = pointer.filter(|p| xf.rect.contains(*p)) else { return out };
    if !allowed {
        return out;
    }
    if let Some(tool) = tool {
        view.cursor.claim(Layer::ToolArea, egui::CursorIcon::Crosshair);
        // A click without a drag places the field at once.
        if free && resp.clicked() {
            out.consumed = true;
            if tool == FieldTool::TextTable {
                out.table = Some((page, table_rect(xf, Rect::from_min_size(p, egui::Vec2::ZERO))));
                out.placed = true;
                return out;
            }
            // Typage: a click on a radio button with this tool picks its group for the next buttons.
            if tool == FieldTool::Radio
                && let Some((f, wi)) = form.iter().filter(|f| f.kind == FormFieldKind::Radio).find_map(|f| {
                    f.widgets.iter().position(|w| w.page == Some(page) && screen_rect(xf, info, page, w.rect).contains(p)).map(|wi| (f, wi))
                })
            {
                prep.selected = Some((f.name.clone(), wi));
                prep.also.clear();
                return out;
            }
            let at = to_user(xf, info, page, p);
            let (w, h) = tool.default_size();
            let join = prep.selected.as_ref().and_then(|(n, _)| form.iter().find(|f| &f.name == n));
            prep.select_added = Some(form.len());
            let rect = fit_to_line(tool, at, w, h, prep.lines(page));
            view.pending_edit = Some(Edit::AddField { page, rect, kind: tool.new_field(join), name: None });
            out.placed = true;
        }
        return out;
    }
    if resp.double_clicked() && hit.is_some() && !ui.input(|i| i.modifiers.shift || i.modifiers.command) {
        out.consumed = true;
        out.properties = true;
        return out;
    }
    if resp.clicked() && (held || free) {
        let extend = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        match hit {
            // Shift/⌘-click adds or removes a field from the selection.
            Some((f, wi)) => {
                prep.select((f.name.clone(), wi), extend);
                out.consumed = true;
            }
            None if !held => {
                prep.selected = None;
                prep.also.clear();
            }
            None => out.consumed = true,
        }
    }
    out.consumed |= held;
    out
}

/// A right-click on widget `widget` of field `field` (the top hit there, [`hit`]): the field is
/// selected, so the menu acts on it. Part of a selection of several, it becomes the anchor the
/// others line up with. Not while a field is dragged or a rectangle drawn: the release acts on
/// the selection the drag began with.
pub(crate) fn context(form: &[FormField], field: usize, widget: usize, view: &mut DocView) {
    let Some(f) = form.get(field) else { return };
    let key = (f.name.clone(), widget);
    let prep = &mut view.prepare;
    if prep.grab.is_some() || prep.ignore_release {
        return;
    }
    if let Some(i) = prep.also.iter().position(|k| *k == key) {
        prep.also.remove(i);
        if let Some(old) = prep.selected.replace(key) {
            prep.also.push(old);
        }
    } else if prep.selected.as_ref() != Some(&key) {
        prep.selected = Some(key);
        prep.also.clear();
    }
}

/// Millimetres in PDF points.
const PT_PER_MM: f64 = 72.0 / 25.4;

/// Typage: where a widget is, in millimetres from the top-left corner of its page's visible
/// area (the crop box): the left edge across, the top edge down.
pub fn position_mm(form: &[FormField], info: &DocInfo, key: &(String, usize)) -> Option<[f64; 2]> {
    let w = form.iter().find(|f| f.name == key.0)?.widgets.get(key.1)?;
    let crop = info.pages.get(w.page?)?.crop.map(f64::from);
    Some([(w.rect[0] - crop[0]) / PT_PER_MM, (crop[3] - w.rect[3]) / PT_PER_MM])
}

/// Typage: put every widget of `keys` at the same place across (`x`, its left edge) and/or down
/// (`y`, its top edge), in millimetres from the top-left corner of its page; each keeps its size.
/// One undoable step; `None` when nothing moves.
pub fn place_at(form: &[FormField], info: &DocInfo, keys: &[(String, usize)], x: Option<f64>, y: Option<f64>) -> Option<Edit> {
    let mut edits = Vec::new();
    for (name, wi) in keys {
        let Some(w) = form.iter().find(|f| &f.name == name).and_then(|f| f.widgets.get(*wi)) else { continue };
        let Some(crop) = w.page.and_then(|p| info.pages.get(p)).map(|p| p.crop.map(f64::from)) else { continue };
        let r = w.rect;
        let (width, height) = (r[2] - r[0], r[3] - r[1]);
        let left = x.filter(|v| v.is_finite()).map_or(r[0], |v| crop[0] + v * PT_PER_MM);
        let top = y.filter(|v| v.is_finite()).map_or(r[3], |v| crop[3] - v * PT_PER_MM);
        let nr = [left, top - height, left + width, top];
        if r.iter().zip(&nr).any(|(a, b)| (a - b).abs() > 1e-6) {
            edits.push(Edit::SetFieldProps { name: name.clone(), props: Box::new(FieldProps { rect: Some((*wi, nr)), ..Default::default() }) });
        }
    }
    (!edits.is_empty()).then(|| Edit::Batch { label: "Place fields".into(), edits })
}

/// The rect of widget `key` and its page.
fn widget_at(form: &[FormField], key: &(String, usize)) -> Option<([f64; 4], usize)> {
    let w = form.iter().find(|f| f.name == key.0)?.widgets.get(key.1)?;
    Some((w.rect, w.page?))
}

/// Typage: a widget's width and height in millimetres.
pub fn size_mm(form: &[FormField], key: &(String, usize)) -> Option<[f64; 2]> {
    let (r, _) = widget_at(form, key)?;
    Some([(r[2] - r[0]) / PT_PER_MM, (r[3] - r[1]) / PT_PER_MM])
}

fn set_rects(label: &str, moves: Vec<((String, usize), [f64; 4])>, form: &[FormField]) -> Option<Edit> {
    let edits: Vec<Edit> = moves
        .into_iter()
        .filter(|(k, nr)| widget_at(form, k).is_some_and(|(r, _)| r.iter().zip(nr).any(|(a, b)| (a - b).abs() > 1e-6)))
        .map(|((name, wi), rect)| Edit::SetFieldProps { name, props: Box::new(FieldProps { rect: Some((wi, rect)), ..Default::default() }) })
        .collect();
    (!edits.is_empty()).then(|| Edit::Batch { label: label.into(), edits })
}

/// Typage: give every widget of `keys` this width and/or height (millimetres, at least 2); each
/// keeps its top-left corner.
pub fn resize_to(form: &[FormField], keys: &[(String, usize)], w: Option<f64>, h: Option<f64>) -> Option<Edit> {
    let pt = |v: Option<f64>| v.filter(|v| v.is_finite()).map(|v| v.max(2.0) * PT_PER_MM);
    let (w, h) = (pt(w), pt(h));
    let moves = keys
        .iter()
        .filter_map(|k| {
            let (r, _) = widget_at(form, k)?;
            let width = w.unwrap_or(r[2] - r[0]);
            let height = h.unwrap_or(r[3] - r[1]);
            Some((k.clone(), [r[0], r[3] - height, r[0] + width, r[3]]))
        })
        .collect();
    set_rects("Resize fields", moves, form)
}

/// Typage: the same gap (millimetres) between every widget of `keys`, page by page: in a column
/// (`column`, top to bottom, each keeping its X) or in a row (left to right, each keeping its Y).
/// The first stays where it is.
pub fn space_out(form: &[FormField], keys: &[(String, usize)], gap_mm: f64, column: bool) -> Option<Edit> {
    if !gap_mm.is_finite() {
        return None;
    }
    let gap = gap_mm * PT_PER_MM;
    let mut items: Vec<((String, usize), [f64; 4], usize)> = keys.iter().filter_map(|k| widget_at(form, k).map(|(r, p)| (k.clone(), r, p))).collect();
    items.sort_by(|a, b| a.2.cmp(&b.2).then(if column { b.1[3].total_cmp(&a.1[3]) } else { a.1[0].total_cmp(&b.1[0]) }));
    let mut moves = Vec::new();
    let mut prev: Option<([f64; 4], usize)> = None;
    for (k, r, page) in items {
        let nr = match prev.filter(|(_, p)| *p == page) {
            Some((pr, _)) if column => {
                let top = pr[1] - gap;
                [r[0], top - (r[3] - r[1]), r[2], top]
            }
            Some((pr, _)) => {
                let left = pr[2] + gap;
                [left, r[1], left + (r[2] - r[0]), r[3]]
            }
            None => r,
        };
        prev = Some((nr, page));
        moves.push((k, nr));
    }
    set_rects("Space fields", moves, form)
}

/// The kind of field a copy of `f` is: the same type, choices and options.
fn same_kind(f: &FormField, taken: &mut Vec<String>) -> NewField {
    match f.kind {
        FormFieldKind::Text => NewField::Text { multiline: f.flags & field_flags::MULTILINE != 0 },
        FormFieldKind::CheckBox => NewField::CheckBox,
        FormFieldKind::Radio => {
            let export = (1..=u64::MAX).map(|i| format!("Choice{i}")).find(|c| !taken.contains(c)).unwrap_or_else(|| "Choice".into());
            taken.push(export.clone());
            NewField::Radio { group: Some(f.name.clone()), export }
        }
        FormFieldKind::PushButton => NewField::Button { caption: String::new() },
        FormFieldKind::Combo => NewField::Combo { options: f.options.iter().map(|(_, t)| t.clone()).collect(), editable: f.flags & field_flags::EDIT != 0 },
        FormFieldKind::List => NewField::List { options: f.options.iter().map(|(_, t)| t.clone()).collect(), multi: f.flags & field_flags::MULTI_SELECT != 0 },
        FormFieldKind::Signature => NewField::Signature,
    }
}

/// Typage: `count` new fields like widget `key` (same type and size), every `step_mm`
/// millimetres from it, downward (`down`) or to the right; those that would leave the page are
/// not made. A radio button's copies join its group, each with its own choice.
pub fn repeat_field(form: &[FormField], info: &DocInfo, key: &(String, usize), count: usize, step_mm: f64, down: bool) -> Option<Edit> {
    let f = form.iter().find(|f| f.name == key.0)?;
    let (r, page) = widget_at(form, key)?;
    let crop = info.pages.get(page)?.crop.map(f64::from);
    if !step_mm.is_finite() || step_mm <= 0.0 {
        return None;
    }
    let step = step_mm * PT_PER_MM;
    let mut taken: Vec<String> = f.widgets.iter().filter_map(|w| w.on_state.clone()).collect();
    let mut edits = Vec::new();
    for i in 1..=count.min(200) {
        let off = step * i as f64;
        let rect = if down { [r[0], r[1] - off, r[2], r[3] - off] } else { [r[0] + off, r[1], r[2] + off, r[3]] };
        if rect[1] < crop[1] - 0.5 || rect[2] > crop[2] + 0.5 {
            break;
        }
        edits.push(Edit::AddField { page, rect, kind: same_kind(f, &mut taken), name: None });
    }
    (!edits.is_empty()).then(|| Edit::Batch { label: "Repeat field".into(), edits })
}

/// Align, Center, Distribute and Set Fields to Same Size (Prepare a form, several fields
/// selected).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrange {
    AlignLeft,
    AlignRight,
    AlignTop,
    AlignBottom,
    /// Centres on one vertical line (the anchor's).
    AlignCenterH,
    /// Centres on one horizontal line.
    AlignCenterV,
    DistributeH,
    DistributeV,
    SameWidth,
    SameHeight,
    SameSize,
}

impl Arrange {
    pub fn label(self) -> &'static str {
        match self {
            Arrange::AlignLeft | Arrange::AlignRight | Arrange::AlignTop | Arrange::AlignBottom | Arrange::AlignCenterH | Arrange::AlignCenterV => {
                "Align fields"
            }
            Arrange::DistributeH | Arrange::DistributeV => "Distribute fields",
            Arrange::SameWidth | Arrange::SameHeight | Arrange::SameSize => "Match field sizes",
        }
    }
}

/// The edits that arrange the selected widgets (user space; the anchor stays put).
pub fn arrange(form: &[FormField], anchor: &(String, usize), others: &[(String, usize)], op: Arrange) -> Option<Edit> {
    let rect_of = |k: &(String, usize)| form.iter().find(|f| f.name == k.0).and_then(|f| f.widgets.get(k.1)).map(|w| w.rect);
    let a = rect_of(anchor)?;
    let mut items: Vec<((String, usize), [f64; 4])> = others.iter().filter_map(|k| rect_of(k).map(|r| (k.clone(), r))).collect();
    if items.is_empty() {
        return None;
    }
    let (aw, ah) = (a[2] - a[0], a[3] - a[1]);
    let mut moved: Vec<((String, usize), [f64; 4])> = Vec::new();
    match op {
        Arrange::DistributeH | Arrange::DistributeV => {
            // Even gaps between all selected fields (the outermost stay).
            items.push((anchor.clone(), a));
            if items.len() < 3 {
                return None;
            }
            let horiz = op == Arrange::DistributeH;
            items.sort_by(|x, y| if horiz { x.1[0].total_cmp(&y.1[0]) } else { y.1[3].total_cmp(&x.1[3]) });
            let size = |r: &[f64; 4]| if horiz { r[2] - r[0] } else { r[3] - r[1] };
            let (first, last) = (items[0].1, items[items.len() - 1].1);
            let span = if horiz { last[2] - first[0] } else { first[3] - last[1] };
            let total: f64 = items.iter().map(|(_, r)| size(r)).sum();
            let gap = (span - total) / (items.len() - 1) as f64;
            let mut at = if horiz { first[0] } else { first[3] };
            for (k, r) in &items {
                let s = size(r);
                let nr = if horiz { [at, r[1], at + s, r[3]] } else { [r[0], at - s, r[2], at] };
                at = if horiz { at + s + gap } else { at - s - gap };
                moved.push((k.clone(), nr));
            }
        }
        _ => {
            for (k, r) in items {
                let (w, h) = (r[2] - r[0], r[3] - r[1]);
                let nr = match op {
                    Arrange::AlignLeft => [a[0], r[1], a[0] + w, r[3]],
                    Arrange::AlignRight => [a[2] - w, r[1], a[2], r[3]],
                    Arrange::AlignTop => [r[0], a[3] - h, r[2], a[3]],
                    Arrange::AlignBottom => [r[0], a[1], r[2], a[1] + h],
                    Arrange::AlignCenterH => {
                        let cx = (a[0] + a[2]) / 2.0;
                        [cx - w / 2.0, r[1], cx + w / 2.0, r[3]]
                    }
                    Arrange::AlignCenterV => {
                        let cy = (a[1] + a[3]) / 2.0;
                        [r[0], cy - h / 2.0, r[2], cy + h / 2.0]
                    }
                    Arrange::SameWidth => [r[0], r[1], r[0] + aw, r[3]],
                    Arrange::SameHeight => [r[0], r[3] - ah, r[2], r[3]],
                    _ => [r[0], r[3] - ah, r[0] + aw, r[3]],
                };
                moved.push((k, nr));
            }
        }
    }
    let edits: Vec<Edit> = moved
        .into_iter()
        .filter(|(k, nr)| rect_of(k).is_some_and(|r| r.iter().zip(nr).any(|(x, y)| (x - y).abs() > 1e-6)))
        .map(|((name, wi), rect)| Edit::SetFieldProps { name, props: Box::new(FieldProps { rect: Some((wi, rect)), ..Default::default() }) })
        .collect();
    (!edits.is_empty()).then(|| Edit::Batch { label: op.label().into(), edits })
}

/// Fields with their light-blue fill and name tags, the selection with its handles, and the
/// rectangle being drawn or dragged to the pages' `pointer`.
pub(crate) fn paint_page(cx: PageToolContext<'_>, form: &[FormField], tab_order: &[(usize, usize)], view: &DocView) {
    let PageToolContext { ui, xf, page, info, ptr, .. } = cx;
    let painter = ui.painter();
    let pointer = ptr.pos;
    let prep = &view.prepare;
    let grab = prep.grab.filter(|(gp, ..)| *gp == page);
    let zoom = xf.zoom().clamp(0.5, 3.0);
    let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
    let mut guides = (None, None);
    // Typage: while the selected field is moved, the other selected fields follow it.
    let follow = match (grab, pointer, prep.selected.as_ref()) {
        (Some((_, g @ Grab::Move(_), start)), Some(p), Some((n, i))) => form.iter().find(|f| &f.name == n).and_then(|f| f.widgets.get(*i)).map(|w| {
            let from = screen_rect(xf, info, page, w.rect);
            moved(xf, info, page, form, prep, w.rect, Drag { grab: g, delta: p - start, shift, alt }).0.min - from.min
        }),
        _ => None,
    };
    for f in form {
        for (wi, w) in f.widgets.iter().enumerate().filter(|(_, w)| w.page == Some(page)) {
            let mut r = screen_rect(xf, info, page, w.rect);
            let primary = prep.selected.as_ref().is_some_and(|(n, i)| n == &f.name && *i == wi);
            let also = prep.also.iter().any(|(n, i)| n == &f.name && *i == wi);
            let selected = primary || also;
            if also && let Some(d) = follow {
                r = r.translate(d);
            }
            if primary && let (Some((_, g, start)), Some(p)) = (grab, pointer) {
                let (moved_to, gx, gy) = moved(xf, info, page, form, prep, w.rect, Drag { grab: g, delta: p - start, shift, alt });
                r = moved_to;
                guides = (gx, gy);
            }
            painter.rect_filled(r, CornerRadius::ZERO, FIELD_FILL);
            painter.rect_stroke(
                r,
                CornerRadius::ZERO,
                Stroke::new(1.0, if selected { SELECT_BLUE } else { Color32::from_gray(90) }),
                egui::StrokeKind::Inside,
            );
            // The name tag: white text on black, clipped to the field.
            // The full name, as Acrobat shows it: MASTER.first, not first (#2696).
            let label = f.name.as_str();
            let font = theme::regular((9.0 * zoom).clamp(7.0, 13.0));
            let galley = painter.layout_no_wrap(label.to_string(), font, Color32::WHITE);
            let size = galley.size() + vec2(6.0, 2.0);
            let tag = Rect::from_center_size(r.center(), size);
            let clip = painter.clip_rect().intersect(r);
            let p2 = painter.with_clip_rect(clip);
            p2.rect_filled(tag, CornerRadius::same(1), if selected { SELECT_BLUE } else { Color32::BLACK });
            p2.galley(tag.min + vec2(3.0, 1.0), galley, Color32::WHITE);
            if selected {
                painter.rect_stroke(r.expand(1.0), CornerRadius::ZERO, Stroke::new(2.0, SELECT_BLUE), egui::StrokeKind::Outside);
            }
            if primary {
                for (c, ..) in handles(r) {
                    painter.circle(c, 3.5, Color32::WHITE, Stroke::new(1.5, SELECT_BLUE));
                }
            }
        }
    }
    if prep.show_tab_numbers {
        let mut placed = Vec::new();
        for (number, (fi, wi)) in tab_order.iter().copied().enumerate() {
            let Some(field) = form.get(fi) else { continue };
            let Some(widget) = field.widgets.get(wi) else { continue };
            if widget.page != Some(page) {
                continue;
            }
            let mut r = screen_rect(xf, info, page, widget.rect);
            let selected = prep.selected.as_ref().is_some_and(|(name, index)| name == &field.name && *index == wi);
            if selected && let (Some((_, grab, start)), Some(pointer)) = (grab, pointer) {
                r = moved(xf, info, page, form, prep, widget.rect, Drag { grab, delta: pointer - start, shift, alt }).0;
            }
            let label = number.saturating_add(1).to_string();
            let font = theme::semibold((10.0 * zoom).clamp(8.0, 14.0));
            let galley = painter.layout_no_wrap(label, font, Color32::WHITE);
            let Some(badge) = place_tab_badge(r, xf.rect, galley.size() + vec2(8.0, 5.0), &placed) else { continue };
            placed.push(badge);
            let clipped = painter.with_clip_rect(painter.clip_rect().intersect(xf.rect));
            clipped.rect_filled(badge, CornerRadius::same(3), SELECT_BLUE);
            clipped.galley(badge.min + vec2(4.0, 2.0), galley, Color32::WHITE);
        }
    }
    // Typage: the guides of a field lined up with another while it moves.
    if let Some(crop) = info.pages.get(page).map(|p| p.crop.map(f64::from)) {
        let guide = Stroke::new(1.0, Color32::from_rgb(0xd0, 0x1f, 0x8c));
        let clipped = painter.with_clip_rect(painter.clip_rect().intersect(xf.rect));
        if let Some(x) = guides.0 {
            let line = screen_rect(xf, info, page, [x, crop[1], x, crop[3]]);
            clipped.extend(egui::Shape::dashed_line(&[line.min, line.max], guide, 5.0, 3.0));
        }
        if let Some(y) = guides.1 {
            let line = screen_rect(xf, info, page, [crop[0], y, crop[2], y]);
            clipped.extend(egui::Shape::dashed_line(&[line.min, line.max], guide, 5.0, 3.0));
        }
    }
    if let (Some((_, Grab::Draw(from) | Grab::Select(from), _)), Some(p)) = (grab, pointer) {
        let r = Rect::from_two_pos(from, p).intersect(xf.rect);
        painter.rect_filled(r, CornerRadius::ZERO, FIELD_FILL);
        painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0, SELECT_BLUE), egui::StrokeKind::Inside);
    }
}

/// Delete the selected field and every field selected with it (#95), as one undoable step, and
/// clear the selection. Each selection is one widget, so selecting one radio button of a group,
/// or one copy of a duplicated field, deletes only that one, as in Acrobat (#4609); a field's
/// last widget takes the field with it.
pub(crate) fn delete_selected(view: &mut DocView) -> Option<Edit> {
    let first = view.prepare.selected.take()?;
    let mut picked = vec![first];
    for w in std::mem::take(&mut view.prepare.also) {
        if !picked.contains(&w) {
            picked.push(w);
        }
    }
    // A field's later widgets first, so the indices of the ones still to go don't shift.
    picked.sort_by_key(|w| std::cmp::Reverse(w.1));
    if picked.len() == 1 {
        return picked.pop().map(|(name, widget)| Edit::DeleteWidget { name, widget });
    }
    let label = format!("Delete {} fields", picked.len());
    Some(Edit::Batch { label, edits: picked.into_iter().map(|(name, widget)| Edit::DeleteWidget { name, widget }).collect() })
}

/// The arrow keys move the selected field a point, Shift and an arrow ten points, as in Acrobat,
/// as the object nudge does (`object_ui::nudge_keys`) and as dragging it does (#2608). The keys
/// are consumed before the view turns the page with them; one press is one undo step.
pub(crate) fn nudge_keys(ctx: &egui::Context, keys: PageKeys, view: &mut DocView, doc: &Document) {
    if ctx.egui_wants_keyboard_input() || view.prepare.grab.is_some() {
        return;
    }
    let Some((name, wi)) = view.prepare.selected.clone() else { return };
    let Some(w) = doc.form.iter().find(|f| f.name == name).and_then(|f| f.widgets.get(wi)) else { return };
    let Some(page) = w.page else { return };
    let Some(xf) = view.page_xform(page) else { return };
    use egui::Key;
    let mut step = egui::Vec2::ZERO;
    // Only an arrow pressed alone or with Shift, judged by each press's own modifiers (the
    // frame's can differ when a key is let go in the same frame). Alt+← / Alt+→ go back and
    // forward through the view history (#3632) and Alt+↑ / ↓ is Calculation order's move.
    keys.take_presses(ctx, |key, modifiers| {
        if modifiers.alt || modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
            return false;
        }
        let direction = match key {
            Key::ArrowLeft => egui::vec2(-1.0, 0.0),
            Key::ArrowRight => egui::vec2(1.0, 0.0),
            Key::ArrowUp => egui::vec2(0.0, -1.0),
            Key::ArrowDown => egui::vec2(0.0, 1.0),
            _ => return false,
        };
        step += direction * if modifiers.shift { 10.0 } else { 1.0 };
        true
    });
    if step == egui::Vec2::ZERO {
        return;
    }
    // A point in view space whatever the zoom and whatever way the view is turned; the page's own
    // rotation turns it into the user-space move the widget's rect is stored in.
    let c = xf.rect.center();
    let unit = |d: egui::Vec2| {
        let (a, b) = (xf.screen_to_view(c), xf.screen_to_view(c + d));
        let v = egui::vec2(b.0 - a.0, b.1 - a.1);
        if v.length() > 0.0 { v / v.length() } else { egui::Vec2::ZERO }
    };
    let delta = unit(egui::vec2(1.0, 0.0)) * step.x + unit(egui::vec2(0.0, 1.0)) * step.y;
    let Ok(offset) = doc.object_move_offset(page, [f64::from(delta.x), f64::from(delta.y)]) else { return };
    // Typage: every selected field moves by the same amount, as one undo step.
    let mut keys = vec![(name, wi)];
    keys.extend(view.prepare.also.iter().cloned());
    view.pending_edit = one_or_batch("Move fields", carried(&doc.form, &keys, offset, |_| true));
}

/// Typage: the edits that move the widgets `keys` by `d` (user space), those `on` lets through.
fn carried(form: &[FormField], keys: &[(String, usize)], d: [f64; 2], on: impl Fn(usize) -> bool) -> Vec<Edit> {
    keys.iter()
        .filter_map(|(n, wi)| {
            let w = form.iter().find(|f| &f.name == n)?.widgets.get(*wi)?;
            w.page.filter(|p| on(*p))?;
            let r = w.rect;
            let rect = [r[0] + d[0], r[1] + d[1], r[2] + d[0], r[3] + d[1]];
            Some(Edit::SetFieldProps { name: n.clone(), props: Box::new(FieldProps { rect: Some((*wi, rect)), ..Default::default() }) })
        })
        .collect()
}

/// Typage: one edit as it is, several as one undo step called `label`.
fn one_or_batch(label: &str, mut edits: Vec<Edit>) -> Option<Edit> {
    if edits.len() > 1 { Some(Edit::Batch { label: label.into(), edits }) } else { edits.pop() }
}

/// Delete removes the selected fields; Escape clears the selection.
pub(crate) fn select_all(view: &mut DocView, form: &[FormField]) {
    let mut selected =
        form.iter().flat_map(|f| f.widgets.iter().enumerate().filter(|(_, w)| w.page == Some(view.current)).map(|(wi, _)| (f.name.clone(), wi)));
    view.prepare.selected = selected.next();
    view.prepare.also = selected.collect();
}

fn cancel_marquee(prep: &mut PrepareView) {
    prep.grab = None;
    prep.ignore_release = true;
    if let Some(before) = prep.marquee_before.take() {
        let mut before = before.into_iter();
        prep.selected = before.next();
        prep.also = before.collect();
    }
}

/// Delete removes the selected fields and Escape deselects them, while no text field has focus and
/// nothing is over the pages.
pub(crate) fn keys(ctx: &egui::Context, keys: PageKeys, view: &mut DocView) {
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    if view.prepare.marquee_before.is_some() && keys.take(ctx, egui::Key::Escape) {
        cancel_marquee(&mut view.prepare);
        return;
    }
    if view.prepare.selected.is_none() {
        return;
    }
    let del = keys.pressed(ctx, egui::Key::Delete) || keys.pressed(ctx, egui::Key::Backspace);
    if del {
        view.pending_edit = delete_selected(view);
    } else if keys.pressed(ctx, egui::Key::Escape) {
        view.prepare.selected = None;
        view.prepare.also.clear();
    }
}

/// After an Add field edit: select the new field (the form's last).
pub(crate) fn after_refresh(view: &mut DocView, form: &[FormField]) {
    view.prepare.also.retain(|(name, wi)| form.iter().any(|f| &f.name == name && *wi < f.widgets.len()));
    if let Some(n) = view.prepare.select_added.take() {
        if form.len() > n
            && let Some(f) = form.last()
        {
            view.prepare.selected = Some((f.name.clone(), 0));
        } else if let Some((name, _)) = &view.prepare.selected
            && let Some(f) = form.iter().find(|f| &f.name == name)
        {
            // A radio button joined the selected group: select the new button.
            view.prepare.selected = Some((f.name.clone(), f.widgets.len().saturating_sub(1)));
        }
    }
    if let Some((name, wi)) = &view.prepare.selected
        && !form.iter().any(|f| &f.name == name && *wi < f.widgets.len())
    {
        view.prepare.selected = None;
    }
}

#[cfg(test)]
mod tests {
    use egui::pos2;

    use super::*;

    /// Typage: a moved field settles on the grid, but lining up with a field near it wins and
    /// shows a guide; a Shift-move leaves its other direction alone.
    #[test]
    fn a_moved_field_settles_on_the_grid_or_on_its_neighbour() {
        let crop = [0.0, 0.0, 595.0, 842.0];
        let grid = PT_PER_MM * 5.0;
        let snap = Snap::default();
        let (r, gx, gy) = snap_rect([31.0, 700.0, 91.0, 720.0], &[], &[], crop, snap, 4.0, None);
        let on_grid = |v: f64| ((v / grid) - (v / grid).round()).abs() < 1e-9;
        assert!(on_grid(r[0]) && on_grid(crop[3] - r[3]), "{r:?}");
        assert_eq!((gx, gy), (None, None));
        assert!((r[2] - r[0] - 60.0).abs() < 1e-9, "the size is kept");
        let other = [100.0, 500.0, 160.0, 520.0];
        let (r, gx, _) = snap_rect([102.5, 600.0, 162.5, 620.0], &[other], &[], crop, snap, 4.0, None);
        assert_eq!((r[0], gx), (100.0, Some(100.0)), "lined up with the field above");
        let (r, _, gy) = snap_rect([31.0, 703.0, 91.0, 723.0], &[], &[], crop, snap, 4.0, Some(Axis::Horizontal));
        assert_eq!((r[1], r[3], gy), (703.0, 723.0, None), "a horizontal move keeps its height");
        let off = Snap { grid: false, neighbours: false, ..snap };
        assert_eq!(snap_rect([31.0, 703.0, 91.0, 723.0], &[other], &[], crop, off, 4.0, None).0, [31.0, 703.0, 91.0, 723.0]);
        // A resize by the bottom-right corner: that corner settles, the top-left stays.
        let (r, gx, _) = snap_corner([40.0, 600.0, 158.0, 640.0], &[other], &[], crop, snap, 4.0, false, false);
        assert_eq!((r[0], r[3], r[2], gx), (40.0, 640.0, 160.0, Some(160.0)), "the right edge meets the other field's");
        assert!(on_grid(crop[3] - r[1]), "the bottom edge on the grid: {r:?}");
    }

    /// Typage: a radio button moved near a column of others joins the column (same left edge)
    /// and keeps the gap they have between them, rather than settling beside them.
    #[test]
    fn a_radio_button_falls_into_the_column_with_the_same_gap() {
        let crop = [0.0, 0.0, 595.0, 842.0];
        let snap = Snap { grid: false, ..Snap::default() };
        let column = [[100.0, 500.0, 114.0, 514.0], [100.0, 480.0, 114.0, 494.0]];
        let (r, gx, gy) = snap_rect([102.0, 458.0, 116.0, 472.0], &column, &[], crop, snap, 4.0, None);
        assert_eq!((r[0], gx), (100.0, Some(100.0)), "in the column: {r:?}");
        assert!((r[3] - 474.0).abs() < 1e-9 && gy.is_some(), "the same 6 pt gap under the last button: {r:?}");
    }

    /// Typage: a field moved next to a line of text takes the line's middle, and a field placed by
    /// a click beside a line takes the line's height.
    #[test]
    fn fields_settle_on_a_line_of_text() {
        let crop = [0.0, 0.0, 595.0, 842.0];
        let snap = Snap { grid: false, ..Snap::default() };
        let line = [72.0, 600.0, 250.0, 612.0];
        let (r, _, gy) = snap_rect([260.0, 598.0, 400.0, 616.0], &[], &[line], crop, snap, 4.0, None);
        assert!(((r[1] + r[3]) / 2.0 - 606.0).abs() < 1e-9 && gy.is_some(), "on the line's middle: {r:?}");
        let placed = fit_to_line(FieldTool::Text, [260.0, 615.0], 144.0, 22.0, &[line]);
        assert!(placed[3] - placed[1] < 22.0 && placed[3] - placed[1] >= 12.0, "about the line's height: {placed:?}");
        assert!(((placed[1] + placed[3]) / 2.0 - 606.0).abs() < 1e-9, "on the line: {placed:?}");
        let far = fit_to_line(FieldTool::Text, [260.0, 300.0], 144.0, 22.0, &[line]);
        assert_eq!(far, [260.0, 278.0, 404.0, 300.0], "away from text, the tool's own size");
    }

    #[test]
    fn corner_drags_stretch_freely_and_keep_proportions_with_shift() {
        let r = Rect::from_min_max(pos2(100.0, 100.0), pos2(196.0, 132.0));
        let free = dragged(r, Grab::Corner(false, false), vec2(24.0, 0.0), false);
        assert_eq!(free, Rect::from_min_max(pos2(100.0, 100.0), pos2(220.0, 132.0)));
        for (left, top) in [(true, true), (false, true), (true, false), (false, false)] {
            let d = vec2(if left { -48.0 } else { 48.0 }, 0.0);
            let out = dragged(r, Grab::Corner(left, top), d, true);
            assert!((out.width() / out.height() - 3.0).abs() < 0.001, "{left} {top}: {out:?}");
            // The opposite corner stays put.
            assert_eq!(if left { out.max.x } else { out.min.x }, if left { r.max.x } else { r.min.x });
            assert_eq!(if top { out.max.y } else { out.min.y }, if top { r.max.y } else { r.min.y });
        }
        assert_eq!(dragged(r, Grab::Move(None), vec2(5.0, 6.0), false), r.translate(vec2(5.0, 6.0)));
    }

    /// Shift keeps a move to one axis: whichever the drag has gone further along, so the field
    /// follows the pointer's main direction and never drifts on the other.
    #[test]
    fn shift_keeps_a_move_horizontal_or_vertical() {
        let r = Rect::from_min_max(pos2(100.0, 100.0), pos2(196.0, 132.0));
        assert_eq!(dragged(r, Grab::Move(None), vec2(40.0, 6.0), true), r.translate(vec2(40.0, 0.0)), "mostly right");
        assert_eq!(dragged(r, Grab::Move(None), vec2(-40.0, 6.0), true), r.translate(vec2(-40.0, 0.0)), "mostly left");
        assert_eq!(dragged(r, Grab::Move(None), vec2(5.0, -30.0), true), r.translate(vec2(0.0, -30.0)), "mostly up");
        assert_eq!(dragged(r, Grab::Move(None), vec2(-5.0, 30.0), true), r.translate(vec2(0.0, 30.0)), "mostly down");
        // Releasing Shift moves freely again.
        assert_eq!(dragged(r, Grab::Move(None), vec2(40.0, 6.0), false), r.translate(vec2(40.0, 6.0)));
        // A chosen axis holds even where the drag has gone further along the other one.
        assert_eq!(dragged(r, Grab::Move(Some(Axis::Horizontal)), vec2(40.0, 60.0), true), r.translate(vec2(40.0, 0.0)));
        assert_eq!(dragged(r, Grab::Move(Some(Axis::Vertical)), vec2(60.0, 40.0), true), r.translate(vec2(0.0, 40.0)));
        assert_eq!(dragged(r, Grab::Move(Some(Axis::Vertical)), vec2(60.0, 40.0), false), r.translate(vec2(60.0, 40.0)));
    }

    /// The axis is chosen once the drag has gone a few pixels with Shift held, kept while Shift
    /// stays down whichever way the drag then turns, and freed when Shift is let go.
    #[test]
    fn a_shift_move_locks_its_axis_until_shift_is_let_go() {
        assert_eq!(lock_axis(None, vec2(2.0, 1.0), true), None, "not yet past the jitter");
        let axis = lock_axis(None, vec2(40.0, 0.0), true);
        assert_eq!(axis, Some(Axis::Horizontal));
        assert_eq!(lock_axis(axis, vec2(40.0, 42.0), true), axis, "crossing the diagonal keeps it");
        assert_eq!(lock_axis(axis, vec2(0.0, 300.0), true), axis);
        assert_eq!(lock_axis(axis, vec2(40.0, 42.0), false), None, "Shift let go frees it");
        assert_eq!(lock_axis(None, vec2(40.0, 42.0), true), Some(Axis::Vertical), "and pressing it again chooses afresh");
        assert_eq!(lock_axis(None, vec2(f32::NAN, 0.0), true), None, "a non-finite delta chooses nothing");
    }

    #[test]
    fn tab_badge_rect_tracks_dragged_rect_and_clamps_to_page_edges() {
        let page = Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 80.0));
        let widget = Rect::from_min_size(pos2(30.0, 40.0), vec2(20.0, 15.0));
        let size = vec2(24.0, 14.0);
        let original = tab_badge_rect(widget, page, size).unwrap();
        let moved = dragged(widget, Grab::Move(None), vec2(12.0, 8.0), false);
        assert_eq!(tab_badge_rect(moved, page, size).unwrap().min, original.min + vec2(12.0, 8.0));

        let near_edge = Rect::from_min_size(pos2(100.0, 95.0), vec2(8.0, 8.0));
        let badge = tab_badge_rect(near_edge, page, size).unwrap();
        assert!(page.contains_rect(badge));
    }

    #[test]
    fn tab_badge_is_omitted_when_it_cannot_fit_on_the_page() {
        let page = Rect::from_min_size(pos2(10.0, 20.0), vec2(20.0, 12.0));
        let widget = Rect::from_min_size(pos2(10.0, 20.0), vec2(4.0, 4.0));
        assert_eq!(tab_badge_rect(widget, page, vec2(24.0, 14.0)), None);
    }

    #[test]
    fn tab_badges_near_the_right_edge_do_not_overlap() {
        let page = Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 80.0));
        let size = vec2(24.0, 14.0);
        let first_widget = Rect::from_min_size(pos2(104.0, 45.0), vec2(8.0, 8.0));
        let second_widget = Rect::from_min_size(pos2(106.0, 45.0), vec2(8.0, 8.0));
        let first = place_tab_badge(first_widget, page, size, &[]).unwrap();
        let second = place_tab_badge(second_widget, page, size, &[first]).unwrap();
        assert!(!first.intersects(second), "{first:?} overlaps {second:?}");
        assert!(page.contains_rect(first) && page.contains_rect(second));
    }
}

//! Typage: Typst annotations. The Typst tool is clicked on a page; the Typst editor opens in the
//! Tools pane, beside the page, with a code editor, ready-made boxes and a live preview under the
//! code; Validate turns the code into a stamp whose
//! appearance is the vector drawing and which keeps its code, so Edit Typst code opens it again.
//! The drawing is also saved as SVG on request. Typst runs inside the app: nothing is downloaded.

use std::sync::{Arc, Mutex, PoisonError};

use egui::{Align, Layout};
use pdfcraft_engine::{DocId, Edit, TypstPreview};

use crate::canvas::{DocView, PageToolContext};
use crate::page_cursor::Layer;
use crate::theme::Tokens;
use crate::{PdfCraftApp, widgets};

/// Pixels per point of the preview (sharp on high-density screens).
const PREVIEW_SCALE: f32 = 2.0;
/// How long typing pauses before the preview is compiled again, in seconds.
const PAUSE: f64 = 0.3;
/// The Tools pane is at least this wide while the Typst editor is in it, in points.
const EDITOR_WIDTH: f32 = 420.0;
/// The widest an annotation is before its lines wrap, in centimetres on the page: the range
/// offered and where it starts.
pub(crate) const MIN_WRAP_CM: f32 = 3.0;
pub(crate) const MAX_WRAP_CM: f32 = 25.0;
pub(crate) const DEFAULT_WRAP_CM: f32 = 9.0;

/// `cm` on the page, in points (user-space units).
fn wrap_points(cm: f32) -> f64 {
    f64::from(cm.clamp(MIN_WRAP_CM, MAX_WRAP_CM)) * 72.0 / 2.54
}

/// The width the preview wraps to, in points as Typst lays it out: the page width divided by
/// the size the annotation will have.
/// Typage: the size of Typst's text at scale 1, in points: the Size slider shows the scale as it.
pub(crate) const BASE_PT: f32 = 11.0;
pub(crate) const MIN_PT: f32 = 3.0;
pub(crate) const MIN_SCALE: f32 = MIN_PT / BASE_PT;
pub(crate) const MAX_SCALE: f32 = 4.0;

/// Typage: the Size slider, in points of text (`pt`), half a point at a time.
pub(crate) fn size_slider(pt: &mut f32) -> egui::Slider<'_> {
    // Steps count from the lowest end: whole points from 3 pt, so 11 pt is one of them.
    egui::Slider::new(pt, MIN_PT..=MAX_SCALE * BASE_PT)
        .step_by(0.5)
        .custom_formatter(|v, _| format!("{v:.1} pt"))
        .custom_parser(|s| s.trim().trim_end_matches("pt").trim().replace(',', ".").parse::<f64>().ok())
}

fn preview_max_width(cm: f32, scale: f32) -> f64 {
    wrap_points(cm) / f64::from(scale.clamp(0.05, 20.0))
}


/// Where the code goes when it is validated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TypstTarget {
    /// A new annotation whose top-left corner is `at` (user space) on `page`.
    New { page: usize, at: [f64; 2] },
    /// The Typst annotation at `(page, index)`, which keeps its place and size.
    Edit { page: usize, index: usize },
}

/// The ready-made boxes of `modeles.typ`: name, name shown, and the colour of its edge.
pub const BOXES: [(&str, &str, u32); 11] = [
    ("warning-box", "Warning", 0xc77700),
    ("danger-box", "Danger", 0xc0262d),
    ("info-box", "Information", 0x1f6fb2),
    ("note-box", "Note", 0x4b5563),
    ("tip-box", "Tip", 0x13795b),
    ("success-box", "Success", 0x2e7d32),
    ("important-box", "Important", 0x7b2cbf),
    ("example-box", "Example", 0x0e7490),
    ("definition-box", "Definition", 0x0e4f5c),
    ("theorem-box", "Theorem", 0x1e3a8a),
    ("code-box", "Code", 0x57606a),
];

/// What the Code button inserts: a code block in the code box.
const CODE_SNIPPET: (&str, &str) = ("#code-box[```\n", "\n```]");

/// Symbols the palette puts where the cursor is, as themselves (Typst reads them in text and in
/// formulas alike).
const SYMBOLS: [&str; 33] = [
    "α", "β", "γ", "δ", "ε", "θ", "λ", "μ", "π", "σ", "φ", "ω", "Δ", "Ω", "±", "×", "÷", "·", "≤", "≥", "≠", "≈", "∞", "→", "⇒", "⇔", "∈", "∀",
    "∃", "∂", "∇", "°", "…",
];

/// Formula pieces the palette puts where the cursor is: what its button shows (translated) and
/// the Typst code, put between `$` when the cursor is outside a formula.
const STRUCTURES: [(&str, &str); 15] = [
    ("a/b", "(a)/(b)"),
    ("√x", "sqrt(x)"),
    ("ⁿ√x", "root(n, x)"),
    ("xⁿ", "x^(n)"),
    ("xᵢ", "x_(i)"),
    ("Vector", "arrow(v)"),
    ("Integral", "integral_a^b f(x) dif x"),
    ("Sum", "sum_(i=1)^n"),
    ("Product", "product_(i=1)^n"),
    ("Limit", "lim_(x -> 0)"),
    ("Derivative", "(dif f)/(dif x)"),
    ("Absolute value", "abs(x)"),
    ("Parentheses", "lr(( x ))"),
    ("Matrix", "mat(1, 2; 3, 4)"),
    ("System", "cases(x + y = 1, x - y = 0)"),
];

/// The most templates kept, and the longest name.
const MAX_FAVORITES: usize = 200;
const MAX_FAVORITE_NAME: usize = 80;

/// The id of the code editor, to put a symbol where its cursor is.
fn code_editor_id() -> egui::Id {
    egui::Id::unique("pdf_best_typst_code")
}

/// Put something in the code where the editor's cursor is (at the end when it has none): `put`
/// gets the code and that character, and returns the character the cursor goes to.
fn put_at_cursor(ctx: &egui::Context, d: &mut TypstDraft, put: impl FnOnce(&mut String, usize) -> usize) {
    let id = code_editor_id();
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    let at = state.cursor.char_range().map_or(usize::MAX, |r| r.primary.index.0);
    let after = put(&mut d.code, at);
    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(after))));
    state.store(ctx, id);
    d.focus = true;
}

/// Put the box `name` at character `at` of `code` (past the end: at the end), empty, and return
/// the character inside its brackets, where its text goes.
fn insert_box(code: &mut String, at: usize, name: &str) -> usize {
    if name == "code-box" {
        return insert_empty(code, at, CODE_SNIPPET);
    }
    insert_empty(code, at, (&format!("#{name}["), "]"))
}

/// Put `open` and `close` in `code` at character `at` (past the end: at the end) with nothing
/// between them, and return the character between them, where the person types.
fn insert_empty(code: &mut String, at: usize, (open, close): (&str, &str)) -> usize {
    let byte = code.char_indices().nth(at).map_or(code.len(), |(b, _)| b);
    code.insert_str(byte, &format!("{open}{close}"));
    code[..byte].chars().count() + open.chars().count()
}

/// Letters a box key may use with Ctrl (⌘ on macOS): not those of Select all, Copy, Paste, Cut,
/// Undo and Redo, which the code editor needs.
const BOX_KEY_LETTERS: &str = "BDEFGHIJKLMNOPQRSTUW";

/// Ctrl (⌘ on macOS) and `letter`.
fn box_key(letter: char) -> Option<crate::keymap::Binding> {
    let key = egui::Key::from_name(&letter.to_string())?;
    Some(crate::keymap::Binding { command: true, shift: false, alt: false, mac_ctrl: false, key })
}

/// The box keys before any choice: Information, Danger, Note, Theorem and Example.
pub(crate) fn default_box_keys() -> Vec<(&'static str, crate::keymap::Binding)> {
    [("info-box", 'I'), ("danger-box", 'D'), ("note-box", 'N'), ("theorem-box", 'T'), ("example-box", 'E')]
        .into_iter()
        .filter_map(|(name, letter)| Some((name, box_key(letter)?)))
        .collect()
}

/// The box keys, for the settings: every box, with its key or `null`.
pub(crate) fn keys_to_json(keys: &[(&'static str, crate::keymap::Binding)]) -> serde_json::Value {
    let map = BOXES
        .iter()
        .map(|(name, ..)| ((*name).to_owned(), keys.iter().find(|(n, _)| n == name).map_or(serde_json::Value::Null, |(_, b)| b.to_text().into())))
        .collect();
    serde_json::Value::Object(map)
}

/// The box keys kept by [`keys_to_json`]; the defaults when none were kept. A key that is not a
/// box key, or a second box with the same key, is left out.
pub(crate) fn keys_from_json(v: &serde_json::Value) -> Vec<(&'static str, crate::keymap::Binding)> {
    let Some(map) = v.as_object() else { return default_box_keys() };
    let allowed: Vec<crate::keymap::Binding> = BOX_KEY_LETTERS.chars().filter_map(box_key).collect();
    let mut keys: Vec<(&'static str, crate::keymap::Binding)> = Vec::new();
    for (name, ..) in BOXES {
        let Some(b) = map.get(name).and_then(|k| k.as_str()).and_then(crate::keymap::Binding::parse) else { continue };
        if allowed.contains(&b) && !keys.iter().any(|(_, k)| *k == b) {
            keys.push((name, b));
        }
    }
    keys
}

/// The background of the boxes, for the settings.
pub(crate) fn fill_to_json() -> serde_json::Value {
    let f = pdfcraft_engine::typst::box_fill();
    serde_json::json!({"strength": f.strength, "all": f.all})
}

/// The background kept by [`fill_to_json`], in use from now on; the default when unreadable.
pub(crate) fn fill_from_json(v: &serde_json::Value) {
    let default = pdfcraft_engine::typst::BoxFill::default();
    let strength = v["strength"].as_u64().and_then(|s| u8::try_from(s).ok()).unwrap_or(default.strength);
    pdfcraft_engine::typst::set_box_fill(pdfcraft_engine::typst::BoxFill { strength, all: v["all"].as_bool().unwrap_or(default.all) });
}

/// The box keys, while the Typst editor shows the code: the box goes where the cursor is.
pub(crate) fn box_keys(app: &mut PdfCraftApp, ctx: &egui::Context) {
    if app.typst_draft.own.is_some() {
        return;
    }
    let hit = app.typst_keys.iter().find(|(_, b)| ctx.input_mut(|i| i.consume_key(b.modifiers(), b.key))).map(|(name, _)| *name);
    if let Some(name) = hit {
        put_at_cursor(ctx, &mut app.typst_draft, |code, at| insert_box(code, at, name));
    }
}

/// Whether the end of `before` is inside a formula: after an odd number of `$` (a `\$` is a
/// dollar sign, not a formula).
fn in_math(before: &str) -> bool {
    let (mut inside, mut escaped) = (false, false);
    for c in before.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '$' => inside = !inside,
            _ => {}
        }
    }
    inside
}

/// Put `snippet` in `code` at character `at` (past the end: at the end). A formula piece
/// (`structure`) outside a formula goes between `$`. Returns the character just after it.
fn insert_symbol(code: &mut String, at: usize, snippet: &str, structure: bool) -> usize {
    let byte = code.char_indices().nth(at).map_or(code.len(), |(b, _)| b);
    let text = if structure && !in_math(&code[..byte]) { format!("$ {snippet} $") } else { snippet.to_owned() };
    code.insert_str(byte, &text);
    code[..byte].chars().count() + text.chars().count()
}

/// A box's colour now: the one chosen for it, or its own.
pub(crate) fn box_rgb(name: &str, own: u32) -> [u8; 3] {
    pdfcraft_engine::typst::box_colors().into_iter().find(|(n, _)| *n == name).map_or_else(
        || {
            let [_, r, g, b] = own.to_be_bytes();
            [r, g, b]
        },
        |(_, c)| c,
    )
}

/// The box colours chosen, for the settings: each box name with its colour as `#rrggbb`.
pub(crate) fn colors_to_json() -> serde_json::Value {
    let map = pdfcraft_engine::typst::box_colors().into_iter().map(|(n, [r, g, b])| (n.to_owned(), format!("#{r:02x}{g:02x}{b:02x}").into())).collect();
    serde_json::Value::Object(map)
}

/// The box colours kept by [`colors_to_json`], in use from now on; unreadable ones are left out.
pub(crate) fn colors_from_json(v: &serde_json::Value) {
    let parse = |s: &str| -> Option<[u8; 3]> {
        let hex = s.strip_prefix('#').filter(|h| h.len() == 6)?;
        let n = u32::from_str_radix(hex, 16).ok()?;
        let [_, r, g, b] = n.to_be_bytes();
        Some([r, g, b])
    };
    let colors: Vec<(String, [u8; 3])> =
        v.as_object().map(|m| m.iter().filter_map(|(k, c)| Some((k.clone(), parse(c.as_str()?)?))).collect()).unwrap_or_default();
    pdfcraft_engine::typst::set_box_colors(&colors);
}

/// The templates, for the settings: a list of objects with a name and a code.
pub(crate) fn favorites_to_json(favorites: &[(String, String)]) -> serde_json::Value {
    favorites.iter().map(|(name, code)| serde_json::json!({"name": name, "code": code})).collect()
}

/// The templates kept by [`favorites_to_json`]; empty, too long or unreadable ones are left out.
pub(crate) fn favorites_from_json(v: &serde_json::Value) -> Vec<(String, String)> {
    let Some(list) = v.as_array() else { return Vec::new() };
    list.iter()
        .filter_map(|f| {
            let name = f["name"].as_str()?.trim();
            let code = f["code"].as_str()?;
            let ok = !name.is_empty() && name.chars().count() <= MAX_FAVORITE_NAME && !code.trim().is_empty() && code.len() <= pdfcraft_engine::typst::MAX_SOURCE;
            ok.then(|| (name.to_owned(), code.to_owned()))
        })
        .take(MAX_FAVORITES)
        .collect()
}

/// Keep `code` as the template `name`, in place of one of the same name. `false` when there is no
/// name or no code, or too many templates already.
fn keep_favorite(favorites: &mut Vec<(String, String)>, name: &str, code: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_FAVORITE_NAME || code.trim().is_empty() {
        return false;
    }
    if let Some(f) = favorites.iter_mut().find(|(n, _)| n == name) {
        f.1 = code.to_owned();
        return true;
    }
    if favorites.len() >= MAX_FAVORITES {
        return false;
    }
    favorites.push((name.to_owned(), code.to_owned()));
    true
}

type Outcome = Arc<Mutex<Option<Result<TypstPreview, String>>>>;

/// The code being written in the Typst window, and its preview.
#[derive(Default)]
pub struct TypstDraft {
    pub doc: Option<DocId>,
    pub target: Option<TypstTarget>,
    pub code: String,
    /// The size of a new annotation, 1.0 being Typst's own (a 12 pt formula stays 12 pt).
    pub scale: f32,
    /// Put the keyboard in the editor when the window opens.
    focus: bool,
    /// The code the preview below shows, and what it gave.
    shown_for: Option<String>,
    shown: Option<Result<Shown, String>>,
    texture: Option<egui::TextureHandle>,
    /// A compilation running in the background: its code and where it puts its result.
    job: Option<(String, Outcome)>,
    /// Typage: the width and line spacing the running compilation lays the code out with. One that
    /// changed meanwhile (a slider being dragged) compiles again as soon as it is done.
    job_layout: (Option<f64>, f64),
    /// When the code last changed (egui time), to wait for a pause in typing.
    changed_at: f64,
    last_code: String,
    /// The person's own definitions being edited (Customize…), in place of the code.
    own: Option<OwnDraft>,
    /// The name of the template being kept (Save as template…), while it is typed.
    fav_name: Option<String>,
    /// Where the annotation being edited is drawn (its corner, size and wrap width).
    place: Option<pdfcraft_engine::TypstLayout>,
    /// The Tools pane's width before the editor widened it, given back when it closes.
    width_before: Option<f32>,
    /// Typst note on selected words: the passage's rectangle and its quads (user space), which
    /// the new annotation is linked to and which is highlighted with it.
    pub link: Option<([f64; 4], Vec<[f64; 8]>)>,
    /// Typage: Enter was pressed on this code before its preview was ready: it is validated once
    /// the preview shows it, unless it fails to compile or is changed first.
    enter_for: Option<String>,
}

/// The person's own Typst functions, as they are being written.
struct OwnDraft {
    text: String,
    /// Why Save refused them.
    error: Option<String>,
}

/// A preview that compiled.
struct Shown {
    size: (f64, f64),
    svg: String,
    warnings: Vec<String>,
}

impl TypstDraft {
    fn new(doc: DocId, target: TypstTarget, code: String) -> Self {
        Self { doc: Some(doc), target: Some(target), code, scale: 1.0, focus: true, ..Self::default() }
    }

    /// Whether the Typst editor is open (in the Tools pane).
    pub fn is_open(&self) -> bool {
        self.doc.is_some()
    }

    /// Whether the preview shows the code as it is now, compiled without errors.
    pub fn ready(&self) -> bool {
        self.shown_for.as_deref() == Some(self.code.as_str()) && matches!(self.shown, Some(Ok(_)))
    }

    /// The SVG of the code as it is now, when it compiled.
    fn svg(&self) -> Option<String> {
        match (&self.shown, self.ready()) {
            (Some(Ok(s)), true) => Some(s.svg.clone()),
            _ => None,
        }
    }

    /// The drawing as it would go on page: its page, rectangle (user space), texture, and the
    /// annotation it replaces; None until it has compiled.
    /// `rotation`: each page's clockwise turn, as the drawing is turned with its page.
    fn live(&self, doc: DocId, rotation: impl Fn(usize) -> i64) -> Option<(usize, [f32; 4], egui::TextureId, Option<usize>)> {
        if self.doc != Some(doc) || self.own.is_some() {
            return None;
        }
        let (Some(Ok(shown)), Some(texture)) = (&self.shown, &self.texture) else { return None };
        let (page, at, scale, edited) = match self.target? {
            TypstTarget::New { page, at } => (page, at, f64::from(self.scale), None),
            TypstTarget::Edit { page, index } => {
                let p = self.place?;
                (page, p.at, f64::from(self.scale), Some(index))
            }
        };
        let (w, h) = (shown.size.0 * scale, shown.size.1 * scale);
        let rect = pdfcraft_engine::typst_rect(rotation(page), at, (w, h));
        Some((page, rect.map(|v| v as f32), texture.id(), edited))
    }

    /// Take a finished compilation, and start one once typing pauses.
    fn poll(&mut self, ctx: &egui::Context, max_width: Option<f64>) {
        let now = ctx.input(|i| i.time);
        if self.code != self.last_code {
            self.last_code = self.code.clone();
            self.changed_at = now;
        }
        if let Some((code, outcome)) = &self.job {
            let done = outcome.lock().unwrap_or_else(PoisonError::into_inner).take();
            match done {
                Some(result) => {
                    // Laid out for another width or spacing than now: shown, and done again.
                    let current = self.job_layout == (max_width, pdfcraft_engine::typst::leading());
                    self.shown_for = current.then(|| code.clone());
                    self.job = None;
                    match result {
                        Ok(p) => {
                            let size = [p.image.width as usize, p.image.height as usize];
                            let image = egui::ColorImage::from_rgba_premultiplied(size, &p.image.rgba);
                            self.texture = Some(ctx.load_texture("typst-preview", image, egui::TextureOptions::LINEAR));
                            self.shown = Some(Ok(Shown { size: p.size, svg: p.svg, warnings: p.warnings }));
                        }
                        Err(e) => self.shown = Some(Err(e)),
                    }
                }
                None => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    return;
                }
            }
        }
        if self.shown_for.as_deref() == Some(self.code.as_str()) {
            return;
        }
        let wait = PAUSE - (now - self.changed_at);
        if wait > 0.0 && self.shown_for.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        let code = self.code.clone();
        let outcome: Outcome = Arc::default();
        self.job = Some((code.clone(), outcome.clone()));
        self.job_layout = (max_width, pdfcraft_engine::typst::leading());
        compile_in_background(code, max_width, outcome, ctx.clone());
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
}

/// Typst runs off the UI thread, so long code never freezes the window.
#[cfg(not(target_arch = "wasm32"))]
fn compile_in_background(code: String, max_width: Option<f64>, outcome: Outcome, ctx: egui::Context) {
    let run = {
        let outcome = outcome.clone();
        move || {
            let result = pdfcraft_engine::typst_preview(&code, PREVIEW_SCALE, max_width);
            *outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
            ctx.request_repaint();
        }
    };
    if std::thread::Builder::new().name("typst-preview".into()).spawn(run).is_err() {
        *outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(Err("the preview could not start".into()));
    }
}

/// The browser build has no threads: the preview is compiled at once.
#[cfg(target_arch = "wasm32")]
fn compile_in_background(code: String, max_width: Option<f64>, outcome: Outcome, ctx: egui::Context) {
    *outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(pdfcraft_engine::typst_preview(&code, PREVIEW_SCALE, max_width));
    ctx.request_repaint();
}

/// The Typst tool on one page: a click that nobody holds (`free`) asks for the Typst window, for
/// a new annotation whose top-left corner is the click. `true` once asked.
pub(crate) fn place(cx: PageToolContext<'_>, free: bool, view: &mut DocView) -> bool {
    let PageToolContext { resp, xf, ptr, page, info, .. } = cx;
    let (Some(p), Some(page_info)) = (ptr.within(xf.rect), info.pages.get(page)) else { return false };
    view.cursor.claim(Layer::ToolArea, egui::CursorIcon::Text);
    if !(free && resp.clicked()) {
        return false;
    }
    let (vx, vy) = xf.screen_to_view(p);
    let u = page_info.view_to_user(vx, vy);
    view.typst_at = Some((page, [f64::from(u[0]), f64::from(u[1])]));
    true
}

/// The editor's drawing being dragged on its page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveDrag {
    page: usize,
    /// How far it was moved, in page view points: the zoom can change under the drag.
    by: [f32; 2],
    /// The button is up: the app moves the annotation there.
    done: bool,
}

impl LiveDrag {
    /// How far it was moved, on screen.
    pub(crate) fn offset(self, xf: &crate::canvas::PageXform) -> egui::Vec2 {
        xf.norm_to_screen(self.by[0] / xf.pw, self.by[1] / xf.ph) - xf.norm_to_screen(0.0, 0.0)
    }
}

/// Where the editor's drawing lies on `page`, on screen.
fn live_rect(view: &DocView, xf: &crate::canvas::PageXform, info: &pdfcraft_render::DocInfo, page: usize) -> Option<egui::Rect> {
    view.comments.typst_live.filter(|(p, ..)| *p == page).map(|(_, rect, ..)| xf.user_rect(info, page, rect))
}

/// The editor's drawing under `p`: a drag from there moves it. The hand, the zoom and the
/// snapshot keep their own drags.
pub(crate) fn live_hit(
    view: &DocView,
    xf: &crate::canvas::PageXform,
    info: &pdfcraft_render::DocInfo,
    page: usize,
    tool: crate::QuickTool,
    p: egui::Pos2,
) -> Option<crate::page_router::Hit> {
    use crate::QuickTool;
    if matches!(tool, QuickTool::Hand | QuickTool::MarqueeZoom | QuickTool::Snapshot) {
        return None;
    }
    live_rect(view, xf, info, page)?
        .contains(p)
        .then(|| crate::page_router::Hit::new(crate::page_router::Owner::TypstLive, Layer::Placed, egui::CursorIcon::Grab))
}

/// The editor's drawing being dragged: its page and where it was before the drag, on screen.
pub(crate) fn live_moving(view: &DocView, info: &pdfcraft_render::DocInfo) -> Option<(usize, egui::Rect)> {
    let page = view.comments.typst_drag.filter(|d| !d.done)?.page;
    Some((page, live_rect(view, &view.page_xform(page)?, info, page)?))
}

/// The distance `by` (on screen), cut so that `r` moved by it stays on the page.
fn kept_on_page(by: egui::Vec2, r: egui::Rect, page: egui::Rect) -> egui::Vec2 {
    by.clamp((page.min - r.min).min(egui::Vec2::ZERO), (page.max - r.max).max(egui::Vec2::ZERO))
}

/// A drag of the editor's drawing on one page. `true` while the press is its own.
pub(crate) fn drag_live(cx: PageToolContext<'_>, press: crate::page_router::PagePress, view: &mut DocView) -> bool {
    let PageToolContext { resp, xf, ptr, page, info, .. } = cx;
    if press != crate::page_router::PagePress::Mine(crate::page_router::Owner::TypstLive) {
        // Escape let the press go: the drawing goes back to its place.
        view.comments.typst_drag.take_if(|d| d.page == page && !d.done);
        return false;
    }
    let Some(r) = live_rect(view, xf, info, page) else { return true };
    view.cursor.claim(Layer::Drag, egui::CursorIcon::Grabbing);
    let dragged = resp.dragged_by(egui::PointerButton::Primary) || resp.drag_stopped_by(egui::PointerButton::Primary);
    if let (true, Some(from), Some(to)) = (dragged, ptr.origin, ptr.released.or(ptr.pos)) {
        let moved = xf.norm_to_screen(0.0, 0.0) + kept_on_page(to - from, r, xf.rect);
        let (x, y) = xf.screen_to_view(moved);
        view.comments.typst_drag = Some(LiveDrag { page, by: [x, y], done: false });
    }
    if ptr.released.is_some() {
        // A click moves nothing, and gives the keyboard back to the code.
        let by = view.comments.typst_drag.filter(|d| d.page == page).map_or([0.0; 2], |d| d.by);
        view.comments.typst_drag = Some(LiveDrag { page, by, done: true });
    }
    true
}

/// A section's title in capitals, as the panels' own section titles, that a field can be
/// labelled by.
fn section_label(ui: &mut egui::Ui, t: &Tokens, text: &str) -> egui::Response {
    ui.add_space(8.0);
    let label = egui::RichText::new(crate::i18n::upper_label(text)).font(crate::theme::semibold(10.5)).color(t.text_faint).extra_letter_spacing(0.6);
    let r = ui.add(egui::Label::new(label).selectable(false));
    ui.add_space(2.0);
    r
}

/// A ready-made box as a button: its name on a tint of its colour, with a bar of its colour at
/// the left, as the box itself is drawn.
fn box_chip(ui: &mut egui::Ui, t: &Tokens, label: &str, color: egui::Color32) -> egui::Response {
    let font = crate::theme::medium(12.0);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, t.text);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(galley.size().x + 22.0, 26.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let tint = if resp.hovered() { 0.30 } else { 0.14 };
    let radius = egui::CornerRadius::same(5);
    ui.painter().rect(rect, radius, t.card.lerp_to_gamma(color, tint), egui::Stroke::new(1.0, t.card.lerp_to_gamma(color, 0.55)), egui::StrokeKind::Inside);
    let bar = egui::Rect::from_min_size(rect.min, egui::vec2(4.0, rect.height()));
    ui.painter().rect_filled(bar, egui::CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 }, color);
    ui.painter().galley(egui::pos2(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0), galley, t.text);
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), egui::CornerRadius::same(7), egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Outside);
    }
    crate::theme::hand(resp)
}

/// Put `snippet` at the end of the code, on its own line.
fn append(code: &mut String, snippet: &str) {
    if !code.is_empty() && !code.ends_with('\n') {
        code.push('\n');
    }
    code.push_str(snippet);
}

/// The Typst editor in the Tools pane: its title and Close, then the code, the preview under it
/// and Validate, all in one scrolling column as wide as the pane.
pub(crate) fn panel(app: &mut PdfCraftApp, ui: &mut egui::Ui, t: &Tokens) {
    let d = &app.typst_draft;
    let title = if d.own.is_some() {
        "Customize the Typst annotations"
    } else if matches!(d.target, Some(TypstTarget::Edit { .. })) {
        "Edit Typst code"
    } else {
        "Typst annotation"
    };
    let (_, close) = crate::panels::panel_header(ui, t, title, None);
    if close {
        app.close_typst();
        return;
    }
    let (validate, cancel, export) = egui::ScrollArea::vertical()
        .id_salt("typst-panel")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Clear of the scrollbar, which floats over the right edge.
            ui.set_max_width((ui.available_width() - 12.0).max(0.0));
            body(ui, app, t)
        })
        .inner;
    if export {
        app.typst_export();
    }
    // The editor stays open when the code is refused, so nothing typed is lost.
    if (validate && app.typst_validate()) || cancel {
        app.close_typst();
    }
}

/// Typage: a slider was let go, or changed by a click or a key: the drawing is made again
/// then, not at every step of a drag, which made the window lag.

/// The Typst editor's content. Returns (validate, cancel, export as SVG).
pub(crate) fn body(ui: &mut egui::Ui, app: &mut PdfCraftApp, t: &Tokens) -> (bool, bool, bool) {
    if app.typst_draft.own.is_some() {
        own_body(ui, app, t);
        return (false, false, false);
    }
    let d = &mut app.typst_draft;
    let wrap = &mut app.typst_wrap_cm;
    let spacing = &mut app.typst_prefs.line_spacing;
    // An annotation edited keeps the width its lines wrap to, as Validate does.
    // Typage: at another size it keeps the width it takes on the page.
    let kept = d.place.and_then(|p| p.width.map(|w| w * p.scale / f64::from(d.scale.max(0.05)))).filter(|_| matches!(d.target, Some(TypstTarget::Edit { .. })));
    d.poll(ui.ctx(), Some(kept.unwrap_or_else(|| preview_max_width(*wrap, d.scale))));
    let editing = matches!(d.target, Some(TypstTarget::Edit { .. }));
    ui.label(
        egui::RichText::new(tl!("Formulas go between $ signs. Typst runs inside Typage: nothing is downloaded and no file is read."))
            .small()
            .color(t.text_muted),
    );
    // Insert: buttons with an icon, and the symbols and formula pieces as menus over the page.
    widgets::section_title(ui, tl!("Insert"));
    let mut symbol: Option<(&str, bool)> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        if widgets::icon_pill(ui, "superscript", tl!("Formula"), false).clicked() {
            put_at_cursor(ui.ctx(), d, |code, at| insert_empty(code, at, ("$ ", " $")));
        }
        if widgets::icon_pill(ui, "grid-3x3", tl!("Table"), false).clicked() {
            put_at_cursor(ui.ctx(), d, |code, at| insert_empty(code, at, ("#table(columns: 2, [", "], [], [], [])")));
        }
        if widgets::icon_pill(ui, "type", tl!("No background"), false).on_hover_text(tl!("Text and formulas alone on the page, with no frame and no colour")).clicked() {
            put_at_cursor(ui.ctx(), d, |code, at| insert_empty(code, at, ("#text[", "]")));
        }
        if widgets::icon_pill(ui, "code-xml", tl!("Code"), false).on_hover_text(tl!("A block of computer code, in a fixed-width font")).clicked() {
            put_at_cursor(ui.ctx(), d, |code, at| insert_box(code, at, "code-box"));
        }
        let symbols = widgets::icon_pill(ui, "sparkles", tl!("Symbols"), false).on_hover_text(tl!("Greek letters and symbols, put where the cursor is"));
        egui::Popup::menu(&symbols).show(|ui| {
            ui.set_max_width(250.0);
            ui.horizontal_wrapped(|ui| {
                for s in SYMBOLS {
                    if ui.add(egui::Button::new(egui::RichText::new(s).size(15.0)).min_size(egui::vec2(26.0, 24.0))).clicked() {
                        symbol = Some((s, false));
                    }
                }
            });
        });
        let pieces = widgets::icon_pill(ui, "braces", tl!("Formula pieces"), false).on_hover_text(tl!("Fractions, roots, integrals… put where the cursor is"));
        egui::Popup::menu(&pieces).show(|ui| {
            ui.set_max_width(260.0);
            ui.horizontal_wrapped(|ui| {
                for (shown, code) in STRUCTURES {
                    if ui.button(tl!(shown)).on_hover_text(code).clicked() {
                        symbol = Some((code, true));
                    }
                }
            });
        });
    });
    if let Some((snippet, structure)) = symbol {
        put_at_cursor(ui.ctx(), d, |code, at| insert_symbol(code, at, snippet, structure));
    }
    // The ready-made boxes, each a chip in its own colour; its key shows when hovered.
    widgets::section_title(ui, tl!("Boxes"));
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for (name, label, color) in BOXES {
            let [r, g, b] = box_rgb(name, color);
            let key = app.typst_keys.iter().find(|(n, _)| *n == name).map(|(_, k)| k.label(ui.ctx()));
            let tip = match key {
                Some(k) => format!("#{name}[…]  ·  {k}"),
                None => format!("#{name}[…]"),
            };
            if box_chip(ui, t, tl!(label), egui::Color32::from_rgb(r, g, b)).on_hover_text(tip).clicked() {
                chosen = Some(name);
            }
        }
    });
    if let Some(name) = chosen {
        // Typage: the box goes in empty where the cursor is, and the cursor inside it.
        put_at_cursor(ui.ctx(), d, |code, at| insert_box(code, at, name));
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        // Typage: a background on every box, in its own colour; its strength is in Customize….
        let mut fill = pdfcraft_engine::typst::box_fill();
        let on = ui
            .add(widgets::checkbox(&mut fill.all, tl!("Coloured background")))
            .on_hover_text(tl!("Every box gets a background in its own colour. Its strength is in Customize…"));
        if on.changed() {
            pdfcraft_engine::typst::set_box_fill(fill);
            d.shown_for = None;
        }
        if widgets::icon_pill(ui, "palette", tl!("Customize…"), false).on_hover_text(tl!("Choose the colours of the boxes, or write your own Typst functions")).clicked() {
            let current = pdfcraft_engine::typst::definitions();
            let text = if current.trim().is_empty() { pdfcraft_engine::typst::DEFINITIONS_EXAMPLE.to_owned() } else { current };
            d.own = Some(OwnDraft { text, error: None });
        }
    });
    // Typage: the person's templates: put one in the code, keep the code as one, or remove one.
    let title = section_label(ui, t, tl!("My templates"));
    ui.horizontal_wrapped(|ui| {
        let favorites = &mut app.typst_favorites;
        let (mut insert, mut remove) = (None, None);
        // Typage: the list is named by its title, for screen readers.
        let list = craft_ui::ComboBox::from_id_salt("typst-favorites").selected_text(tl!("My templates")).width(150.0).show_ui(ui, |ui| {
            if favorites.is_empty() {
                ui.label(egui::RichText::new(tl!("None yet: write some code, then Save as template.")).color(t.text_muted));
            }
            for (i, (name, code)) in favorites.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.selectable_label(false, name).on_hover_text(code).clicked() {
                        insert = Some(i);
                    }
                    if ui.small_button("×").on_hover_text(tl!("Remove this template")).clicked() {
                        remove = Some(i);
                    }
                });
            }
        });
        list.response.labelled_by(title.id);
        if let Some((_, code)) = insert.and_then(|i| favorites.get(i)) {
            append(&mut d.code, code);
            d.focus = true;
        }
        if let Some(i) = remove.filter(|i| *i < favorites.len()) {
            favorites.remove(i);
        }
        match d.fav_name.as_mut() {
            None => {
                let can = !d.code.trim().is_empty();
                let save = ui.add_enabled_ui(can, |ui| widgets::icon_pill(ui, "bookmark-plus", tl!("Save as template…"), false)).inner;
                if save.on_hover_text(tl!("Keep this code to put it in again later")).clicked() {
                    d.fav_name = Some(String::new());
                }
            }
            Some(name) => {
                let l = ui.label(tl!("Template name:"));
                let field = ui.add(egui::TextEdit::singleline(name).desired_width(160.0).char_limit(MAX_FAVORITE_NAME)).labelled_by(l.id);
                if field.gained_focus() || name.is_empty() {
                    field.request_focus();
                }
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let ok = ui.add_enabled(!name.trim().is_empty(), egui::Button::new(tl!("Keep"))).clicked() || (enter && !name.trim().is_empty());
                if ok {
                    let name = name.clone();
                    if keep_favorite(favorites, &name, &d.code) {
                        d.fav_name = None;
                    }
                } else if ui.button(tl!("Cancel")).clicked() {
                    d.fav_name = None;
                }
            }
        }
    });
    // The code, in a frame of its own so the place to write is plain to see.
    let label = section_label(ui, t, tl!("Typst code"));
    let error_line = match (&d.shown, d.shown_for.as_deref() == Some(d.code.as_str())) {
        (Some(Err(e)), true) => crate::tools::typst_syntax::error_line(e),
        _ => None,
    };
    let (colours, code_size, dark) = (app.typst_prefs.syntax_colors, app.typst_prefs.code_size, ui.visuals().dark_mode);
    let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
        let job = crate::tools::typst_syntax::layout(text.as_str(), egui::FontId::monospace(code_size), dark, colours, error_line, wrap);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    if d.link.is_some() {
        ui.label(egui::RichText::new(tl!("Linked to the selected words: a line joins them on the page.")).small().color(t.accent_text));
    }
    let editor = egui::Frame::new()
        .fill(t.card)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            let code = egui::TextEdit::multiline(&mut d.code)
                    .id(code_editor_id())
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .hint_text(tl!("Write Typst here, or click a button above."))
                    .layouter(&mut layouter)
                    .desired_rows(9)
                    .desired_width(f32::INFINITY)
                    .char_limit(pdfcraft_engine::typst::MAX_SOURCE)
                    // Typage: Enter validates (below); Shift+Enter goes to the next line.
                    .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))
                    .show(ui);
            crate::tools::spell_ui::mark(ui, &mut d.code, code, true).labelled_by(label.id)
        })
        .inner;
    if std::mem::take(&mut d.focus) {
        editor.request_focus();
    }
    let enter = editor.has_focus()
        && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none())));
    if enter {
        d.enter_for = Some(d.code.clone());
    }
    // Typage: the drawing is shown on the page, where it goes (see `TypstDraft::live`); here only
    // what is wrong with the code, and the compiler's warnings.
    let error_color = ui.visuals().error_fg_color;
    match (&d.shown, &d.texture) {
        _ if d.code.trim().is_empty() => {
            ui.label(egui::RichText::new(tl!("Write some Typst code above.")).color(egui::Color32::DARK_GRAY));
        }
        (Some(Ok(s)), Some(_)) => {
            ui.label(egui::RichText::new(tl!("The drawing is shown on the page, where it goes.")).small().color(t.text_muted));
            for w in &s.warnings {
                ui.label(egui::RichText::new(w).small().color(egui::Color32::from_rgb(0x8a, 0x5a, 0x00)));
            }
        }
        (Some(Err(e)), _) => {
            ui.label(egui::RichText::new(tl!("The code has errors:")).color(error_color).strong());
            for line in e.lines() {
                // "ligne 3, colonne 5 : …": the place first, plain to see, then what is wrong.
                match line.split_once(" : ") {
                    Some((place, what)) if line.starts_with("ligne ") => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(place).strong().color(error_color));
                            ui.label(egui::RichText::new(what).color(error_color));
                        });
                    }
                    _ => {
                        ui.label(egui::RichText::new(line).color(error_color));
                    }
                }
            }
            if error_line.is_some() {
                ui.label(egui::RichText::new(tl!("The line is tinted red in the code above.")).small().color(egui::Color32::DARK_GRAY));
            }
        }
        _ => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(egui::RichText::new(tl!("Compiling…")).color(egui::Color32::DARK_GRAY));
            });
        }
    }
    let stale = d.shown_for.as_deref() != Some(d.code.as_str());
    // Typage: the line keeps its place when empty, so the sliders below don't move while one is
    // dragged and the preview is compiled again.
    let updating = stale && d.shown.is_some() && !d.code.trim().is_empty();
    ui.label(egui::RichText::new(if updating { tl!("Updating the preview…") } else { " " }).small().color(t.text_muted));
    widgets::section_title(ui, tl!("Layout"));
    if editing {
        ui.label(egui::RichText::new(tl!("The annotation keeps its place. Move it on the page with the Select tool.")).small().color(t.text_muted));
    }
    // Typage: the size of the text in points, Typst's own being 11 pt; an annotation edited too.
    ui.horizontal(|ui| {
        let l = ui.label(tl!("Size:"));
        let mut pt = d.scale * BASE_PT;
        // Typage: each slider keeps its own id however the rows above change, so a drag stays on it.
        let size = ui
            .push_id("typst-size", |ui| ui.add(size_slider(&mut pt)))
            .inner
            .labelled_by(l.id);
        // The lines wrap at another width once the size changes.
        if size.changed() {
            d.scale = (pt / BASE_PT).clamp(MIN_SCALE, MAX_SCALE);
            d.shown_for = None;
        }
    });
    // Typage: past this width, the lines wrap rather than the drawing shrinking.
    ui.horizontal(|ui| {
        let l = ui.label(tl!("Maximum width:"));
        let slider = egui::Slider::new(wrap, MIN_WRAP_CM..=MAX_WRAP_CM).step_by(0.5).custom_formatter(|v, _| format!("{v:.1} cm"));
        // Typage: the drawing follows the slider while it is dragged, compiled again as often as it can.
        if ui.push_id("typst-wrap", |ui| ui.add(slider)).inner.labelled_by(l.id).on_hover_text(tl!("Longer lines go on to the next line")).changed() {
            d.shown_for = None;
        }
    });
    // Typage: the space between lines, for every annotation compiled from now on.
    ui.horizontal(|ui| {
        let l = ui.label(tl!("Space between lines:"));
        let (lo, hi) = (pdfcraft_engine::typst::MIN_LEADING, pdfcraft_engine::typst::MAX_LEADING);
        let slider = egui::Slider::new(spacing, lo..=hi).step_by(0.05).custom_formatter(|v, _| format!("{v:.2} em"));
        if ui.push_id("typst-leading", |ui| ui.add(slider)).inner.labelled_by(l.id).on_hover_text(tl!("Wider, the lines of a text or an equation no longer touch")).changed() {
            pdfcraft_engine::typst::set_leading(*spacing);
            d.shown_for = None;
        }
    });
    ui.add_space(12.0);
    let ready = d.ready();
    let (mut validate, mut cancel, mut export) = (false, false, false);
    ui.horizontal(|ui| {
        if ui.add_enabled(ready, egui::Button::new(tl!("Export as SVG…"))).on_hover_text(tl!("Save the drawing as a vector SVG file")).clicked() {
            export = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let ok = ui.add_enabled_ui(ready, |ui| widgets::pill_button(ui, tl!("Validate"), true)).inner;
            if ok.on_hover_text(tl!("Enter (Shift+Enter: new line)")).clicked() {
                validate = true;
            }
            if widgets::pill_button(ui, tl!("Cancel"), false).clicked() {
                cancel = true;
            }
        });
    });
    if ready && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)) {
        validate = true;
    }
    if let Some(code) = d.enter_for.clone() {
        let failed = d.shown_for.as_deref() == Some(code.as_str()) && matches!(d.shown, Some(Err(_)));
        if code != d.code || failed {
            d.enter_for = None;
        } else if ready {
            d.enter_for = None;
            validate = true;
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
    (validate, cancel, export)
}

/// Customize…: the person's own Typst functions, used by every annotation from now on. Save checks
/// them first and keeps the window here, with the reason, when they don't compile.
fn own_body(ui: &mut egui::Ui, app: &mut PdfCraftApp, t: &Tokens) {
    ui.label(
        egui::RichText::new(tl!("Functions written here can be used in every Typst annotation. A function with the name of a ready-made box replaces it. pdfbest-callout(body, title: none, accent: …, fill: …) draws a box."))
        .color(t.text_muted),
    );
    ui.add_space(8.0);
    // Typage: each box's colour, in use at once (the preview is drawn again with it).
    ui.label(egui::RichText::new(tl!("Colours of the boxes")).strong());
    let mut colors: Vec<(String, [u8; 3])> = pdfcraft_engine::typst::box_colors().into_iter().map(|(n, c)| (n.to_owned(), c)).collect();
    let mut changed = false;
    egui::Grid::new("typst-box-colors").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
        for (name, label, own) in BOXES.iter().filter(|(n, ..)| *n != "code-box") {
            let mut rgb = box_rgb(name, *own);
            let l = ui.label(tl!(label));
            if ui.color_edit_button_srgb(&mut rgb).labelled_by(l.id).on_hover_text(tl!("Choose its colour")).changed() {
                colors.retain(|(n, _)| n != name);
                colors.push(((*name).to_owned(), rgb));
                changed = true;
            }
            if colors.iter().any(|(n, _)| n == name) {
                if ui.small_button(tl!("Default")).on_hover_text(tl!("Its own colour back")).clicked() {
                    colors.retain(|(n, _)| n != name);
                    changed = true;
                }
            } else {
                ui.label("");
            }
            ui.end_row();
        }
    });
    if changed {
        pdfcraft_engine::typst::set_box_colors(&colors);
        app.typst_draft.shown_for = None;
    }
    // Typage: the boxes' background: on every box or only with `filled: true`, and how strong.
    ui.add_space(10.0);
    ui.label(egui::RichText::new(tl!("Background of the boxes")).strong());
    let mut fill = pdfcraft_engine::typst::box_fill();
    let mut fill_changed = ui.add(widgets::checkbox(&mut fill.all, tl!("A coloured background on every box"))).changed();
    ui.horizontal(|ui| {
        let l = ui.label(tl!("Strength:"));
        let mut strength = f32::from(fill.strength);
        let slider = egui::Slider::new(&mut strength, 1.0..=f32::from(pdfcraft_engine::typst::MAX_FILL_STRENGTH)).custom_formatter(|v, _| format!("{v:.0} %"));
        if ui.add(slider).labelled_by(l.id).changed() {
            fill.strength = strength.round().clamp(1.0, 255.0) as u8;
            fill_changed = true;
        }
    });
    if !fill.all {
        ui.label(egui::RichText::new(tl!("Without it, a box has a background when its code asks for one: #info-box(filled: true)[…]")).small().color(t.text_muted));
    }
    if fill_changed {
        pdfcraft_engine::typst::set_box_fill(fill);
        app.typst_draft.shown_for = None;
    }
    // Typage: the keys that put a box in the code, only while the Typst editor is open.
    ui.add_space(10.0);
    ui.label(egui::RichText::new(tl!("Keys for the boxes")).strong());
    ui.label(egui::RichText::new(tl!("They work only while the Typst editor is open, and put the box where the cursor is.")).small().color(t.text_muted));
    let choices: Vec<crate::keymap::Binding> = BOX_KEY_LETTERS.chars().filter_map(box_key).collect();
    let mut set: Option<(&'static str, Option<crate::keymap::Binding>)> = None;
    egui::Grid::new("typst-box-keys").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
        for (name, label, _) in BOXES {
            let current = app.typst_keys.iter().find(|(n, _)| *n == name).map(|(_, k)| *k);
            let l = ui.label(tl!(label));
            let shown = current.map_or_else(|| tl!("None").to_owned(), |k| k.label(ui.ctx()));
            let combo = craft_ui::ComboBox::from_id_salt(("typst-box-key", name)).selected_text(shown).width(110.0).show_ui(ui, |ui| {
                if ui.selectable_label(current.is_none(), tl!("None")).clicked() {
                    set = Some((name, None));
                }
                for k in &choices {
                    // A key another box has is shown with that box's name: choosing it moves it here.
                    let owner = app.typst_keys.iter().find(|(n, b)| b == k && *n != name).and_then(|(n, _)| BOXES.iter().find(|(b, ..)| b == n)).map(|(_, l, _)| tl!(l));
                    let text = match owner {
                        Some(o) => format!("{}  ({o})", k.label(ui.ctx())),
                        None => k.label(ui.ctx()),
                    };
                    if ui.selectable_label(current == Some(*k), text).clicked() {
                        set = Some((name, Some(*k)));
                    }
                }
            });
            combo.response.labelled_by(l.id);
            ui.end_row();
        }
    });
    if let Some((name, key)) = set {
        app.typst_keys.retain(|(n, k)| *n != name && Some(*k) != key);
        if let Some(k) = key {
            app.typst_keys.push((name, k));
        }
    }
    if ui.small_button(tl!("Default keys")).clicked() {
        app.typst_keys = default_box_keys();
    }
    ui.add_space(10.0);
    ui.label(egui::RichText::new(tl!("My Typst functions")).strong());
    let Some(own) = app.typst_draft.own.as_mut() else { return };
    let label = ui.label(tl!("Typst code"));
    ui.add(egui::TextEdit::multiline(&mut own.text).code_editor().desired_rows(14).desired_width(f32::INFINITY).char_limit(pdfcraft_engine::typst::MAX_SOURCE))
        .labelled_by(label.id);
    if let Some(e) = &own.error {
        ui.add_space(6.0);
        let error_color = ui.visuals().error_fg_color;
        ui.label(egui::RichText::new(tl!("The code has errors:")).color(error_color).strong());
        ui.label(egui::RichText::new(e).monospace().color(error_color));
    }
    ui.add_space(6.0);
    ui.label(egui::RichText::new(tl!("Annotations already on the page keep their drawing; they use the new functions when their code is edited again.")).small().color(t.text_muted));
    ui.add_space(12.0);
    let (mut save, mut back, mut example) = (false, false, false);
    ui.horizontal(|ui| {
        if ui.button(tl!("Restore the example")).clicked() {
            example = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::pill_button(ui, tl!("Save"), true).clicked() {
                save = true;
            }
            if widgets::pill_button(ui, tl!("Back"), false).clicked() {
                back = true;
            }
        });
    });
    if example {
        own.text = pdfcraft_engine::typst::DEFINITIONS_EXAMPLE.to_owned();
        own.error = None;
    }
    if save {
        app.typst_save_definitions();
    } else if back {
        app.typst_draft.own = None;
    }
}

impl PdfCraftApp {
    /// Save in Customize…: use the functions being written, when they compile, and go back to the
    /// code. `true` once saved.
    pub(crate) fn typst_save_definitions(&mut self) -> bool {
        let Some(own) = self.typst_draft.own.as_mut() else { return false };
        match pdfcraft_engine::typst::set_definitions(&own.text) {
            Ok(()) => {
                self.typst_draft.own = None;
                // The preview is drawn again with them.
                self.typst_draft.shown_for = None;
                self.notify_tr("Your Typst functions are saved.");
                true
            }
            Err(e) => {
                own.error = Some(e.to_string());
                false
            }
        }
    }

    /// Open the Typst editor for `target` in document `doc`, starting from `code`, in the Tools
    /// pane beside the page; the pane is widened for it when narrow, and given back on close.
    pub(crate) fn open_typst(&mut self, doc: DocId, target: TypstTarget, code: String) {
        let width_before = self.typst_draft.width_before.take();
        self.typst_draft = TypstDraft::new(doc, target, code);
        self.typst_draft.scale = self.typst_prefs.default_scale.clamp(0.25, 4.0);
        if let TypstTarget::Edit { page, index } = target {
            self.typst_draft.place = self.session.typst_layout(doc, page, index);
            // Typage: an annotation edited starts at its own size.
            if let Some(p) = self.typst_draft.place {
                self.typst_draft.scale = (p.scale as f32).clamp(MIN_SCALE, MAX_SCALE);
            }
        }
        let pane = crate::side_panels::Pane::Tools;
        let width = self.side_panels.width(pane);
        if width < EDITOR_WIDTH {
            self.side_panels.set_width(pane, EDITOR_WIDTH);
        }
        self.typst_draft.width_before = width_before.or((width < EDITOR_WIDTH).then_some(width));
    }

    /// Close the Typst editor; the Tools pane gets its width back.
    pub(crate) fn close_typst(&mut self) {
        if let Some(width) = self.typst_draft.width_before.take() {
            self.side_panels.restore_tools_width(width);
        }
        self.typst_draft = TypstDraft::default();
    }

    /// The Typst requests of tab `index`'s frame: a click of the Typst tool, Edit Typst code or
    /// Export as SVG from a comment's menu. Also keeps the list of its Typst annotations current.
    pub(crate) fn typst_frame_requests(&mut self, index: usize) {
        let Some(view) = self.views.get_mut(index) else { return };
        let id = view.id;
        let at = view.typst_at.take();
        let request = view.comments.typst_request.take();
        let dropped = view.comments.typst_drag.take_if(|d| d.done);
        if let Some(drag) = dropped {
            self.typst_moved(index, drag);
        }
        if let Some(doc) = self.session.get(id) {
            let generation = doc.edit_generation();
            let view = &mut self.views[index];
            if view.comments.typst_generation != Some(generation) {
                let notes = self.session.typst_notes(id);
                view.comments.typst_marks = notes.iter().map(|n| (n.page, n.index)).collect();
                view.comments.typst_notes = notes;
                // Typage: the annotation being edited was moved or resized on the page: the drawing
                // shown there follows it, and Validate keeps that place and width.
                if let Some(TypstTarget::Edit { page, index }) = self.typst_draft.target
                    && self.typst_draft.doc == Some(id)
                {
                    let place = self.session.typst_layout(id, page, index);
                    if place != self.typst_draft.place {
                        if place.map(|p| p.width) != self.typst_draft.place.map(|p| p.width) {
                            self.typst_draft.shown_for = None;
                        }
                        // Resized on the page: the Size slider follows.
                        if let Some(p) = place.filter(|p| self.typst_draft.place.is_none_or(|q| (q.scale - p.scale).abs() > 1e-6)) {
                            self.typst_draft.scale = (p.scale as f32).clamp(MIN_SCALE, MAX_SCALE);
                        }
                        self.typst_draft.place = place;
                    }
                }
                view.comments.typst_generation = Some(generation);
            }
            view.comments.typst_links_shown = self.typst_prefs.show_links;
            view.magnet.off = !self.magnet;
            let turns: Vec<i64> = doc.info.pages.iter().map(|p| i64::from(p.rotation)).collect();
            view.comments.typst_live = self.typst_draft.live(id, |page| turns.get(page).copied().unwrap_or(0));
        }
        let link = self.views.get_mut(index).and_then(|v| v.comments.typst_link_request.take());
        if let Some((page, at, rect, quads)) = link {
            // Typst note on selected words: a new annotation, linked to them.
            self.open_typst(id, TypstTarget::New { page, at }, String::new());
            self.typst_draft.link = Some((rect, quads));
        } else if let Some((page, at)) = at
            && self.typst_draft.is_open()
        {
            // The editor is open beside the page: a click there moves where the code goes, and
            // keeps what is typed.
            let d = &mut self.typst_draft;
            d.doc = Some(id);
            d.target = Some(TypstTarget::New { page, at });
            d.focus = true;
        } else if let Some((page, at)) = at {
            // A new annotation starts empty (the code kept to start again is in My templates).
            self.open_typst(id, TypstTarget::New { page, at }, String::new());
        }
        if let Some((page, index, svg)) = request {
            self.typst_request(id, page, index, svg);
        }
    }

    /// The editor's drawing was dropped on its page: what is written goes there. An annotation
    /// being edited moves at once, as when it is dragged with the editor closed.
    fn typst_moved(&mut self, index: usize, drag: LiveDrag) {
        let Some(id) = self.views.get(index).map(|v| v.id).filter(|id| self.typst_draft.doc == Some(*id)) else { return };
        self.typst_draft.focus = true;
        let Some(page) = self.session.get(id).and_then(|d| d.info.pages.get(drag.page)) else { return };
        let (a, b) = (page.view_to_user(0.0, 0.0), page.view_to_user(drag.by[0], drag.by[1]));
        let (dx, dy) = (f64::from(b[0] - a[0]), f64::from(b[1] - a[1]));
        let still = drag.by == [0.0; 2];
        match self.typst_draft.target.as_mut() {
            Some(TypstTarget::New { page, at }) if *page == drag.page => *at = [at[0] + dx, at[1] + dy],
            Some(TypstTarget::Edit { page, index: k }) if *page == drag.page => {
                let (page, k) = (*page, *k);
                // It stays selected, with its handles to resize it.
                self.views[index].comments.select_only((page, k));
                if !still {
                    self.apply_edit(Edit::MoveAnnotation { page, index: k, dx, dy });
                }
            }
            _ => {}
        }
    }

    /// Edit Typst code (`svg` false) or Export as SVG (`svg` true) for the comment at `(page, index)`.
    pub(crate) fn typst_request(&mut self, id: DocId, page: usize, index: usize, svg: bool) {
        let Some(code) = self.session.typst_source(id, page, index) else {
            self.notify_tr("This comment is not a Typst annotation.");
            return;
        };
        if svg {
            match pdfcraft_engine::typst::compile(&code) {
                Ok(r) => self.save_typst_svg(r.svg),
                Err(e) => self.notify_fmt("Couldn't draw the Typst annotation: {e}", &[("e", &e.to_string())]),
            }
        } else {
            self.open_typst(id, TypstTarget::Edit { page, index }, code);
        }
    }

    /// The selected Typst annotation, for the Edit Typst code and Export as SVG commands.
    pub(crate) fn typst_command(&mut self, svg: bool) {
        let Some((i, id)) = self.active_ids() else { return };
        let target = self.views[i].comments.target();
        match target {
            Some((page, index)) => self.typst_request(id, page, index, svg),
            None => self.notify_tr("Select a Typst annotation first (click it with the Select tool)."),
        }
    }

    /// Validate in the Typst window: add the annotation, or change the code of the one edited.
    /// `true` once applied (the window closes); `false` keeps it open with the code.
    pub(crate) fn typst_validate(&mut self) -> bool {
        let d = &self.typst_draft;
        let (Some(doc), Some(target)) = (d.doc, d.target) else { return true };
        if self.active_ids().map(|(_, id)| id) != Some(doc) {
            self.notify_tr("The document of this Typst annotation is no longer the active one.");
            return false;
        }
        let source = d.code.clone();
        let author = self.comment_prefs.author.clone();
        let max_width = Some(wrap_points(self.typst_wrap_cm));
        let edit = match target {
            TypstTarget::New { page, at } => {
                let link = d.link.as_ref().map(|(rect, _)| *rect);
                let add = Edit::AddTypstStamp { page, at, scale: f64::from(d.scale.clamp(0.05, 20.0)), source: source.clone(), author: author.clone(), max_width, link };
                // The passage is highlighted with it, in one undo step, when the settings ask so.
                match d.link.as_ref().filter(|(_, quads)| !quads.is_empty() && self.typst_prefs.highlight_passage) {
                    Some((_, quads)) => {
                        let tool = crate::comments::CommentTool::Highlight;
                        let highlight = tool.markup().map(|kind| {
                            Edit::AddAnnotation(pdfcraft_engine::NewAnnotation {
                                page,
                                shape: pdfcraft_engine::Shape::TextMarkup { kind, quads: quads.clone() },
                                style: self.comment_prefs.style(tool),
                                contents: String::new(),
                                author,
                            })
                        });
                        match highlight {
                            Some(h) => Edit::Batch { label: add.label().wording.to_owned(), edits: vec![h, add] },
                            None => add,
                        }
                    }
                    None => add,
                }
            }
            TypstTarget::Edit { page, index } => {
                // Typage: the size changed in the window, or the one it has.
                let scale = d.place.filter(|p| (p.scale - f64::from(d.scale)).abs() > 1e-3).map(|_| f64::from(d.scale));
                Edit::EditTypstStamp { page, index, source: source.clone(), author, max_width, scale }
            }
        };
        self.apply_edit(edit)
    }

    /// Export as SVG in the Typst window: the drawing of the code as it is now.
    pub(crate) fn typst_export(&mut self) {
        if let Some(svg) = self.typst_draft.svg() {
            self.save_typst_svg(svg);
        }
    }

    fn save_typst_svg(&mut self, svg: String) {
        let name = "annotation-typst.svg".to_owned();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let write = move |app: &mut Self, path: std::path::PathBuf| match crate::editing::write_atomically(&path.to_string_lossy(), svg.as_bytes()) {
                Ok(()) => app.notify_fmt("Exported to {path}", &[("path", &path.display().to_string())]),
                Err(e) => app.notify_fmt("Couldn't write {name}: {e}", &[("name", &path.display().to_string()), ("e", &e.to_string())]),
            };
            match self.save_override.clone() {
                Some(p) => write(self, p.into()),
                None => {
                    let dialog = rfd::AsyncFileDialog::new().set_title(tl!("Export as SVG…").to_string()).add_filter("SVG", &["svg"]).set_file_name(name);
                    self.ask_one(crate::pickers::Ask::Save(dialog), None, write);
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Err(e) = crate::editing::download(&name, svg.as_bytes()) {
            self.notify_error(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_go_on_their_own_line() {
        let mut code = String::from("$x$");
        append(&mut code, "#info-box[a]");
        assert_eq!(code, "$x$\n#info-box[a]");
        let mut empty = String::new();
        append(&mut empty, "$y$");
        assert_eq!(empty, "$y$");
    }

    /// The English texts of the Typst window, its menu items, commands and notices.
    fn english_texts() -> Vec<String> {
        let source = include_str!("typst_ui.rs");
        let mut keys: Vec<String> = Vec::new();
        for opener in ["tl!(\"", "notify_tr(\"", "notify_fmt(\"", "{ \"", "else { \""] {
            for piece in source.split(opener).skip(1) {
                if let Some(end) = piece.find('"') {
                    keys.push(piece[..end].to_owned());
                }
            }
        }
        let menu = include_str!("comments/menu.rs");
        for piece in menu.split("tl!(\"").skip(1) {
            if let Some(end) = piece.find('"')
                && piece[..end].contains("Typst")
            {
                keys.push(piece[..end].to_owned());
            }
        }
        // The keyboard shortcuts window, whose keys can be changed.
        let dialogs = include_str!("../dialogs.rs");
        let shortcuts = dialogs.find("fn dialog_shortcuts").map_or("", |start| {
            let part = &dialogs[start..];
            &part[..part.find("/// `Dialog::About`").unwrap_or(part.len())]
        });
        assert!(shortcuts.contains("fn shortcut_editor"), "the shortcuts window is found");
        for opener in ["tl!(\"", "notify_fmt(\""] {
            for piece in shortcuts.split(opener).skip(1) {
                if let Some(end) = piece.find('"') {
                    keys.push(piece[..end].to_owned());
                }
            }
        }
        keys.extend(BOXES.iter().map(|(_, label, _)| (*label).to_owned()));
        keys.extend(STRUCTURES.iter().filter(|(label, _)| label.starts_with(char::is_uppercase)).map(|(label, _)| (*label).to_owned()));
        keys.extend(pdfcraft_engine::commands::COMMANDS.iter().filter(|c| c.id.starts_with("comment.typst")).map(|c| c.label.to_owned()));
        keys.retain(|k| !k.is_empty() && !k.starts_with('#') && k.chars().any(char::is_alphabetic));
        keys.sort();
        keys.dedup();
        keys
    }

    /// English is the key; French and German must have every one of them (a missing one would
    /// show in English in the middle of a French or German window).
    #[test]
    fn the_typst_window_speaks_french_and_german() {
        let catalogs = [
            ("fr", include_str!("../../../../i18n/locales/fr/pdfcraft.tsv"), include_str!("../../../../i18n/locales/fr/common.tsv")),
            ("de", include_str!("../../../../i18n/locales/de/pdfcraft.tsv"), include_str!("../../../../i18n/locales/de/common.tsv")),
        ];
        let keys = english_texts();
        assert!(keys.len() > 25, "{keys:?}");
        assert!(keys.iter().any(|k| k == "Edit Typst code…") && keys.iter().any(|k| k == "Theorem"), "{keys:?}");
        for (lang, app, common) in catalogs {
            let has = |k: &str| {
                app.lines().chain(common.lines()).any(|line| {
                    let mut cols = line.split('\t');
                    let (_, en, tr) = (cols.next(), cols.next(), cols.next());
                    en == Some(k) && tr.is_some_and(|t| !t.trim().is_empty())
                })
            };
            let missing: Vec<&String> = keys.iter().filter(|k| !has(k)).collect();
            assert!(missing.is_empty(), "{lang}: missing {missing:?}");
        }
    }

    /// A one-page PDF with nothing on it.
    fn blank() -> Vec<u8> {
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 300 400] >>",
            "<< /Type /Page /Parent 2 0 R >>",
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    /// The whole way through the app: a click of the Typst tool opens the window, Validate adds
    /// the annotation, its menu knows it, and Edit Typst code opens its code again.
    #[test]
    fn a_click_validate_and_edit_go_through_the_app() {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.open_bytes("doc.pdf", None, blank()).unwrap();
        let (i, id) = app.active_ids().unwrap();
        app.views[i].typst_at = Some((0, [50.0, 350.0]));
        app.typst_frame_requests(i);
        assert!(app.typst_draft.is_open() && app.dialog.is_none(), "the editor opens in the pane, not in a window");
        assert!(matches!(app.typst_draft.target, Some(TypstTarget::New { page: 0, .. })));
        app.typst_draft.code = "#tip-box[$pi approx 3.14$]".into();
        assert!(app.typst_validate(), "the annotation is added");
        let doc = app.session.get(id).unwrap();
        assert_eq!(doc.info.annotations.len(), 1);
        assert_eq!(doc.info.annotations[0].subtype, "Stamp");
        // The comment's menu offers Edit Typst code and Export as SVG for it.
        app.typst_frame_requests(i);
        assert_eq!(app.views[i].comments.typst_marks, vec![(0, 0)]);
        app.close_typst();
        app.views[i].comments.typst_request = Some((0, 0, false));
        app.typst_frame_requests(i);
        assert!(app.typst_draft.is_open());
        assert_eq!(app.typst_draft.code, "#tip-box[$pi approx 3.14$]");
        assert_eq!(app.typst_draft.target, Some(TypstTarget::Edit { page: 0, index: 0 }));
        app.typst_draft.code = "$e^(i pi) + 1 = 0$".into();
        assert!(app.typst_validate());
        assert_eq!(app.session.typst_source(id, 0, 0).as_deref(), Some("$e^(i pi) + 1 = 0$"));
        // Typage: reopened, it starts at its own size; twice that draws it twice as wide.
        let width = |app: &PdfCraftApp| {
            let r = app.session.get(id).unwrap().info.annotations[0].rect;
            (r[2] - r[0]).abs()
        };
        let before = width(&app);
        app.views[i].comments.typst_request = Some((0, 0, false));
        app.typst_frame_requests(i);
        assert!((app.typst_draft.scale - app.typst_prefs.default_scale).abs() < 0.01, "its own size: {}", app.typst_draft.scale);
        app.typst_draft.scale *= 2.0;
        assert!(app.typst_validate());
        assert!(width(&app) > before * 1.8, "{before} → {}", width(&app));
        app.typst_draft.scale /= 2.0;
        // Code with errors is refused, and the window keeps it.
        app.views[i].comments.typst_request = Some((0, 0, false));
        app.typst_frame_requests(i);
        app.typst_draft.code = "#let x = (".into();
        assert!(!app.typst_validate(), "the window stays open");
        assert_eq!(app.session.typst_source(id, 0, 0).as_deref(), Some("$e^(i pi) + 1 = 0$"));
    }

    /// While an annotation's code is edited, its drawing is shown on the page where it is, over
    /// the annotation it replaces, and only once it has compiled.
    #[test]
    fn the_code_edited_is_drawn_live_where_its_annotation_is() {
        let mut app = PdfCraftApp::new();
        app.open_bytes("doc.pdf", None, blank()).unwrap();
        let (i, id) = app.active_ids().unwrap();
        app.views[i].typst_at = Some((0, [50.0, 350.0]));
        app.typst_frame_requests(i);
        app.typst_draft.code = "$ a = 50 / 6 $".into();
        assert!(app.typst_validate());
        app.views[i].comments.typst_request = Some((0, 0, false));
        app.typst_frame_requests(i);
        assert_eq!(app.views[i].comments.typst_live, None, "nothing is drawn before it compiles");
        let ctx = egui::Context::default();
        let start = std::time::Instant::now();
        while !app.typst_draft.ready() && start.elapsed().as_secs() < 30 {
            app.typst_draft.poll(&ctx, None);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        app.typst_frame_requests(i);
        let (page, live, _, edited) = app.views[i].comments.typst_live.expect("drawn once compiled");
        let placed = app.session.get(id).unwrap().info.annotations[0].rect;
        assert_eq!((page, edited), (0, Some(0)));
        let near = |a: f32, b: f32| (a - b).abs() < 2.0;
        assert!(near(live[0], placed[0]) && near(live[3], placed[3]), "same top-left corner: {live:?} vs {placed:?}");
        assert!(live[2] > live[0] && live[1] < live[3], "it has a size");
        // Resized on the page while its code is edited: the drawing follows, still that one.
        let wide = f64::from(live[2] - live[0]) * 3.0;
        assert!(app.apply_edit(pdfcraft_engine::Edit::WrapTypstStamp { page: 0, index: 0, width: wide }));
        app.typst_draft.code = "$ a = 50 / 6 $ et un texte assez long pour aller à la ligne".into();
        app.typst_frame_requests(i);
        let start = std::time::Instant::now();
        while !app.typst_draft.ready() && start.elapsed().as_secs() < 30 {
            app.typst_draft.poll(&ctx, app.typst_draft.place.and_then(|p| p.width));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        app.typst_frame_requests(i);
        let (_, after, _, edited) = app.views[i].comments.typst_live.expect("still drawn");
        assert_eq!(edited, Some(0), "it still replaces the same annotation");
        assert!(after[2] - after[0] > (live[2] - live[0]) * 1.5, "wider once resized: {live:?} → {after:?}");
        assert!(app.typst_validate());
        let placed = app.session.get(id).unwrap().info.annotations[0].rect;
        assert!(((placed[2] - placed[0]) - (after[2] - after[0])).abs() < 3.0, "Validate gives it the size shown: {placed:?} vs {after:?}");
        app.views[i].comments.typst_request = Some((0, 0, false));
        app.typst_frame_requests(i);
        app.close_typst();
        app.typst_frame_requests(i);
        assert_eq!(app.views[i].comments.typst_live, None, "gone once the editor closes");
    }

    /// The drawing on the page follows the Maximum width slider while it is dragged, before it is let go.
    #[test]
    fn the_drawing_follows_the_width_slider_while_it_is_dragged() {
        type H = egui_kittest::Harness<'static, PdfCraftApp>;
        fn live(h: &mut H) -> [f32; 4] {
            let start = std::time::Instant::now();
            while (h.state().typst_draft.job.is_some() || h.state().views[0].comments.typst_live.is_none()) && start.elapsed().as_secs() < 60 {
                h.run_steps(2);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            h.run_steps(2);
            h.state().views[0].comments.typst_live.expect("drawn once compiled").1
        }
        let mut h: H = egui_kittest::Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(|_cc| {
            let mut app = PdfCraftApp::new();
            app.set_option("language", "en").unwrap();
            app.open_bytes("doc.pdf", None, blank()).unwrap();
            app.quick_tool = crate::QuickTool::Select;
            app.views[0].typst_at = Some((0, [20.0, 380.0]));
            app.typst_wrap_cm = 9.0;
            app
        });
        h.run_steps(2);
        h.state_mut().typst_draft.code = "Some words that go on and on, long enough to wrap onto several lines at any width.".into();
        let wide = live(&mut h);
        use egui_kittest::kittest::Queryable as _;
        let bar = h.get_by_role_and_label(egui::accesskit::Role::Slider, "Maximum width:").rect();
        let from = bar.center();
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for k in 1..=6 {
            h.hover_at(egui::pos2(from.x - (from.x - bar.left()) * k as f32 / 6.0, from.y));
            h.run_steps(1);
        }
        let narrow = live(&mut h);
        assert!(h.state().typst_wrap_cm < 9.0, "the slider moved: {}", h.state().typst_wrap_cm);
        assert_eq!(h.state().typst_draft.scale, 1.0, "the Size slider above stays");
        assert_eq!(pdfcraft_engine::typst::leading(), pdfcraft_engine::typst::DEFAULT_LEADING, "and the spacing below");
        assert!(narrow[2] - narrow[0] < wide[2] - wide[0], "narrower before the slider is let go: {wide:?} → {narrow:?}");
        h.drop_at(egui::pos2(bar.left(), from.y));
        h.run_steps(2);
    }

    /// Enter validates what is written, once its drawing is ready; Shift+Enter goes to the next line.
    #[test]
    fn enter_validates_and_shift_enter_goes_to_the_next_line() {
        type H = egui_kittest::Harness<'static, PdfCraftApp>;
        let mut h: H = egui_kittest::Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(|_cc| {
            let mut app = PdfCraftApp::new();
            app.set_option("language", "en").unwrap();
            app.open_bytes("doc.pdf", None, blank()).unwrap();
            app.quick_tool = crate::QuickTool::Select;
            app.views[0].typst_at = Some((0, [50.0, 350.0]));
            app
        });
        h.run_steps(4);
        assert!(h.state().typst_draft.is_open());
        h.state_mut().typst_draft.code = "$ a $".into();
        h.run_steps(2);
        h.key_press(egui::Key::End);
        h.run_steps(1);
        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
        h.run_steps(2);
        h.event(egui::Event::Text("b".into()));
        h.run_steps(2);
        assert_eq!(h.state().typst_draft.code, "$ a $\nb", "Shift+Enter goes to the next line");
        assert!(h.state().typst_draft.is_open());
        // Pressed at once, before the drawing is ready: it is placed once it is.
        h.key_press(egui::Key::Enter);
        let start = std::time::Instant::now();
        while h.state().typst_draft.is_open() && start.elapsed().as_secs() < 60 {
            h.run_steps(2);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!h.state().typst_draft.is_open(), "Enter validated");
        let id = h.state().views[0].id;
        assert_eq!(h.state().session.get(id).unwrap().info.annotations.len(), 1, "the annotation is on the page");
    }

    /// What is being written is dragged by its drawing on the page, a new annotation as well as one
    /// whose code is edited, and the code stays; Escape puts it back; it can't leave its page.
    #[test]
    fn the_drawing_is_dragged_while_its_code_is_written() {
        type H = egui_kittest::Harness<'static, PdfCraftApp>;
        fn live(h: &mut H) -> [f32; 4] {
            let start = std::time::Instant::now();
            while (h.state().views[0].comments.typst_live.is_none() || h.state().views[0].page_screen_rect(0).is_none()) && start.elapsed().as_secs() < 60 {
                h.run_steps(2);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            h.run_steps(4);
            h.state().views[0].comments.typst_live.expect("drawn once compiled").1
        }
        // Press the middle of the drawing and carry it by `by` points on screen; then let go, or Escape first.
        fn drag(h: &mut H, by: egui::Vec2, escape: bool) {
            let r = live(h);
            let view = &h.state().views[0];
            let info = &h.state().session.get(view.id).unwrap().info;
            let from = view.page_xform(0).unwrap().user_rect(info, 0, r).center();
            h.hover_at(from);
            h.run_steps(1);
            h.drag_at(from);
            h.run_steps(1);
            for k in 1..=4 {
                h.hover_at(from + by * (k as f32 / 4.0));
                h.run_steps(1);
            }
            if escape {
                h.key_press(egui::Key::Escape);
                h.run_steps(1);
            }
            h.drop_at(from + by);
            h.run_steps(4);
        }
        let mut h: H = egui_kittest::Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(|_cc| {
            let mut app = PdfCraftApp::new();
            app.set_option("language", "en").unwrap();
            app.open_bytes("doc.pdf", None, blank()).unwrap();
            app.quick_tool = crate::QuickTool::Select;
            app.views[0].typst_at = Some((0, [50.0, 350.0]));
            app
        });
        h.run_steps(2);
        h.state_mut().typst_draft.code = "$ a = 50 / 6 $".into();
        let before = live(&mut h);
        drag(&mut h, egui::vec2(60.0, 40.0), false);
        let after = live(&mut h);
        assert!(after[0] > before[0] && after[3] < before[3], "right and down: {before:?} → {after:?}");
        assert_eq!(h.state().typst_draft.code, "$ a = 50 / 6 $");
        assert!(matches!(h.state().typst_draft.target, Some(TypstTarget::New { page: 0, .. })), "still one new annotation");
        drag(&mut h, egui::vec2(60.0, 40.0), true);
        assert_eq!(live(&mut h), after, "Escape puts it back");
        assert!(h.state().typst_draft.is_open(), "Escape let go of the drag alone");

        assert!(h.state_mut().typst_validate());
        h.state_mut().close_typst();
        h.run_steps(2);
        let id = h.state().views[0].id;
        let placed = |h: &H| h.state().session.get(id).unwrap().info.annotations[0].rect;
        let first = placed(&h);
        assert!((first[0] - after[0]).abs() < 2.0 && (first[3] - after[3]).abs() < 2.0, "added where it was dropped: {first:?} vs {after:?}");

        h.state_mut().views[0].comments.typst_request = Some((0, 0, false));
        h.run_steps(2);
        drag(&mut h, egui::vec2(-30.0, 50.0), false);
        let moved = placed(&h);
        assert!(moved[0] < first[0] && moved[3] < first[3], "the edited one moves: {first:?} → {moved:?}");
        let shown = live(&mut h);
        assert!((shown[0] - moved[0]).abs() < 2.0 && (shown[3] - moved[3]).abs() < 2.0, "and its drawing with it");
        drag(&mut h, egui::vec2(-2000.0, 0.0), false);
        assert!(placed(&h)[0] > -1.0, "it stays on the page: {:?}", placed(&h));
        assert_eq!(h.state().session.get(id).unwrap().info.annotations.len(), 1);
    }

    /// A Typst note on selected words is linked to them and highlights them with it.
    #[test]
    fn a_note_is_linked_to_its_words() {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.open_bytes("doc.pdf", None, blank()).unwrap();
        let (i, id) = app.active_ids().unwrap();
        let passage = [20.0, 300.0, 120.0, 312.0];
        let quads = vec![[20.0, 312.0, 120.0, 312.0, 20.0, 300.0, 120.0, 300.0]];
        app.views[i].comments.typst_link_request = Some((0, [130.0, 312.0], passage, quads));
        app.typst_frame_requests(i);
        assert!(app.typst_draft.is_open() && app.typst_draft.link.is_some());
        app.typst_draft.code = "Voir la définition $f(x)$".into();
        assert!(app.typst_validate());
        app.typst_frame_requests(i);
        let notes = &app.views[i].comments.typst_notes;
        assert!(notes.iter().any(|n| n.link == Some(passage)), "{notes:?}");
        let doc = app.session.get(id).unwrap();
        assert!(doc.info.annotations.iter().any(|a| a.subtype == "Highlight"), "the words are highlighted too");
    }

    /// The editor sits beside the page: a click on the page while it is open moves where the
    /// code goes without losing it, and closing gives the Tools pane its own width back.
    #[test]
    fn the_editor_beside_the_page_keeps_the_code_and_the_pane_width() {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.open_bytes("doc.pdf", None, blank()).unwrap();
        let (i, _) = app.active_ids().unwrap();
        let pane = crate::side_panels::Pane::Tools;
        let narrow = app.side_panels.width(pane);
        assert!(narrow < EDITOR_WIDTH, "the default pane is narrower than the editor");
        app.views[i].typst_at = Some((0, [50.0, 350.0]));
        app.typst_frame_requests(i);
        assert!(app.side_panels.width(pane) > narrow, "the pane widens for the editor");
        app.typst_draft.code = "$x + y$".into();
        app.views[i].typst_at = Some((0, [120.0, 200.0]));
        app.typst_frame_requests(i);
        assert_eq!(app.typst_draft.code, "$x + y$", "what is typed stays");
        assert_eq!(app.typst_draft.target, Some(TypstTarget::New { page: 0, at: [120.0, 200.0] }));
        app.close_typst();
        assert!(!app.typst_draft.is_open());
        assert_eq!(app.side_panels.width(pane), narrow, "the pane gets its width back");
    }

    #[test]
    fn every_box_offered_exists_in_the_templates() {
        for (name, _, _) in BOXES {
            assert!(pdfcraft_engine::typst::MODELES.contains(&format!("#let {name}(")), "{name}");
        }
    }

    /// A symbol goes where the cursor is; a formula piece outside a formula comes with its `$`,
    /// inside one without, and the cursor ends just after it.
    #[test]
    fn the_palette_puts_symbols_where_the_cursor_is() {
        let mut code = String::from("Soit  donc");
        let after = insert_symbol(&mut code, 5, "α", false);
        assert_eq!(code, "Soit α donc");
        assert_eq!(after, 6);
        let mut code = String::from("Aire : ");
        let after = insert_symbol(&mut code, 7, "sqrt(x)", true);
        assert_eq!(code, "Aire : $ sqrt(x) $");
        assert_eq!(after, code.chars().count());
        let mut code = String::from("$ a +  $");
        insert_symbol(&mut code, 5, "sqrt(x)", true);
        assert_eq!(code, "$ a +sqrt(x)  $", "already in a formula: no second $");
        let mut code = String::from(r"prix 5 \$ et ");
        insert_symbol(&mut code, usize::MAX, "sqrt(x)", true);
        assert!(code.ends_with("et $ sqrt(x) $"), r"a \$ is not a formula: {code}");
    }

    /// Templates keep their name and code, replace one of the same name, refuse an empty one, and
    /// come back from the settings; broken entries are left out.
    #[test]
    fn templates_are_kept_and_come_back() {
        let mut favorites = Vec::new();
        assert!(keep_favorite(&mut favorites, " Loi d'Ohm ", "$U = R I$"));
        assert!(keep_favorite(&mut favorites, "Boîte", "#info-box[a]"));
        assert!(keep_favorite(&mut favorites, "Loi d'Ohm", "$U = R dot I$"));
        assert!(!keep_favorite(&mut favorites, "  ", "$x$") && !keep_favorite(&mut favorites, "Vide", " \n"));
        assert_eq!(favorites, vec![("Loi d'Ohm".to_owned(), "$U = R dot I$".to_owned()), ("Boîte".to_owned(), "#info-box[a]".to_owned())]);
        let mut saved = favorites_to_json(&favorites);
        saved.as_array_mut().unwrap().push(serde_json::json!({"name": "", "code": "$x$"}));
        saved.as_array_mut().unwrap().push(serde_json::json!(42));
        assert_eq!(favorites_from_json(&saved), favorites);
        assert!(favorites_from_json(&serde_json::Value::Null).is_empty());
    }

    /// A box key puts an empty box where the cursor is, with the cursor inside it.
    #[test]
    fn a_box_key_puts_the_box_where_the_cursor_is() {
        let mut code = String::from("Avant  après");
        let inside = insert_box(&mut code, 6, "danger-box");
        assert_eq!(code, "Avant #danger-box[] après");
        assert_eq!(code.chars().nth(inside), Some(']'), "the cursor is inside the brackets");
        let mut code = String::from("é");
        insert_box(&mut code, usize::MAX, "info-box");
        assert_eq!(code, "é#info-box[]");
        // The code box is empty too, the cursor on the line between its marks, and it compiles.
        let mut code = String::new();
        let inside = insert_box(&mut code, 0, "code-box");
        assert!(!code.contains("print"), "{code}");
        code.insert_str(inside, "x = 1");
        assert!(code.lines().any(|l| l == "x = 1"), "{code}");
        assert!(pdfcraft_engine::typst_preview(&code, 1.0, None).is_ok(), "{code}");
    }

    /// The box keys come back from the settings, none kept gives the defaults, and a key that is
    /// not a box key or is taken twice is left out.
    #[test]
    fn box_keys_come_back_from_the_settings() {
        let keys = vec![("tip-box", box_key('K').unwrap()), ("danger-box", box_key('D').unwrap())];
        assert_eq!(keys_from_json(&keys_to_json(&keys)), vec![("danger-box", box_key('D').unwrap()), ("tip-box", box_key('K').unwrap())]);
        assert_eq!(keys_from_json(&serde_json::Value::Null), default_box_keys());
        let all_none = keys_to_json(&[]);
        assert!(keys_from_json(&all_none).is_empty(), "every key removed stays removed");
        let odd = serde_json::json!({"info-box": "cmd+C", "note-box": "cmd+N", "tip-box": "cmd+N"});
        assert_eq!(keys_from_json(&odd), vec![("note-box", box_key('N').unwrap())]);
    }

    /// The colours chosen come back from the settings; an unreadable one is left out.
    #[test]
    fn box_colours_come_back_from_the_settings() {
        colors_from_json(&serde_json::json!({"danger-box": "#12ab34", "tip-box": "vert", "pas-une-boite": "#000000"}));
        let saved = colors_to_json();
        let shown = box_rgb("danger-box", 0xc0262d);
        let other = box_rgb("tip-box", 0x13795b);
        colors_from_json(&serde_json::Value::Null);
        assert_eq!(saved, serde_json::json!({"danger-box": "#12ab34"}));
        assert_eq!(shown, [0x12, 0xab, 0x34]);
        assert_eq!(other, [0x13, 0x79, 0x5b], "an unreadable colour leaves the box's own");
        assert_eq!(box_rgb("danger-box", 0xc0262d), [0xc0, 0x26, 0x2d]);
    }
}

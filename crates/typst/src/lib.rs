//! Typage: Typst code compiled offline into one vector drawing, for Typst annotations.
//!
//! [`compile`] turns the code a person types into a page exactly the size of its content, as a
//! one-page PDF (which the engine turns into a stamp's appearance) and as SVG (for export). The
//! compiler is the `typst` library itself, embedded: fonts come from `typst-assets`, no file is
//! read from disk and no package is downloaded, so the same code always gives the same drawing,
//! with or without a network. The ready-made boxes of `modeles.typ` (`#warning-box[…]`,
//! `#info-box[…]`, `#code-box[…]`…) are always available, and so are the person's own definitions
//! ([`set_definitions`]), which may add functions or redefine a box.

use std::sync::{Arc, OnceLock, RwLock};

use typst::diag::{FileError, FileResult, Severity, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World, WorldExt};
use typst_layout::PagedDocument;

/// The ready-made boxes, imported before the person's code.
pub const MODELES: &str = include_str!("modeles.typ");

/// What the person's own definitions start as: comments saying how to write one.
pub const DEFINITIONS_EXAMPLE: &str = "// Vos propres fonctions Typst, disponibles dans toutes les annotations.
// Elles peuvent aussi remplacer un encadré prêt à l'emploi. Exemples (retirez les // pour les utiliser) :
// #let rose-box(body, title: none) = pdfbest-callout(body, title: title, accent: rgb(\"#c2185b\"), fill: rgb(\"#fce4ec\"))
// #let vecteur(x) = $arrow(#x)$
";

/// The person's own definitions (Typst code), used by every compilation from now on.
static DEFINITIONS: RwLock<String> = RwLock::new(String::new());

/// Use `text` as the person's own definitions. Refused, keeping the ones in use, when they don't
/// compile with a box and a formula after them, or are longer than [`MAX_SOURCE`].
pub fn set_definitions(text: &str) -> Result<(), TypstError> {
    check_definitions(text)?;
    if let Ok(mut d) = DEFINITIONS.write() {
        *d = text.to_owned();
    }
    Ok(())
}

/// Whether `text` would be accepted by [`set_definitions`], without using it.
pub fn check_definitions(text: &str) -> Result<(), TypstError> {
    if text.len() > MAX_SOURCE {
        return Err(TypstError::TooLong(text.len()));
    }
    compile_with("#info-box[$x$]", text).map(|_| ())
}

/// The person's own definitions in use ("" when there are none).
pub fn definitions() -> String {
    DEFINITIONS.read().map(|d| d.clone()).unwrap_or_default()
}

/// The boxes whose colour can be chosen ([`set_box_colors`]): those drawn by `pdfbest-callout`.
pub const COLORED_BOXES: [&str; 10] =
    ["warning-box", "danger-box", "info-box", "note-box", "tip-box", "success-box", "important-box", "example-box", "definition-box", "theorem-box"];

/// The colours the person chose for some boxes (name, red-green-blue), used from now on.
static BOX_COLORS: RwLock<Vec<(&'static str, [u8; 3])>> = RwLock::new(Vec::new());

/// Draw each box of `colors` (a name of [`COLORED_BOXES`] and its colour) in that colour: its edge
/// and title, and its pale background when `filled: true`. The other boxes keep their own; a name
/// that is not a box is left out.
pub fn set_box_colors(colors: &[(String, [u8; 3])]) {
    let kept = colors.iter().filter_map(|(name, rgb)| COLORED_BOXES.iter().find(|b| **b == name.as_str()).map(|b| (*b, *rgb))).collect();
    if let Ok(mut c) = BOX_COLORS.write() {
        *c = kept;
    }
}

/// The colours chosen with [`set_box_colors`].
pub fn box_colors() -> Vec<(&'static str, [u8; 3])> {
    BOX_COLORS.read().map(|c| c.clone()).unwrap_or_default()
}

/// Each box of [`COLORED_BOXES`] with the colour `modeles.typ` gives its edge.
pub const BOX_ACCENTS: [(&str, [u8; 3]); 10] = [
    ("warning-box", [0xc7, 0x77, 0x00]),
    ("danger-box", [0xc0, 0x26, 0x2d]),
    ("info-box", [0x1f, 0x6f, 0xb2]),
    ("note-box", [0x4b, 0x55, 0x63]),
    ("tip-box", [0x13, 0x79, 0x5b]),
    ("success-box", [0x2e, 0x7d, 0x32]),
    ("important-box", [0x7b, 0x2c, 0xbf]),
    ("example-box", [0x0e, 0x74, 0x90]),
    ("definition-box", [0x0e, 0x4f, 0x5c]),
    ("theorem-box", [0x1e, 0x3a, 0x8a]),
];

/// How strong a box's background is, in percent of its colour, until the person chooses.
pub const DEFAULT_FILL_STRENGTH: u8 = 20;
/// The strongest background offered: past it, black text no longer reads well on it.
pub const MAX_FILL_STRENGTH: u8 = 60;

/// The background of the boxes: its strength (percent of the box's colour), and whether every
/// box has one without `filled: true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoxFill {
    pub strength: u8,
    pub all: bool,
}

impl Default for BoxFill {
    fn default() -> Self {
        Self { strength: DEFAULT_FILL_STRENGTH, all: false }
    }
}

static BOX_FILL: RwLock<BoxFill> = RwLock::new(BoxFill { strength: DEFAULT_FILL_STRENGTH, all: false });

/// Use `fill` for the boxes' background from now on; the strength is kept between 1 and
/// [`MAX_FILL_STRENGTH`].
pub fn set_box_fill(fill: BoxFill) {
    let fill = BoxFill { strength: fill.strength.clamp(1, MAX_FILL_STRENGTH), all: fill.all };
    if let Ok(mut f) = BOX_FILL.write() {
        *f = fill;
    }
}

/// The background chosen with [`set_box_fill`].
pub fn box_fill() -> BoxFill {
    BOX_FILL.read().map(|f| *f).unwrap_or_default()
}

/// Typage: the space between two lines of an annotation, in em of its text (Typst's own is 0.65):
/// also between the lines of an equation, so fractions on one line don't touch the next.
pub const DEFAULT_LEADING: f64 = 0.8;
pub const MIN_LEADING: f64 = 0.2;
pub const MAX_LEADING: f64 = 3.0;

static LEADING: RwLock<f64> = RwLock::new(DEFAULT_LEADING);

/// Space lines `em` apart from now on (kept between [`MIN_LEADING`] and [`MAX_LEADING`]).
pub fn set_leading(em: f64) {
    let em = if em.is_finite() { em.clamp(MIN_LEADING, MAX_LEADING) } else { DEFAULT_LEADING };
    if let Ok(mut l) = LEADING.write() {
        *l = em;
    }
}

/// The space chosen with [`set_leading`].
pub fn leading() -> f64 {
    LEADING.read().map(|l| *l).unwrap_or(DEFAULT_LEADING)
}

/// The ready-made boxes, each coloured box redefined after them with its chosen colour and the
/// chosen background: `filled: true` always has a background, `filled: false` never, and with
/// no `filled` a box has one when every box should.
fn modeles_text() -> String {
    let mut text = MODELES.to_owned();
    text.push_str(&box_redefinitions(box_fill(), &box_colors()));
    text
}

/// The boxes redefined for `fill` and the colours `chosen` (see [`modeles_text`]).
fn box_redefinitions(fill: BoxFill, chosen: &[(&str, [u8; 3])]) -> String {
    let mut text = String::new();
    for (name, own) in BOX_ACCENTS {
        let [r, g, b] = chosen.iter().find(|(n, _)| *n == name).map_or(own, |(_, c)| *c);
        let c = format!("rgb(\"#{r:02x}{g:02x}{b:02x}\")");
        let lighten = 100 - u32::from(fill.strength);
        let by_default = if fill.all { "true" } else { "false" };
        text.push_str(&format!(
            "\n#let {name}(body, title: none, filled: auto) = pdfbest-callout(body, title: title, accent: {c}, fill: if filled == true or (filled == auto and {by_default}) {{ {c}.lighten({lighten}%) }} else {{ none }})"
        ));
    }
    text
}

/// The longest code accepted, in bytes: an annotation is a formula, a table or a short text.
pub const MAX_SOURCE: usize = 256 * 1024;

/// The name of the PDF key, on the annotation, that keeps its Typst code.
pub const SOURCE_KEY: &[u8] = b"PdfBestTypst";

/// A compiled annotation.
#[derive(Clone, Debug)]
pub struct Rendered {
    /// A one-page PDF whose page is the drawing, sized to its content.
    pub pdf: Vec<u8>,
    /// The same drawing as an SVG document (vector).
    pub svg: String,
    /// Its size in points (width, height).
    pub size: (f64, f64),
    /// Warnings from the compiler (the drawing was made anyway).
    pub warnings: Vec<Message>,
}

/// A message about the person's code, placed in it when it can be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    /// 1-based line and column in the person's code, when the message points into it.
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub text: String,
}

impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.line, self.column) {
            (Some(l), Some(c)) => write!(f, "ligne {l}, colonne {c} : {}", self.text),
            (Some(l), None) => write!(f, "ligne {l} : {}", self.text),
            _ => f.write_str(&self.text),
        }
    }
}

/// Why the code gave no drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypstError {
    Empty,
    TooLong(usize),
    /// The compiler's errors, in the order it found them.
    Code(Vec<Message>),
    /// The code made no page, or the PDF or SVG writer refused it.
    Output(String),
}

impl std::fmt::Display for TypstError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("le code Typst est vide"),
            Self::TooLong(n) => write!(f, "le code Typst est trop long ({n} octets, au plus {MAX_SOURCE})"),
            Self::Code(m) => {
                let list: Vec<String> = m.iter().map(ToString::to_string).collect();
                f.write_str(&list.join("\n"))
            }
            Self::Output(e) => write!(f, "le dessin n'a pas pu être produit : {e}"),
        }
    }
}

impl std::error::Error for TypstError {}

/// The files of a compilation: `main.typ` (frame and boxes), `annotation.typ` (the person's code).
const MAIN: &str = "/main.typ";
const CODE: &str = "/annotation.typ";
const BOXES: &str = "/pdf_best/modeles.typ";
const OWN: &str = "/pdf_best/perso.typ";

/// Put before the person's definitions, on their first line, so they can use the boxes.
const OWN_IMPORT: &str = "#import \"/pdf_best/modeles.typ\": *; ";

/// Put before the person's code, on its first line, so the boxes are in its scope; the `;` ends
/// the import, so the code's own lines keep their numbers (columns on line 1 are shifted back).
const IMPORT: &str = "#import \"/pdf_best/modeles.typ\": *; #import \"/pdf_best/perso.typ\": *; ";

/// What wraps the person's code: a page the size of its content, or `width` points wide with its
/// lines wrapping to it, a transparent background, and the boxes. Kept apart from the code so
/// messages point at the person's own lines. `extra`: more room on the left, top, right and
/// bottom, in points, for what is drawn past the lines (a large operator below the last line, an
/// accent above the first): see [`overflow`].
fn main_text(width: Option<f64>, extra: [f64; 4]) -> String {
    let width = width.map_or_else(|| "auto".to_owned(), |w| format!("{:.2}pt", (w + extra[0] + extra[2]).clamp(MIN_WIDTH, MAX_WIDTH)));
    let [l, t, r, b] = extra.map(|e| 2.0 + e);
    let leading = leading();
    format!(
        "#set page(width: {width}, height: auto, margin: (left: {l:.2}pt, top: {t:.2}pt, right: {r:.2}pt, bottom: {b:.2}pt), fill: none)\n\
         #set text(lang: \"fr\")\n\
         #set par(leading: {leading:.3}em)\n\
         #import \"{BOXES}\": *\n\
         #import \"{OWN}\": *\n\
         #include \"{CODE}\"\n"
    )
}

fn file_id(path: &str) -> Option<FileId> {
    Some(RootedPath::new(VirtualRoot::Project, VirtualPath::new(path).ok()?).intern())
}

/// The fonts bundled with Typst, read once.
fn fonts() -> &'static (LazyHash<FontBook>, Vec<Font>) {
    static FONTS: OnceLock<(LazyHash<FontBook>, Vec<Font>)> = OnceLock::new();
    FONTS.get_or_init(|| {
        let fonts: Vec<Font> = typst_assets::fonts().flat_map(|data| Font::iter(Bytes::new(data))).collect();
        (LazyHash::new(FontBook::from_fonts(&fonts)), fonts)
    })
}

fn library() -> &'static LazyHash<Library> {
    static LIBRARY: OnceLock<LazyHash<Library>> = OnceLock::new();
    LIBRARY.get_or_init(|| LazyHash::new(Library::default()))
}

/// The world of one compilation: three sources in memory, the bundled fonts, nothing else.
struct Sandbox {
    main: Source,
    code: Source,
    boxes: Source,
    own: Source,
}

impl World for Sandbox {
    fn library(&self) -> &LazyHash<Library> {
        library()
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &fonts().0
    }

    fn main(&self) -> FileId {
        self.main.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        [&self.main, &self.code, &self.boxes, &self.own]
            .into_iter()
            .find(|s| s.id() == id)
            .cloned()
            .ok_or_else(|| refused(id))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        // Annotations draw only what their code says: no image or data file from disk.
        Err(refused(id))
    }

    fn font(&self, index: usize) -> Option<Font> {
        fonts().1.get(index).cloned()
    }

    fn today(&self, offset: Option<typst::foundations::Duration>) -> Option<Datetime> {
        let _ = offset;
        // A fixed date keeps a drawing the same every time it is compiled again.
        None
    }
}

/// Packages need a download and other files a disk: an annotation gets neither.
fn refused(id: FileId) -> FileError {
    match id.root() {
        VirtualRoot::Package(spec) => FileError::Other(Some(
            format!("le paquet {spec} n'est pas disponible : Typage fonctionne sans internet et ne télécharge aucun paquet").into(),
        )),
        VirtualRoot::Project => FileError::Other(Some(
            "une annotation ne peut pas lire de fichier (images et données doivent être écrites dans le code)".into(),
        )),
    }
}

/// The compiler's most frequent messages in plain French; others stay as Typst wrote them.
pub fn french(text: &str) -> String {
    const EXACT: &[(&str, &str)] = &[
        ("unclosed delimiter", "délimiteur non fermé : une parenthèse, un crochet, une accolade ou un $ n'est pas refermé"),
        ("unclosed string", "texte entre guillemets non refermé"),
        ("unclosed raw text", "bloc de code ``` non refermé"),
        ("unexpected closing bracket", "crochet fermant ] en trop"),
        ("unexpected closing paren", "parenthèse fermante ) en trop"),
        ("unexpected closing brace", "accolade fermante } en trop"),
        ("unexpected argument", "argument en trop"),
        ("unexpected end of block comment", "fin de commentaire */ en trop"),
        ("unexpected dollar sign", "signe $ en trop"),
        ("unexpected colon", "deux-points en trop"),
        ("unexpected comma", "virgule en trop"),
        ("unexpected equals sign", "signe = inattendu"),
        ("division by zero", "division par zéro"),
    ];
    // (English start, French, whether the rest of the message, a name, follows the French).
    const PREFIX: &[(&str, &str, bool)] = &[
        ("unknown variable: ", "nom inconnu : ", true),
        ("unknown symbol modifier", "variante de symbole inconnue", false),
        ("unexpected argument: ", "argument inconnu : ", true),
        ("missing argument: ", "argument manquant : ", true),
        ("duplicate argument: ", "argument donné deux fois : ", true),
        ("the character ", "ce caractère n'est pas permis ici : ", true),
        ("cannot add ", "impossible d'additionner ", true),
        ("cannot multiply ", "impossible de multiplier ", true),
        ("if you meant to display multiple letters as is", "pour écrire plusieurs lettres, séparez-les par des espaces (a b) ou mettez-les entre guillemets (\"abc\")", false),
        ("if you meant to display this as text", "pour l'écrire comme du texte, mettez-le entre guillemets", false),
        ("if you wanted to display a symbol", "pour un symbole, cherchez son nom dans Symboles", false),
    ];
    let text = text.trim();
    if let Some((_, f)) = EXACT.iter().find(|(e, _)| *e == text) {
        return (*f).to_owned();
    }
    for (p, f, keep) in PREFIX {
        if let Some(rest) = text.strip_prefix(p) {
            // `the character `#` is not valid in code`: only the quoted character is kept.
            let rest = rest.split(" is not valid").next().unwrap_or(rest);
            return if *keep { format!("{f}{rest}") } else { (*f).to_owned() };
        }
    }
    if let Some(rest) = text.strip_prefix("expected ") {
        return match rest.split_once(", found ") {
            Some((a, b)) => format!("{} attendu, mais {} trouvé", french_word(a), french_word(b)),
            None => format!("{} attendu ici", french_word(rest)),
        };
    }
    text.to_owned()
}

fn french_word(w: &str) -> String {
    const WORDS: &[(&str, &str)] = &[
        ("expression", "une expression"),
        ("comma", "une virgule"),
        ("colon", "deux-points"),
        ("semicolon or line break", "un point-virgule ou un retour à la ligne"),
        ("closing paren", "une parenthèse fermante )"),
        ("closing bracket", "un crochet fermant ]"),
        ("closing brace", "une accolade fermante }"),
        ("content", "du contenu"),
        ("string", "du texte entre guillemets"),
        ("integer", "un nombre entier"),
        ("float", "un nombre"),
        ("length", "une longueur"),
        ("color", "une couleur"),
        ("identifier", "un nom"),
        ("dollar sign", "un signe $"),
        ("body", "un contenu entre crochets"),
        ("function", "une fonction"),
        ("array", "une liste"),
        ("dictionary", "un dictionnaire"),
        ("boolean", "true ou false"),
    ];
    WORDS.iter().find(|(e, _)| *e == w).map_or_else(|| w.to_owned(), |(_, f)| (*f).to_owned())
}

fn message(world: &Sandbox, d: &SourceDiagnostic) -> Message {
    let mut text = french(&d.message);
    for h in &d.hints {
        text.push_str(&format!(" (conseil : {})", french(&h.v)));
    }
    let span = d.span;
    let (line, column) = match (span.id(), world.range(span)) {
        (Some(id), Some(range)) if id == world.code.id() => {
            let lines = world.code.lines();
            {
                let line = lines.byte_to_line(range.start);
                let column = lines.byte_to_column(range.start).map(|c| if line == Some(0) { c.saturating_sub(IMPORT.chars().count()) } else { c });
                (line.map(|l| l + 1), column.map(|c| c + 1))
            }
        }
        (Some(id), Some(range)) if id == world.own.id() => {
            // Said apart: the line is in the person's definitions, not in this annotation.
            let line = world.own.lines().byte_to_line(range.start).map(|l| l + 1);
            text = match line {
                Some(l) => format!("dans vos définitions, ligne {l} : {text}"),
                None => format!("dans vos définitions : {text}"),
            };
            (None, None)
        }
        _ => (None, None),
    };
    Message { line, column, text }
}

/// Compile `code` into one drawing, with the person's own definitions. Errors carry the
/// compiler's messages, placed in `code`.
pub fn compile(code: &str) -> Result<Rendered, TypstError> {
    compile_with(code, &definitions())
}

/// The narrowest and widest a wrapped annotation's page can be, in points.
pub const MIN_WIDTH: f64 = 20.0;
pub const MAX_WIDTH: f64 = 5000.0;

/// The name of the PDF key, on the annotation, that keeps the width its lines wrap to, in points
/// as Typst lays it out (before the annotation's scale). No key: the drawing is its natural width.
pub const WIDTH_KEY: &[u8] = b"PdfBestTypstWidth";

/// The name of the PDF key, on the annotation, that keeps the passage of the page it is linked
/// to: four numbers, its left, bottom, right and top in user space. Typage draws a line from the
/// passage to the annotation; other readers show the annotation and the passage's highlight.
pub const LINK_KEY: &[u8] = b"PdfBestTypstLink";

/// The passage written under [`LINK_KEY`], or `None` when the text is not four numbers.
pub fn parse_link(text: &str) -> Option<[f64; 4]> {
    let n: Vec<f64> = text.split_whitespace().filter_map(|v| v.parse().ok()).filter(|v: &f64| v.is_finite()).collect();
    match n[..] {
        [a, b, c, d] => Some([a.min(c), b.min(d), a.max(c), b.max(d)]),
        _ => None,
    }
}

/// The text kept under [`LINK_KEY`] for the passage `rect`.
pub fn link_text(rect: [f64; 4]) -> String {
    format!("{:.2} {:.2} {:.2} {:.2}", rect[0], rect[1], rect[2], rect[3])
}

/// The width to lay `code` out at so it is no wider than `max` points: `None` (its natural width)
/// when it fits or there is no `max`, else `max`, so its lines wrap rather than shrink.
pub fn fit_width(code: &str, max: Option<f64>) -> Result<Option<f64>, TypstError> {
    let Some(max) = max.filter(|m| m.is_finite() && *m > 0.0) else { return Ok(None) };
    let natural = compile(code)?;
    Ok((natural.size.0 > max + 0.5).then(|| max.clamp(MIN_WIDTH, MAX_WIDTH)))
}

/// [`compile`] at `width` points wide (its lines wrap to it), or its natural width when `None`.
pub fn compile_wrapped(code: &str, width: Option<f64>) -> Result<Rendered, TypstError> {
    compile_full(code, &definitions(), width.filter(|w| w.is_finite()))
}

/// [`compile`] with `own` as the person's definitions.
pub fn compile_with(code: &str, own: &str) -> Result<Rendered, TypstError> {
    compile_full(code, own, None)
}

fn compile_full(code: &str, own: &str, width: Option<f64>) -> Result<Rendered, TypstError> {
    if code.trim().is_empty() {
        return Err(TypstError::Empty);
    }
    if code.len() > MAX_SOURCE {
        return Err(TypstError::TooLong(code.len()));
    }
    // Laid out once; again, with room for it, when something is drawn past the page's edge.
    let (first, page) = compile_once(code, own, width, [0.0; 4])?;
    let mut extra = overflow(&page);
    // A width asked for is kept: only room above and below is added then.
    if width.is_some() {
        extra[0] = 0.0;
        extra[2] = 0.0;
    }
    if extra.iter().all(|e| *e < 0.25) {
        return Ok(first);
    }
    Ok(compile_once(code, own, width, extra.map(|e| e + 0.5))?.0)
}

/// How far, in points, what the page draws goes past its left, top, right and bottom edges:
/// glyphs (a sum sign hanging below the line), shapes and images, groups' transforms included.
fn overflow(page: &typst_layout::Page) -> [f64; 4] {
    use typst::layout::{Frame, FrameItem, Point, Transform};
    fn walk(frame: &Frame, ts: Transform, ink: &mut [f64; 4]) {
        for (pos, item) in frame.items() {
            let ts = ts.pre_concat(Transform::translate(pos.x, pos.y));
            let [a, c] = match item {
                FrameItem::Group(g) => {
                    walk(&g.frame, ts.pre_concat(g.transform), ink);
                    continue;
                }
                FrameItem::Text(t) => {
                    // The run's glyph box, from its baseline, already downward like the page.
                    let b = t.bbox();
                    [b.min, b.max]
                }
                FrameItem::Shape(shape, _) => {
                    let b = shape.bbox(true);
                    [b.min, b.max]
                }
                FrameItem::Image(_, size, _) => [Point::zero(), size.to_point()],
                _ => continue,
            };
            for p in [a, c, Point::new(a.x, c.y), Point::new(c.x, a.y)] {
                let p = p.transform(ts);
                let (x, y) = (p.x.to_pt(), p.y.to_pt());
                if x.is_finite() && y.is_finite() {
                    *ink = [ink[0].min(x), ink[1].min(y), ink[2].max(x), ink[3].max(y)];
                }
            }
        }
    }
    let size = page.frame.size();
    let mut ink = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    walk(&page.frame, Transform::identity(), &mut ink);
    if !ink[0].is_finite() {
        return [0.0; 4];
    }
    // At most a page's worth either way: a drawing thrown far away gets no more room than that.
    let cap = |v: f64| v.clamp(0.0, 500.0);
    [cap(-ink[0]), cap(-ink[1]), cap(ink[2] - size.x.to_pt()), cap(ink[3] - size.y.to_pt())]
}

/// One layout of `code` with `extra` room around it: the drawing, and its page to measure.
fn compile_once(code: &str, own: &str, width: Option<f64>, extra: [f64; 4]) -> Result<(Rendered, typst_layout::Page), TypstError> {
    let id = |p| file_id(p).ok_or_else(|| TypstError::Output(format!("chemin interne {p}")));
    let world = Sandbox {
        main: Source::new(id(MAIN)?, main_text(width, extra)),
        code: Source::new(id(CODE)?, format!("{IMPORT}{code}")),
        boxes: Source::new(id(BOXES)?, modeles_text()),
        own: Source::new(id(OWN)?, format!("{OWN_IMPORT}{own}")),
    };
    let warned = typst::compile::<PagedDocument>(&world);
    let warnings: Vec<Message> = warned.warnings.iter().map(|d| message(&world, d)).collect();
    let document = warned.output.map_err(|errors| {
        TypstError::Code(errors.iter().filter(|d| d.severity == Severity::Error).map(|d| message(&world, d)).collect())
    })?;
    let page = match document.pages() {
        [] => return Err(TypstError::Output("le code ne produit aucune page".into())),
        [page] => page,
        more => {
            return Err(TypstError::Code(vec![Message {
                line: None,
                column: None,
                text: format!("le code produit {} pages ; une annotation tient sur une seule (retirez les sauts de page)", more.len()),
            }]));
        }
    };
    let size = page.frame.size();
    let size = (size.x.to_pt(), size.y.to_pt());
    let pdf = typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default()).map_err(|errors| {
        TypstError::Output(errors.iter().map(|d| d.message.to_string()).collect::<Vec<_>>().join("; "))
    })?;
    let svg = typst_svg::svg(page, &typst_svg::SvgOptions::default());
    Ok((Rendered { pdf, svg, size, warnings }, page.clone()))
}

/// The drawing of `code` shared between threads (the live preview compiles off the UI thread).
pub fn compile_shared(code: &str) -> Result<Arc<Rendered>, TypstError> {
    compile(code).map(Arc::new)
}

#[cfg(test)]
mod tests;

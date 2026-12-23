//! Typage: Typst annotations, from the edit to the saved file read by another PDF library.

use std::sync::Arc;

use super::tests::fixture;
use super::*;

fn session_with(n: usize) -> (Session, DocId) {
    let mut s = Session::new().with_clock(|| 1_700_000_000);
    let id = s.open("fixture.pdf", None, Arc::new(fixture(n)), None).expect("opens");
    (s, id)
}

const FORMULA: &str = "$ E_c = 1/2 m v^2 $";

fn add(s: &mut Session, id: DocId, page: usize, at: [f64; 2], scale: f64, source: &str) {
    s.apply(id, Edit::AddTypstStamp { page, at, scale, source: source.into(), author: "Test".into(), max_width: None, link: None }).expect("adds the Typst annotation");
}

/// The annotations of `page` in `pdf`, as lopdf (an independent PDF library) reads them.
fn lopdf_annots(pdf: &[u8], page: usize) -> (lopdf::Document, Vec<lopdf::Dictionary>) {
    let doc = lopdf::Document::load_mem(pdf).expect("the saved PDF opens in lopdf");
    let page_id = *doc.get_pages().get(&(page as u32 + 1)).expect("page");
    let page = doc.get_dictionary(page_id).expect("page dict");
    let annots = match page.get(b"Annots").expect("the page has annotations") {
        lopdf::Object::Reference(r) => doc.get_object(*r).and_then(lopdf::Object::as_array).expect("array").clone(),
        lopdf::Object::Array(a) => a.clone(),
        other => panic!("{other:?}"),
    };
    let dicts = annots
        .iter()
        .map(|a| match a {
            lopdf::Object::Reference(r) => doc.get_dictionary(*r).expect("annotation").clone(),
            lopdf::Object::Dictionary(d) => d.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    (doc, dicts)
}

fn text(doc: &lopdf::Document, d: &lopdf::Dictionary, key: &[u8]) -> Option<String> {
    let o = d.get(key).ok()?;
    let o = match o {
        lopdf::Object::Reference(r) => doc.get_object(*r).ok()?,
        o => o,
    };
    let bytes = o.as_str().ok()?;
    Some(lopdf::decode_text_string(o).unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned()))
}

fn rect(d: &lopdf::Dictionary) -> [f32; 4] {
    let a = d.get(b"Rect").and_then(lopdf::Object::as_array).expect("Rect");
    let n: Vec<f32> = a.iter().map(|o| o.as_float().expect("number")).collect();
    [n[0].min(n[2]), n[1].min(n[3]), n[0].max(n[2]), n[1].max(n[3])]
}

#[test]
fn a_typst_annotation_is_a_stamp_any_reader_draws_and_keeps_its_code() {
    let (mut s, id) = session_with(2);
    let source = "#warning-box[Ne pas oublier : $x != 0$]\n// accents : é à ç";
    add(&mut s, id, 1, [30.0, 250.0], 1.0, source);
    assert_eq!(s.typst_source(id, 1, 0).as_deref(), Some(source));

    let saved = s.save_bytes(id).unwrap();
    let (doc, annots) = lopdf_annots(&saved, 1);
    assert_eq!(annots.len(), 1);
    let a = &annots[0];
    assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Stamp");
    // Its look is a vector drawing (an appearance stream), which every reader shows.
    let ap = a.get(b"AP").and_then(lopdf::Object::as_dict).expect("/AP");
    assert!(ap.get(b"N").is_ok(), "normal appearance");
    // The code, hidden in the annotation, comes back character for character.
    assert_eq!(text(&doc, a, pdfcraft_typst::SOURCE_KEY).as_deref(), Some(source));
    // Its top-left corner is where it was placed, on the page.
    let r = rect(a);
    assert!((r[0] - 30.0).abs() < 0.01 && (r[3] - 250.0).abs() < 0.01, "{r:?}");
    assert!(r[2] > r[0] + 20.0 && r[1] < r[3] - 10.0, "{r:?}");

    // Reopened by Typage, the code is still there to edit.
    let mut again = Session::new().with_clock(|| 1_700_000_000);
    let id2 = again.open("saved.pdf", None, saved, None).unwrap();
    assert_eq!(again.typst_source(id2, 1, 0).as_deref(), Some(source));
    assert_eq!(again.get(id2).unwrap().info.annotations.len(), 1);
}

/// Typage: the size chosen when the code is edited draws it larger, from the same corner.
#[test]
fn editing_the_code_at_another_size_draws_it_larger_from_its_corner() {
    let (mut s, id) = session_with(1);
    add(&mut s, id, 0, [40.0, 200.0], 1.0, "$x + y$");
    let before = s.get(id).unwrap().info.annotations[0].rect;
    s.apply(id, Edit::EditTypstStamp { page: 0, index: 0, source: "$x + y$".into(), author: "Test".into(), max_width: None, scale: Some(2.0) }).unwrap();
    let after = s.get(id).unwrap().info.annotations[0].rect;
    let w = |r: [f32; 4]| ((r[2] - r[0]).abs(), (r[3] - r[1]).abs());
    assert!(w(after).0 > w(before).0 * 1.8 && w(after).1 > w(before).1 * 1.8, "{before:?} → {after:?}");
    assert!((before[0].min(before[2]) - after[0].min(after[2])).abs() < 0.5, "same left edge");
    assert!((before[1].max(before[3]) - after[1].max(after[3])).abs() < 0.5, "same top edge");
}

#[test]
fn editing_the_code_keeps_the_corner_and_the_scale() {
    let (mut s, id) = session_with(1);
    add(&mut s, id, 0, [40.0, 200.0], 2.0, "$x$");
    let before = s.get(id).unwrap().info.annotations[0].rect;
    s.apply(id, Edit::EditTypstStamp { page: 0, index: 0, source: "$x + y + z + w$".into(), author: "Test".into(), max_width: None, scale: None }).unwrap();
    let doc = s.get(id).unwrap();
    assert_eq!(doc.info.annotations.len(), 1, "replaced, not added");
    let after = doc.info.annotations[0].rect;
    let left = |r: [f32; 4]| r[0].min(r[2]);
    let top = |r: [f32; 4]| r[1].max(r[3]);
    let width = |r: [f32; 4]| (r[2] - r[0]).abs();
    let height = |r: [f32; 4]| (r[3] - r[1]).abs();
    assert!((left(after) - left(before)).abs() < 0.01 && (top(after) - top(before)).abs() < 0.01, "{before:?} {after:?}");
    assert!(width(after) > width(before) * 2.0, "a longer formula is wider");
    // Same scale: the height of one line of maths doesn't change.
    assert!((height(after) - height(before)).abs() < height(before) * 0.25, "{before:?} {after:?}");
    assert_eq!(s.typst_source(id, 0, 0).as_deref(), Some("$x + y + z + w$"));

    // Undo brings the first code back.
    s.undo(id).unwrap();
    assert_eq!(s.typst_source(id, 0, 0).as_deref(), Some("$x$"));
}

#[test]
fn code_with_errors_changes_nothing() {
    let (mut s, id) = session_with(1);
    let err = s.apply(id, Edit::AddTypstStamp { page: 0, at: [10.0, 100.0], scale: 1.0, source: "#let x = (".into(), author: "T".into(), max_width: None, link: None });
    assert!(err.is_err());
    assert!(s.get(id).unwrap().info.annotations.is_empty());
    add(&mut s, id, 0, [10.0, 100.0], 1.0, FORMULA);
    let err = s.apply(id, Edit::EditTypstStamp { page: 0, index: 0, source: "#nexistepas[]".into(), author: "T".into(), max_width: None, scale: None });
    assert!(err.is_err());
    assert_eq!(s.typst_source(id, 0, 0).as_deref(), Some(FORMULA));
}

#[test]
fn other_annotations_survive_typst_annotations_and_saves() {
    let (mut s, id) = session_with(1);
    let shape = Shape::Rectangle { rect: [20.0, 20.0, 60.0, 60.0] };
    let style = Style::default_for(&shape);
    s.apply(id, Edit::AddAnnotation(NewAnnotation { page: 0, style, shape, contents: "Carré".into(), author: "Test".into() })).unwrap();
    let first = s.save_bytes(id).unwrap();
    let mut s2 = Session::new().with_clock(|| 1_700_000_000);
    let id2 = s2.open("one.pdf", None, first, None).unwrap();
    add(&mut s2, id2, 0, [100.0, 280.0], 1.0, FORMULA);
    add(&mut s2, id2, 0, [100.0, 150.0], 1.0, "#info-box[Deux]");
    // Editing the first Typst annotation leaves the square and the other one alone.
    s2.apply(id2, Edit::EditTypstStamp { page: 0, index: 1, source: "$a^2 + b^2 = c^2$".into(), author: "Test".into(), max_width: None, scale: None }).unwrap();
    let saved = s2.save_bytes(id2).unwrap();
    let (doc, annots) = lopdf_annots(&saved, 0);
    assert_eq!(annots.len(), 3, "the square and two Typst annotations");
    let square: Vec<_> = annots.iter().filter(|a| a.get(b"Subtype").unwrap().as_name().unwrap() == b"Square").collect();
    assert_eq!(square.len(), 1);
    assert_eq!(rect(square[0]), [20.0, 20.0, 60.0, 60.0]);
    assert_eq!(text(&doc, square[0], b"Contents").as_deref(), Some("Carré"));
    let mut codes: Vec<String> = annots.iter().filter_map(|a| text(&doc, a, pdfcraft_typst::SOURCE_KEY)).collect();
    codes.sort();
    assert_eq!(codes, vec!["#info-box[Deux]".to_owned(), "$a^2 + b^2 = c^2$".to_owned()]);
}

#[test]
fn a_comment_that_is_not_typst_cannot_be_edited_as_typst() {
    let (mut s, id) = session_with(1);
    let shape = Shape::Rectangle { rect: [20.0, 20.0, 60.0, 60.0] };
    let style = Style::default_for(&shape);
    s.apply(id, Edit::AddAnnotation(NewAnnotation { page: 0, style, shape, contents: "x".into(), author: "T".into() })).unwrap();
    assert_eq!(s.typst_source(id, 0, 0), None);
    assert!(s.apply(id, Edit::EditTypstStamp { page: 0, index: 0, source: FORMULA.into(), author: "T".into(), max_width: None, scale: None }).is_err());
}

/// Made narrower from a side, a Typst annotation's text keeps its size and wraps: it gets taller,
/// as wide as asked, from the same corner; editing its code then keeps that width.
#[test]
fn a_narrower_typst_annotation_wraps_its_text() {
    let (mut s, id) = session_with(1);
    let words = "Un texte assez long pour tenir sur plusieurs lignes une fois la boîte rétrécie.";
    add(&mut s, id, 0, [40.0, 300.0], 2.0, words);
    let left = |r: [f32; 4]| r[0].min(r[2]);
    let top = |r: [f32; 4]| r[1].max(r[3]);
    let width = |r: [f32; 4]| (r[2] - r[0]).abs();
    let height = |r: [f32; 4]| (r[3] - r[1]).abs();
    let before = s.get(id).unwrap().info.annotations[0].rect;
    let narrow = f64::from(width(before)) / 3.0;
    s.apply(id, Edit::WrapTypstStamp { page: 0, index: 0, width: narrow }).unwrap();
    let doc = s.get(id).unwrap();
    assert_eq!(doc.info.annotations.len(), 1, "replaced, not added");
    let after = doc.info.annotations[0].rect;
    assert!((f64::from(width(after)) - narrow).abs() < 1.0, "as wide as asked: {narrow} {after:?}");
    assert!(height(after) > height(before) * 2.0, "its lines wrap, so it is taller: {before:?} {after:?}");
    assert!((left(after) - left(before)).abs() < 0.01 && (top(after) - top(before)).abs() < 0.01, "same corner: {before:?} {after:?}");
    assert_eq!(s.typst_source(id, 0, 0).as_deref(), Some(words), "the same code");

    // New code keeps the width it wraps to.
    s.apply(id, Edit::EditTypstStamp { page: 0, index: 0, source: format!("{words} {words}"), author: "Test".into(), max_width: None, scale: None }).unwrap();
    let edited = s.get(id).unwrap().info.annotations[0].rect;
    assert!((width(edited) - width(after)).abs() < 1.0, "{after:?} {edited:?}");
    assert!(height(edited) > height(after), "more text, more lines: {after:?} {edited:?}");

    // Undone, it is back as it was.
    s.undo(id).unwrap();
    s.undo(id).unwrap();
    let undone = s.get(id).unwrap().info.annotations[0].rect;
    assert!((width(undone) - width(before)).abs() < 0.01 && (height(undone) - height(before)).abs() < 0.01, "{before:?} {undone:?}");
}

/// A maximum width: text that would be wider wraps to it, its letters keeping their size; a
/// short formula keeps its natural size; editing the code without a kept width applies it too.
#[test]
fn a_long_text_wraps_to_the_widest_allowed() {
    let (mut s, id) = session_with(1);
    let words = "Il faut appliquer la force au bon endroit afin de pouvoir trouver les angles correctement, ici la force.";
    let width = |r: [f32; 4]| f64::from((r[2] - r[0]).abs());
    let height = |r: [f32; 4]| f64::from((r[3] - r[1]).abs());
    let rect = |s: &Session, i: usize| s.get(id).unwrap().info.annotations[i].rect;
    add(&mut s, id, 0, [20.0, 500.0], 1.0, words);
    let free = rect(&s, 0);
    add(&mut s, id, 0, [20.0, 400.0], 1.0, FORMULA);
    let formula = width(rect(&s, 1));
    // Room for the formula, not for the text on one line.
    let max = formula * 1.5;
    assert!(max < width(free), "the text alone is wider: {formula} {free:?}");
    s.apply(id, Edit::AddTypstStamp { page: 0, at: [20.0, 300.0], scale: 1.0, source: FORMULA.into(), author: "T".into(), max_width: Some(max), link: None }).unwrap();
    assert!((width(rect(&s, 2)) - formula).abs() < 0.5, "a short formula keeps its own width");
    s.apply(id, Edit::AddTypstStamp { page: 0, at: [20.0, 200.0], scale: 1.0, source: words.into(), author: "T".into(), max_width: Some(max), link: None }).unwrap();
    let wrapped = rect(&s, 3);
    assert!(width(wrapped) <= max + 0.5, "no wider than allowed: {max} {wrapped:?}");
    assert!(height(wrapped) > height(free) * 2.0, "its lines wrap instead of shrinking: {free:?} {wrapped:?}");
    s.apply(id, Edit::EditTypstStamp { page: 0, index: 2, source: words.into(), author: "T".into(), max_width: Some(max), scale: None }).unwrap();
    // The edited annotation takes the last place.
    let edited = rect(&s, 3);
    assert!(width(edited) <= max + 0.5, "editing applies it too: {edited:?}");
}

/// Whatever the maximum, an annotation never goes past the right edge of the page: its lines
/// wrap a little before it.
#[test]
fn an_annotation_stays_inside_the_page() {
    let (mut s, id) = session_with(1);
    let right = s.get(id).unwrap().page_boxes()[0][1][2];
    let words = "Un texte bien trop long pour tenir sur une seule ligne de la page, même en partant du milieu de celle-ci.";
    let left = right / 2.0;
    s.apply(id, Edit::AddTypstStamp { page: 0, at: [left, 300.0], scale: 1.0, source: words.into(), author: "T".into(), max_width: None, link: None }).unwrap();
    let r = s.get(id).unwrap().info.annotations[0].rect;
    assert!(f64::from(r[0].max(r[2])) < right, "inside the page: {r:?}, right edge {right}");
    assert!(f64::from((r[3] - r[1]).abs()) > 20.0, "on several lines: {r:?}");
}

#[test]
fn a_linked_annotation_keeps_its_passage_when_its_code_changes() {
    let (mut s, id) = session_with(1);
    let passage = [72.0, 700.0, 200.0, 714.0];
    s.apply(id, Edit::AddTypstStamp { page: 0, at: [300.0, 700.0], scale: 1.0, source: FORMULA.into(), author: "T".into(), max_width: None, link: Some(passage) }).unwrap();
    let note = s.typst_notes(id).pop().expect("the annotation");
    assert_eq!(note.link, Some(passage));
    s.apply(id, Edit::EditTypstStamp { page: 0, index: note.index, source: "#info-box[Autre]".into(), author: "T".into(), max_width: None, scale: None }).unwrap();
    let note = s.typst_notes(id).pop().expect("the annotation");
    assert_eq!((note.source.as_str(), note.link), ("#info-box[Autre]", Some(passage)));
}

/// A Typst annotation copied and pasted is still a Typst annotation: the copy keeps its code,
/// line breaks included, and its wrap width, so it opens in the Typst editor.
#[test]
fn a_pasted_typst_annotation_keeps_its_code() {
    let (mut s, id) = session_with(1);
    let source = "$ a = 50 / 6 $ \\n#warning-box[« é » & <b>]";
    add(&mut s, id, 0, [60.0, 500.0], 1.0, source);
    s.apply(id, Edit::WrapTypstStamp { page: 0, index: 0, width: 150.0 }).expect("wraps");
    let xfdf = s.export_comments(id, &[(0, 0)]).expect("copies");
    s.apply(id, Edit::PasteComments { xfdf, page: 0, offset: Some([0.0, -200.0]) }).expect("pastes");
    assert_eq!(s.typst_notes(id).len(), 2, "the copy is a Typst annotation");
    assert_eq!(s.typst_source(id, 0, 1).as_deref(), Some(source));
    let (a, b) = (s.typst_layout(id, 0, 0).unwrap(), s.typst_layout(id, 0, 1).unwrap());
    assert!(a.width.is_some() && a.width == b.width, "{a:?} vs {b:?}");
}

/// On a turned (landscape) page a Typst annotation is turned with the page, so it reads upright:
/// a wide formula lies along the page's height in user space, keeps the corner it was put at,
/// and keeps its place and size when its code is changed.
#[test]
fn a_typst_annotation_reads_upright_on_a_turned_page() {
    for degrees in [90, 270] {
        let (mut s, id) = session_with(1);
        s.apply(id, Edit::RotatePages { pages: vec![0], degrees }).expect("turns");
        let at = [200.0, 300.0];
        add(&mut s, id, 0, at, 1.0, "$ a + b + c + d + e + f + g = 42 $");
        let rect = s.get(id).unwrap().info.annotations[0].rect;
        assert!(rect[3] - rect[1] > (rect[2] - rect[0]) * 2.0, "{degrees}°: it lies along the page's height: {rect:?}");
        let before = s.typst_layout(id, 0, 0).unwrap();
        assert!((before.at[0] - at[0]).abs() < 0.5 && (before.at[1] - at[1]).abs() < 0.5, "{degrees}°: {before:?}");
        assert!((before.scale - 1.0).abs() < 0.01, "{degrees}°: {before:?}");
        let src = "$ a + b + c + d + e + f + g = 43 $".to_owned();
        s.apply(id, Edit::EditTypstStamp { page: 0, index: 0, source: src, author: "Test".into(), max_width: None, scale: None }).expect("edits");
        let after = s.typst_layout(id, 0, 0).unwrap();
        assert!((after.at[0] - before.at[0]).abs() < 0.5 && (after.at[1] - before.at[1]).abs() < 0.5 && (after.scale - before.scale).abs() < 0.01, "{degrees}°: {before:?} → {after:?}");
    }
}

/// Copied from a landscape page to a portrait one (and back), a Typst annotation still reads
/// upright: wider than high as it reads, the same size, and inside the page. One too wide for
/// the page wraps.
#[test]
fn a_typst_annotation_pasted_on_a_page_turned_another_way_reads_upright() {
    let reads = |s: &Session, id: DocId, page: usize, index: usize, turn: i64| {
        let r = s.get(id).unwrap().info.annotations.iter().find(|a| (a.page, a.index) == (page, index)).expect("pasted").rect.map(f64::from);
        (r, typst_corner(turn, r).1)
    };
    for (from, to) in [(90, 0), (270, 0), (0, 90), (0, 270)] {
        let (mut s, id) = session_with(2);
        for (page, degrees) in [(0, from), (1, to)] {
            if degrees != 0 {
                s.apply(id, Edit::RotatePages { pages: vec![page], degrees }).expect("turns");
            }
        }
        add(&mut s, id, 0, [200.0, 300.0], 1.0, "$ a + b + c + d + e + f = 42 $");
        let (_, size) = reads(&s, id, 0, 0, from);
        let xfdf = s.export_comments(id, &[(0, 0)]).expect("copies");
        s.apply(id, Edit::PasteComments { xfdf, page: 1, offset: Some([0.0, 0.0]) }).expect("pastes");
        let (rect, pasted) = reads(&s, id, 1, 0, to);
        assert!((pasted.0 - size.0).abs() < 1.0 && (pasted.1 - size.1).abs() < 1.0, "{from}° → {to}°: {size:?} → {pasted:?}");
        let crop = s.get(id).unwrap().info.pages[1].crop.map(f64::from);
        assert!(rect[0] >= crop[0] - 0.5 && rect[1] >= crop[1] - 0.5 && rect[2] <= crop[2] + 0.5 && rect[3] <= crop[3] + 0.5, "{rect:?} in {crop:?}");
        let pdf = s.save_bytes(id).expect("saves");
        let (doc, annots) = lopdf_annots(&pdf, 1);
        let ap = annots[0].get(b"AP").and_then(lopdf::Object::as_dict).expect("AP");
        let form = doc.get_object(ap.get(b"N").and_then(lopdf::Object::as_reference).expect("N")).and_then(lopdf::Object::as_stream).expect("form");
        let m: Vec<f32> = form.dict.get(b"Matrix").and_then(lopdf::Object::as_array).map(|a| a.iter().filter_map(|v| v.as_float().ok()).collect()).unwrap_or(vec![1.0, 0.0]);
        let want = match to {
            90 => (0.0, 1.0),
            270 => (0.0, -1.0),
            _ => (1.0, 0.0),
        };
        assert_eq!((m[0], m[1]), want, "{from}° → {to}°: drawn turned as its page is");
    }
}

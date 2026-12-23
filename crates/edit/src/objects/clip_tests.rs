use std::sync::Arc;

use pdfcraft_cos::{Document, SaveOptions, write_incremental};

use super::*;
use crate::{delete_shapes, move_objects, place_objects};

/// A document of `objs` (object 1 the catalog), numbered in order.
fn pdf(objs: &[String]) -> Document {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

fn stream(content: &str) -> String {
    format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len())
}

/// Two 300 × 300 pages. The first draws `source` with Helvetica as /F1, a 4 × 2 RGB image /Im0,
/// a half-opaque ExtGState /GS0 and Courier as /F2; the second draws `target` with Courier
/// under the same name /F1, so a paste from the first must rename the font it brings.
fn two_pages(source: &str, target: &str) -> Document {
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 300] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << /Font << /F1 7 0 R /F2 8 0 R >> /XObject << /Im0 9 0 R >> /ExtGState << /GS0 << /ca 0.5 /CA 0.5 >> >> >> >>"
            .into(),
        "<< /Type /Page /Parent 2 0 R /Contents 6 0 R /Resources << /Font << /F1 8 0 R >> >> >>".into(),
        stream(source),
        stream(target),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /XObject /Subtype /Image /Width 4 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length 24 >>\nstream\n\u{7f}\u{0}\u{0}\u{0}\u{7f}\u{0}\u{0}\u{0}\u{7f}\u{7f}\u{7f}\u{0}\u{0}\u{7f}\u{7f}\u{7f}\u{0}\u{7f}@@@\u{0}\u{0}\u{0}\nendstream".into(),
    ])
}

/// What the page state, the copied paragraph and picture and the objects left out are drawn with.
const SOURCE: &str = "q 1 0 0 1 10 10 cm 0 0 270 270 re W n 0 0 1 rg /GS0 gs \
    BT /F2 10 Tf 200 20 Td (Skip) Tj ET \
    BT /F1 24 Tf 1.5 Tc 20 170 Td (Copied) Tj 0 -30 Td (Too) Tj ET \
    q 1 0 0 rg 150 230 100 40 re f Q \
    q 80 0 0 40 20 60 cm /Im0 Do Q Q \
    BT /F1 12 Tf 200 250 Td (After) Tj ET";

fn target(doc: &Document, page: usize, want: impl Fn(&EditableObject) -> bool) -> ObjectTarget {
    editable_objects(doc, page).unwrap().into_iter().find(|o| want(o)).unwrap().target
}

fn render(doc: &Document, page: usize) -> pdfcraft_render::RenderedPage {
    let bytes = write_incremental(doc, &SaveOptions::default()).unwrap();
    let mut renderer = pdfcraft_render::PageRenderer::new(Arc::new(bytes), pdfcraft_render::RenderConfig::default());
    renderer.render(pdfcraft_render::RenderRequest { page, kind: pdfcraft_render::RequestKind::Pixels, scale: 1.0, ..Default::default() })
}

/// The pixels of `page` in user-space box `r` (a page 300 high at scale 1), shifted by `by`.
fn pixels(page: &pdfcraft_render::RenderedPage, r: [f64; 4], by: [f64; 2]) -> Vec<u8> {
    let (x0, x1) = ((r[0] + by[0]) as u32, (r[2] + by[0]) as u32);
    let (y0, y1) = ((300.0 - r[3] - by[1]) as u32, (300.0 - r[1] - by[1]) as u32);
    let mut out = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * page.width + x) * 4) as usize;
            out.extend_from_slice(&page.rgba[i..i + 4]);
        }
    }
    out
}

/// The paragraph "Copied" / "Too" (one or two of them, as the lines group) and the picture.
fn copied_paragraph_and_picture(doc: &Document) -> CopiedObjects {
    let targets: Vec<_> = editable_objects(doc, 0)
        .unwrap()
        .into_iter()
        .filter(|o| o.target.kind == ObjectKind::Image || o.text.as_deref().is_some_and(|t| t.contains("Copied") || t.contains("Too")))
        .map(|o| o.target)
        .collect();
    copy_objects(doc, 0, &targets).unwrap()
}

#[test]
fn a_copy_takes_the_selected_objects_their_state_and_only_the_resources_they_use() {
    let doc = two_pages(SOURCE, "");
    let copied = copied_paragraph_and_picture(&doc);
    let content = String::from_utf8_lossy(&copied.content).into_owned();
    assert!(content.contains("(Copied)") && content.contains("(Too)") && content.contains("/Im0 Do"), "{content}");
    // The page's clip and its colour and transparency still apply; nothing else is painted.
    assert!(content.contains("W\nn") && content.contains("/GS0 gs") && content.contains("rg"), "{content}");
    assert!(!content.contains("Skip") && !content.contains("After") && !content.contains("\nf\n"), "{content}");
    let names = |cat: &[u8]| copied.resources.get(cat).and_then(Object::as_dict).map(|d| d.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>());
    assert_eq!(names(b"Font"), Some(vec![b"F1".to_vec(), b"F2".to_vec()]), "the font of the skipped text stays selected for what follows");
    assert_eq!(names(b"XObject"), Some(vec![b"Im0".to_vec()]));
    assert_eq!(names(b"ExtGState"), Some(vec![b"GS0".to_vec()]));
    assert!(copied.text().contains("Copied") && copied.text().contains("Too") && !copied.text().contains("Skip"), "{}", copied.text());
    assert_eq!(pdfcraft_content::parse(&copied.content).ops.iter().filter(|o| o.is("q")).count(), 3, "balanced: {content}");
}

#[test]
fn pasted_objects_draw_the_same_on_another_page_under_renamed_resources() {
    let mut doc = two_pages(SOURCE, "BT /F1 10 Tf 5 5 Td (x) Tj ET");
    let copied = copied_paragraph_and_picture(&doc);
    paste_objects(&mut doc, 1, &copied, [0.0, 0.0]).unwrap();
    let (source, pasted) = (render(&doc, 0), render(&doc, 1));
    let area = [copied.rect[0] - 4.0, copied.rect[1] - 4.0, copied.rect[2] + 4.0, copied.rect[3] + 4.0];
    let (before, after) = (pixels(&source, area, [0.0, 0.0]), pixels(&pasted, area, [0.0, 0.0]));
    assert!(before.chunks(4).any(|p| p != [255, 255, 255, 255]), "the copied objects are drawn");
    assert_eq!(before, after, "the paste draws the same pixels");
    let red = pixels(&pasted, [160.0, 240.0, 260.0, 280.0], [0.0, 0.0]);
    assert!(red.chunks(4).all(|p| p == [255, 255, 255, 255]), "what wasn't selected isn't pasted");
    // Its own /F1 (Courier) is left alone; the copy's Helvetica comes under another name.
    let fonts =
        pdfcraft_model::pages(&doc)[1].dict.get(b"Resources").map(|r| doc.resolve(r)).unwrap().as_dict().unwrap().get(b"Font").cloned().unwrap();
    let fonts = doc.resolve(&fonts).as_dict().cloned().unwrap();
    assert_eq!(fonts.get(b"F1"), Some(&Object::Ref(pdfcraft_cos::ObjRef::new(8, 0))));
    assert!(fonts.iter().any(|(k, v)| k != b"F1" && *v == Object::Ref(pdfcraft_cos::ObjRef::new(7, 0))), "{fonts:?}");
    let texts: Vec<_> = editable_objects(&doc, 1).unwrap().into_iter().filter_map(|o| o.text).collect();
    assert!(texts.iter().any(|t| t.contains("Copied")) && !texts.iter().any(|t| t.contains("Skip")), "{texts:?}");
    assert_eq!(crate::images::page_images(&doc, 1).unwrap().len(), 1);
}

#[test]
fn a_paste_onto_its_own_page_moves_by_the_offset_and_draws_the_same() {
    let mut doc = two_pages(SOURCE, "");
    let copied = copied_paragraph_and_picture(&doc);
    let before = render(&doc, 0);
    paste_objects(&mut doc, 0, &copied, [150.0, 0.0]).unwrap();
    let after = render(&doc, 0);
    let area = [copied.rect[0] - 2.0, copied.rect[1] - 2.0, copied.rect[2] + 2.0, copied.rect[3] + 2.0];
    assert!(area[2] + 150.0 < 300.0, "{area:?}");
    // The copy (and the clip it is drawn in) lands 150 pt to the right, the original stays.
    // Antialiasing elsewhere on the page may round an edge pixel one step differently.
    let (moved, original) = (pixels(&after, area, [150.0, 0.0]), pixels(&before, area, [0.0, 0.0]));
    assert_eq!(moved.len(), original.len());
    assert!(original.iter().any(|v| *v != 255), "the copied objects are drawn");
    assert!(moved.iter().zip(&original).all(|(a, b)| a.abs_diff(*b) <= 2), "the paste draws the same pixels, moved");
    assert_eq!(pixels(&after, area, [0.0, 0.0]), original);
    // Within the document and the page, the resources are the page's own, under their names.
    let res = pdfcraft_model::pages(&doc)[0].dict.get(b"Resources").map(|r| doc.resolve(r)).unwrap();
    let fonts = res.as_dict().unwrap().get(b"Font").and_then(Object::as_dict).cloned().unwrap();
    assert_eq!(fonts.len(), 2, "{fonts:?}");
    assert_eq!(editable_objects(&doc, 0).unwrap().iter().filter(|o| o.target.kind == ObjectKind::Image).count(), 2);
}

/// Artwork without resources of its own takes the names of the page drawing it. Pasted onto a
/// page whose names differ, artwork that names nothing still draws the same; artwork that names
/// a font would find another one, so the paste is refused.
#[test]
fn artwork_inheriting_resources_pastes_only_when_it_names_none() {
    for (art, pastes) in [("0 0 1 rg 0 0 60 30 re f", true), ("BT /F1 9 Tf (n) Tj ET", false)] {
        let mut doc = pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 300] >>".into(),
            "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << /Font << /F1 7 0 R >> /XObject << /Art 8 0 R >> >> >>".into(),
            "<< /Type /Page /Parent 2 0 R /Contents 6 0 R /Resources << /Font << /F1 9 0 R >> >> >>".into(),
            stream("BT /F1 12 Tf 20 250 Td (Title) Tj ET q 1 0 0 1 20 100 cm /Art Do Q"),
            stream(""),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
            format!("<< /Type /XObject /Subtype /Form /BBox [0 0 60 30] /Length {} >>\nstream\n{art}\nendstream", art.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".into(),
        ]);
        let all: Vec<_> = editable_objects(&doc, 0).unwrap().into_iter().map(|o| o.target).collect();
        let copied = copy_objects(&doc, 0, &all).unwrap();
        let pasted = paste_objects(&mut doc, 1, &copied, [0.0, 0.0]);
        assert_eq!(pasted.is_ok(), pastes, "{art}: {pasted:?}");
        if let Err(EditError::Invalid(why)) = pasted {
            assert!(why.starts_with("the copied objects can't be pasted here") && why.contains("uses its resources"), "{why}");
        }
    }
}

#[test]
fn added_content_is_copied_with_everything_its_stream_paints() {
    let mut doc = two_pages(SOURCE, "");
    let item = crate::Content::Text(crate::AddedText {
        rect: [20.0, 20.0, 200.0, 60.0],
        text: "Added box".into(),
        size: 12.0,
        ..crate::AddedText::default()
    });
    crate::add_content(&mut doc, 0, &item).unwrap();
    let added = target(&doc, 0, |o| o.target.kind == ObjectKind::Added);
    let copied = copy_objects(&doc, 0, &[added]).unwrap();
    assert_eq!(copied.text(), "Added box");
    paste_objects(&mut doc, 1, &copied, [0.0, 0.0]).unwrap();
    let texts: Vec<_> = editable_objects(&doc, 1).unwrap().into_iter().filter_map(|o| o.text).collect();
    assert_eq!(texts, ["Added box"], "pasted as the page's own text");
    assert!(crate::list_added(&doc).iter().all(|a| a.page == 0));
}

#[test]
fn copying_and_pasting_refuse_what_they_cannot_do_and_change_nothing() {
    let doc = two_pages(SOURCE, "");
    let text = target(&doc, 0, |o| o.text.as_deref().is_some_and(|t| t.contains("Copied")));
    assert!(copy_objects(&doc, 0, &[]).is_err());
    assert!(copy_objects(&doc, 0, &[text, text]).is_err(), "selected twice");
    assert!(copy_objects(&doc, 0, &[ObjectTarget { kind: ObjectKind::Image, index: 9 }]).is_err(), "stale");
    assert!(copy_objects(&doc, 5, &[text]).is_err(), "no such page");
    let copied = copy_objects(&doc, 0, &[text]).unwrap();
    for offset in [[f64::NAN, 0.0], [f64::INFINITY, 0.0], [2e9, 0.0]] {
        let mut work = doc.clone();
        assert!(paste_objects(&mut work, 1, &copied, offset).is_err(), "{offset:?}");
        assert!(!work.is_modified(), "a refused paste changes nothing");
    }
    assert!(paste_objects(&mut doc.clone(), 7, &copied, [0.0, 0.0]).is_err());

    // Text drawn as a clipping path before the selection would clip it: refused, not dropped.
    let clipped = two_pages("BT /F1 20 Tf 7 Tr 20 20 Td (Mask) Tj ET 0 Tr BT /F1 20 Tf 20 200 Td (Shown) Tj ET", "");
    let shown = target(&clipped, 0, |o| o.text.as_deref() == Some("Shown"));
    assert!(copy_objects(&clipped, 0, &[shown]).is_err());

    // Stray `Q`, `ET` and an unfinished path or text object: the copy is still balanced.
    let stray = two_pages("Q Q ET 10 10 m 20 20 l BT /F1 20 Tf 20 200 Td (Stray) Tj", "");
    let shown = target(&stray, 0, |o| o.text.as_deref() == Some("Stray"));
    let copied = copy_objects(&stray, 0, &[shown]).unwrap();
    let ops = pdfcraft_content::parse(&copied.content).ops;
    assert_eq!(ops.iter().filter(|o| o.is("q")).count(), ops.iter().filter(|o| o.is("Q")).count());
    assert_eq!(ops.iter().filter(|o| o.is("BT")).count(), ops.iter().filter(|o| o.is("ET")).count());
    let mut work = stray.clone();
    paste_objects(&mut work, 1, &copied, [0.0, 0.0]).unwrap();
}

/// Typage: a filled shape the page draws (SOURCE's red box) is listed, moved and deleted like
/// the other objects; the clip before it (`re W n`) is not a shape. Checked on the drawn page.
#[test]
fn a_page_s_own_shapes_are_listed_moved_and_deleted() {
    let doc = two_pages(SOURCE, "");
    let shapes: Vec<_> = editable_objects(&doc, 0).unwrap().into_iter().filter(|o| o.target.kind == ObjectKind::Shape).collect();
    assert_eq!(shapes.len(), 1, "the red box, not the clip: {shapes:?}");
    let red = shapes[0].clone();
    // Under the page's `10 10 cm`.
    assert!((red.rect[0] - 160.0).abs() < 0.01 && (red.rect[3] - 280.0).abs() < 0.01, "{:?}", red.rect);
    let before = render(&doc, 0);
    let inside = [red.rect[0] + 10.0, red.rect[1] + 10.0, red.rect[0] + 40.0, red.rect[1] + 30.0];
    // Half-opaque (SOURCE's /GS0): pink on white, red well above green and blue.
    let is_red = |px: &[u8]| px.chunks(4).all(|p| p[0] > 200 && p[1] < p[0] - 60 && p[2] < p[0] - 60);
    assert!(is_red(&pixels(&before, inside, [0.0, 0.0])));

    let mut moved = doc.clone();
    move_objects(&mut moved, 0, &[red.target], [-120.0, -60.0]).unwrap();
    let after = render(&moved, 0);
    assert!(!is_red(&pixels(&after, inside, [0.0, 0.0])), "it left its place");
    // (Where it went, a word of the page shows over its lower part: its top corner is checked.)
    let corner = [inside[0], inside[3] - 6.0, inside[0] + 6.0, inside[3]];
    assert!(is_red(&pixels(&after, corner, [-120.0, -60.0])), "and shows where it went");
    let left = editable_objects(&moved, 0).unwrap();
    assert!(left.iter().any(|o| o.target.kind == ObjectKind::Shape && (o.rect[0] - 40.0).abs() < 0.01), "listed where it went: {left:?}");
    // The paragraph it was drawn with stays where it was.
    let text = |d: &Document| editable_objects(d, 0).unwrap().into_iter().filter(|o| o.target.kind == ObjectKind::Text).map(|o| o.rect).collect::<Vec<_>>();
    assert_eq!(text(&moved), text(&doc));

    let mut deleted = doc.clone();
    delete_shapes(&mut deleted, 0, &[red.target.index]).unwrap();
    assert!(!is_red(&pixels(&render(&deleted, 0), inside, [0.0, 0.0])), "gone");
    assert!(editable_objects(&deleted, 0).unwrap().iter().all(|o| o.target.kind != ObjectKind::Shape));
    assert_eq!(text(&deleted), text(&doc), "the text stays");
    // A stale index changes nothing.
    let mut stale = doc.clone();
    assert!(delete_shapes(&mut stale, 0, &[5]).is_err());
    assert_eq!(editable_objects(&stale, 0).unwrap(), editable_objects(&doc, 0).unwrap());

    // Copied with the rest, it draws the same red box.
    let copy = copy_objects(&doc, 0, &[red.target]).unwrap();
    assert!(String::from_utf8_lossy(&copy.content).contains("re"), "the box's path is in the copy");
}

/// Typage: a comment is listed with the page's objects, moves with them by the same vector,
/// and is left out of a copy, which takes only what the page draws.
#[test]
fn a_comment_moves_with_the_page_objects() {
    let doc = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 300 300] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>".into(),
        stream("BT /F1 24 Tf 20 200 Td (Title) Tj ET"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Annot /Subtype /FreeText /Rect [150 50 250 80] /Contents (Note) /DA (/Helv 12 Tf 0 g) >>".into(),
    ]);
    let before = editable_objects(&doc, 0).unwrap();
    let note = before.iter().find(|o| o.target.kind == ObjectKind::Annotation).expect("the comment is listed").clone();
    let title = before.iter().find(|o| o.target.kind == ObjectKind::Text).expect("the paragraph is listed").clone();
    let mut work = doc.clone();
    move_objects(&mut work, 0, &[note.target, title.target], [10.0, -5.0]).unwrap();
    let after = editable_objects(&work, 0).unwrap();
    let moved = |o: &EditableObject| after.iter().find(|a| a.target.kind == o.target.kind).unwrap().rect;
    for o in [&note, &title] {
        let r = moved(o);
        assert!((r[0] - o.rect[0] - 10.0).abs() < 0.01 && (r[1] - o.rect[1] + 5.0).abs() < 0.01, "{:?} moved by the vector: {:?} -> {r:?}", o.target.kind, o.rect);
    }
    assert!(copy_objects(&doc, 0, &[note.target, title.target]).is_err(), "a copy of page objects leaves comments to the comment tools");
}

/// Typage: a heading wrapped in marked content with its real text (\`/Span << /ActualText … >>
/// BDC\` … \`EMC\`, as word processors write it) moves like any other paragraph.
#[test]
fn a_heading_in_marked_content_moves() {
    let doc = two_pages("/Span << /ActualText (Title) >> BDC BT /F1 24 Tf 20 200 Td (Title) Tj ET EMC BT /F1 12 Tf 20 100 Td (Body) Tj ET", "");
    let title = editable_objects(&doc, 0).unwrap().into_iter().find(|o| o.text.as_deref() == Some("Title")).expect("the heading is listed");
    let mut work = doc.clone();
    move_objects(&mut work, 0, &[title.target], [10.0, -5.0]).unwrap();
    let find = |doc: &Document| editable_objects(doc, 0).unwrap().into_iter().find(|o| o.text.as_deref() == Some("Title")).unwrap();
    // And again, as often as it is dragged, its box going with it at its own size.
    for times in 1..=30 {
        let moved = find(&work);
        for (side, by) in [(0, 10.0), (1, -5.0), (2, 10.0), (3, -5.0)] {
            assert!((moved.rect[side] - title.rect[side] - by * f64::from(times)).abs() < 0.01, "move {times}: {:?} -> {:?}", title.rect, moved.rect);
        }
        move_objects(&mut work, 0, &[moved.target], [10.0, -5.0]).unwrap();
    }
}

/// Typage: dragging the page's text, lines and backgrounds again and again changes the move
/// already there instead of adding one each time: a full page must not reach its size limit.
#[test]
fn moving_again_does_not_grow_the_page() {
    let doc = two_pages("0.9 g 10 10 50 50 re f 0 g BT /F1 24 Tf 20 200 Td (Title) Tj 0 -40 Td (Two) Tj ET", "");
    let size = |d: &Document| crate::text::content_streams(d, &pdfcraft_model::pages(d)[0].dict).unwrap().iter().map(|s| pdfcraft_content::parse(&s.data).ops.len()).sum::<usize>();
    let step = |d: &mut Document| {
        let all: Vec<_> = editable_objects(d, 0).unwrap().iter().map(|o| o.target).collect();
        move_objects(d, 0, &all, [4.0, -3.0]).unwrap();
    };
    let mut work = doc.clone();
    step(&mut work);
    let once = size(&work);
    for _ in 0..9 {
        step(&mut work);
    }
    assert_eq!(size(&work), once);
    for (a, b) in editable_objects(&doc, 0).unwrap().iter().zip(editable_objects(&work, 0).unwrap()) {
        assert!((b.rect[0] - a.rect[0] - 40.0).abs() < 0.01 && (b.rect[1] - a.rect[1] + 30.0).abs() < 0.01, "{:?} -> {:?}", a.rect, b.rect);
    }
}

/// Typage: objects of every kind, each moved by its own vector in one change (lined up, spaced
/// out), go where they are sent; the others stay.
#[test]
fn objects_move_each_by_its_own_vector() {
    let doc = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 300 300] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /Fig 7 0 R >> >> /Annots [6 0 R] >>".into(),
        stream("1 0 0 rg 200 200 40 40 re f q 1 0 0 1 10 10 cm /Fig Do Q 0 g BT /F1 24 Tf 20 250 Td (Title) Tj ET BT /F1 12 Tf 20 150 Td (Body) Tj ET BT /F1 12 Tf 20 100 Td (Stays) Tj ET"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Annot /Subtype /FreeText /Rect [150 50 250 80] /Contents (Note) /DA (/Helv 12 Tf 0 g) >>".into(),
        "<< /Type /XObject /Subtype /Form /BBox [0 0 30 20] /Length 24 >>\nstream\n0 0 1 rg 0 0 30 20 re f \nendstream".into(),
    ]);
    let before = editable_objects(&doc, 0).unwrap();
    let moves: Vec<_> = before
        .iter()
        .filter(|o| o.text.as_deref() != Some("Stays"))
        .enumerate()
        .map(|(i, o)| (o.target, [3.0 + i as f64, -2.0 * (i as f64 + 1.0)]))
        .collect();
    let kinds: BTreeSet<_> = moves.iter().map(|(t, _)| t.kind).collect();
    assert!(kinds.len() >= 4, "text, image, shape and comment: {before:?}");
    let mut work = doc.clone();
    place_objects(&mut work, 0, &moves).unwrap();
    let after = editable_objects(&work, 0).unwrap();
    for o in &before {
        let by = moves.iter().find(|(t, _)| *t == o.target).map_or([0.0, 0.0], |(_, by)| *by);
        let now = after.iter().find(|a| a.target.kind == o.target.kind && a.text == o.text).unwrap();
        assert!((now.rect[0] - o.rect[0] - by[0]).abs() < 0.01 && (now.rect[1] - o.rect[1] - by[1]).abs() < 0.01, "{o:?} by {by:?} -> {now:?}");
    }
}

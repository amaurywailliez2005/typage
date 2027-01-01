//! What Typage adds over PdfCraft: the magnifier, pictures in callouts, file fields, typed text
//! kept on a click beside it, and cropping from the menus.

use egui::{Event, Modifiers, PointerButton, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_engine::{Edit, LineEnding, NewAnnotation, Shape};
use pdfcraft_ui_egui::PdfCraftApp;

use crate::support::settle;

fn pdf(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

/// Two 300 × 400 pages with a line of text at y 300.
fn text_pdf() -> Vec<u8> {
    let line = "BT /F1 12 Tf 40 300 Td (Signed and approved by the committee.) Tj ET";
    let page = "<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << /Font << /F1 6 0 R >> >> >>".to_string();
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 400] >>".into(),
        page.clone(),
        page,
        format!("<< /Length {} >>\nstream\n{line}\nendstream", line.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ])
}

fn open() -> Harness<'static, PdfCraftApp> {
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(|_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.open_bytes("test.pdf", None, text_pdf()).unwrap();
        app.set_option("zoom", "150").unwrap();
        app
    });
    settle(&mut h);
    h
}

/// A point of page 1, in points from its top-left.
fn at(h: &Harness<'static, PdfCraftApp>, x: f32, y: f32) -> Pos2 {
    let r = h.state().views[0].page_screen_rect(0).expect("the page is on screen");
    r.min + egui::vec2(x, y) * (r.width() / 300.0)
}

fn button(h: &mut Harness<'static, PdfCraftApp>, pos: Pos2, pressed: bool) {
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
}

fn click(h: &mut Harness<'static, PdfCraftApp>, pos: Pos2) {
    h.hover_at(pos);
    h.run_steps(2);
    button(h, pos, true);
    h.run_steps(1);
    button(h, pos, false);
    h.run_steps(4);
}

fn document<'a>(h: &'a Harness<'static, PdfCraftApp>) -> &'a pdfcraft_engine::Document {
    let app = h.state();
    app.session.get(app.views[0].id).unwrap()
}

#[test]
fn holding_the_button_still_opens_the_loupe() {
    for on in [true, false] {
        let mut h = open();
        h.state_mut().loupe = on;
        let p = at(&h, 150.0, 200.0);
        h.hover_at(p);
        h.run_steps(2);
        button(&mut h, p, true);
        h.run_steps(1);
        assert!(!h.state().views[0].loupe_open(), "a short press is the tool's");
        h.run_steps(60);
        assert_eq!(h.state().views[0].loupe_open(), on);
        button(&mut h, p, false);
        h.run_steps(2);
        assert!(!h.state().views[0].loupe_open());
    }
}

#[test]
fn a_click_on_a_blank_place_keeps_what_was_typed() {
    let mut h = open();
    assert!(h.state_mut().execute("edit.edit_text"));
    h.run_steps(3);
    let on = at(&h, 60.0, 96.0);
    click(&mut h, on);
    assert!(h.state().views[0].line_editor.is_some(), "the paragraph opens for typing");
    h.key_press_modifiers(Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    h.event(Event::Text("Revised title".into()));
    h.run_steps(2);
    let blank = at(&h, 150.0, 220.0);
    click(&mut h, blank);
    assert!(h.state().views[0].line_editor.is_none());
    assert_eq!(document(&h).text_lines(0)[0].text, "Revised title");
}

#[test]
fn a_picture_goes_inside_the_selected_callout() {
    let mut h = open();
    let id = h.state().views[0].id;
    let shape = Shape::Callout {
        rect: [120.0, 100.0, 220.0, 180.0],
        knee: [100.0, 140.0],
        point: [40.0, 200.0],
        font_size: 10.0,
        ending: LineEnding::OpenArrow,
    };
    h.state_mut()
        .session
        .apply(id, Edit::AddAnnotation(NewAnnotation { page: 0, shape, style: Default::default(), contents: "Look".into(), author: "Me".into() }))
        .unwrap();
    h.run_steps(3);
    let callout = document(&h).info.annotations[0].index;
    h.state_mut().views[0].comments.selected = Some((0, callout));
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 4, image::Rgb([200, 30, 30])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    h.state_mut().add_image_comment("dot.png".into(), png.into_inner());
    h.run_steps(3);
    let picture = document(&h).info.annotations.iter().find(|a| a.subtype == "Stamp").expect("the picture is a comment").clone();
    let r = picture.rect;
    assert!(r[0] >= 120.0 && r[1] >= 100.0 && r[2] <= 220.0 && r[3] <= 180.0, "inside the box: {r:?}");
    let comments = &h.state().views[0].comments;
    assert!(comments.selected == Some((0, picture.index)) && comments.also.contains(&(0, callout)), "they move together");
}

#[test]
fn a_file_field_attaches_the_chosen_file() {
    let mut h = open();
    assert!(h.state_mut().execute("form.add.file"));
    h.run_steps(3);
    let (a, b) = (at(&h, 40.0, 220.0), at(&h, 160.0, 250.0));
    h.hover_at(a);
    h.run_steps(1);
    button(&mut h, a, true);
    h.run_steps(1);
    h.hover_at(b);
    h.run_steps(2);
    button(&mut h, b, false);
    h.run_steps(4);
    assert_eq!(document(&h).form.len(), 1, "the field is drawn");
    let dir = std::env::temp_dir().join(format!("typage-file-field-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("plan.txt");
    std::fs::write(&path, "a plan").unwrap();
    h.state_mut().save_override = Some(path.to_string_lossy().into_owned());
    // Fill it in as a reader would.
    h.get_by_label("Preview").click();
    h.run_steps(4);
    let c = at(&h, 100.0, 235.0);
    click(&mut h, c);
    assert!(document(&h).info.attachments.iter().any(|f| f.name == "plan.txt"), "{:?}", document(&h).info.attachments);
}

#[test]
fn margins_are_cut_and_a_crop_is_given_to_every_page() {
    let mut h = open();
    let size = |h: &Harness<'static, PdfCraftApp>, p: usize| document(h).info.pages[p].height;
    let before = size(&h, 0);
    assert!(h.state_mut().execute("page.trim_margins"));
    h.run_steps(5);
    assert!(size(&h, 0) < before && size(&h, 1) < before);
    assert!(h.state_mut().execute("edit.undo"));
    h.run_steps(3);
    let id = h.state().views[0].id;
    let spec = pdfcraft_engine::BoxSpec::Margins([20.0, 30.0, 20.0, 30.0]);
    h.state_mut().session.apply(id, Edit::SetPageBox { pages: vec![0], which: pdfcraft_engine::PageBox::Crop, spec }).unwrap();
    h.run_steps(3);
    assert!(h.state_mut().execute("page.crop_all"));
    h.run_steps(3);
    assert!((size(&h, 1) - size(&h, 0)).abs() < 0.1 && size(&h, 1) < before);
}

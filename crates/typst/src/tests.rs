use super::*;

/// The drawing opened by lopdf, an independent PDF library (not Typst's writer, not PDFCraft's reader).
fn one_page(pdf: &[u8]) {
    let doc = lopdf::Document::load_mem(pdf).expect("the PDF opens in lopdf");
    assert_eq!(doc.get_pages().len(), 1, "one page");
}

#[test]
fn a_formula_becomes_a_one_page_vector_pdf_and_an_svg() {
    let r = compile("$ E_c = 1/2 m v^2 $").unwrap();
    one_page(&r.pdf);
    assert!(r.size.0 > 10.0 && r.size.1 > 5.0, "{:?}", r.size);
    assert!(r.svg.starts_with("<svg") && r.svg.contains("</svg>"));
    // Vector: the formula is drawn as glyph outlines, never as a picture.
    assert!(!r.svg.contains("<image"));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn the_page_is_as_big_as_the_content() {
    let short = compile("$x$").unwrap();
    let long = compile("$x + y + z + a + b + c + d + e + f + g + h$").unwrap();
    assert!(long.size.0 > short.size.0 * 3.0, "{:?} {:?}", long.size, short.size);
    let table = compile("#table(columns: 2, [a], [b], [c], [d], [e], [f])").unwrap();
    assert!(table.size.1 > short.size.1 * 2.0);
}

#[test]
fn ready_made_boxes_are_available_without_import() {
    let plain = compile("Ne pas diviser par zéro.").unwrap();
    for name in [
        "warning-box",
        "danger-box",
        "info-box",
        "note-box",
        "tip-box",
        "success-box",
        "important-box",
        "example-box",
        "definition-box",
        "theorem-box",
        "code-box",
    ] {
        let r = compile(&format!("#{name}[Ne pas diviser par zéro.]")).unwrap_or_else(|e| panic!("{name}: {e}"));
        // The box frames the same text: bigger both ways (the page is sized to its content)…
        assert!(r.size.0 > plain.size.0 && r.size.1 > plain.size.1, "{name}: {:?} vs {:?}", r.size, plain.size);
        // …but adds no title line of its own: the colour says what it is.
        // (The frame's margins add less than a line and a half; a title line and margins more.)
        assert!(r.size.1 - plain.size.1 < plain.size.1 * 1.5, "{name} has no title of its own: {:?} vs {:?}", r.size, plain.size);
        let titled = compile(&format!("#{name}(title: \"Mon titre\")[Ne pas diviser par zéro.]")).unwrap();
        assert!(titled.size.1 > r.size.1, "{name}: a title adds a line");
    }
}

#[test]
fn the_code_box_shows_code_in_a_fixed_width_font() {
    let block = compile("#code-box[```python\nprint(\"bonjour\")\nx = 1\n```]").unwrap();
    let short = compile("#code-box(lang: \"python\", \"x = 1\")").unwrap();
    assert!(block.size.1 > short.size.1, "two lines are taller than one: {:?} {:?}", block.size, short.size);
    // Fixed width: a line of i's is as wide as a line of m's of the same length.
    let i = compile("#code-box(\"iiiiiiiiii\")").unwrap();
    let m = compile("#code-box(\"mmmmmmmmmm\")").unwrap();
    assert!((i.size.0 - m.size.0).abs() < 0.5, "{:?} {:?}", i.size, m.size);
}

#[test]
fn the_person_s_own_definitions_add_and_replace_functions() {
    let own = "#let rose-box(body) = pdfbest-callout(body, accent: red, fill: white)\n#let vecteur(x) = $arrow(#x)$";
    assert!(compile_with("#rose-box[$vecteur(u)$]", own).is_ok());
    // Not known without them.
    assert!(compile_with("#rose-box[a]", "").is_err());
    // A box can be redefined: here the info box becomes plain text.
    let plain = compile_with("#info-box[abc]", "#let info-box(body) = body").unwrap();
    let boxed = compile_with("#info-box[abc]", "").unwrap();
    assert!(plain.size.0 < boxed.size.0);
    // A mistake in them is said to be there, not in the annotation.
    let e = compile_with("$x$", "#let f(x) = (\n").unwrap_err();
    assert!(e.to_string().contains("dans vos définitions"), "{e}");
    // And they are refused whole, leaving the ones in use as they were.
    let before = definitions();
    assert!(set_definitions("#let f(x) = (\n").is_err());
    assert_eq!(definitions(), before);
    assert!(check_definitions(DEFINITIONS_EXAMPLE).is_ok(), "the example compiles");
}

#[test]
fn errors_point_at_the_person_s_own_line() {
    let e = compile("Bonjour\n#let x = (\n").unwrap_err();
    let TypstError::Code(messages) = e else { panic!("{e:?}") };
    assert!(!messages.is_empty());
    // The frame Typage adds around the code doesn't shift the line numbers.
    assert!(messages.iter().any(|m| m.line == Some(2) || m.line == Some(3)), "{messages:?}");
    let e = compile("#nexistepas[a]").unwrap_err();
    let TypstError::Code(messages) = e else { panic!("{e:?}") };
    assert_eq!(messages[0].line, Some(1), "{messages:?}");
}

#[test]
fn nothing_is_downloaded_and_no_file_is_read() {
    let e = compile("#import \"@preview/cetz:0.4.2\": canvas\nx").unwrap_err();
    assert!(e.to_string().contains("sans internet"), "{e}");
    let e = compile("#image(\"C:/Windows/win.ini\")").unwrap_err();
    assert!(e.to_string().contains("fichier"), "{e}");
    let e = compile("#read(\"/main.typ\")").unwrap_err();
    assert!(matches!(e, TypstError::Code(_)), "{e:?}");
}

#[test]
fn empty_long_and_multi_page_code_is_refused() {
    assert_eq!(compile("  \n ").unwrap_err(), TypstError::Empty);
    assert!(matches!(compile(&"a".repeat(MAX_SOURCE + 1)), Err(TypstError::TooLong(_))));
    let e = compile("a #pagebreak() b").unwrap_err();
    assert!(e.to_string().contains("une seule"), "{e}");
}

#[test]
fn the_same_code_gives_the_same_drawing() {
    let a = compile("#info-box[$sum_(k=1)^n k = n(n+1)/2$]").unwrap();
    let b = compile("#info-box[$sum_(k=1)^n k = n(n+1)/2$]").unwrap();
    assert_eq!(a.svg, b.svg);
    assert_eq!(a.size, b.size);
}

#[test]
fn boxes_have_no_background_unless_asked_but_code_has_one() {
    let svg = |code: &str| compile(code).unwrap().svg.to_lowercase();
    // The background is the box's colour lightened (20 % of it until the person chooses).
    assert!(svg("#warning-box[a]") != svg("#warning-box(filled: true)[a]"), "no background by default; asked for, it is there");
    assert_eq!(svg("#warning-box[a]"), svg("#warning-box(filled: false)[a]"));
    assert!(svg("#code-box(\"x = 1\")").contains("#f6f8fa"), "code keeps its grey background");
}

/// A colour chosen for a box draws it in that colour, its pale background too; the others keep
/// theirs, and a name that is not a box changes nothing. (Only this test uses the theorem box.)
#[test]
fn a_chosen_colour_draws_its_box() {
    let svg = |code: &str| compile(code).unwrap().svg.to_lowercase();
    let before = svg("#theorem-box[a]");
    assert!(before.contains("#1e3a8a"), "its own colour first");
    set_box_colors(&[("theorem-box".into(), [0x12, 0xab, 0x34]), ("not-a-box".into(), [0, 0, 0])]);
    let after = svg("#theorem-box[a]");
    let filled = svg("#theorem-box(filled: true)[a]");
    set_box_colors(&[]);
    assert!(after.contains("#12ab34") && !after.contains("#1e3a8a"), "drawn in the chosen colour");
    assert!(filled != after, "a pale background when asked for");
    assert_eq!(box_colors().len(), 0);
    assert!(svg("#theorem-box[a]").contains("#1e3a8a"), "its own colour back");
}

/// The background setting: a stronger one is darker, "every box" gives one without
/// `filled: true`, and `filled: false` still has none. Checked through the redefinitions
/// themselves, so the settings other tests compile with are never changed.
#[test]
fn the_background_can_be_stronger_and_on_every_box() {
    let svg = |code: &str, fill: BoxFill| compile_with(code, &box_redefinitions(fill, &[])).unwrap().svg.to_lowercase();
    // The lightest background colour drawn in an SVG: its fill with the most light.
    let light = |s: &str| {
        s.match_indices("fill=\"#").filter_map(|(i, m)| u32::from_str_radix(s.get(i + m.len()..i + m.len() + 6)?, 16).ok()).map(|c| (c >> 16) + ((c >> 8) & 0xff) + (c & 0xff)).filter(|l| *l < 765).max()
    };
    let pale = svg("#info-box(filled: true)[a]", BoxFill { strength: 12, all: true });
    let strong = svg("#info-box(filled: true)[a]", BoxFill { strength: 50, all: true });
    assert!(light(&strong) < light(&pale), "a stronger background is darker: {:?} {:?}", light(&strong), light(&pale));
    let plain = |all| svg("#info-box[a]", BoxFill { strength: 30, all });
    assert!(plain(true) != plain(false), "every box gets a background without filled: true");
    assert_eq!(svg("#info-box(filled: false)[a]", BoxFill { strength: 30, all: true }), plain(false), "filled: false keeps none");
}

/// Each box's colour in [`BOX_ACCENTS`] is the one `modeles.typ` draws it with, so the boxes
/// redefined for a background keep their colour.
#[test]
fn the_box_colours_are_those_of_the_templates() {
    for (name, [r, g, b]) in BOX_ACCENTS {
        let line = MODELES.lines().find(|l| l.starts_with(&format!("#let {name}("))).unwrap_or_default();
        assert!(line.contains(&format!("accent: rgb(\"#{r:02x}{g:02x}{b:02x}\")")), "{name}: {line}");
    }
    assert_eq!(BOX_ACCENTS.map(|(n, _)| n), COLORED_BOXES);
}

#[test]
fn errors_are_said_in_french_with_their_line() {
    let Err(TypstError::Code(m)) = compile("Bonjour\n#info-box[oups") else { panic!("an unclosed box is an error") };
    assert_eq!(m[0].line, Some(2), "{m:?}");
    assert!(m[0].text.contains("non fermé"), "{m:?}");
    let Err(TypstError::Code(m)) = compile("#inconnu") else { panic!("an unknown name is an error") };
    assert!(m[0].text.starts_with("nom inconnu"), "{m:?}");
}

#[test]
fn a_link_reads_back() {
    let rect = [10.0, 20.5, 110.25, 40.0];
    assert_eq!(parse_link(&link_text(rect)), Some(rect));
    assert_eq!(parse_link("1 2 3"), None);
}

/// A sum sign hangs below the last line: the drawing makes room for it instead of cutting it.
#[test]
fn a_sign_below_the_last_line_is_not_cut() {
    let code = "salut comment\n\nvas tu $sum dot pi$";
    let (tight, page) = compile_once(code, "", None, [0.0; 4]).unwrap();
    assert!(overflow(&page)[3] > 0.5, "the sign goes past the bottom: {:?}", overflow(&page));
    let r = compile(code).unwrap();
    assert!(r.size.1 > tight.size.1, "{:?} vs {:?}", r.size, tight.size);
    let plain = compile("salut comment").unwrap();
    let (bare, _) = compile_once("salut comment", "", None, [0.0; 4]).unwrap();
    assert!((plain.size.1 - bare.size.1).abs() < 0.01, "plain text keeps its size: {:?} vs {:?}", plain.size, bare.size);
}

/// The space between lines is chosen: wider, a text and an equation on two lines get taller.
#[test]
fn the_space_between_lines_can_be_widened() {
    for code in [r"Une ligne \ une autre", r"$ a = 50 / 6 \ s = (b - c) / d $"] {
        set_leading(0.4);
        let tight = compile(code).unwrap();
        set_leading(1.5);
        let wide = compile(code).unwrap();
        set_leading(DEFAULT_LEADING);
        assert!(wide.size.1 > tight.size.1 + 5.0, "{code}: {:?} vs {:?}", tight.size, wide.size);
    }
}

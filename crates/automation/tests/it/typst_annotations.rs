//! Typage: Typst annotations without the window, through the same tools as `pdfcraft-cli run`.
use pdfcraft_automation::{Automation, Content};
use pdfcraft_engine::Session;
use serde_json::{Value, json};

fn call(a: &mut Automation, name: &str, args: Value) -> Value {
    match a.call(name, &args).unwrap_or_else(|e| panic!("{name}: {e}")).remove(0) {
        Content::Json(v) => v,
        _ => panic!("expected JSON"),
    }
}

#[test]
fn typst_annotations_are_added_read_edited_and_exported() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::new();
    std::fs::write(dir.path().join("blank.pdf"), session.create_blank(300.0, 400.0, 1).unwrap().as_slice()).unwrap();
    let mut a = Automation::new().with_root(dir.path()).unwrap();
    let id = call(&mut a, "doc_open", json!({ "path": "blank.pdf" }))["doc"].as_u64().unwrap();

    let code = "#warning-box[Attention : $x != 0$]";
    call(&mut a, "typst_add", json!({ "doc": id, "page": 1, "at": [40.0, 40.0], "code": code }));
    let read = call(&mut a, "typst_source", json!({ "doc": id, "page": 1, "index": 1 }));
    assert_eq!(read["code"], code);

    // Code with errors changes nothing, and says where the error is.
    let refused = a.call("typst_edit", &json!({ "doc": id, "page": 1, "index": 1, "code": "#let x = (" }));
    assert!(refused.is_err());
    assert_eq!(call(&mut a, "typst_source", json!({ "doc": id, "page": 1, "index": 1 }))["code"], code);

    // Laid out again narrower, it keeps its code; a width that is not a size is refused.
    assert!(a.call("typst_wrap", &json!({ "doc": id, "page": 1, "index": 1, "width": 0.0 })).is_err());
    call(&mut a, "typst_wrap", json!({ "doc": id, "page": 1, "index": 1, "width": 60.0 }));
    assert_eq!(call(&mut a, "typst_source", json!({ "doc": id, "page": 1, "index": 1 }))["code"], code);

    call(&mut a, "typst_edit", json!({ "doc": id, "page": 1, "index": 1, "code": "$integral_0^1 x dif x = 1/2$" }));
    let out = call(&mut a, "typst_svg", json!({ "doc": id, "page": 1, "index": 1, "path": "formule.svg" }));
    let svg = std::fs::read_to_string(dir.path().join("formule.svg")).unwrap();
    assert!(svg.starts_with("<svg") && svg.contains("</svg>") && !svg.contains("<image"));
    assert!(out["width"].as_f64().unwrap() > 20.0);

    // Saved and opened again: the code is still in the annotation.
    call(&mut a, "doc_save", json!({ "doc": id, "path": "annotated.pdf" }));
    let again = call(&mut a, "doc_open", json!({ "path": "annotated.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(call(&mut a, "typst_source", json!({ "doc": again, "page": 1, "index": 1 }))["code"], "$integral_0^1 x dif x = 1/2$");

    // Another comment is not a Typst annotation.
    call(&mut a, "comment_add", json!({ "doc": again, "page": 1, "type": "rectangle", "rect": [10.0, 300.0, 60.0, 350.0] }));
    assert!(a.call("typst_source", &json!({ "doc": again, "page": 1, "index": 2 })).is_err());
}

//! Typage: copy form fields (Prepare a form, ⌘C) and paste them (⌘V) into this or another open
//! document, with their type, size, place on the page and properties. A name the document
//! already uses gets a number, so the copy is filled in on its own.

use pdfcraft_engine::{Document, Edit, FormFieldKind, NewField};

use super::{FieldDraft, PT_PER_MM, same_kind};

/// One copied field: where it was and what it is.
#[derive(Clone, Debug)]
struct Copied {
    /// Its page, counted from the first copied field's.
    page: usize,
    rect: [f64; 4],
    kind: NewField,
    /// The copied field's name, and its properties.
    draft: FieldDraft,
}

/// Fields copied while preparing a form.
#[derive(Clone, Debug)]
pub struct FieldClip {
    fields: Vec<Copied>,
    /// The document and page they came from: pasted there again, they move aside.
    from: (pdfcraft_engine::DocId, usize),
    /// How many times they were pasted there: each copy lands a little further.
    pasted_there: usize,
}

impl FieldClip {
    /// The widgets `keys` (field name, widget) of document `id`; `None` when none is on a page.
    pub fn copy(doc: &Document, id: pdfcraft_engine::DocId, keys: &[(String, usize)]) -> Option<Self> {
        let mut found: Vec<(usize, [f64; 4], NewField, FieldDraft)> = Vec::new();
        for (name, widget) in keys {
            let Some(f) = doc.form.iter().find(|f| &f.name == name) else { continue };
            let Some(w) = f.widgets.get(*widget) else { continue };
            let (Some(page), Some(draft)) = (w.page, FieldDraft::of(doc, name, *widget)) else { continue };
            let mut taken = Vec::new();
            let kind = match same_kind(f, &mut taken) {
                // The copy keeps this button's own choice.
                NewField::Radio { group, .. } => NewField::Radio { group, export: draft.export_value.clone() },
                kind => kind,
            };
            found.push((page, w.rect, kind, draft));
        }
        let first = found.iter().map(|(p, ..)| *p).min()?;
        let fields = found.into_iter().map(|(page, rect, kind, draft)| Copied { page: page - first, rect, kind, draft }).collect();
        Some(Self { fields, from: (id, first), pasted_there: 0 })
    }

    /// How many fields are copied.
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    /// The edit that pastes the fields into `doc` (document `id`), the first copied field's page
    /// on `page`; one undo step. Each field keeps its place on the page, moved back onto a smaller
    /// page; pasted where they came from, they land 5 mm lower and to the right, then further.
    pub fn paste(&mut self, doc: &Document, id: pdfcraft_engine::DocId, page: usize) -> Option<Edit> {
        let pages = doc.info.pages.len();
        let aside = if self.from == (id, page) {
            self.pasted_there += 1;
            self.pasted_there as f64 * 5.0 * PT_PER_MM
        } else {
            0.0
        };
        let mut taken: Vec<String> = doc.form.iter().map(|f| f.name.clone()).collect();
        // A radio group copied with several of its buttons stays one group in the copy.
        let mut groups: Vec<(String, String)> = Vec::new();
        let mut edits = Vec::new();
        for c in &self.fields {
            let page = (page + c.page).min(pages.checked_sub(1)?);
            let crop = doc.info.pages.get(page)?.crop.map(f64::from);
            let rect = inside([c.rect[0] + aside, c.rect[1] - aside, c.rect[2] + aside, c.rect[3] - aside], crop);
            let old = &c.draft.field;
            let (name, kind) = match &c.kind {
                NewField::Radio { export, .. } => {
                    let name = match groups.iter().find(|(o, _)| o == old) {
                        Some((_, n)) => n.clone(),
                        None => {
                            let n = free_name(old, &taken);
                            taken.push(n.clone());
                            groups.push((old.clone(), n.clone()));
                            n
                        }
                    };
                    (name.clone(), NewField::Radio { group: Some(name), export: export.clone() })
                }
                kind => {
                    let n = free_name(old, &taken);
                    taken.push(n.clone());
                    (n, kind.clone())
                }
            };
            let first_button = !matches!(c.kind, NewField::Radio { .. }) || edits.iter().all(|e| !adds(e, &name));
            edits.push(Edit::AddField { page, rect, kind, name: Some(name.clone()) });
            // A radio group takes its properties from its first button.
            let props = c.draft.copy_props();
            if first_button && props != pdfcraft_engine::FieldProps::default() {
                edits.push(Edit::SetFieldProps { name, props: Box::new(props) });
            }
        }
        (!edits.is_empty()).then(|| Edit::Batch { label: "Paste fields".into(), edits })
    }

    /// Whether a copied field is of a kind the pasted copy can't fully take: an image field's
    /// picture and a signature's signing are left behind.
    pub fn loses_something(&self) -> bool {
        self.fields.iter().any(|c| matches!(c.kind, NewField::Image) || c.draft.kind == FormFieldKind::Signature)
    }
}

/// Whether `e` adds the field `name`.
fn adds(e: &Edit, name: &str) -> bool {
    matches!(e, Edit::AddField { name: Some(n), .. } if n == name)
}

/// `name`, or the first of `name-1`, `name-2`… that `taken` doesn't hold.
fn free_name(name: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == name) {
        return name.to_string();
    }
    (1..).map(|i| format!("{name}-{i}")).find(|n| !taken.contains(n)).unwrap_or_else(|| name.to_string())
}

/// `r` moved onto the page `crop`, when it sticks out (a page smaller than the copied one's).
fn inside(r: [f64; 4], crop: [f64; 4]) -> [f64; 4] {
    let shift = |lo: f64, hi: f64, min: f64, max: f64| if hi > max { (max - hi).max(min - lo) } else if lo < min { min - lo } else { 0.0 };
    let dx = shift(r[0], r[2], crop[0], crop[2]);
    let dy = shift(r[1], r[3], crop[1], crop[3]);
    [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_gets_the_first_free_number() {
        let taken = vec!["Nom".to_string(), "Nom-1".to_string()];
        assert_eq!(free_name("Nom", &taken), "Nom-2");
        assert_eq!(free_name("Prénom", &taken), "Prénom");
    }

    #[test]
    fn a_field_past_the_page_edge_comes_back_onto_the_page() {
        let crop = [0.0, 0.0, 400.0, 600.0];
        let r = inside([380.0, 590.0, 440.0, 610.0], crop);
        assert!(r[2] <= 400.0 && r[3] <= 600.0 && r[0] >= 0.0 && r[1] >= 0.0, "{r:?}");
        assert!((r[2] - r[0] - 60.0).abs() < 1e-9, "the size is kept");
        assert_eq!(inside([10.0, 10.0, 70.0, 30.0], crop), [10.0, 10.0, 70.0, 30.0]);
    }
}

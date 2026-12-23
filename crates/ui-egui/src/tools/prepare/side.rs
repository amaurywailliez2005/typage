//! Typage: the selected fields' settings in the Prepare a form panel, as the Typst panel shows a
//! box's: one field shows everything Field Properties has, several fields what they share and
//! the tools that line them up. A change applies at once (one undo step each), without OK.

use pdfcraft_engine::{DocId, Edit};

use super::{Arrange, FieldDraft};
use crate::{PdfCraftApp, theme, widgets};

/// What the panel edits: a draft of the document's fields, rebuilt when the selection or the
/// document changes.
#[derive(Clone, Debug)]
pub struct Side {
    doc: DocId,
    /// The selected widgets the draft was made for.
    keys: Vec<(String, usize)>,
    /// The document's edit generation the draft was read at.
    generation: u64,
    draft: Draft,
}

#[derive(Clone, Debug)]
enum Draft {
    One {
        draft: Box<FieldDraft>,
        /// The changes last sent, so a refused one is not sent again every frame.
        tried: Option<Box<pdfcraft_engine::FieldProps>>,
    },
    Many {
        draft: Option<Box<crate::bulk_fields::Draft>>,
        tried: Option<Vec<Edit>>,
    },
}

impl PdfCraftApp {
    /// Apply what Field Properties' draft `d` changes, keeping the field selected under its new
    /// name; false when the document refused it (the notice says why).
    pub(crate) fn apply_field_draft(&mut self, d: &FieldDraft) -> bool {
        let Some(props) = d.props() else { return true };
        let form = |app: &PdfCraftApp| app.active_ids().and_then(|(_, id)| app.session.get(id)).map(|doc| doc.form.clone());
        // A rename also renames the field in the formulas that read it.
        let before = props.name.as_ref().and_then(|_| form(self));
        // The widget being edited, by object: a radio button that joins a group by its new name
        // is appended after the group's own buttons, so its index changes.
        let widget = before.as_ref().and_then(|all| all.iter().find(|f| f.name == d.field)?.widgets.get(d.widget).map(|w| w.obj));
        // Read before the edit: a rename takes the old name out of the selection.
        let selected = self.active.and_then(|i| self.views[i].prepare.selected.clone()).map(|(n, _)| n);
        if !self.apply_edit(Edit::SetFieldProps { name: d.field.clone(), props: Box::new(props) }) {
            return false;
        }
        let Some(i) = self.active else { return true };
        // Keep the (possibly renamed) field selected.
        // A dotted name is the full name; a plain one renames the field within its parent.
        let typed = d.name.trim();
        let prefix = d.field.rsplit_once('.').filter(|_| !typed.contains('.')).map(|(p, _)| format!("{p}.")).unwrap_or_default();
        let name = format!("{prefix}{typed}");
        let after = form(self);
        let index = widget.and_then(|obj| after.as_ref()?.iter().find(|f| f.name == name)?.widgets.iter().position(|w| w.obj == obj)).unwrap_or(d.widget);
        if let (Some(before), Some(after)) = (before, after) {
            let n = pdfcraft_engine::form_calculations_changed(&before, &after).iter().filter(|f| **f != name).count();
            if n > 0 {
                self.notify(crate::i18n::trn(crate::i18n::current(), n as u64, "{n} calculation now uses the new name.", "{n} calculations now use the new name."));
            }
        }
        if selected.as_ref().map_or(name != d.field, |n| *n == d.field) {
            self.views[i].prepare.selected = Some((name, index));
        }
        true
    }
}

/// The selected fields' settings, under Preview in the Prepare a form panel. Nothing when no field
/// is selected.
pub(crate) fn panel(app: &mut PdfCraftApp, ui: &mut egui::Ui, t: &theme::Tokens) {
    let Some((i, id)) = app.active_ids() else { return };
    let keys: Vec<(String, usize)> = {
        let prep = &app.views[i].prepare;
        prep.selected.iter().chain(prep.also.iter()).cloned().collect()
    };
    if keys.is_empty() || app.form_preview {
        app.field_side = None;
        return;
    }
    let Some(doc) = app.session.get(id) else { return };
    let generation = doc.edit_generation();
    let names = app.views[i].prepare.names();
    let typing = ui.ctx().egui_wants_keyboard_input();
    let stale = app.field_side.as_ref().is_none_or(|s| s.doc != id || s.keys != keys || (s.generation != generation && !typing));
    if stale {
        let tab = app.field_side.as_ref().and_then(|s| match &s.draft {
            Draft::One { draft, .. } => Some(draft.tab),
            Draft::Many { .. } => None,
        });
        let draft = if names.len() == 1 {
            let Some(mut d) = FieldDraft::of(doc, &keys[0].0, keys[0].1) else {
                app.field_side = None;
                return;
            };
            d.others = doc.form.iter().filter(|x| x.name != d.field).map(|x| x.name.clone()).collect();
            d.chained = doc.field_action_chains(&d.field);
            if let Some(o) = d.original.as_mut() {
                o.others = d.others.clone();
            }
            d.tab = tab.filter(|tab| d.tabs().iter().any(|(x, _)| x == tab)).unwrap_or(super::FieldTab::General);
            // The field as it is counts as already applied: only a change of the user's is written.
            let tried = d.props().map(Box::new);
            Draft::One { draft: Box::new(d), tried }
        } else {
            Draft::Many { draft: crate::bulk_fields::Draft::new(doc, names.clone()).ok().map(Box::new), tried: None }
        };
        app.field_side = Some(Side { doc: id, keys: keys.clone(), generation, draft });
    }
    let form = doc.form.clone();
    let Some(mut side) = app.field_side.take() else { return };
    ui.add_space(4.0);
    let width = ui.available_width();
    match &mut side.draft {
        Draft::One { draft, tried } => {
            ui.label(egui::RichText::new(crate::i18n::fmt(tl!("Field “{name}”"), &[("name", &draft.field)])).font(theme::semibold(15.0)));
            ui.label(egui::RichText::new(tl!(draft.title())).small().color(t.text_muted));
            ui.add_space(4.0);
            ui.push_id("typage-field-side", |ui| super::properties::fields(ui, draft, t, (width - 70.0).clamp(120.0, 290.0)));
            if keys.len() > 1 {
                arrange(app, ui, t, &form, &keys);
            }
            // A change applies once nothing is being typed or dragged: one undo step for each.
            let busy = ui.ctx().egui_wants_keyboard_input() || ui.input(|i| i.pointer.any_down());
            if let Some(props) = draft.props().filter(|_| !busy)
                && tried.as_deref() != Some(&props)
            {
                *tried = Some(Box::new(props));
                let d = (**draft).clone();
                app.apply_field_draft(&d);
            }
        }
        Draft::Many { draft, tried } => {
            ui.label(egui::RichText::new(crate::i18n::fmt(tl!("{n} fields selected"), &[("n", &names.len().to_string())])).font(theme::semibold(15.0)));
            arrange(app, ui, t, &form, &keys);
            if let Some(d) = draft.as_deref_mut() {
                ui.add_space(8.0);
                widgets::section_title(ui, tl!("Shared Field Properties"));
                ui.push_id("typage-fields-side", |ui| crate::bulk_fields::side_body(ui, d, t));
                let busy = ui.ctx().egui_wants_keyboard_input() || ui.input(|i| i.pointer.any_down());
                let edits = app.session.get(id).and_then(|doc| d.edits(doc).ok()).unwrap_or_default();
                if !busy && !edits.is_empty() && tried.as_ref() != Some(&edits) {
                    *tried = Some(edits.clone());
                    app.apply_edit(Edit::Batch { label: "Change field properties".into(), edits });
                }
            } else {
                ui.label(egui::RichText::new(tl!("These fields can't be edited together; select fields of the same kind.")).small().color(t.text_muted));
            }
        }
    }
    // Put the draft back unless something replaced it meanwhile.
    if app.field_side.is_none() {
        app.field_side = Some(side);
    }
    ui.add_space(6.0);
    ui.separator();
}

/// Line up, size alike and space out the selected widgets `keys` (the first is the reference).
fn arrange(app: &mut PdfCraftApp, ui: &mut egui::Ui, t: &theme::Tokens, form: &[pdfcraft_engine::FormField], keys: &[(String, usize)]) {
    let Some(i) = app.active else { return };
    let (anchor, others) = (&keys[0], &keys[1..]);
    let mut edit = None;
    ui.add_space(8.0);
    widgets::section_title(ui, tl!("Align"));
    ui.horizontal_wrapped(|ui| {
        for (op, label) in [
            (Arrange::AlignLeft, "Left"),
            (Arrange::AlignRight, "Right"),
            (Arrange::AlignTop, "Top"),
            (Arrange::AlignBottom, "Bottom"),
            (Arrange::AlignCenterH, "Center horizontally"),
            (Arrange::AlignCenterV, "Center vertically"),
        ] {
            if ui.button(tl!(label)).clicked() {
                edit = super::arrange(form, anchor, others, op);
            }
        }
    });
    widgets::section_title(ui, tl!("Set Fields to Same Size"));
    ui.horizontal_wrapped(|ui| {
        for (op, label) in [(Arrange::SameWidth, "Width"), (Arrange::SameHeight, "Height"), (Arrange::SameSize, "Both")] {
            if ui.button(tl!(label)).clicked() {
                edit = super::arrange(form, anchor, others, op);
            }
        }
    });
    widgets::section_title(ui, tl!("Same gap between the fields"));
    let gap_id = egui::Id::unique("typage-hotbar-field-gap");
    let mut gap = ui.data(|d| d.get_temp::<f64>(gap_id)).unwrap_or(5.0);
    ui.horizontal_wrapped(|ui| {
        let l = ui.label(tl!("Gap"));
        ui.add(egui::DragValue::new(&mut gap).range(0.0..=500.0).speed(0.5).max_decimals(1).suffix(" mm")).labelled_by(l.id);
        if ui.button(tl!("In a column")).on_hover_text(tl!("From top to bottom; the first field stays")).clicked() {
            edit = super::space_out(form, keys, gap, true);
        }
        if ui.button(tl!("In a row")).on_hover_text(tl!("From left to right; the first field stays")).clicked() {
            edit = super::space_out(form, keys, gap, false);
        }
    });
    ui.data_mut(|d| d.insert_temp(gap_id, gap));
    ui.label(egui::RichText::new(tl!("The first field selected stays in place.")).small().color(t.text_muted));
    if edit.is_some() {
        app.views[i].pending_edit = edit;
    }
}

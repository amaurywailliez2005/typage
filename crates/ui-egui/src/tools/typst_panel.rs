//! Typage: the Typst annotations panel, opened from the navigation rail. It lists every Typst
//! annotation of the document, with a search. The Typst settings kept between sessions (Preferences ▸ Typst annotations) are here too.

use egui::{Align, Layout, RichText, Sense, Stroke, vec2};
use pdfcraft_engine::{DocId, Edit, TypstNote};

use crate::theme::{self, Tokens};
use crate::{PdfCraftApp, icons, widgets};

/// The Typst settings (Preferences ▸ Typst annotations).
#[derive(Clone, Debug, PartialEq)]
pub struct TypstPrefs {
    /// The code editor paints functions, formulas, text and comments each in its colour.
    pub syntax_colors: bool,
    /// The size of the code editor's text, in points.
    pub code_size: f32,
    /// The size a new annotation starts at (1.0: Typst's own).
    pub default_scale: f32,
    /// Lines from linked passages to their annotations are drawn on the page.
    pub show_links: bool,
    /// A passage an annotation is linked to is highlighted in the PDF too.
    pub highlight_passage: bool,
    /// The space between two lines of an annotation, in em (equations' lines too).
    pub line_spacing: f64,
}

pub(crate) const MIN_CODE_SIZE: f32 = 10.0;
pub(crate) const MAX_CODE_SIZE: f32 = 22.0;

impl Default for TypstPrefs {
    fn default() -> Self {
        Self {
            syntax_colors: true,
            code_size: 13.0,
            default_scale: 1.0,
            show_links: true,
            highlight_passage: true,
            line_spacing: pdfcraft_engine::typst::DEFAULT_LEADING,
        }
    }
}

impl TypstPrefs {
    pub(crate) fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "syntax_colors": self.syntax_colors,
            "code_size": self.code_size,
            "default_scale": self.default_scale,
            "show_links": self.show_links,
            "highlight_passage": self.highlight_passage,
            "line_spacing": self.line_spacing,
        })
    }

    /// The settings kept; anything missing or out of range is the default.
    pub(crate) fn from_json(v: &serde_json::Value) -> Self {
        let d = Self::default();
        let num = |key: &str| v[key].as_f64().filter(|n| n.is_finite());
        Self {
            syntax_colors: v["syntax_colors"].as_bool().unwrap_or(d.syntax_colors),
            code_size: num("code_size").map_or(d.code_size, |n| (n as f32).clamp(MIN_CODE_SIZE, MAX_CODE_SIZE)),
            default_scale: num("default_scale").map_or(d.default_scale, |n| (n as f32).clamp(0.25, 4.0)),
            show_links: v["show_links"].as_bool().unwrap_or(d.show_links),
            highlight_passage: v["highlight_passage"].as_bool().unwrap_or(d.highlight_passage),
            line_spacing: num("line_spacing").map_or(d.line_spacing, |n| n.clamp(pdfcraft_engine::typst::MIN_LEADING, pdfcraft_engine::typst::MAX_LEADING)),
        }
    }
}

/// What a Typst annotation is, for its row: a name and a colour.
fn kind(code: &str) -> (String, egui::Color32) {
    let first_box = crate::typst_ui::BOXES.iter().filter_map(|(name, label, own)| code.find(&format!("#{name}")).map(|at| (at, *name, *label, *own))).min();
    if let Some((_, name, label, own)) = first_box {
        let [r, g, b] = crate::typst_ui::box_rgb(name, own);
        return (tl!(label).to_owned(), egui::Color32::from_rgb(r, g, b));
    }
    if code.trim_start().starts_with('$') {
        return (tl!("Formula").to_owned(), egui::Color32::from_rgb(0x0e, 0x6f, 0x86));
    }
    (tl!("Text").to_owned(), egui::Color32::from_rgb(0x6a, 0x73, 0x7d))
}

/// The first line of the code worth showing, cut to `max` characters.
fn preview(code: &str, max: usize) -> String {
    let line = code.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("//")).unwrap_or("");
    if line.chars().count() > max { format!("{}…", line.chars().take(max).collect::<String>()) } else { line.to_owned() }
}

/// What the panel asks of the app once it is drawn.
enum Act {
    Close,
    Go(usize, usize),
    Edit(usize, usize),
    Delete(usize, usize),
}

/// The Typst annotations panel on the right.
pub(crate) fn right_panel(app: &mut PdfCraftApp, ui: &mut egui::Ui) {
    let t = Tokens::get(ui.ctx());
    let Some((index, id)) = app.active_ids() else { return };
    let can_edit = app.session.get(id).is_some_and(|d| d.allows_annotation() && d.read_only_reason.is_none());
    let notes = app.views[index].comments.typst_notes.clone();
    let mut act = None;
    let search_id = egui::Id::unique(("typst-panel-search", id.0));
    let mut query: String = ui.data(|d| d.get_temp(search_id)).unwrap_or_default();
    egui::Frame::NONE
        .fill(t.panel)
        .inner_margin(egui::Margin { left: 14, right: 12, top: 12, bottom: 8 })
        .stroke(Stroke::new(1.0, t.divider))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tl!("Typst annotations")).font(theme::semibold(15.5)));
                ui.label(RichText::new(notes.len().to_string()).font(theme::medium(13.0)).color(t.text_faint));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icons::button(ui, "x", 26.0, false, tl!("Close")).clicked() {
                        act = Some(Act::Close);
                    }
                });
            });
            ui.add_space(6.0);
            egui::ScrollArea::vertical().id_salt("typst-panel").auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 12.0).max(0.0));
                widgets::section_title(ui, tl!("In this document"));
                ui.horizontal(|ui| {
                    let l = ui.label(tl!("Search"));
                    let w = (ui.available_width() - 30.0).max(40.0);
                    ui.add(egui::TextEdit::singleline(&mut query).desired_width(w).hint_text(tl!("Words of the code"))).labelled_by(l.id);
                    if !query.is_empty() && icons::button(ui, "x", 24.0, false, tl!("Clear")).clicked() {
                        query.clear();
                    }
                });
                ui.add_space(4.0);
                let wanted = query.trim().to_lowercase();
                let shown: Vec<&TypstNote> = notes.iter().filter(|n| wanted.is_empty() || n.source.to_lowercase().contains(&wanted)).collect();
                if notes.is_empty() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(tl!("No Typst annotation yet. Choose the Typst tool, then click on the page; or select words and choose Typst note."))
                            .color(t.text_muted),
                    );
                } else if shown.is_empty() {
                    ui.label(RichText::new(tl!("No annotation has these words.")).color(t.text_muted));
                }
                for note in shown {
                    row(ui, &t, note, can_edit, &mut act);
                }
            });
        });
    ui.data_mut(|d| d.insert_temp(search_id, query));
    match act {
        Some(Act::Close) => app.choose_right_panel(None),
        Some(Act::Go(page, i)) => go_to(app, index, id, page, i),
        Some(Act::Edit(page, i)) => {
            go_to(app, index, id, page, i);
            app.typst_request(id, page, i, false);
        }
        Some(Act::Delete(page, i)) => {
            app.apply_edit(Edit::DeleteAnnotation { page, index: i });
        }
        None => {}
    }
}

/// Show the annotation at `(page, i)` and select it.
fn go_to(app: &mut PdfCraftApp, index: usize, id: DocId, page: usize, i: usize) {
    let Some(doc) = app.session.get(id) else { return };
    let rect = doc.info.annotations.iter().find(|a| a.page == page && a.index == i).map(|a| a.rect);
    let view = &mut app.views[index];
    match rect {
        Some(r) => {
            view.reveal_rect(page, r, &doc.info);
            view.flash = Some((page, r, 0.0));
        }
        None => view.go_to_page(page),
    }
    view.comments.select_only((page, i));
}

/// One annotation: a bar of its colour, its kind, page and first line; a click shows it, a
/// double-click opens its code, and a right-click offers both and Delete.
fn row(ui: &mut egui::Ui, t: &Tokens, note: &TypstNote, can_edit: bool, act: &mut Option<Act>) {
    let (name, color) = kind(&note.source);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    let page = (note.page + 1).to_string();
    let title = crate::i18n::fmt(tl!("{kind} · page {page}"), &[("kind", &name), ("page", &page)]);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
    let press = theme::Press::track(ui, &resp);
    press.wash(ui, rect, 6, false);
    let body = rect.translate(press.offset());
    let painter = ui.painter();
    painter.rect_filled(egui::Rect::from_min_size(body.min + vec2(2.0, 6.0), vec2(4.0, body.height() - 12.0)), 2.0, color);
    let text_x = body.left() + 14.0;
    let width = (body.width() - 40.0).max(10.0);
    widgets::paint_left(ui, egui::pos2(text_x, body.top() + 14.0), &title, theme::semibold(12.5), t.text, width);
    widgets::paint_left(ui, egui::pos2(text_x, body.top() + 32.0), &preview(&note.source, 80), egui::FontId::monospace(11.0), t.text_muted, width);
    if note.link.is_some() {
        icons::paint(ui, egui::Rect::from_center_size(egui::pos2(body.right() - 14.0, body.top() + 14.0), vec2(16.0, 16.0)), "link", 14.0, t.text_faint);
    }
    let resp = theme::hand(resp).on_hover_text(tl!("Click: show it. Double-click: edit its code."));
    if resp.double_clicked() && can_edit {
        *act = Some(Act::Edit(note.page, note.index));
    } else if resp.clicked() {
        *act = Some(Act::Go(note.page, note.index));
    }
    resp.context_menu(|ui| {
        if ui.button(tl!("Show it")).clicked() {
            *act = Some(Act::Go(note.page, note.index));
        }
        if ui.add_enabled(can_edit, egui::Button::new(tl!("Edit Typst code"))).clicked() {
            *act = Some(Act::Edit(note.page, note.index));
        }
        if ui.add_enabled(can_edit, egui::Button::new(tl!("Delete"))).clicked() {
            *act = Some(Act::Delete(note.page, note.index));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_come_back_and_bad_values_fall_back() {
        let prefs = TypstPrefs { syntax_colors: false, code_size: 16.0, show_links: false, ..TypstPrefs::default() };
        assert_eq!(TypstPrefs::from_json(&prefs.to_json()), prefs);
        let odd = TypstPrefs::from_json(&serde_json::json!({ "code_size": 500.0, "default_scale": -3.0 }));
        assert!(odd.code_size <= MAX_CODE_SIZE);
        assert_eq!(odd.default_scale, 0.25);
    }

    #[test]
    fn each_kind_of_annotation_has_its_name() {
        let names: Vec<String> = ["Un texte $x$ #danger-box[!]", "$ x^2 $", "Bonjour"]
            .iter()
            .map(|c| kind(c).0)
            .collect();
        let unique: std::collections::HashSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), names.len(), "{names:?}");
    }
}

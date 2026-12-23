//! Typage: the Typst annotations panel, opened from the navigation rail. It lists every Typst
//! annotation of the document, with a search. The Typst settings kept between sessions (Preferences ▸ Typst annotations) are here too.

use egui::{Align, Layout, RichText, Sense, Stroke, vec2};
use pdfcraft_engine::{DocId, Edit, TypstNote};

use crate::theme::{self, Tokens};
use crate::typst_ui::BASE_PT;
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

/// The line that colours a whole annotation's text, as [`colored`] writes it: before and after the
/// colour's six digits.
const COLOR_LINE: (&str, &str) = ("#set text(fill: rgb(\"#", "\"))");

/// `code` without the line [`colored`] put before it, and that line's colour.
fn uncolored(code: &str) -> (&str, Option<[u8; 3]>) {
    let (first, rest) = code.split_once('\n').unwrap_or((code, ""));
    let hex = first.trim().strip_prefix(COLOR_LINE.0).and_then(|l| l.strip_suffix(COLOR_LINE.1)).filter(|h| h.len() == 6);
    match hex.and_then(|h| u32::from_str_radix(h, 16).ok()) {
        Some(n) => {
            let [_, r, g, b] = n.to_be_bytes();
            (rest, Some([r, g, b]))
        }
        None => (code, None),
    }
}

/// `code` with its text in `color`, or in its own colours again.
fn colored(code: &str, color: Option<[u8; 3]>) -> String {
    let code = uncolored(code).0;
    match color {
        Some([r, g, b]) => format!("{}{r:02x}{g:02x}{b:02x}{}\n{code}", COLOR_LINE.0, COLOR_LINE.1),
        None => code.to_owned(),
    }
}

/// What a Typst annotation is, for its row: a name and a colour.
fn kind(code: &str) -> (String, egui::Color32) {
    let code = uncolored(code).0;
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
    let line = uncolored(code).0.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("//")).unwrap_or("");
    if line.chars().count() > max { format!("{}…", line.chars().take(max).collect::<String>()) } else { line.to_owned() }
}

/// What the panel asks of the app once it is drawn.
enum Act {
    Close,
    Go(usize, usize),
    /// Add the annotation to those selected, or take it out.
    Toggle(usize, usize),
    SelectAll,
    /// Every selected annotation at this size (points of text).
    Size(f32),
    /// The text of every selected annotation in this colour, or in its own.
    Color(Option<[u8; 3]>),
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
                if notes.len() > 1 {
                    many_section(app, ui, &t, (index, id), &notes, can_edit, &mut act);
                }
                for note in shown {
                    let selected = app.views[index].comments.is_selected((note.page, note.index));
                    row(ui, &t, note, selected, can_edit, &mut act);
                }
            });
        });
    ui.data_mut(|d| d.insert_temp(search_id, query));
    match act {
        Some(Act::Close) => app.choose_right_panel(None),
        Some(Act::Go(page, i)) => go_to(app, index, id, page, i),
        Some(Act::Toggle(page, i)) => app.views[index].comments.toggle((page, i)),
        Some(Act::SelectAll) => {
            let mut keys = notes.iter().map(|n| (n.page, n.index));
            let comments = &mut app.views[index].comments;
            if let Some(first) = keys.next() {
                comments.select_only(first);
                comments.also = keys.collect();
            }
        }
        Some(Act::Size(pt)) => change_selected(app, index, id, &notes, |n| (n.source.clone(), Some(f64::from(pt / BASE_PT)))),
        Some(Act::Color(color)) => change_selected(app, index, id, &notes, |n| (colored(&n.source, color), None)),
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

/// Change every selected annotation together, in one undo step: `change` gives each its code and,
/// when it changes, its scale. They stay selected.
fn change_selected(app: &mut PdfCraftApp, index: usize, id: DocId, notes: &[TypstNote], change: impl Fn(&TypstNote) -> (String, Option<f64>)) {
    let Some(doc) = app.session.get(id) else { return };
    let comments = &app.views[index].comments;
    let (kept, also) = (comments.selected, comments.also.clone());
    let edits: Vec<Edit> = notes
        .iter()
        .filter(|n| comments.is_selected((n.page, n.index)))
        .map(|n| {
            let (source, scale) = change(n);
            // It keeps its author, whoever changes its look.
            let author = doc.info.annotations.iter().find(|a| (a.page, a.index) == (n.page, n.index)).and_then(|a| a.author.clone()).unwrap_or_default();
            Edit::EditTypstStamp { page: n.page, index: n.index, source, author, max_width: None, scale }
        })
        .collect();
    if !edits.is_empty() && app.apply_edit(Edit::Batch { label: "Change Typst annotations".into(), edits }) {
        // Each keeps its place in its page's list.
        let comments = &mut app.views[index].comments;
        (comments.selected, comments.also) = (kept, also);
    }
}

/// Choosing several annotations, and what changes them together.
fn many_section(app: &PdfCraftApp, ui: &mut egui::Ui, t: &Tokens, (index, id): (usize, DocId), notes: &[TypstNote], can_edit: bool, act: &mut Option<Act>) {
    let comments = &app.views[index].comments;
    let chosen: Vec<&TypstNote> = notes.iter().filter(|n| comments.is_selected((n.page, n.index))).collect();
    ui.horizontal_wrapped(|ui| {
        if ui.button(tl!("Select all")).clicked() {
            *act = Some(Act::SelectAll);
        }
        ui.label(RichText::new(tl!("Ctrl+click adds an annotation to the selection.")).small().color(t.text_muted));
    });
    let Some(first) = chosen.first().filter(|_| chosen.len() > 1) else { return };
    egui::Frame::NONE.fill(t.card).corner_radius(6).inner_margin(8).show(ui, |ui| {
        ui.label(
            RichText::new(crate::i18n::trn(crate::i18n::current(), chosen.len() as u64, "{n} annotation selected", "{n} annotations selected")).font(theme::semibold(13.0)),
        );
        // What the first one has, until something else is chosen here.
        let key = egui::Id::unique(("typst-many", id.0, first.page, first.index));
        let (mut pt, mut rgb) = ui.data(|d| d.get_temp::<(f32, [u8; 3])>(key)).unwrap_or_else(|| {
            let scale = app.session.typst_layout(id, first.page, first.index).map_or(1.0, |l| l.scale as f32);
            ((scale * BASE_PT * 2.0).round() / 2.0, uncolored(&first.source).1.unwrap_or([0, 0, 0]))
        });
        ui.add_enabled_ui(can_edit, |ui| {
            ui.horizontal_wrapped(|ui| {
                let l = ui.label(tl!("Size:"));
                ui.add(egui::DragValue::new(&mut pt).range(crate::typst_ui::MIN_PT..=crate::typst_ui::MAX_SCALE * BASE_PT).speed(0.1).max_decimals(1).suffix(" pt"))
                    .labelled_by(l.id);
                if ui.button(tl!("Same size for all")).clicked() {
                    *act = Some(Act::Size(pt));
                }
            });
            ui.horizontal_wrapped(|ui| {
                let l = ui.label(tl!("Text colour:"));
                ui.color_edit_button_srgb(&mut rgb).labelled_by(l.id);
                if ui.button(tl!("Same colour for all")).clicked() {
                    *act = Some(Act::Color(Some(rgb)));
                }
                if ui.button(tl!("Default")).on_hover_text(tl!("Its own colour back")).clicked() {
                    *act = Some(Act::Color(None));
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(key, (pt, rgb)));
    });
    ui.add_space(4.0);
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
fn row(ui: &mut egui::Ui, t: &Tokens, note: &TypstNote, selected: bool, can_edit: bool, act: &mut Option<Act>) {
    let (name, color) = kind(&note.source);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    let page = (note.page + 1).to_string();
    let title = crate::i18n::fmt(tl!("{kind} · page {page}"), &[("kind", &name), ("page", &page)]);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &title));
    let press = theme::Press::track(ui, &resp);
    press.wash(ui, rect, 6, selected);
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
    } else if resp.clicked() && ui.input(|i| i.modifiers.command || i.modifiers.shift) {
        *act = Some(Act::Toggle(note.page, note.index));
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
    fn a_colour_is_put_on_the_code_once_and_taken_off() {
        let code = "$ x^2 $\nand text";
        let red = colored(code, Some([255, 0, 16]));
        let blue = colored(&red, Some([0, 0, 255]));
        assert_eq!((uncolored(&red).1, uncolored(&blue).1), (Some([255, 0, 16]), Some([0, 0, 255])));
        assert_eq!(colored(&blue, None), code);
        assert_eq!(kind(&blue), kind(code), "it is still a formula");
        // Code the person wrote is not taken for it.
        assert_eq!(uncolored("#set text(fill: red)\nx"), ("#set text(fill: red)\nx", None));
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

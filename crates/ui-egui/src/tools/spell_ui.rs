//! Typage: spell checking while typing. Words the dictionaries don't know are underlined in the text
//! boxes of comments, added text and Typst notes; a right-click on one offers words to put in its
//! place. The dictionaries are `.aff` and `.dic` files in the person's dictionary folder; none
//! comes with Typage. Each text is read with the dictionary that knows most of its words.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use egui::{Color32, Stroke, pos2};
use pdfcraft_spell::Dictionary;

use crate::PdfCraftApp;

/// The file of words the person added, one a line.
const MINE: &str = "my-words.txt";
/// The most text a box is checked for.
const MOST: usize = 50_000;

#[derive(Default)]
struct State {
    /// The folder read, or being read.
    folder: Option<PathBuf>,
    off: bool,
    dictionaries: Vec<(String, Arc<Dictionary>)>,
    mine: HashSet<String>,
    /// Changes whenever the same text may be marked differently.
    version: u64,
}

/// The checker of one window context.
#[derive(Clone, Default)]
struct Spell(Arc<Mutex<State>>);

impl Spell {
    fn of(ctx: &egui::Context) -> Spell {
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Spell>(egui::Id::unique("typage-spelling")).clone())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    fn knows(&self, d: &Dictionary, word: &str) -> bool {
        d.correct(word) || (!self.mine.is_empty() && self.mine.contains(&word.to_lowercase()))
    }

    /// The dictionary that knows most of `words`.
    fn dictionary_for<'a>(&self, words: impl Iterator<Item = &'a str> + Clone) -> Option<Arc<Dictionary>> {
        let unknown = |d: &Dictionary| words.clone().take(400).filter(|w| !self.knows(d, w)).count();
        self.dictionaries.iter().min_by_key(|(_, d)| unknown(d)).map(|(_, d)| Arc::clone(d))
    }

    /// The unknown words of `text`, as byte ranges.
    fn unknown(&self, text: &str, typst: bool) -> Vec<std::ops::Range<usize>> {
        if self.off || self.dictionaries.is_empty() || text.len() > MOST {
            return Vec::new();
        }
        let mut words = pdfcraft_spell::words(text, typst);
        let Some(d) = self.dictionary_for(words.iter().map(|r| &text[r.clone()])) else { return Vec::new() };
        words.retain(|r| !self.knows(&d, &text[r.clone()]));
        words
    }
}

/// The language code a dictionary's file name stands for: `fr_FR.dic`, `de-classic.dic` or
/// `dictionary-fr/index.dic`.
fn language_of(dic: &Path) -> Option<String> {
    let name = |p: &Path| p.file_stem().map(|s| s.to_string_lossy().to_lowercase());
    let mut stem = name(dic)?;
    if stem == "index" {
        stem = dic.parent()?.file_name()?.to_string_lossy().to_lowercase();
    }
    let stem = stem.trim_start_matches("dictionary-");
    let code: String = stem.chars().take_while(char::is_ascii_alphabetic).collect();
    (2..=3).contains(&code.len()).then_some(code)
}

fn read_pair(dic: &Path) -> Option<Dictionary> {
    let text = |p: &Path| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    Dictionary::read(&text(&dic.with_extension("aff"))?, &text(dic)?)
}

fn read_folder(folder: &Path) -> (Vec<(String, Arc<Dictionary>)>, HashSet<String>) {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dic")));
    files.sort();
    let found = files.iter().filter_map(|p| Some((language_of(p)?, Arc::new(read_pair(p)?)))).collect();
    let mine = std::fs::read_to_string(folder.join(MINE)).unwrap_or_default();
    (found, mine.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect())
}

/// Keep the checker in step with the app: on or off, and the folder its dictionaries are in, read
/// on another thread the first time.
pub(crate) fn sync(app: &PdfCraftApp, ctx: &egui::Context) {
    let spell = Spell::of(ctx);
    let mut s = spell.state();
    if s.off == app.spelling {
        s.off = !app.spelling;
        s.version += 1;
    }
    if s.off || s.folder == app.ocr_verify.dictionary_dir {
        return;
    }
    s.folder.clone_from(&app.ocr_verify.dictionary_dir);
    drop(s);
    reload(ctx);
}

fn reload(ctx: &egui::Context) {
    let spell = Spell::of(ctx);
    let Some(folder) = spell.state().folder.clone() else { return };
    let ctx = ctx.clone();
    let read = move || {
        let (dictionaries, mine) = read_folder(&folder);
        let mut s = spell.state();
        if s.folder.as_deref() == Some(&*folder) {
            (s.dictionaries, s.mine) = (dictionaries, mine);
            s.version += 1;
        }
        drop(s);
        ctx.request_repaint();
    };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(read);
    #[cfg(target_arch = "wasm32")]
    read();
}

/// Add `word` to the person's own words, kept in the dictionary folder.
fn learn(spell: &Spell, word: &str) {
    use std::io::Write as _;
    let mut s = spell.state();
    if !s.mine.insert(word.to_lowercase()) {
        return;
    }
    s.version += 1;
    if let Some(folder) = &s.folder {
        let write = || {
            std::fs::create_dir_all(folder)?;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(folder.join(MINE))?;
            writeln!(f, "{word}")
        };
        if let Err(e) = write() {
            log::warn!("the word could not be kept: {e}");
        }
    }
}

/// The unknown words of a box's text, kept until the text changes.
#[derive(Clone, Default)]
struct Marked {
    text: String,
    version: u64,
    unknown: Arc<Vec<std::ops::Range<usize>>>,
}

/// The unknown word a right-click was on, with what is offered for it.
#[derive(Clone, Default)]
struct Clicked {
    word: String,
    range: std::ops::Range<usize>,
    offers: Arc<Vec<String>>,
}

/// Underline the unknown words of `text`, which the editor `out` shows, and offer others on a
/// right-click. Returns the editor's response, marked as changed when a word was replaced.
pub(crate) fn mark(ui: &egui::Ui, text: &mut String, out: egui::text_edit::TextEditOutput, typst: bool) -> egui::Response {
    let mut resp = out.response.response;
    let spell = Spell::of(ui.ctx());
    let s = spell.state();
    if s.off || s.dictionaries.is_empty() {
        return resp;
    }
    let key = resp.id.with("spelling");
    let mut marked = ui.ctx().data(|d| d.get_temp::<Marked>(key)).unwrap_or_default();
    if marked.version != s.version || marked.text != *text {
        marked = Marked { text: text.clone(), version: s.version, unknown: Arc::new(s.unknown(text, typst)) };
        ui.ctx().data_mut(|d| d.insert_temp(key, marked.clone()));
    }
    // The word being typed is left alone until it is finished.
    let caret = out.cursor_range.filter(|_| resp.has_focus()).map(|c| c.primary.index.into());
    let place = |byte: usize| -> usize { text[..byte].chars().count() };
    let painter = ui.painter().with_clip_rect(out.text_clip_rect);
    let red = if ui.visuals().dark_mode { Color32::from_rgb(0xFF, 0x6B, 0x6B) } else { Color32::from_rgb(0xD1, 0x2B, 0x2B) };
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let mut under = None;
    for r in marked.unknown.iter() {
        let (a, b): (usize, usize) = (place(r.start), place(r.end));
        if caret == Some(b) {
            continue;
        }
        // A word that starts a row is where that row starts, not at the end of the one before.
        let at = |index: usize, prefer_next_row| {
            out.galley.pos_from_cursor(egui::text::CCursor { index: index.into(), prefer_next_row }).translate(out.galley_pos.to_vec2())
        };
        let (from, to) = (at(a, true), at(b, false));
        if (from.top() - to.top()).abs() > 1.0 || to.left() <= from.left() {
            continue;
        }
        let y = from.bottom() - 1.0;
        let steps = ((to.left() - from.left()) / 2.5).ceil().max(1.0) as usize;
        let wave = (0..=steps).map(|i| pos2((from.left() + i as f32 * 2.5).min(to.left()), y + if i % 2 == 0 { 0.0 } else { 1.8 })).collect();
        painter.add(egui::Shape::line(wave, Stroke::new(1.0, red)));
        if pointer.is_some_and(|p| egui::Rect::from_min_max(from.left_top(), to.right_bottom()).expand(1.0).contains(p)) {
            under = Some(r.clone());
        }
    }
    let menu = resp.id.with("spelling-menu");
    if resp.secondary_clicked() {
        let clicked = under.map(|range| {
            let word = text[range.clone()].to_string();
            let words = pdfcraft_spell::words(text, typst);
            let offers = s.dictionary_for(words.iter().map(|r| &text[r.clone()])).map(|d| d.suggest(&word)).unwrap_or_default();
            Clicked { word, range, offers: Arc::new(offers) }
        });
        ui.ctx().data_mut(|d| match clicked {
            Some(c) => {
                d.insert_temp(menu, c);
            }
            None => d.remove::<Clicked>(menu),
        });
    }
    drop(s);
    let Some(clicked) = ui.ctx().data(|d| d.get_temp::<Clicked>(menu)) else { return resp };
    egui::Popup::context_menu(&resp).id(menu).show(|ui| {
        if clicked.offers.is_empty() {
            ui.label(egui::RichText::new(tl!("No suggestion")).weak());
        }
        for offer in clicked.offers.iter() {
            if ui.button(offer).clicked() {
                if text.get(clicked.range.clone()) == Some(clicked.word.as_str()) {
                    text.replace_range(clicked.range.clone(), offer);
                    resp.mark_changed();
                }
                ui.close();
            }
        }
        ui.separator();
        if ui.button(tl!("Add to my words")).clicked() {
            learn(&spell, &clicked.word);
            ui.close();
        }
    });
    resp
}

impl PdfCraftApp {
    /// Edit ▸ Add a dictionary…: choose a `.dic` file, with its `.aff` beside it.
    pub(crate) fn add_dictionary_dialog(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::file_filter::AddFilterAnyCase as _;
            let dialog = rfd::AsyncFileDialog::new().set_title(tl!("Add a dictionary")).add_filter_any_case(tl!("Dictionaries"), &["dic"]);
            self.ask_one(crate::pickers::Ask::File(dialog), None, |app, path| app.add_dictionary(&path));
        }
        #[cfg(target_arch = "wasm32")]
        self.notify_tr("Dictionaries are not available on the web yet");
    }

    /// Copy the dictionary `dic` (and the `.aff` and licence beside it) into the dictionary folder.
    pub fn add_dictionary(&mut self, dic: &Path) {
        let Some(folder) = self.ocr_verify.dictionary_dir.clone() else { return };
        let (Some(code), true) = (language_of(dic), read_pair(dic).is_some()) else {
            self.notify_tr("This is not a dictionary Typage can read: it needs a .dic file named after its language, with its .aff file beside it");
            return;
        };
        let copy = || -> std::io::Result<()> {
            std::fs::create_dir_all(&folder)?;
            std::fs::copy(dic.with_extension("aff"), folder.join(format!("{code}.aff")))?;
            std::fs::copy(dic, folder.join(format!("{code}.dic")))?;
            if let Some(licence) = dic.parent().map(|p| p.join("license")).filter(|p| p.is_file()) {
                std::fs::copy(licence, folder.join(format!("{code}-license.txt")))?;
            }
            Ok(())
        };
        match copy() {
            Ok(()) => {
                self.spelling = true;
                if let Some(ctx) = self.ctx.clone() {
                    sync(self, &ctx);
                    reload(&ctx);
                }
                self.notify_fmt("The dictionary {name} is ready", &[("name", &code)]);
            }
            Err(e) => self.notify_fmt("Couldn't save: {e}", &[("e", &e.to_string())]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dictionary_file_names_its_language() {
        for (path, code) in
            [("x/fr_FR.dic", Some("fr")), ("dictionary-de/index.dic", Some("de")), ("en-US.dic", Some("en")), ("x/words.dic", None), ("1.dic", None)]
        {
            assert_eq!(language_of(Path::new(path)).as_deref(), code, "{path}");
        }
    }

    #[test]
    fn each_text_is_read_in_its_own_language_and_words_can_be_learnt() {
        let dir = std::env::temp_dir().join(format!("typage-spelling-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (code, words) in [("fr", "3\nbonjour\nmonde\nchat\n"), ("en", "3\nhello\nworld\ncat\n")] {
            std::fs::write(dir.join(format!("{code}.aff")), "SET UTF-8\n").unwrap();
            std::fs::write(dir.join(format!("{code}.dic")), words).unwrap();
        }
        let (dictionaries, mine) = read_folder(&dir);
        assert_eq!(dictionaries.len(), 2);
        let spell = Spell::default();
        *spell.state() = State { folder: Some(dir.clone()), dictionaries, mine, ..Default::default() };
        let unknown = |t: &str| spell.state().unknown(t, false).into_iter().map(|r| t[r].to_string()).collect::<Vec<_>>();
        assert_eq!(unknown("Bonjour le monde"), ["le"]);
        assert_eq!(unknown("Hello wrld cat"), ["wrld"]);
        learn(&spell, "Le");
        assert!(unknown("Bonjour le monde").is_empty());
        assert!(read_folder(&dir).1.contains("le"), "the word is kept");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

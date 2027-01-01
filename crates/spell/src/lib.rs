//! Typage: spell checking with the dictionaries most editors use, an `.aff` file of word endings and
//! a `.dic` file of words. Written from the public description of the format (the `hunspell(5)`
//! manual page). No dictionary is part of Typage: they are read from a folder on the computer.
//!
//! What is read: prefixes and suffixes (two suffixes deep), flags of every kind, `NEEDAFFIX`,
//! `CIRCUMFIX`, `FORBIDDENWORD`, `ONLYINCOMPOUND`, `NOSUGGEST`, `ICONV`, `REP`, `TRY`, and compound
//! words made with `COMPOUNDBEGIN`, `COMPOUNDMIDDLE`, `COMPOUNDEND` and `COMPOUNDFLAG`.
//! `COMPOUNDRULE` (ordinals such as "11th") is not: words with a digit are never marked.

use std::collections::{HashMap, HashSet};

type Flag = u32;
type Flags = Box<[Flag]>;

/// Longest word looked at, in letters: longer ones are accepted.
const LONGEST: usize = 64;
/// How many suggestions are given at most.
const SUGGESTIONS: usize = 6;

#[derive(Clone, Copy, Default, PartialEq)]
enum FlagKind {
    #[default]
    Letter,
    Long,
    Number,
}

#[derive(Debug)]
enum Place {
    Any,
    OneOf(Vec<char>),
    NoneOf(Vec<char>),
}

impl Place {
    fn takes(&self, c: char) -> bool {
        match self {
            Place::Any => true,
            Place::OneOf(l) => l.contains(&c),
            Place::NoneOf(l) => !l.contains(&c),
        }
    }
}

/// One line of a `PFX` or `SFX` table.
#[derive(Debug)]
struct Affix {
    flag: Flag,
    /// May stand with an affix at the other end.
    cross: bool,
    strip: Box<str>,
    /// The flags a word gets with it.
    gives: Flags,
    when: Vec<Place>,
}

#[derive(Default)]
struct Special {
    need_affix: Option<Flag>,
    circumfix: Option<Flag>,
    forbidden: Option<Flag>,
    only_in_compound: Option<Flag>,
    no_suggest: Option<Flag>,
    compound: Option<Flag>,
    begin: Option<Flag>,
    middle: Option<Flag>,
    end: Option<Flag>,
}

/// A dictionary, ready to check words.
#[derive(Default)]
pub struct Dictionary {
    words: HashMap<Box<str>, Vec<Flags>>,
    prefixes: HashMap<Box<str>, Vec<Affix>>,
    suffixes: HashMap<Box<str>, Vec<Affix>>,
    special: Special,
    compound_min: usize,
    convert: Vec<(String, String)>,
    replace: Vec<(String, String)>,
    letters: Vec<char>,
    added: HashSet<String>,
}

fn flags_of(s: &str, kind: FlagKind, alias: &[Flags]) -> Flags {
    if !alias.is_empty()
        && let Ok(n) = s.parse::<usize>()
    {
        return n.checked_sub(1).and_then(|n| alias.get(n)).cloned().unwrap_or_default();
    }
    match kind {
        FlagKind::Letter => s.chars().map(u32::from).collect(),
        FlagKind::Long => {
            let c: Vec<char> = s.chars().collect();
            // Two letters make one flag: kept apart by the first one's place above any letter's.
            c.chunks(2).map(|p| ((u32::from(p[0]) & 0x7FF) << 21) | p.get(1).map_or(0, |b| u32::from(*b))).collect()
        }
        FlagKind::Number => s.split(',').filter_map(|n| n.trim().parse().ok()).collect(),
    }
}

fn places(s: &str) -> Vec<Place> {
    let mut out = Vec::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '.' => out.push(Place::Any),
            '[' => {
                let mut l: Vec<char> = it.by_ref().take_while(|c| *c != ']').collect();
                if l.first() == Some(&'^') {
                    l.remove(0);
                    out.push(Place::NoneOf(l));
                } else {
                    out.push(Place::OneOf(l));
                }
            }
            c => out.push(Place::OneOf(vec![c])),
        }
    }
    // A lone dot is no condition at all.
    if s == "." { Vec::new() } else { out }
}

fn has(flags: &[Flag], f: Option<Flag>) -> bool {
    f.is_some_and(|f| flags.contains(&f))
}

fn capital(w: &str) -> String {
    let mut c = w.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

impl Dictionary {
    /// Read a dictionary from the text of its two files (UTF-8). `None` when they aren't one.
    pub fn read(aff: &str, dic: &str) -> Option<Dictionary> {
        let mut d = Dictionary { compound_min: 3, ..Default::default() };
        let mut kind = FlagKind::default();
        let mut alias: Vec<Flags> = Vec::new();
        // The kind of flag is needed before any flag is read.
        for line in aff.lines() {
            let mut w = line.split_whitespace();
            match (w.next(), w.next()) {
                (Some("FLAG"), Some("long")) => kind = FlagKind::Long,
                (Some("FLAG"), Some("num")) => kind = FlagKind::Number,
                (Some("SET"), Some(set)) if !set.eq_ignore_ascii_case("UTF-8") => return None,
                _ => {}
            }
        }
        let mut alias_head = true;
        for line in aff.trim_start_matches('\u{feff}').lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let one = || w.get(1).and_then(|f| flags_of(f, kind, &[]).first().copied());
            match w.first().copied() {
                Some("NEEDAFFIX" | "PSEUDOROOT") => d.special.need_affix = one(),
                Some("CIRCUMFIX") => d.special.circumfix = one(),
                Some("FORBIDDENWORD") => d.special.forbidden = one(),
                Some("ONLYINCOMPOUND") => d.special.only_in_compound = one(),
                Some("NOSUGGEST") => d.special.no_suggest = one(),
                Some("COMPOUNDFLAG") => d.special.compound = one(),
                Some("COMPOUNDBEGIN") => d.special.begin = one(),
                Some("COMPOUNDMIDDLE") => d.special.middle = one(),
                Some("COMPOUNDEND") => d.special.end = one(),
                Some("COMPOUNDMIN") => d.compound_min = w.get(1).and_then(|n| n.parse().ok()).unwrap_or(3).clamp(1, 20),
                Some("TRY") => d.letters = w.get(1).unwrap_or(&"").chars().collect(),
                Some("ICONV") if w.len() >= 3 => d.convert.push((w[1].into(), w[2].into())),
                Some("REP") if w.len() >= 3 => d.replace.push((w[1].into(), w[2].replace('_', " "))),
                // The first line of the list is its length.
                Some("AF") if std::mem::take(&mut alias_head) => {}
                Some("AF") => alias.push(w.get(1).map(|f| flags_of(f, kind, &[])).unwrap_or_default()),
                _ => {}
            }
        }
        let mut cross: HashMap<(bool, Flag), bool> = HashMap::new();
        for line in aff.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let suffix = match w.first() {
                Some(&"SFX") => true,
                Some(&"PFX") => false,
                _ => continue,
            };
            let Some(flag) = w.get(1).and_then(|f| flags_of(f, kind, &[]).first().copied()) else { continue };
            // The head of a table: its flag, whether it crosses, and how many lines follow.
            if let std::collections::hash_map::Entry::Vacant(e) = cross.entry((suffix, flag)) {
                e.insert(w.get(2) == Some(&"Y"));
                continue;
            }
            let (Some(strip), Some(add)) = (w.get(2), w.get(3)) else { continue };
            let (add, gives) = add.split_once('/').unwrap_or((add, ""));
            let plain = |s: &str| if s == "0" { String::new() } else { s.to_string() };
            let rule = Affix {
                flag,
                cross: cross.get(&(suffix, flag)).copied().unwrap_or(false),
                strip: plain(strip).into(),
                gives: if gives.is_empty() { Flags::default() } else { flags_of(gives, kind, &alias) },
                when: places(w.get(4).unwrap_or(&".")),
            };
            let table = if suffix { &mut d.suffixes } else { &mut d.prefixes };
            table.entry(plain(add).into()).or_default().push(rule);
        }
        for line in dic.trim_start_matches('\u{feff}').lines().skip(1) {
            let entry = line.split(['\t', ' ']).next().unwrap_or_default();
            let (word, flags) = match entry.char_indices().find(|(i, c)| *c == '/' && *i > 0 && !entry[..*i].ends_with('\\')) {
                Some((i, _)) => (&entry[..i], flags_of(&entry[i + 1..], kind, &alias)),
                None => (entry, Flags::default()),
            };
            if !word.is_empty() && !word.starts_with('#') {
                d.words.entry(word.replace("\\/", "/").into()).or_default().push(flags);
            }
        }
        (!d.words.is_empty()).then_some(d)
    }

    /// Words the person added are right from now on.
    pub fn add(&mut self, word: &str) {
        self.added.insert(self.tidy(word));
    }

    fn tidy(&self, word: &str) -> String {
        if self.convert.is_empty() {
            return word.replace(['’', '‘'], "'");
        }
        let mut out = String::with_capacity(word.len());
        let mut rest = word;
        while let Some(c) = rest.chars().next() {
            match self.convert.iter().filter(|(a, _)| rest.starts_with(a.as_str())).max_by_key(|(a, _)| a.len()) {
                Some((a, b)) if !a.is_empty() => {
                    out.push_str(b);
                    rest = &rest[a.len()..];
                }
                _ => {
                    out.push(c);
                    rest = &rest[c.len_utf8()..];
                }
            }
        }
        out.replace(['’', '‘'], "'")
    }

    fn entries(&self, word: &str) -> &[Flags] {
        self.words.get(word).map_or(&[], Vec::as_slice)
    }

    /// Every suffix (or prefix) `word` may have, with the word it then comes from.
    fn stems<'a>(&'a self, word: &'a str, suffix: bool) -> impl Iterator<Item = (&'a Affix, String)> + 'a {
        let cuts = word.char_indices().map(|(i, _)| i).chain([word.len()]);
        cuts.flat_map(move |i| {
            let (front, back) = word.split_at(i);
            let (kept, add, table) = if suffix { (front, back, &self.suffixes) } else { (back, front, &self.prefixes) };
            table.get(add).into_iter().flatten().filter_map(move |a| {
                let stem = if suffix { format!("{kept}{}", a.strip) } else { format!("{}{kept}", a.strip) };
                if a.when.len() > stem.chars().count() {
                    return None;
                }
                let fits = if suffix {
                    a.when.iter().rev().zip(stem.chars().rev()).all(|(p, c)| p.takes(c))
                } else {
                    a.when.iter().zip(stem.chars()).all(|(p, c)| p.takes(c))
                };
                (fits && !stem.is_empty()).then_some((a, stem))
            })
        })
    }

    /// Whether `word` can be read as a word of the list with its endings such that `ok` takes the
    /// flags: the listed word's, then those its endings give it.
    fn read_as(&self, word: &str, ok: &dyn Fn(&[Flag], &[&Affix]) -> bool) -> bool {
        if self.entries(word).iter().any(|e| ok(e, &[])) {
            return true;
        }
        for (s, stem) in self.stems(word, true) {
            if self.entries(&stem).iter().any(|e| e.contains(&s.flag) && ok(e, &[s])) {
                return true;
            }
            // An ending on an ending.
            for (s2, stem2) in self.stems(&stem, true).filter(|(s2, _)| s2.gives.contains(&s.flag)) {
                if self.entries(&stem2).iter().any(|e| e.contains(&s2.flag) && ok(e, &[s])) {
                    return true;
                }
            }
        }
        for (p, rest) in self.stems(word, false) {
            if self.entries(&rest).iter().any(|e| e.contains(&p.flag) && ok(e, &[p])) {
                return true;
            }
            if !p.cross {
                continue;
            }
            for (s, stem) in self.stems(&rest, true).filter(|(s, _)| s.cross) {
                let both = |e: &Flags| e.contains(&s.flag) && (e.contains(&p.flag) || s.gives.contains(&p.flag));
                if self.entries(&stem).iter().any(|e| both(e) && ok(e, &[p, s])) {
                    return true;
                }
            }
        }
        false
    }

    /// The rules about affixes that hold wherever a word stands.
    fn affixes_hold(&self, entry: &[Flag], affixes: &[&Affix]) -> bool {
        let sp = &self.special;
        let round = affixes.iter().filter(|a| has(&a.gives, sp.circumfix)).count();
        let unfinished = if affixes.is_empty() { has(entry, sp.need_affix) } else { affixes.iter().all(|a| has(&a.gives, sp.need_affix)) };
        !has(entry, sp.forbidden) && !unfinished && (round == 0 || round == 2)
    }

    fn plain(&self, word: &str) -> bool {
        let only = self.special.only_in_compound;
        self.read_as(word, &|e, a| self.affixes_hold(e, a) && !has(e, only) && !a.iter().any(|a| has(&a.gives, only)))
    }

    /// Whether `part` may stand in a compound word at the place `flag` says.
    fn piece(&self, part: &str, flag: Option<Flag>) -> bool {
        let any = self.special.compound;
        let at = |f: &[Flag]| has(f, flag) || has(f, any);
        self.read_as(part, &|e, a| self.affixes_hold(e, a) && (at(e) || a.iter().any(|a| at(&a.gives))))
    }

    fn compound(&self, word: &str) -> bool {
        let sp = &self.special;
        if sp.compound.is_none() && (sp.begin.is_none() || sp.end.is_none()) {
            return false;
        }
        let cuts: Vec<usize> = word.char_indices().map(|(i, _)| i).chain([word.len()]).collect();
        let n = cuts.len() - 1;
        let min = self.compound_min;
        if n < 2 * min {
            return false;
        }
        // `reached[i]`: the first `i` letters are a start and middle pieces.
        let mut reached = vec![false; n + 1];
        for i in min..=n - min {
            reached[i] = self.piece(&word[..cuts[i]], sp.begin)
                || (min..=i.saturating_sub(min)).any(|j| reached[j] && self.piece(&word[cuts[j]..cuts[i]], sp.middle));
            if reached[i] && self.piece(&word[cuts[i]..], sp.end) {
                return true;
            }
        }
        false
    }

    fn known(&self, word: &str) -> bool {
        if self.added.contains(word) {
            return true;
        }
        if self.entries(word).iter().any(|e| has(e, self.special.forbidden)) {
            return false;
        }
        self.plain(word) || self.compound(word)
    }

    /// `word` as it is written, or the small-letter word a capital at the start of a sentence or
    /// capitals throughout stand for.
    fn any_case(&self, word: &str) -> bool {
        if self.known(word) {
            return true;
        }
        let Some(first) = word.chars().next().filter(|c| c.is_uppercase()) else { return false };
        let small = word.to_lowercase();
        let rest_small = word.chars().skip(1).all(|c| !c.is_uppercase());
        let all_big = word.chars().all(|c| !c.is_lowercase());
        // "L'Europe" in capitals: the name after the apostrophe keeps its own.
        let named = || small.split_once('\'').is_some_and(|(a, b)| self.known(&format!("{a}'{}", capital(b))));
        let after = || word.strip_prefix(first).is_some_and(|r| self.known(&format!("{}{r}", first.to_lowercase())));
        ((rest_small || all_big) && self.known(&small)) || (all_big && (self.known(&capital(&small)) || named())) || after()
    }

    /// Whether `word` is written right. Words with a digit, and words of one letter, always are.
    pub fn correct(&self, word: &str) -> bool {
        let n = word.chars().count();
        if !(2..=LONGEST).contains(&n) || word.chars().any(|c| c.is_ascii_digit()) {
            return true;
        }
        let word = self.tidy(word);
        let word = word.trim_matches(['\'', '-']);
        if word.is_empty() || self.any_case(word) {
            return true;
        }
        word.contains('-') && word.split('-').all(|p| p.chars().count() < 2 || self.any_case(p) || self.compound_start(p))
    }

    /// "Rechtschreib-" before "und Grammatikprüfung": a start alone, before a hyphen.
    fn compound_start(&self, part: &str) -> bool {
        self.special.begin.is_some() && self.piece(part, self.special.begin)
    }

    /// Words like `word` that are written right, the likeliest first.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let whole = self.tidy(word);
        let big = whole.chars().next().is_some_and(char::is_uppercase);
        let small = whole.to_lowercase();
        let w: Vec<char> = small.chars().collect();
        let mut out: Vec<String> = Vec::new();
        if w.len() > LONGEST / 2 {
            return out;
        }
        let mut offer = |c: String| {
            if out.len() >= SUGGESTIONS {
                return;
            }
            let good = |s: &str| self.known(s) && !self.entries(s).iter().any(|e| has(e, self.special.no_suggest));
            let found = if c.split(' ').all(|p| !p.is_empty() && good(p)) {
                if big { capital(&c) } else { c }
            } else {
                // A noun or a name.
                let c = capital(&c);
                if c.contains(' ') || !good(&c) {
                    return;
                }
                c
            };
            if found != whole && !out.contains(&found) {
                out.push(found);
            }
        };
        let text = |l: &[char]| l.iter().collect::<String>();
        offer(small.clone());
        // A letter held down: each run once, then twice.
        let mut runs: Vec<(char, usize)> = Vec::new();
        for c in &w {
            match runs.last_mut() {
                Some((l, n)) if l == c => *n += 1,
                _ => runs.push((*c, 1)),
            }
        }
        if runs.iter().any(|r| r.1 > 2) {
            for most in [1, 2] {
                offer(runs.iter().flat_map(|(c, n)| std::iter::repeat_n(*c, if *n > 2 { most } else { *n })).collect());
            }
        }
        for (a, b) in &self.replace {
            let (a, anchored) = (a.trim_start_matches('^').trim_end_matches('$'), a.starts_with('^') || a.ends_with('$'));
            if !anchored && !a.is_empty() {
                for (i, _) in small.match_indices(a) {
                    offer(format!("{}{b}{}", &small[..i], &small[i + a.len()..]));
                }
            }
        }
        // One accent, then two letters swapped, one too many, one wrong, one missing.
        const ACCENTS: [&str; 7] = ["eéèêë", "aàâä", "iîï", "oôöœ", "uùûü", "cç", "sß"];
        for i in 0..w.len() {
            for other in ACCENTS.iter().filter(|g| g.contains(w[i])).flat_map(|g| g.chars()).filter(|c| *c != w[i]) {
                let mut c = w.clone();
                c[i] = other;
                offer(text(&c));
            }
        }
        for i in 1..w.len() {
            let mut c = w.clone();
            c.swap(i - 1, i);
            offer(text(&c));
        }
        for i in 0..w.len() {
            let mut c = w.clone();
            c.remove(i);
            offer(text(&c));
        }
        let letters: Vec<char> = self.letters.iter().copied().filter(|c| c.is_lowercase()).collect();
        for i in 0..w.len() {
            for l in &letters {
                let mut c = w.clone();
                c[i] = *l;
                offer(text(&c));
            }
        }
        for i in 0..=w.len() {
            for l in &letters {
                let mut c = w.clone();
                c.insert(i, *l);
                offer(text(&c));
            }
        }
        for i in 2..w.len().saturating_sub(1) {
            offer(format!("{} {}", text(&w[..i]), text(&w[i..])));
        }
        out
    }
}

/// The words of `text`, as byte ranges. What isn't prose is left out: web and e-mail addresses,
/// file paths and, with `typst`, formulas, code, labels, references and comments.
pub fn words(text: &str, typst: bool) -> Vec<std::ops::Range<usize>> {
    let skip = if typst { typst_code(text) } else { Vec::new() };
    let mut out = Vec::new();
    let mut at = 0;
    for chunk in text.split_inclusive(char::is_whitespace) {
        let start = at;
        at += chunk.len();
        if ["://", "@", "\\", "www."].iter().any(|s| chunk.contains(s)) {
            continue;
        }
        let mut from: Option<usize> = None;
        for (i, c) in chunk.char_indices().chain([(chunk.len(), ' ')]) {
            let inside =
                c.is_alphanumeric() || (from.is_some() && matches!(c, '\'' | '’' | '-' | '\u{301}' | '\u{300}' | '\u{302}' | '\u{308}' | '\u{327}'));
            match (from, inside) {
                (None, true) => from = Some(i),
                (Some(f), false) => {
                    let word = chunk[f..i].trim_end_matches(['\'', '’', '-']);
                    let r = start + f..start + f + word.len();
                    if !skip.iter().any(|s| s.start < r.end && r.start < s.end) {
                        out.push(r);
                    }
                    from = None;
                }
                _ => {}
            }
        }
    }
    out
}

/// The parts of Typst markup that aren't prose.
fn typst_code(text: &str) -> Vec<std::ops::Range<usize>> {
    let b = text.as_bytes();
    let until = |from: usize, end: &str| text.get(from..).and_then(|t| t.find(end)).map_or(text.len(), |n| from + n + end.len());
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let end = match b[i] {
            b'\\' => i + 2,
            b'$' => until(i + 1, "$"),
            b'`' if text[i..].starts_with("```") => until(i + 3, "```"),
            b'`' => until(i + 1, "`"),
            b'<' if b.get(i + 1).is_some_and(u8::is_ascii_alphabetic) => until(i + 1, ">"),
            b'/' if b.get(i + 1) == Some(&b'/') => text[i..].find('\n').map_or(text.len(), |n| i + n),
            b'/' if b.get(i + 1) == Some(&b'*') => until(i + 2, "*/"),
            b'#' => {
                // A call or a keyword, with what stands between its parentheses; text in square
                // brackets after it is prose again.
                let mut j = i + 1;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || matches!(b[j], b'-' | b'_' | b'.')) {
                    j += 1;
                }
                if ["#let", "#set", "#show", "#import", "#include"].contains(&&text[i..j]) {
                    j = text[i..].find('\n').map_or(text.len(), |n| i + n);
                }
                if b.get(j) == Some(&b'(') {
                    let mut depth = 0usize;
                    while j < b.len() {
                        match b[j] {
                            b'(' => depth += 1,
                            b')' => depth = depth.saturating_sub(1),
                            _ => {}
                        }
                        j += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                j
            }
            _ => {
                i += 1;
                continue;
            }
        };
        let end = end.clamp(i + 1, text.len().max(i + 1));
        out.push(i..end);
        i = end;
        while i < text.len() && !text.is_char_boundary(i) {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFF: &str = "SET UTF-8\nFLAG long\nTRY esarintulo\nNEEDAFFIX ()\nFORBIDDENWORD !!\nICONV 1\nICONV ’ '\n\
        PFX L' Y 1\nPFX L' 0 l' [aeiouh]\n\
        SFX S. Y 2\nSFX S. 0 s [^x]\nSFX S. al aux al\n\
        SFX E. Y 1\nSFX E. 0 e/S. .\n\
        REP 1\nREP f ph\n";
    const DIC: &str = "6\narbre/L'S.\ncheval/S.\ngrand/E.S.\nparl/()\nphoto/S.\nfotte/!!\n";

    #[test]
    fn endings_are_read_from_the_rules() {
        let d = Dictionary::read(AFF, DIC).unwrap();
        for w in ["arbre", "arbres", "l'arbre", "l’arbres", "chevaux", "grande", "grandes", "Arbre", "ARBRES", "L'arbre", "x", "A4", "arbre-cheval"]
        {
            assert!(d.correct(w), "{w}");
        }
        for w in ["l'cheval", "parl", "arbrs", "aRbre", "grandss", "arbre-chevl"] {
            assert!(!d.correct(w), "{w}");
        }
    }

    #[test]
    fn suggestions_are_words_and_keep_the_capital() {
        let mut d = Dictionary::read(AFF, DIC).unwrap();
        assert_eq!(d.suggest("Foto").first().map(String::as_str), Some("Photo"));
        assert!(d.suggest("abrre").contains(&"arbre".to_string()));
        assert!(d.suggest("arbrrrre").contains(&"arbre".to_string()));
        assert!(!d.correct("typage"));
        d.add("typage");
        assert!(d.correct("typage"));
    }

    #[test]
    fn compound_words_are_made_of_pieces_in_their_place() {
        let aff =
            "COMPOUNDBEGIN x\nCOMPOUNDMIDDLE y\nCOMPOUNDEND z\nONLYINCOMPOUND o\nCOMPOUNDMIN 2\nSFX j Y 1\nSFX j 0 s/xy .\nSFX E Y 1\nSFX E 0 en .\n";
        let d = Dictionary::read(aff, "4\nArbeit/j\nplatz/zo\nzeit/jzE\nArbeitsx/o\n").unwrap();
        for w in ["Arbeit", "Arbeitsplatz", "Arbeitszeitsplatz", "Arbeitszeiten"] {
            assert!(d.correct(w), "{w}");
        }
        for w in ["platz", "Arbeitplatz", "platzarbeit", "Arbeitsx"] {
            assert!(!d.correct(w), "{w}");
        }
    }

    #[test]
    fn prose_is_told_from_addresses_and_typst_code() {
        let list = |t: &str, typst| words(t, typst).into_iter().map(|r| t[r].to_string()).collect::<Vec<_>>();
        assert_eq!(list("L’été, c'est-à-dire (ici) a@b.ch https://x.ch/fo 'mot'", false), ["L’été", "c'est-à-dire", "ici", "mot"]);
        assert_eq!(
            list("Un *mot* $alpha + b$ #text(fill: red)[rouge] `cod` <lab> é // fin\n#set page(x)\nbon", true),
            ["Un", "mot", "rouge", "é", "bon"]
        );
        for odd in ["#", "$", "`é", "#é(", "\\", "\\é", "<é", "/*é", "#let"] {
            words(odd, true);
        }
    }

    #[test]
    fn files_that_are_no_dictionary_are_refused() {
        assert!(Dictionary::read("", "").is_none());
        assert!(Dictionary::read("SET ISO8859-1\n", "1\nmot\n").is_none());
        for aff in ["SFX", "PFX a", "SFX a Y\nSFX a 0", "SFX a Y 1\nSFX a 0 é/", "COMPOUNDBEGIN", "FLAG num\nSFX 1 Y 1\nSFX 1 0 a [^", "AF 1\nAF"] {
            if let Some(d) = Dictionary::read(aff, "2\nmot/a\n/\n") {
                d.correct("étéa");
                d.suggest("m");
            }
        }
    }
}

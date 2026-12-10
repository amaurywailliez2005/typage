//! Typage: colours for the Typst code editor. A small reader of Typst's three modes (text,
//! code after `#`, formulas between `$`) that gives each piece of the code a kind; the editor
//! paints each kind in its colour and the line the compiler complains about on a red tint. It
//! only colours: a piece it misreads is still compiled by Typst itself.

use std::ops::Range;

/// What a piece of the code is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Text,
    /// `#name` and the name of a function called in code.
    Function,
    /// `let`, `if`, `set`, `none`, `true`…
    Keyword,
    Str,
    Number,
    /// A formula between `$`.
    Math,
    Comment,
    /// A heading (`= Title`) or strong/emphasis markers.
    Heading,
    /// Brackets, parentheses and other punctuation of code.
    Punct,
}

const KEYWORDS: &[&str] =
    &["let", "if", "else", "for", "in", "while", "set", "show", "import", "include", "return", "none", "auto", "true", "false", "and", "or", "not", "context"];

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Markup,
    /// Code inside parentheses, until the one that closes them.
    Code,
    /// Code after `#let`, `#set`… until the end of the line.
    Line,
    Math,
}

/// The pieces of `code`, in order, each with its kind; together they cover every byte.
pub(crate) fn pieces(code: &str) -> Vec<(Range<usize>, Kind)> {
    let b = code.as_bytes();
    let mut out: Vec<(Range<usize>, Kind)> = Vec::new();
    let mut push = |r: Range<usize>, k: Kind| {
        if r.is_empty() {
            return;
        }
        match out.last_mut() {
            Some((last, lk)) if *lk == k && last.end == r.start => last.end = r.end,
            _ => out.push((r, k)),
        }
    };
    // The modes entered and not yet left; the bottom one is the text.
    let mut stack = vec![Mode::Markup];
    let mut i = 0;
    let mut line_start = true;
    while i < b.len() {
        let mode = *stack.last().unwrap_or(&Mode::Markup);
        let c = b[i];
        let start = i;
        // Comments are the same in every mode.
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            let end = code[i..].find('\n').map_or(b.len(), |n| i + n);
            push(i..end, Kind::Comment);
            i = end;
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = code[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
            push(i..end, Kind::Comment);
            i = end;
            continue;
        }
        let at_line_start = line_start;
        line_start = c == b'\n' || (line_start && (c == b' ' || c == b'\t'));
        match mode {
            Mode::Markup => match c {
                b'\\' => {
                    i = next_char(code, i + 1);
                    push(start..i, Kind::Text);
                }
                b'#' if b.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic() || *n == b'_') => {
                    i = ident_end(b, i + 1);
                    if KEYWORDS.contains(&&code[start + 1..i]) {
                        push(start..i, Kind::Keyword);
                        stack.push(Mode::Line);
                        continue;
                    }
                    push(start..i, Kind::Function);
                    if b.get(i) == Some(&b'(') {
                        stack.push(Mode::Code);
                        push(i..i + 1, Kind::Punct);
                        i += 1;
                    } else if b.get(i) == Some(&b'[') {
                        stack.push(Mode::Markup);
                        push(i..i + 1, Kind::Punct);
                        i += 1;
                    }
                }
                b'$' => {
                    stack.push(Mode::Math);
                    push(i..i + 1, Kind::Math);
                    i += 1;
                }
                b']' if stack.len() > 1 => {
                    stack.pop();
                    push(i..i + 1, Kind::Punct);
                    i += 1;
                    // `#box(…)[…][…]`: a second body follows the first.
                    if b.get(i) == Some(&b'[') && stack.last() == Some(&Mode::Markup) {
                        stack.push(Mode::Markup);
                        push(i..i + 1, Kind::Punct);
                        i += 1;
                    }
                }
                b'=' if at_line_start => {
                    let end = code[i..].find('\n').map_or(b.len(), |n| i + n);
                    push(i..end, Kind::Heading);
                    i = end;
                }
                b'*' | b'_' => {
                    push(i..i + 1, Kind::Heading);
                    i += 1;
                }
                _ => {
                    i = next_char(code, i);
                    push(start..i, Kind::Text);
                }
            },
            Mode::Line if c == b'\n' => {
                stack.pop();
                push(i..i + 1, Kind::Text);
                i += 1;
            }
            Mode::Code | Mode::Line => match c {
                b'"' => {
                    i = string_end(b, i);
                    push(start..i, Kind::Str);
                }
                b'(' => {
                    stack.push(Mode::Code);
                    push(i..i + 1, Kind::Punct);
                    i += 1;
                }
                b')' => {
                    stack.pop();
                    push(i..i + 1, Kind::Punct);
                    i += 1;
                    if b.get(i) == Some(&b'[') && stack.last() == Some(&Mode::Markup) {
                        stack.push(Mode::Markup);
                        push(i..i + 1, Kind::Punct);
                        i += 1;
                    }
                }
                b'[' => {
                    stack.push(Mode::Markup);
                    push(i..i + 1, Kind::Punct);
                    i += 1;
                }
                b'$' => {
                    stack.push(Mode::Math);
                    push(i..i + 1, Kind::Math);
                    i += 1;
                }
                b'0'..=b'9' => {
                    i = number_end(b, i);
                    push(start..i, Kind::Number);
                }
                c if c.is_ascii_alphabetic() || c == b'_' => {
                    i = ident_end(b, i);
                    let word = &code[start..i];
                    let kind = if KEYWORDS.contains(&word) {
                        Kind::Keyword
                    } else if b.get(i) == Some(&b'(') || b.get(i) == Some(&b'[') {
                        Kind::Function
                    } else {
                        Kind::Text
                    };
                    push(start..i, kind);
                }
                b':' | b',' | b'.' | b'=' | b'+' | b'-' | b'*' | b'/' | b'{' | b'}' => {
                    push(i..i + 1, Kind::Punct);
                    i += 1;
                }
                _ => {
                    i = next_char(code, i);
                    push(start..i, Kind::Text);
                }
            },
            Mode::Math => match c {
                b'$' => {
                    stack.pop();
                    push(i..i + 1, Kind::Math);
                    i += 1;
                }
                b'"' => {
                    i = string_end(b, i);
                    push(start..i, Kind::Str);
                }
                b'#' if b.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic()) => {
                    i = ident_end(b, i + 1);
                    push(start..i, Kind::Function);
                }
                b'\\' => {
                    i = next_char(code, i + 1);
                    push(start..i, Kind::Math);
                }
                _ => {
                    i = next_char(code, i);
                    push(start..i, Kind::Math);
                }
            },
        }
        // Never stuck on a byte: a piece always moves on.
        if i == start {
            i = next_char(code, i);
            push(start..i, Kind::Text);
        }
        if stack.is_empty() {
            stack.push(Mode::Markup);
        }
    }
    out
}

/// The byte after the character at `i` (or the end).
fn next_char(code: &str, i: usize) -> usize {
    code.get(i..).and_then(|s| s.chars().next()).map_or(code.len(), |c| i + c.len_utf8())
}

fn ident_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || (b[i] == b'-' && b.get(i + 1).is_some_and(u8::is_ascii_alphabetic))) {
        i += 1;
    }
    i
}

fn number_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
        i += 1;
    }
    // A unit: `12pt`, `50%`.
    while i < b.len() && (b[i].is_ascii_alphabetic() || b[i] == b'%') {
        i += 1;
    }
    i
}

fn string_end(b: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < b.len() && b[i] != b'"' && b[i] != b'\n' {
        i += if b[i] == b'\\' { 2 } else { 1 };
    }
    (i + 1).min(b.len())
}

/// The colour of each kind, on a light or a dark editor.
fn color(kind: Kind, dark: bool) -> egui::Color32 {
    use egui::Color32 as C;
    match (kind, dark) {
        (Kind::Text, false) => C::from_rgb(0x1f, 0x23, 0x28),
        (Kind::Text, true) => C::from_rgb(0xe6, 0xe6, 0xe6),
        (Kind::Function, false) => C::from_rgb(0x1f, 0x5f, 0xc4),
        (Kind::Function, true) => C::from_rgb(0x79, 0xb8, 0xff),
        (Kind::Keyword, false) => C::from_rgb(0x8a, 0x2b, 0xb2),
        (Kind::Keyword, true) => C::from_rgb(0xd2, 0xa8, 0xff),
        (Kind::Str, false) => C::from_rgb(0xa1, 0x4a, 0x00),
        (Kind::Str, true) => C::from_rgb(0xff, 0xb3, 0x6b),
        (Kind::Number, false) => C::from_rgb(0x0b, 0x6e, 0x4f),
        (Kind::Number, true) => C::from_rgb(0x6c, 0xd9, 0xa8),
        (Kind::Math, false) => C::from_rgb(0x0e, 0x6f, 0x86),
        (Kind::Math, true) => C::from_rgb(0x5f, 0xd3, 0xec),
        (Kind::Comment, false) => C::from_rgb(0x6a, 0x73, 0x7d),
        (Kind::Comment, true) => C::from_rgb(0x8b, 0x94, 0x9e),
        (Kind::Heading, false) => C::from_rgb(0xb3, 0x1d, 0x28),
        (Kind::Heading, true) => C::from_rgb(0xff, 0x8a, 0x8a),
        (Kind::Punct, false) => C::from_rgb(0x57, 0x60, 0x6a),
        (Kind::Punct, true) => C::from_rgb(0xa0, 0xa8, 0xb0),
    }
}

/// The code laid out in its colours (or plain when `colours` is off), with `error_line` (1-based)
/// on a red tint.
pub(crate) fn layout(code: &str, font: egui::FontId, dark: bool, colours: bool, error_line: Option<usize>, wrap: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob { wrap: egui::text::TextWrapping { max_width: wrap, ..Default::default() }, ..Default::default() };
    // Where the error's line is, in bytes.
    let error = error_line.and_then(|l| {
        let start = if l <= 1 { 0 } else { code.match_indices('\n').nth(l - 2).map(|(i, _)| i + 1)? };
        let end = code[start..].find('\n').map_or(code.len(), |n| start + n);
        Some(start..end)
    });
    let tint = if dark { egui::Color32::from_rgba_unmultiplied(0xff, 0x50, 0x50, 60) } else { egui::Color32::from_rgb(0xfd, 0xe2, 0xe2) };
    let pieces = if colours { pieces(code) } else { vec![(0..code.len(), Kind::Text)] };
    for (range, kind) in pieces {
        // A piece crossing the error line's edges is cut there, so only that line is tinted.
        let mut cuts = vec![range.start, range.end];
        if let Some(e) = &error {
            for p in [e.start, e.end] {
                if p > range.start && p < range.end {
                    cuts.push(p);
                }
            }
        }
        cuts.sort_unstable();
        for w in cuts.windows(2) {
            let (a, z) = (w[0], w[1]);
            if a == z {
                continue;
            }
            let on_error = error.as_ref().is_some_and(|e| a >= e.start && z <= e.end && e.start < e.end);
            let mut format = egui::TextFormat::simple(font.clone(), color(kind, dark));
            if kind == Kind::Comment {
                format.italics = true;
            }
            if on_error {
                format.background = tint;
            }
            job.append(&code[a..z], 0.0, format);
        }
    }
    job
}

/// The first line an error message names (`ligne 3, …`), 1-based.
pub(crate) fn error_line(message: &str) -> Option<usize> {
    let rest = &message[message.find("ligne ")? + "ligne ".len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|l| *l > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(code: &str, piece: &str) -> Kind {
        let at = code.find(piece).expect("the piece is in the code");
        pieces(code).into_iter().find(|(r, _)| r.contains(&at)).map(|(_, k)| k).expect("a piece covers it")
    }

    #[test]
    fn each_piece_of_the_code_gets_its_kind() {
        let code = "= Titre\n#info-box(title: \"Note\")[Le texte $x^2$] // fin\n#let a = 12pt";
        assert_eq!(kind_of(code, "#info-box"), Kind::Function);
        assert_eq!(kind_of(code, "\"Note\""), Kind::Str);
        assert_eq!(kind_of(code, "Le texte"), Kind::Text, "the box's body is text again");
        assert_eq!(kind_of(code, "x^2"), Kind::Math);
        assert_eq!(kind_of(code, "// fin"), Kind::Comment);
        assert_eq!(kind_of(code, "Titre"), Kind::Heading);
        assert_eq!(kind_of(code, "12pt"), Kind::Number);
        // Every byte is in exactly one piece, in order.
        let all = pieces(code);
        assert_eq!(all.first().map(|(r, _)| r.start), Some(0));
        assert!(all.windows(2).all(|w| w[0].0.end == w[1].0.start));
        assert_eq!(all.last().map(|(r, _)| r.end), Some(code.len()));
    }

    #[test]
    fn unfinished_code_is_still_read_to_the_end() {
        for code in ["#info-box[", "$ x", "#f(\"a", "é #a(é)[ü", "/* no end", "\\"] {
            let all = pieces(code);
            assert_eq!(all.last().map(|(r, _)| r.end), Some(code.len()), "{code}");
        }
    }

    #[test]
    fn the_error_line_is_read_from_the_message() {
        assert_eq!(error_line("ligne 3, colonne 5 : nom inconnu : x"), Some(3));
        assert_eq!(error_line("le code est vide"), None);
    }
}

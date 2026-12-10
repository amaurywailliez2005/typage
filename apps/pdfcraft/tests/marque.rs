//! Typage is not PDFCraft: the ArtCraft name, its Discord and its website must not reach the
//! interface, and updates must come from Typage's own releases. This test reads the source of every crate
//! and app (comments and test files aside) and the bundled translations Typage shows.

use std::path::{Path, PathBuf};

const FORBIDDEN: [&str; 3] = ["artcraft", "discord.gg", "getartcraft"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if p.is_dir() {
            if name != "tests" && name != "target" {
                rust_files(&p, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" {
            out.push(p);
        }
    }
}

/// The code of one line, without its `//` comment (good enough: no forbidden word holds `//`).
fn code(line: &str) -> &str {
    line.split("//").next().unwrap_or_default()
}

#[test]
fn no_artcraft_brand_in_the_application_code() {
    let mut files = Vec::new();
    for top in ["crates", "apps"] {
        for e in std::fs::read_dir(root().join(top)).unwrap().flatten() {
            rust_files(&e.path().join("src"), &mut files);
        }
    }
    assert!(files.len() > 200, "the source was found ({} files)", files.len());
    let mut hits = Vec::new();
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap_or_default();
        // A `#[cfg(test)] mod tests` block at the end of a file is test code too.
        let text = text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default();
        for (i, line) in text.lines().enumerate() {
            let low = code(line).to_lowercase();
            if FORBIDDEN.iter().any(|w| low.contains(w)) {
                hits.push(format!("{}:{}: {}", f.display(), i + 1, line.trim()));
            }
        }
    }
    assert!(hits.is_empty(), "ArtCraft still shows in the app:\n{}", hits.join("\n"));
}

#[test]
fn brand_files_are_gone_and_the_new_mark_is_there() {
    assert!(!root().join("docs/brand").exists(), "docs/brand (ArtCraft trademarks) must not ship");
    let mark = std::fs::read_to_string(root().join("assets/brand/pdf_best-mark.svg")).unwrap();
    assert!(mark.contains("<svg") && mark.contains("Typage"));
}

#[test]
fn the_name_shown_is_typage() {
    let menus = std::fs::read_to_string(root().join("crates/ui-egui/src/menus.rs")).unwrap();
    assert!(menus.contains("pub(crate) const APP_NAME: &str = \"Typage\";"));
    // The French, English-keyed and German catalogs name Typage, never PdfCraft.
    for lang in ["fr", "de"] {
        let tsv = std::fs::read_to_string(root().join(format!("i18n/locales/{lang}/pdfcraft.tsv"))).unwrap();
        assert!(tsv.contains("Typage"), "{lang}");
        assert!(!tsv.contains("PdfCraft"), "{lang}");
    }
}

#[test]
fn updates_come_only_from_typage() {
    // PDFCraft's releases would replace Typage: the updater names Typage's repository and no other.
    use pdfcraft_ui_egui::updates::{RELEASES_PAGE, REPO};
    assert!(REPO.ends_with("/Typage"));
    assert_eq!(RELEASES_PAGE, format!("https://github.com/{REPO}/releases"));
    let updates = std::fs::read_to_string(root().join("crates/ui-egui/src/platform/updates.rs")).unwrap();
    assert!(!updates.contains("storytold"));
    // The installer and the updater agree on the names they share.
    let nsi = std::fs::read_to_string(root().join("packaging/windows/typage.nsi")).unwrap();
    for name in [pdfcraft_ui_egui::updates::SETUP, pdfcraft_ui_egui::updates::UNINSTALLER, "/MAJ", "/RELANCER"] {
        assert!(nsi.contains(name), "{name}");
    }
}

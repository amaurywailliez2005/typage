//! Typage's updates, with stand-ins for GitHub: what the check at start and Help ▸ Check for
//! updates show, and that the installer waits for the app to close without losing work.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use craft_update::{Asset, Release, parse_version};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_engine::{Edit, FieldValue};
use pdfcraft_ui_egui::PdfCraftApp;
use pdfcraft_ui_egui::updates::SETUP;

type Found = Result<Option<Release>, String>;

fn newer() -> Release {
    Release {
        tag: "v99.0.0".into(),
        version: parse_version("99.0.0"),
        notes: "Nouveaux guides".into(),
        html_url: "https://github.com/amaurywailliez2005/typage/releases/tag/v99.0.0".into(),
        assets: vec![Asset { name: SETUP.into(), ..Default::default() }],
        ..Default::default()
    }
}

/// An app whose release source answers `found`; `installed` as the installer leaves it.
fn app(found: Found, at_start: bool, installed: bool, asked: &Arc<AtomicUsize>) -> Harness<'static, PdfCraftApp> {
    let asked = asked.clone();
    Harness::builder().with_size(egui::vec2(1200.0, 800.0)).build_eframe(move |_cc| {
        let mut app = PdfCraftApp::new();
        app.set_option("language", "en").unwrap();
        app.set_startup_update_check(at_start);
        app.set_update_source(Arc::new(move || {
            asked.fetch_add(1, Ordering::SeqCst);
            found.clone()
        }));
        if installed {
            app.set_update_download(Arc::new(|_, _, percent| {
                percent(50);
                Ok(PathBuf::from("no-such-folder").join(SETUP))
            }));
        }
        app
    })
}

/// Runs frames until `done` (the answers come from threads).
fn until(h: &mut Harness<'static, PdfCraftApp>, done: impl Fn(&Harness<'static, PdfCraftApp>) -> bool) {
    for _ in 0..200 {
        h.run_steps(2);
        if done(h) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("it never happened");
}

#[test]
fn nothing_is_asked_at_start_when_the_preference_is_off() {
    let asked = Arc::default();
    let mut h = app(Ok(Some(newer())), false, true, &asked);
    h.state_mut().update_check_at_start = false;
    h.state_mut().set_startup_update_check(true);
    h.run_steps(6);
    std::thread::sleep(std::time::Duration::from_millis(100));
    h.run_steps(4);
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    assert!(h.query_by_label_contains("is available").is_none());
}

#[test]
fn the_check_at_start_is_silent_without_a_network() {
    let asked = Arc::default();
    let mut h = app(Err("no network".into()), true, true, &asked);
    until(&mut h, |_| asked.load(Ordering::SeqCst) == 1);
    std::thread::sleep(std::time::Duration::from_millis(50));
    h.run_steps(6);
    assert!(h.query_by_label_contains("no network").is_none());
    // Asked for, the same failure is said.
    h.state_mut().check_for_updates();
    until(&mut h, |h| h.query_by_label_contains("no network").is_some());
}

#[test]
fn the_help_menu_check_says_when_there_is_nothing_newer() {
    let mut h = app(Ok(None), false, true, &Arc::default());
    h.run_steps(2);
    h.state_mut().check_for_updates();
    until(&mut h, |h| h.query_by_label_contains("Typage is up to date").is_some());
}

#[test]
fn an_update_downloads_then_closes_the_app_to_install() {
    let mut h = app(Ok(Some(newer())), true, true, &Arc::default());
    until(&mut h, |h| h.query_by_label_contains("99.0.0 is available").is_some());
    assert!(h.query_by_label_contains("Nouveaux guides").is_some(), "the notes show");
    h.get_by_label("Update and restart").click();
    until(&mut h, |h| h.state().pending_update().is_some());
    h.run_steps(1);
    let (setup, restart) = h.state().pending_update().unwrap();
    assert!(setup.ends_with(SETUP));
    assert!(restart, "Typage opens again after the installation");
    assert!(h.query_by_label_contains("99.0.0 is available").is_none(), "the dialog made way for the close");
}

#[test]
fn unsaved_work_is_asked_about_before_an_update_and_cancel_keeps_typage_open() {
    let mut h = app(Ok(Some(newer())), true, true, &Arc::default());
    h.state_mut().open_bytes("form.pdf", None, include_bytes!("../data/form.pdf").to_vec()).unwrap();
    assert!(h.state_mut().apply_edit(Edit::SetFieldValue { name: "name".into(), value: FieldValue::Text("Changed".into()) }));
    until(&mut h, |h| h.query_by_label("Update and restart").is_some());
    h.get_by_label("Update and restart").click();
    until(&mut h, |h| h.state().pending_update().is_some() && h.query_by_label("Cancel").is_some());
    assert!(h.state().pending_update().unwrap().1);
    h.get_by_label("Cancel").click();
    h.run_steps(4);
    let (_, restart) = h.state().pending_update().expect("the update still waits");
    assert!(!restart, "a later ordinary close must not open Typage again");
}

#[test]
fn a_copy_without_the_installer_is_sent_to_the_download_page() {
    let mut h = app(Ok(Some(newer())), true, false, &Arc::default());
    until(&mut h, |h| h.query_by_label("Open the download page").is_some());
    assert!(h.query_by_label("Update and restart").is_none());
}

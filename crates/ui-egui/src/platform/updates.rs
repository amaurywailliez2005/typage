//! Typage's own updates: the check at start and Help ▸ Check for updates ask GitHub for the newest
//! release of Typage, the person chooses, and the installer of that release (`Typage-Setup.exe`)
//! is downloaded, compared with the SHA-256 GitHub publishes, and run once the app has closed.
//! PDFCraft's releases are never asked for: installing one would replace Typage.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    Arc,
    mpsc::{Receiver, TryRecvError, channel},
};

#[cfg(not(target_arch = "wasm32"))]
use craft_update::{Http, Release, Stop};

use crate::PdfCraftApp;
#[cfg(not(target_arch = "wasm32"))]
use crate::{
    theme::{self, Tokens},
    widgets,
};

/// The GitHub repository Typage is published from, with the capitals GitHub gives it: a release's
/// download links must match it letter for letter.
pub const REPO: &str = "amaurywailliez2005/typage";
/// Where every Typage release is listed.
pub const RELEASES_PAGE: &str = "https://github.com/amaurywailliez2005/typage/releases";
/// This system's file in every release (`.github/workflows/release.yml`): a release without it is
/// not offered. Only Windows installs it by itself; macOS and Linux open the download page.
pub const SETUP: &str = if cfg!(target_os = "macos") {
    "Typage-macOS.dmg"
} else if cfg!(windows) {
    "Typage-Setup.exe"
} else {
    "Typage-Linux.AppImage"
};
/// Written beside the program by the installer: only such a copy can update itself.
pub const UNINSTALLER: &str = "Desinstaller.exe";
/// Makes a copy count as another version, to try an update.
#[cfg(not(target_arch = "wasm32"))]
const PRETEND_VAR: &str = "TYPAGE_PRETEND_VERSION";

/// Asks for a newer release (blocking, on its own thread); tests stand in for the network.
#[cfg(not(target_arch = "wasm32"))]
pub type UpdateSource = Arc<dyn Fn() -> Result<Option<Release>, String> + Send + Sync>;
/// Downloads the installer of a release (blocking, on its own thread) and returns where it is.
#[cfg(not(target_arch = "wasm32"))]
pub type UpdateDownload = Arc<dyn Fn(&Release, &Stop, &mut dyn FnMut(u64)) -> Result<PathBuf, String> + Send + Sync>;

#[cfg(not(target_arch = "wasm32"))]
enum Download {
    Percent(u64),
    Done(Result<PathBuf, String>),
}

/// Where the update stands.
#[cfg(not(target_arch = "wasm32"))]
enum Step {
    Idle,
    /// `asked`: from the Help menu, so the answer shows whatever it is.
    Checking {
        answer: Receiver<Result<Option<Release>, String>>,
        asked: bool,
    },
    UpToDate,
    CheckFailed(String),
    Offered(Box<Release>),
    Downloading {
        release: Box<Release>,
        news: Receiver<Download>,
        stop: Arc<Stop>,
        percent: u64,
    },
    DownloadFailed(Box<Release>, String),
    /// The installer is on disk and runs when the app closes.
    Ready(PathBuf),
}

pub(crate) struct Updates {
    /// The Updates dialog is showing.
    pub(crate) open: bool,
    #[cfg(not(target_arch = "wasm32"))]
    step: Step,
    /// Ask for a newer release at start, unless Preferences says not to; the desktop app turns
    /// it on, so tests never reach the network.
    #[cfg(not(target_arch = "wasm32"))]
    startup_check: bool,
    /// Open Typage again after the installation: the app is closing for it.
    #[cfg(not(target_arch = "wasm32"))]
    restart: bool,
    /// This copy can replace itself (it was put there by the installer).
    #[cfg(not(target_arch = "wasm32"))]
    installed: bool,
    #[cfg(not(target_arch = "wasm32"))]
    source: UpdateSource,
    #[cfg(not(target_arch = "wasm32"))]
    download: UpdateDownload,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            open: false,
            #[cfg(not(target_arch = "wasm32"))]
            step: Step::Idle,
            #[cfg(not(target_arch = "wasm32"))]
            startup_check: false,
            #[cfg(not(target_arch = "wasm32"))]
            restart: false,
            #[cfg(not(target_arch = "wasm32"))]
            installed: cfg!(windows)
                && std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(UNINSTALLER).is_file())).unwrap_or(false),
            #[cfg(not(target_arch = "wasm32"))]
            source: Arc::new(newer_release),
            #[cfg(not(target_arch = "wasm32"))]
            download: Arc::new(download_setup),
        }
    }
}

/// The version this copy counts as.
#[cfg(not(target_arch = "wasm32"))]
fn running_version() -> String {
    std::env::var(PRETEND_VAR).ok().filter(|v| craft_update::parse_version(v).is_some()).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

/// The client says which program asks and its version, nothing about the person.
#[cfg(not(target_arch = "wasm32"))]
fn client() -> Result<Http, String> {
    Http::new(&format!("Typage/{}", env!("CARGO_PKG_VERSION")))
}

#[cfg(not(target_arch = "wasm32"))]
fn newer_release() -> Result<Option<Release>, String> {
    use craft_update::http::Fetched;
    match client()?.get_api(&format!("https://api.github.com/repos/{REPO}/releases?per_page=30"), None)? {
        Fetched::Body { text, .. } => {
            let latest = craft_update::parse_github_release_list(&text, REPO, false)?;
            Ok(latest.filter(|release| offers(release, &running_version())))
        }
        Fetched::RateLimited { .. } => Err("GitHub's request limit was reached".into()),
        Fetched::NotModified | Fetched::NotFound => Ok(None),
    }
}

/// Whether `release` is newer than `running` and has an installer.
#[cfg(not(target_arch = "wasm32"))]
fn offers(release: &Release, running: &str) -> bool {
    let newer = release.version.as_ref().zip(craft_update::parse_version(running).as_ref()).is_some_and(|(new, old)| craft_update::is_newer(new, old));
    newer && release.assets.iter().any(|a| a.name == SETUP)
}

/// Downloads the installer into the temporary folder. The link is this repository's own (the
/// release reader keeps no other) and a file that doesn't match GitHub's SHA-256 is refused.
#[cfg(not(target_arch = "wasm32"))]
fn download_setup(release: &Release, stop: &Stop, percent: &mut dyn FnMut(u64)) -> Result<PathBuf, String> {
    let asset = release.assets.iter().find(|a| a.name == SETUP).ok_or("the release has no installer")?;
    let sha256 = asset.sha256.as_deref().ok_or("the release publishes no checksum")?;
    let version = release.version.as_ref().ok_or("the release has no version")?;
    let file = std::env::temp_dir().join("Typage-mise-a-jour").join(format!("{version}")).join(SETUP);
    client()?.download(&asset.url, &file, asset.size, sha256, stop, &mut |transfer| {
        if let craft_update::http::Transfer::Bytes { done, total } = transfer {
            percent(done.saturating_mul(100).checked_div(total).unwrap_or(0).min(100));
        }
    })?;
    Ok(file)
}

impl Updates {
    /// The Updates dialog covers the pages; it is a dialog like the others (`open`).
    pub(crate) fn prompt_open(&self) -> bool {
        false
    }

    /// The installer to run now that the app closes, and whether it opens Typage again.
    #[cfg(not(target_arch = "wasm32"))]
    fn take_install(&mut self) -> Option<(PathBuf, bool)> {
        match std::mem::replace(&mut self.step, Step::Idle) {
            Step::Ready(setup) => Some((setup, self.restart)),
            Step::Downloading { stop, .. } => {
                stop.pause();
                None
            }
            _ => None,
        }
    }

    /// The app closes: start the installer, which waits for the program file to be free. Later
    /// calls do nothing.
    pub(crate) fn exiting(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some((setup, restart)) = self.take_install() {
            let mut command = std::process::Command::new(&setup);
            command.args(["/S", "/MAJ"]).env_remove(PRETEND_VAR);
            if restart {
                command.arg("/RELANCER");
            }
            if let Err(e) = command.spawn() {
                log::error!("the update's installer didn't start: {e}");
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn check(&mut self, ctx: &egui::Context, asked: bool) {
        // One at a time; an update already found or under way keeps its place.
        match &mut self.step {
            Step::Checking { asked: a, .. } => {
                *a |= asked;
                return;
            }
            Step::Offered(_) | Step::Downloading { .. } | Step::Ready(_) => return,
            Step::Idle | Step::UpToDate | Step::CheckFailed(_) | Step::DownloadFailed(..) => {}
        }
        let (tx, answer) = channel();
        let (source, ctx) = (self.source.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(source());
            ctx.request_repaint();
        });
        self.step = Step::Checking { answer, asked };
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start_download(&mut self, ctx: &egui::Context, release: Box<Release>) {
        let (tx, news) = channel();
        let stop = Arc::new(Stop::default());
        let (download, ctx, wanted, asked_to_stop) = (self.download.clone(), ctx.clone(), release.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut last = None;
            let done = download(&wanted, &asked_to_stop, &mut |percent| {
                if last != Some(percent) {
                    last = Some(percent);
                    let _ = tx.send(Download::Percent(percent));
                    ctx.request_repaint();
                }
            });
            let _ = tx.send(Download::Done(done));
            ctx.request_repaint();
        });
        self.step = Step::Downloading { release, news, stop, percent: 0 };
    }

    /// Takes the answers of the threads. True once the installer has just become ready.
    #[cfg(not(target_arch = "wasm32"))]
    fn receive(&mut self) -> bool {
        let next = match &mut self.step {
            Step::Checking { answer, asked } => {
                let asked = *asked;
                let answer = match answer.try_recv() {
                    Ok(answer) => answer,
                    Err(TryRecvError::Empty) => return false,
                    Err(TryRecvError::Disconnected) => Err("the check stopped unexpectedly".into()),
                };
                match answer {
                    Ok(Some(release)) => {
                        self.open = true;
                        Step::Offered(Box::new(release))
                    }
                    Ok(None) if asked => Step::UpToDate,
                    Err(e) if asked => Step::CheckFailed(e),
                    // The check at start says nothing when there is nothing to do: no network is
                    // an ordinary way to use Typage.
                    Ok(None) => Step::Idle,
                    Err(e) => {
                        log::info!("couldn't check for updates: {e}");
                        Step::Idle
                    }
                }
            }
            Step::Downloading { release, news, percent, .. } => {
                let done = loop {
                    match news.try_recv() {
                        Ok(Download::Percent(p)) => *percent = p,
                        Ok(Download::Done(done)) => break done,
                        Err(TryRecvError::Empty) => return false,
                        Err(TryRecvError::Disconnected) => break Err("the download stopped unexpectedly".into()),
                    }
                };
                match done {
                    Ok(setup) => Step::Ready(setup),
                    Err(e) => Step::DownloadFailed(release.clone(), e),
                }
            }
            _ => return false,
        };
        self.step = next;
        matches!(self.step, Step::Ready(_))
    }
}

impl PdfCraftApp {
    /// Whether the app asks for a newer release on its first frame (off until the desktop app turns it on).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_startup_update_check(&mut self, on: bool) {
        self.updates.startup_check = on;
    }

    /// Replaces the network with `source` (tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_update_source(&mut self, source: UpdateSource) {
        self.updates.source = source;
    }

    /// Counts as an installed copy that gets its installer from `download` (tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_update_download(&mut self, download: UpdateDownload) {
        self.updates.download = download;
        self.updates.installed = true;
    }

    /// The installer that runs when the app closes, and whether it opens Typage again (tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pending_update(&self) -> Option<(&std::path::Path, bool)> {
        match &self.updates.step {
            Step::Ready(setup) => Some((setup, self.updates.restart)),
            _ => None,
        }
    }

    /// Help ▸ Check for updates: ask for the latest release and show the outcome.
    pub fn check_for_updates(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(ctx) = self.ctx.clone() else { return };
            self.updates.open = true;
            self.updates.check(&ctx, true);
        }
        #[cfg(target_arch = "wasm32")]
        self.open_url(RELEASES_PAGE);
    }

    /// Starts the check at start and picks up the answers (each frame).
    pub(crate) fn poll_updates(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(ctx) = self.ctx.clone() else { return };
            // Settled on the first frame: a preference turned on later waits for the next start.
            if std::mem::take(&mut self.updates.startup_check) && self.update_check_at_start {
                self.updates.check(&ctx, false);
            }
            // The person canceled the question about unsaved work: Typage stays, and the update
            // installs when they close it themselves.
            if self.updates.restart && self.close_request.is_none() && !self.allow_quit {
                self.updates.restart = false;
            }
            if self.updates.receive() {
                self.restart_to_update(&ctx);
            }
        }
    }

    /// Closes the app so that the update installs, asking about unsaved work first.
    #[cfg(not(target_arch = "wasm32"))]
    fn restart_to_update(&mut self, ctx: &egui::Context) {
        self.updates.open = false;
        self.updates.restart = true;
        self.request_quit(ctx);
    }
}

#[cfg(not(target_arch = "wasm32"))]
enum Answer {
    Close,
    Check,
    Download(Box<Release>),
    Page(String),
    Cancel,
    Restart,
}

/// The Updates dialog.
pub(crate) fn dialog(app: &mut PdfCraftApp, ctx: &egui::Context) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        // The question about unsaved work comes first.
        if !app.updates.open || app.close_request.is_some() {
            return;
        }
        let t = Tokens::get(ctx);
        let mut answer = None;
        let updates = &app.updates;
        let modal = widgets::show_modal_sized(ctx, "updates", true, |ui| {
            ui.set_width(460.0);
            let title = match &updates.step {
                Step::Offered(r) | Step::Downloading { release: r, .. } | Step::DownloadFailed(r, _) => {
                    crate::i18n::fmt(tl!("Typage {version} is available"), &[("version", &r.version_label())])
                }
                Step::Ready(_) => tl!("The update is ready").to_owned(),
                _ => tl!("Updates").to_owned(),
            };
            ui.horizontal(|ui| {
                ui.add(crate::icons::image("cloud", 22.0, t.accent));
                ui.label(egui::RichText::new(title).font(theme::semibold(16.0)));
            });
            ui.add_space(6.0);
            let (main, other) = body(ui, updates, &t);
            ui.add_space(14.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((label, a)) = main
                    && widgets::pill_button(ui, label, true).clicked()
                {
                    answer = Some(a);
                }
                if let Some((label, a)) = other
                    && widgets::pill_button(ui, label, false).clicked()
                {
                    answer = Some(a);
                }
            });
        });
        if answer.is_none() && modal.should_close() {
            answer = Some(Answer::Close);
        }
        match answer {
            None => {}
            Some(Answer::Close) => {
                app.updates.open = false;
                // A finished answer is not shown twice; a download goes on.
                if matches!(app.updates.step, Step::UpToDate | Step::CheckFailed(_) | Step::DownloadFailed(..)) {
                    app.updates.step = Step::Idle;
                }
            }
            Some(Answer::Check) => app.updates.check(ctx, true),
            Some(Answer::Download(release)) => app.updates.start_download(ctx, release),
            Some(Answer::Page(url)) => {
                app.updates.open = false;
                app.open_url(&url);
            }
            Some(Answer::Cancel) => {
                if let Step::Downloading { release, stop, .. } = std::mem::replace(&mut app.updates.step, Step::Idle) {
                    stop.cancel();
                    app.updates.step = Step::Offered(release);
                }
                app.updates.open = false;
            }
            Some(Answer::Restart) => app.restart_to_update(ctx),
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (app, ctx);
}

/// The text of the dialog for where the update stands, and its main and other button.
#[cfg(not(target_arch = "wasm32"))]
type Buttons = (Option<(&'static str, Answer)>, Option<(&'static str, Answer)>);

#[cfg(not(target_arch = "wasm32"))]
fn body(ui: &mut egui::Ui, updates: &Updates, t: &Tokens) -> Buttons {
    let wrapped = |ui: &mut egui::Ui, text: &str| ui.add(egui::Label::new(text).wrap());
    match &updates.step {
        Step::Idle | Step::Checking { .. } => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tl!("Looking for a newer version…"));
            });
            (Some((tl!("Close"), Answer::Close)), None)
        }
        Step::UpToDate => {
            wrapped(ui, &crate::i18n::fmt(tl!("Typage is up to date (version {version})."), &[("version", &running_version())]));
            (Some((tl!("Close"), Answer::Close)), None)
        }
        Step::CheckFailed(e) => {
            wrapped(ui, &crate::i18n::fmt(tl!("Couldn't check for updates: {e}"), &[("e", e)]));
            (Some((tl!("Try again"), Answer::Check)), Some((tl!("Close"), Answer::Close)))
        }
        Step::Offered(release) => {
            wrapped(ui, &crate::i18n::fmt(tl!("You have version {version}."), &[("version", &running_version())]));
            let notes = release.notes.trim();
            if !notes.is_empty() {
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height((ui.ctx().content_rect().height() * 0.55).max(180.0)).show(ui, |ui| ui.add(egui::Label::new(notes).wrap()));
            }
            ui.add_space(8.0);
            let (note, main) = if updates.installed {
                (
                    tl!("Typage closes, updates itself and opens again. It asks about unsaved changes first."),
                    (tl!("Update and restart"), Answer::Download(release.clone())),
                )
            } else if cfg!(windows) {
                (
                    tl!("This copy of Typage was not set up by its installer: download the new version from its page."),
                    (tl!("Open the download page"), Answer::Page(release.html_url.clone())),
                )
            } else {
                (
                    tl!("Download the new version from its page, then put it in place of this one."),
                    (tl!("Open the download page"), Answer::Page(release.html_url.clone())),
                )
            };
            ui.add(egui::Label::new(egui::RichText::new(note).color(t.text_muted).small()).wrap());
            (Some(main), Some((tl!("Later"), Answer::Close)))
        }
        Step::Downloading { percent, .. } => {
            let text = crate::i18n::fmt(tl!("Downloading the update… {percent} %"), &[("percent", &percent.to_string())]);
            ui.label(text);
            ui.add_space(6.0);
            #[allow(clippy::cast_precision_loss)]
            ui.add(egui::ProgressBar::new(*percent as f32 / 100.0));
            (Some((tl!("Keep working"), Answer::Close)), Some((tl!("Cancel"), Answer::Cancel)))
        }
        Step::DownloadFailed(release, e) => {
            wrapped(ui, &crate::i18n::fmt(tl!("The update couldn't be downloaded: {e}"), &[("e", e)]));
            (Some((tl!("Try again"), Answer::Download(release.clone()))), Some((tl!("Close"), Answer::Close)))
        }
        Step::Ready(_) => {
            wrapped(ui, tl!("It installs when Typage closes."));
            (Some((tl!("Restart now"), Answer::Restart)), Some((tl!("Later"), Answer::Close)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, setup: &str) -> Release {
        Release {
            tag: tag.into(),
            version: craft_update::parse_version(tag),
            assets: vec![craft_update::Asset { name: setup.into(), ..Default::default() }],
            ..Default::default()
        }
    }

    #[test]
    fn only_a_newer_release_with_an_installer_is_offered() {
        assert!(offers(&release("v1.2.0", SETUP), "1.1.9"));
        assert!(!offers(&release("v1.2.0", SETUP), "1.2.0"));
        assert!(!offers(&release("v1.2.0", SETUP), "1.10.0"));
        assert!(!offers(&release("v1.2.0", "notes.txt"), "1.1.9"));
    }
}

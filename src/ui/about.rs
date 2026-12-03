//! The dialog about GameFocus: the emblem, the name and version with the update check, what GameFocus does, its
//! links, where its data lives and its license.

use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText, TextureHandle, Ui, Vec2};

use super::{GameFocusApp, dialog_close_button, dialog_frame};
use crate::APP_NAME;
use crate::engine::update::{Check, Outcome, REPOSITORY, UpdateError, VERSION};
use crate::i18n::{Text, fill};
use crate::system::shell;
use crate::ui::{art, theme};

/// Width of the About dialog, in points.
const ABOUT_WIDTH: f32 = 620.0;

/// Side of the emblem in the About dialog, in points.
const LOGO_SIZE: f32 = 72.0;

/// Side of the emblem as drawn into its texture, in pixels.
const LOGO_PIXELS: u32 = 192;

/// The project's site.
const SITE_URL: &str = "https://iringil.github.io/game-focus/";

/// The license's text.
const LICENSE_URL: &str = "https://polyformproject.org/licenses/noncommercial/1.0.0";

/// The state of the update check shown in About.
#[derive(Debug, Default)]
pub(super) enum UpdateState {
    /// Not asked yet.
    #[default]
    Idle,
    /// Asking GitHub.
    Checking(Check),
    /// What the last check found (asked here, or by the daily check).
    Done(Result<Outcome, UpdateError>),
}

impl UpdateState {
    /// Whether a newer version was found.
    pub(super) fn newer(&self) -> bool {
        matches!(self, Self::Done(Ok(Outcome::Newer { .. })))
    }
}

/// A link of the repository on GitHub: `path` after its address.
fn repository_url(path: &str) -> String {
    format!("https://github.com/{REPOSITORY}{path}")
}

/// `THIRD-PARTY.html`, the license notices of the components: next to the exe, or (debug builds) in the repository's
/// `build` folder; `None` when there is none.
fn third_party_notices() -> Option<PathBuf> {
    let beside_exe: Option<PathBuf> =
        std::env::current_exe().ok().and_then(|exe: PathBuf| Some(exe.parent()?.join("THIRD-PARTY.html")));
    let built: Option<PathBuf> = cfg!(debug_assertions)
        .then(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("build").join("THIRD-PARTY.html"));
    [beside_exe, built].into_iter().flatten().find(|path: &PathBuf| path.is_file())
}

/// The emblem of the About dialog, drawn into a texture.
pub(super) fn logo(ctx: &egui::Context) -> TextureHandle {
    let side: usize = LOGO_PIXELS as usize;
    let image: egui::ColorImage =
        egui::ColorImage::from_rgba_unmultiplied([side, side], &art::emblem(LOGO_PIXELS, art::BRAND));
    ctx.load_texture("about-logo", image, egui::TextureOptions::LINEAR)
}

impl GameFocusApp {
    /// The dialog about GameFocus, while open.
    pub(super) fn about_dialog(&mut self, ctx: &egui::Context) {
        if !self.about_open {
            return;
        }
        let width: f32 = ABOUT_WIDTH.min(ctx.content_rect().width() - 80.0);
        let mut close: bool = false;
        let response: egui::ModalResponse<()> = egui::Modal::new(egui::Id::unique("about"))
            .frame(dialog_frame(theme::palette(ctx)))
            .show(ctx, |ui: &mut Ui| {
                ui.set_width(width);
                ui.horizontal_top(|ui: &mut Ui| {
                    let logo: &TextureHandle = self.about_logo.get_or_insert_with(|| logo(ui.ctx()));
                    ui.add(egui::Image::from_texture((logo.id(), Vec2::splat(LOGO_SIZE))));
                    ui.add_space(12.0);
                    ui.vertical(|ui: &mut Ui| self.about_header(ui));
                });
                ui.add_space(16.0);
                self.about_details(ui);
                ui.add_space(14.0);
                close = dialog_close_button(ui, self.text(Text::Close));
            });
        if close || response.should_close() {
            self.about_open = false;
        }
    }

    /// The name, the version with the update check and its result, what GameFocus does, the site and the source.
    fn about_header(&mut self, ui: &mut Ui) {
        let palette: &theme::Palette = theme::palette(ui.ctx());
        let muted: egui::Color32 = palette.muted;
        ui.label(RichText::new(APP_NAME).font(theme::display(22.0)).color(palette.text));
        ui.horizontal(|ui: &mut Ui| {
            ui.label(RichText::new(fill(self.text(Text::Version), &[VERSION])).color(muted));
            let checking: bool = matches!(self.update, UpdateState::Checking(_));
            if ui.add_enabled(!checking, egui::Button::new(self.text(Text::CheckNow))).clicked() {
                self.update = UpdateState::Checking(Check::start());
            }
        });
        self.update_result(ui);
        ui.add_space(6.0);
        ui.add(egui::Label::new(self.text(Text::AboutSummary)).wrap());
        ui.add_space(4.0);
        ui.horizontal(|ui: &mut Ui| {
            ui.hyperlink_to(self.text(Text::Website), SITE_URL);
            ui.add_space(12.0);
            ui.hyperlink_to(self.text(Text::SourceCode), repository_url(""));
        });
    }

    /// The result of the update check under the version: a spinner while asking, then what it found.
    fn update_result(&mut self, ui: &mut Ui) {
        if let UpdateState::Checking(check) = &self.update
            && let Some(result) = check.result()
        {
            self.update = UpdateState::Done(result);
        }
        let palette: &theme::Palette = theme::palette(ui.ctx());
        let (muted, red, blue): (egui::Color32, egui::Color32, egui::Color32) =
            (palette.muted, palette.red, palette.blue);
        match &self.update {
            UpdateState::Idle => {}
            UpdateState::Checking(_) => {
                ui.horizontal(|ui: &mut Ui| {
                    ui.spinner();
                    ui.label(RichText::new(self.text(Text::Checking)).color(muted));
                });
                // The answer comes from another thread: look again soon.
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            }
            UpdateState::Done(Ok(Outcome::UpToDate)) => {
                ui.label(self.text(Text::UpToDate));
            }
            UpdateState::Done(Ok(Outcome::NoReleases)) => {
                ui.label(RichText::new(self.text(Text::NoReleases)).color(muted));
            }
            UpdateState::Done(Ok(Outcome::Newer { version, url })) => {
                let (version, url): (String, String) = (version.clone(), url.clone());
                ui.horizontal(|ui: &mut Ui| {
                    ui.label(RichText::new(fill(self.text(Text::NewerVersion), &[&version])).color(blue).strong());
                    ui.hyperlink_to(self.text(Text::Download), url);
                });
            }
            UpdateState::Done(Err(error)) => {
                let text: String = fill(self.text(Text::CheckFailed), &[&error.to_string()]);
                ui.add(egui::Label::new(RichText::new(text).color(red)).wrap());
            }
        }
    }

    /// The rows under the header: the data folder, the feedback links, the license.
    fn about_details(&mut self, ui: &mut Ui) {
        let muted: egui::Color32 = theme::palette(ui.ctx()).muted;
        let folder: Option<PathBuf> = self.log_path.as_deref().and_then(Path::parent).map(Path::to_path_buf);
        egui::Grid::new("about-details").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui: &mut Ui| {
            if let Some(folder) = folder {
                ui.label(RichText::new(self.text(Text::DataFolder)).color(muted));
                ui.horizontal(|ui: &mut Ui| {
                    ui.label(folder.display().to_string());
                    if ui.button(self.text(Text::Open)).clicked() {
                        shell::open(&folder);
                    }
                });
                ui.end_row();
            }
            ui.label(RichText::new(self.text(Text::Feedback)).color(muted));
            ui.horizontal(|ui: &mut Ui| {
                ui.hyperlink_to(self.text(Text::ReportProblem), repository_url("/issues/new/choose"));
                ui.add_space(12.0);
                ui.hyperlink_to(self.text(Text::ReportVulnerability), repository_url("/security/advisories/new"));
            });
            ui.end_row();
            ui.label(RichText::new(self.text(Text::License)).color(muted));
            ui.horizontal(|ui: &mut Ui| {
                ui.hyperlink_to("PolyForm Noncommercial 1.0.0", LICENSE_URL);
                if let Some(notices) = third_party_notices() {
                    ui.add_space(12.0);
                    if ui.link(self.text(Text::ThirdParty)).clicked() {
                        shell::open(&notices);
                    }
                }
            });
            ui.end_row();
        });
    }
}

/// Opens the links clicked this frame (`hyperlink_to`) through Windows Explorer, with the user's ordinary rights.
pub(super) fn open_links(ctx: &egui::Context) {
    let urls: Vec<String> = ctx.output_mut(|output: &mut egui::PlatformOutput| {
        let mut urls: Vec<String> = Vec::new();
        output.commands.retain(|command: &egui::OutputCommand| match command {
            egui::OutputCommand::OpenUrl(open) => {
                urls.push(open.url.clone());
                false
            }
            _ => true,
        });
        urls
    });
    for url in urls {
        shell::open_link(&url);
    }
}

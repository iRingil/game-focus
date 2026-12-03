//! The dialog adding a game: its exe (watched) and arguments, and, when it starts through a launcher, the launcher's
//! exe and arguments (what Play starts).

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, Layout, Margin, RichText, Ui, Vec2};

use super::{Browse, GameFocusApp, dialog_frame};
use crate::engine::apps::{App, NewApp};
use crate::i18n::Text;
use crate::system::autostart::same_file;
use crate::ui::glyphs::{self, Glyph, Tone};
use crate::ui::theme;

/// Width of the game dialog, in points.
const FORM_WIDTH: f32 = 620.0;

/// Width of the labels' column, in points (a longer label, as the launcher switch's, runs past it).
const LABEL_WIDTH: f32 = 110.0;

/// Height of a row, in points.
const ROW_HEIGHT: f32 = 40.0;

/// The game being described in the dialog.
#[derive(Debug, Default)]
pub(super) struct GameForm {
    /// The game's exe path, as typed or chosen.
    exe: String,
    /// The game's arguments.
    arguments: String,
    /// Whether the game starts through a launcher.
    by_launcher: bool,
    /// The launcher's exe path.
    launcher: String,
    /// The launcher's arguments.
    launcher_arguments: String,
    /// Whether Play starts the game (or its launcher) with administrator rights.
    elevated: bool,
}

impl GameForm {
    /// Puts `exe` in the field `target` chose it for.
    pub(super) fn set(&mut self, target: Browse, exe: &Path) {
        let path: String = exe.display().to_string();
        match target {
            Browse::Launcher => self.launcher = path,
            Browse::Game | Browse::Background => self.exe = path,
        }
    }

    /// Whether no game exe is chosen yet.
    pub(super) fn is_empty(&self) -> bool {
        self.exe.trim().is_empty()
    }

    /// What keeps the game from being added, if anything: a missing or wrong exe, or a game listed already.
    fn problem(&self, apps: &[App]) -> Option<Text> {
        let exe: PathBuf = path_of(&self.exe);
        let launcher: PathBuf = path_of(&self.launcher);
        if self.is_empty() {
            Some(Text::NoGameExe)
        } else if !is_exe(&exe) {
            Some(Text::GameNotFound)
        } else if self.by_launcher && self.launcher.trim().is_empty() {
            Some(Text::NoLauncherExe)
        } else if self.by_launcher && !is_exe(&launcher) {
            Some(Text::LauncherNotFound)
        } else if apps.iter().any(|app: &App| same_file(&app.exe_path, &exe)) {
            Some(Text::GameListed)
        } else {
            None
        }
    }

    /// The game to add.
    fn game(&self) -> NewApp {
        let launcher: PathBuf = path_of(&self.launcher);
        let by: Option<(&Path, &str)> =
            self.by_launcher.then_some((launcher.as_path(), self.launcher_arguments.as_str()));
        NewApp::game(&path_of(&self.exe), &self.arguments, by, self.elevated)
    }
}

/// The path typed in a field: without surrounding spaces and quotes (as copied from Explorer).
fn path_of(text: &str) -> PathBuf {
    PathBuf::from(text.trim().trim_matches('"'))
}

/// Whether `path` is an existing `.exe` file.
fn is_exe(path: &Path) -> bool {
    path.is_file() && path.extension().is_some_and(|extension: &std::ffi::OsStr| extension.eq_ignore_ascii_case("exe"))
}

impl GameFocusApp {
    /// The dialog adding a game, while open.
    pub(super) fn game_form_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.game_form.take() else { return };
        let problem: Option<Text> = form.problem(&self.apps);
        let width: f32 = FORM_WIDTH.min(ctx.content_rect().width() - 80.0);
        let (mut close, mut add): (bool, bool) = (false, false);
        let response: egui::ModalResponse<()> = egui::Modal::new(egui::Id::unique("game-form"))
            .frame(dialog_frame(theme::palette(ctx)))
            .show(ctx, |ui: &mut Ui| {
                ui.set_width(width);
                ui.label(RichText::new(self.text(Text::AddGame)).font(theme::strong(19.0)));
                ui.add_space(16.0);
                let browse: &str = self.text(Text::ChooseExe);
                if path_row(ui, self.text(Text::GameExe), self.text(Text::GameExeInfo), browse, &mut form.exe) {
                    self.browse_for = Some(Browse::Game);
                }
                let optional: &str = self.text(Text::Optional);
                let (label, info): (&str, &str) = (self.text(Text::Arguments), self.text(Text::GameArgumentsInfo));
                text_row(ui, label, info, optional, !form.by_launcher, &mut form.arguments);
                let by_launcher: &str = self.text(Text::ByLauncher);
                row(ui, by_launcher, self.text(Text::ByLauncherInfo), |ui: &mut Ui| {
                    glyphs::switch(ui, &mut form.by_launcher, by_launcher);
                });
                if form.by_launcher {
                    let (label, info): (&str, &str) = (self.text(Text::LauncherExe), self.text(Text::LauncherExeInfo));
                    if path_row(ui, label, info, browse, &mut form.launcher) {
                        self.browse_for = Some(Browse::Launcher);
                    }
                    let (label, info): (&str, &str) =
                        (self.text(Text::Arguments), self.text(Text::LauncherArgumentsInfo));
                    text_row(ui, label, info, optional, true, &mut form.launcher_arguments);
                }
                let as_admin: &str = self.text(Text::RunAsAdmin);
                row(ui, as_admin, self.text(Text::RunAsAdminInfo), |ui: &mut Ui| {
                    glyphs::switch(ui, &mut form.elevated, as_admin);
                });
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    ui.add_enabled_ui(problem.is_none(), |ui: &mut Ui| {
                        if glyphs::button(ui, Glyph::Plus, self.text(Text::Add), Tone::Blue).clicked() {
                            add = true;
                        }
                    });
                    if glyphs::button(ui, Glyph::Cross, self.text(Text::Cancel), Tone::Normal).clicked() {
                        close = true;
                    }
                    if let Some(problem) = problem {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui: &mut Ui| {
                            ui.label(RichText::new(self.text(problem)).color(theme::palette(ui.ctx()).amber));
                        });
                    }
                });
            });
        if add && problem.is_none() {
            self.add(&form.game());
            close = true;
        }
        // A file dialog is about to open for the form: it stays.
        if (close || response.should_close()) && self.browse_for.is_none() {
            return;
        }
        self.game_form = Some(form);
    }
}

/// A row of the dialog: `label` on the left, `control` on the right before the info mark showing `info`.
fn row(ui: &mut Ui, label: &str, info: &str, control: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), ROW_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui: &mut Ui| {
            let label_cell: Vec2 = Vec2::new(LABEL_WIDTH, ROW_HEIGHT);
            ui.allocate_ui_with_layout(label_cell, Layout::left_to_right(Align::Center), |ui: &mut Ui| {
                ui.set_min_width(LABEL_WIDTH);
                ui.label(RichText::new(label).color(theme::palette(ui.ctx()).text));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                glyphs::info(ui, info);
                ui.add_space(4.0);
                control(ui);
            });
        },
    );
}

/// A row with a path field and a Browse button (`browse`); returns whether the button was clicked.
fn path_row(ui: &mut Ui, label: &str, info: &str, browse: &str, path: &mut String) -> bool {
    let mut clicked: bool = false;
    row(ui, label, info, |ui: &mut Ui| {
        clicked = glyphs::button(ui, Glyph::Folder, browse, Tone::Normal).clicked();
        ui.add(egui::TextEdit::singleline(path).desired_width(ui.available_width()).margin(Margin::symmetric(8, 6)));
    });
    clicked
}

/// A row with a text field showing `hint` while empty, usable when `enabled`.
fn text_row(ui: &mut Ui, label: &str, info: &str, hint: &str, enabled: bool, text: &mut String) {
    row(ui, label, info, |ui: &mut Ui| {
        let field: egui::TextEdit<'_> = egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(ui.available_width())
            .margin(Margin::symmetric(8, 6));
        ui.add_enabled(enabled, field);
    });
}

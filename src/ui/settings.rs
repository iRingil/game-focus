//! The settings dialog: one setting per row, its control on the right, an info mark with a tooltip.

use std::time::Duration;

use eframe::egui::{self, Align, Layout, RichText, Stroke, Ui, Vec2};

use super::{GameFocusApp, dialog_buttons, dialog_frame};
use crate::engine::Command;
use crate::engine::store::{CloseAction, MAX_RESTORE_DELAY_SECONDS, StoredName};
use crate::i18n::{Language, Text};
use crate::system::sign_in::SignInTask;
use crate::ui::glyphs::{self, Glyph, Tone};
use crate::ui::theme;
use crate::ui::theme::ThemeChoice;

/// Width of the settings dialog, in points.
const SETTINGS_WIDTH: f32 = 520.0;

/// Width of the settings' controls (fields and drop-downs), in points.
const SETTING_CONTROL_WIDTH: f32 = 200.0;

impl GameFocusApp {
    /// The settings dialog, while open: one setting per row, its control on the right, an info mark at the end.
    pub(super) fn settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut close: bool = false;
        let mut about_clicked: bool = false;
        let width: f32 = SETTINGS_WIDTH.min(ctx.content_rect().width() - 80.0);
        let response: egui::ModalResponse<()> = egui::Modal::new(egui::Id::unique("settings"))
            .frame(dialog_frame(theme::palette(ctx)))
            .show(ctx, |ui: &mut Ui| {
                ui.set_width(width);
                ui.label(RichText::new(self.text(Text::Settings)).font(theme::strong(19.0)));
                ui.add_space(16.0);
                // 0. Theme.
                self.setting_row(ui, Text::Theme, Text::ThemeInfo, |app: &mut Self, ui: &mut Ui| {
                    let mut choice: ThemeChoice = app.settings.theme;
                    let label = |choice: ThemeChoice| -> &'static str {
                        match choice {
                            ThemeChoice::Auto => app.text(Text::ThemeAuto),
                            ThemeChoice::Dark => app.text(Text::ThemeDark),
                            ThemeChoice::Light => app.text(Text::ThemeLight),
                        }
                    };
                    egui::ComboBox::from_id_salt("theme")
                        .width(SETTING_CONTROL_WIDTH)
                        .selected_text(label(choice))
                        .show_ui(ui, |ui: &mut Ui| {
                            for &option in ThemeChoice::ALL {
                                ui.selectable_value(&mut choice, option, label(option));
                            }
                        });
                    if choice != app.settings.theme {
                        app.settings.theme = choice;
                        app.save_settings();
                        theme::set_choice(ui.ctx(), choice);
                    }
                });
                // 1. Restore delay.
                self.setting_row(ui, Text::RestoreDelay, Text::RestoreDelayInfo, |app: &mut Self, ui: &mut Ui| {
                    let mut seconds: u64 = app.settings.restore_delay.as_secs();
                    let suffix: String = format!(" {}", app.text(Text::Seconds));
                    let delay: egui::DragValue<'_> =
                        egui::DragValue::new(&mut seconds).range(0..=MAX_RESTORE_DELAY_SECONDS).suffix(suffix);
                    if ui.add_sized(Vec2::new(SETTING_CONTROL_WIDTH, 30.0), delay).changed() {
                        app.settings.restore_delay = Duration::from_secs(seconds);
                        app.save_settings();
                        app.engine.send(Command::RestoreDelay(app.settings.restore_delay));
                    }
                });
                // 2. Language.
                self.setting_row(ui, Text::Language, Text::LanguageInfo, |app: &mut Self, ui: &mut Ui| {
                    let mut language: Language = app.settings.language;
                    egui::ComboBox::from_id_salt("language")
                        .width(SETTING_CONTROL_WIDTH)
                        .selected_text(language.native_name())
                        .show_ui(ui, |ui: &mut Ui| {
                            for &option in Language::ALL {
                                ui.selectable_value(&mut language, option, option.native_name());
                            }
                        });
                    if language != app.settings.language {
                        app.set_language(language);
                    }
                });
                // 3. Start with Windows.
                self.setting_row(
                    ui,
                    Text::StartWithWindows,
                    Text::StartWithWindowsHint,
                    |app: &mut Self, ui: &mut Ui| {
                        let mut starts: bool = app.starts_with_windows;
                        if glyphs::switch(ui, &mut starts, app.text(Text::StartWithWindows)).changed() {
                            match SignInTask::set(starts) {
                                Ok(()) => app.starts_with_windows = starts,
                                Err(error) => app.problem(Text::ProblemStartWithWindows, vec![error.to_string()]),
                            }
                        }
                    },
                );
                // 4. What the close button does.
                self.setting_row(ui, Text::CloseButton, Text::CloseButtonInfo, |app: &mut Self, ui: &mut Ui| {
                    let mut action: CloseAction = app.settings.close_action;
                    let label = |action: CloseAction| -> &'static str {
                        match action {
                            CloseAction::HideToTray => app.text(Text::CloseHides),
                            CloseAction::Quit => app.text(Text::CloseQuits),
                        }
                    };
                    egui::ComboBox::from_id_salt("close-action")
                        .width(SETTING_CONTROL_WIDTH)
                        .selected_text(label(action))
                        .show_ui(ui, |ui: &mut Ui| {
                            for option in [CloseAction::HideToTray, CloseAction::Quit] {
                                ui.selectable_value(&mut action, option, label(option));
                            }
                        });
                    if action != app.settings.close_action {
                        app.settings.close_action = action;
                        app.save_settings();
                    }
                });
                // 5. The daily update check.
                self.setting_row(ui, Text::CheckUpdates, Text::CheckUpdatesInfo, |app: &mut Self, ui: &mut Ui| {
                    let mut on: bool = app.settings.check_updates;
                    if glyphs::switch(ui, &mut on, app.text(Text::CheckUpdates)).changed() {
                        app.settings.check_updates = on;
                        app.save_settings();
                        app.engine.send(Command::UpdateChecks(on));
                    }
                });
                ui.add_space(14.0);
                // About on the left (marked while a newer version is out), Close on the right.
                dialog_buttons(ui, |ui: &mut Ui| {
                    if glyphs::button(ui, Glyph::Cross, self.text(Text::Close), Tone::Normal).clicked() {
                        close = true;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui: &mut Ui| {
                        let about: egui::Response =
                            glyphs::button(ui, Glyph::Info, self.text(Text::About), Tone::Normal);
                        if self.update.newer() {
                            glyphs::mark(ui, about.rect);
                        }
                        if about.clicked() {
                            about_clicked = true;
                        }
                    });
                });
            });
        if about_clicked {
            self.about_open = true;
            close = true;
        }
        if close || response.should_close() {
            self.settings_open = false;
        }
    }

    /// One row of the settings: `label` on the left, the control `control` draws on the right, then the info mark
    /// showing `info`.
    fn setting_row(&mut self, ui: &mut Ui, label: Text, info: Text, control: impl FnOnce(&mut Self, &mut Ui)) {
        let size: Vec2 = Vec2::new(ui.available_width(), 40.0);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui: &mut Ui| {
            ui.label(RichText::new(self.text(label)).color(theme::palette(ui.ctx()).text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                glyphs::info(ui, self.text(info));
                ui.add_space(4.0);
                control(self, ui);
            });
        });
        let rule: f32 = ui.cursor().top();
        let left: f32 = ui.min_rect().left();
        let right: f32 = left + ui.available_width();
        ui.painter()
            .hline(left..=right, rule, Stroke::new(1.0, theme::palette(ui.ctx()).line.gamma_multiply(0.5)));
        ui.add_space(2.0);
    }
}

//! The settings dialog: tabs (General, Appearance, Advanced, About); on a settings tab one setting per row, its control on the
//! right, an info mark with a tooltip.

use std::time::Duration;

use eframe::egui::{self, Align, Layout, RichText, Stroke, Ui, Vec2};

use super::{GameFocusApp, dialog_close_button, dialog_frame};
use crate::engine::Command;
use crate::engine::store::{CloseAction, MAX_RESTORE_DELAY_SECONDS, StoredName};
use crate::i18n::{Language, Text};
use crate::system::sign_in::SignInTask;
use crate::ui::glyphs;
use crate::ui::theme;
use crate::ui::theme::ThemeChoice;

/// Width of the settings dialog, in points.
const SETTINGS_WIDTH: f32 = 620.0;

/// Width of the settings' controls (fields and drop-downs), in points.
const SETTING_CONTROL_WIDTH: f32 = 200.0;

/// Least width of a tab, in points.
const TAB_WIDTH: f32 = 110.0;

/// A tab of the settings dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(super) enum SettingsTab {
    /// Autostart, the close button, the update check.
    #[default]
    General,
    /// The language and the theme.
    Appearance,
    /// What GameFocus does around games: when the apps come back, freeing memory, pausing Windows Update.
    Advanced,
    /// About GameFocus.
    About,
}

impl SettingsTab {
    /// Every tab, in order.
    const ALL: &'static [Self] = &[Self::General, Self::Appearance, Self::Advanced, Self::About];
}

impl GameFocusApp {
    /// The settings dialog, while open: the title, the tabs, the chosen tab, the Close button.
    pub(super) fn settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut close: bool = false;
        let width: f32 = SETTINGS_WIDTH.min(ctx.content_rect().width() - 80.0);
        let response: egui::ModalResponse<()> = egui::Modal::new(egui::Id::unique("settings"))
            .frame(dialog_frame(theme::palette(ctx)))
            .show(ctx, |ui: &mut Ui| {
                ui.set_width(width);
                ui.label(RichText::new(self.text(Text::Settings)).font(theme::strong(19.0)));
                ui.add_space(12.0);
                self.settings_tabs(ui);
                ui.add_space(14.0);
                // The tabs differ in height: the dialog keeps the height of the tallest, so it doesn't jump.
                let height: f32 = self.tallest_tab(ui, width);
                ui.vertical(|ui: &mut Ui| {
                    ui.set_min_height(height);
                    self.tab(ui, self.settings_tab);
                });
                ui.add_space(14.0);
                close = dialog_close_button(ui, self.text(Text::Close));
            });
        if close || response.should_close() {
            self.settings_open = false;
        }
    }

    /// The content of `tab`.
    fn tab(&mut self, ui: &mut Ui, tab: SettingsTab) {
        match tab {
            SettingsTab::General => self.general_tab(ui),
            SettingsTab::Appearance => self.appearance_tab(ui),
            SettingsTab::Advanced => self.advanced_tab(ui),
            SettingsTab::About => self.about_tab(ui),
        }
    }

    /// The height of the tallest tab at `width`: measured once per language and width, by drawing every tab unseen.
    fn tallest_tab(&mut self, ui: &mut Ui, width: f32) -> f32 {
        let key: egui::Id = egui::Id::unique(("settings-tallest-tab", self.settings.language.key(), width.to_bits()));
        if let Some(height) = ui.data(|data: &egui::util::IdTypeMap| data.get_temp::<f32>(key)) {
            return height;
        }
        let area: egui::Rect = egui::Rect::from_min_size(ui.cursor().min, Vec2::new(width, f32::INFINITY));
        let mut tallest: f32 = 0.0;
        for &tab in SettingsTab::ALL {
            let mut probe: Ui =
                ui.new_child(egui::UiBuilder::new().id_salt(("measure", tab)).max_rect(area).invisible());
            probe.set_width(width);
            self.tab(&mut probe, tab);
            tallest = tallest.max(probe.min_rect().height());
        }
        ui.data_mut(|data: &mut egui::util::IdTypeMap| data.insert_temp(key, tallest));
        tallest
    }

    /// The row of tabs; About is marked while a newer version is out.
    fn settings_tabs(&mut self, ui: &mut Ui) {
        let mut tab: SettingsTab = self.settings_tab;
        let options: [(SettingsTab, &str); 4] = [
            (SettingsTab::General, self.text(Text::TabGeneral)),
            (SettingsTab::Appearance, self.text(Text::TabAppearance)),
            (SettingsTab::Advanced, self.text(Text::TabAdvanced)),
            (SettingsTab::About, self.text(Text::About)),
        ];
        let tabs: Vec<egui::Response> = glyphs::segmented(ui, &mut tab, &options, TAB_WIDTH);
        if self.update.newer()
            && let Some(about) = options
                .iter()
                .position(|(option, _)| *option == SettingsTab::About)
                .and_then(|index: usize| tabs.get(index))
        {
            glyphs::mark(ui, about.rect);
        }
        self.settings_tab = tab;
    }

    /// General: starting with Windows, the close button, the daily update check.
    fn general_tab(&mut self, ui: &mut Ui) {
        self.setting_row(ui, Text::StartWithWindows, Text::StartWithWindowsHint, |app: &mut Self, ui: &mut Ui| {
            let mut starts: bool = app.starts_with_windows;
            if glyphs::switch(ui, &mut starts, app.text(Text::StartWithWindows)).changed() {
                match SignInTask::set(starts) {
                    Ok(()) => app.starts_with_windows = starts,
                    Err(error) => app.problem(Text::ProblemStartWithWindows, vec![error.to_string()]),
                }
            }
        });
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
        self.setting_row(ui, Text::CheckUpdates, Text::CheckUpdatesInfo, |app: &mut Self, ui: &mut Ui| {
            let mut on: bool = app.settings.check_updates;
            if glyphs::switch(ui, &mut on, app.text(Text::CheckUpdates)).changed() {
                app.settings.check_updates = on;
                app.save_settings();
                app.engine.send(Command::UpdateChecks(on));
            }
        });
    }

    /// Appearance: the language and the theme.
    fn appearance_tab(&mut self, ui: &mut Ui) {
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
    }

    /// Advanced: the restore delay, freeing memory and pausing Windows Update for games.
    fn advanced_tab(&mut self, ui: &mut Ui) {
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
        self.setting_row(ui, Text::FreeMemory, Text::FreeMemoryInfo, |app: &mut Self, ui: &mut Ui| {
            let mut on: bool = app.settings.free_memory;
            if glyphs::switch(ui, &mut on, app.text(Text::FreeMemory)).changed() {
                app.settings.free_memory = on;
                app.save_settings();
                app.engine.send(Command::FreeMemory(on));
            }
        });
        self.setting_row(ui, Text::PauseUpdates, Text::PauseUpdatesInfo, |app: &mut Self, ui: &mut Ui| {
            let mut on: bool = app.settings.pause_updates;
            if glyphs::switch(ui, &mut on, app.text(Text::PauseUpdates)).changed() {
                app.settings.pause_updates = on;
                app.save_settings();
                app.engine.send(Command::PauseUpdates(on));
            }
        });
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

//! The top bar: the emblem and name, the Auto/Manual switch, Close all / Start all and Settings.

use eframe::egui::{self, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui, Vec2};

use super::GameFocusApp;
use crate::APP_NAME;
use crate::engine::Command;
use crate::engine::watcher::Mode;
use crate::i18n::Text;
use crate::ui::glyphs::{self, Glyph, Tone};
use crate::ui::theme;

/// Height of the top bar's content, in points: the tallest control.
const TOP_BAR_HEIGHT: f32 = 40.0;

/// Size of the brand emblem in the top bar, in points.
const EMBLEM_SIZE: f32 = 26.0;

impl GameFocusApp {
    /// The top bar: the brand, the mode switch; on the right the actions of Manual mode and the settings. Everything
    /// is centered on one line.
    pub(super) fn top_bar(&mut self, ui: &mut Ui) {
        let size: Vec2 = Vec2::new(ui.available_width(), TOP_BAR_HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui: &mut Ui| {
            ui.add(egui::Image::from_texture((self.emblem.id(), Vec2::splat(EMBLEM_SIZE))));
            ui.label(RichText::new(APP_NAME).font(theme::display(19.0)).color(theme::palette(ui.ctx()).text));
            ui.add_space(18.0);
            self.mode_switch(ui);
            ui.add_space(4.0);
            glyphs::info(ui, self.text(Text::ModesInfo));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                let settings: egui::Response = glyphs::button(ui, Glyph::Gear, self.text(Text::Settings), Tone::Normal);
                // Marked while a newer version is out.
                if self.update.newer() {
                    glyphs::mark(ui, settings.rect);
                }
                let settings: egui::Response = if self.update.newer() {
                    settings.on_hover_text(self.text(Text::UpdateAvailable))
                } else {
                    settings
                };
                if settings.clicked() {
                    self.settings_open = true;
                }
                if self.settings.mode == Mode::Manual {
                    ui.add_space(6.0);
                    let idle: bool = self.status.busy.is_none();
                    ui.add_enabled_ui(idle, |ui: &mut Ui| {
                        if glyphs::button(ui, Glyph::Play, self.text(Text::StartAll), Tone::Normal).clicked() {
                            self.engine.send(Command::StartAll);
                        }
                        if glyphs::button(ui, Glyph::Stop, self.text(Text::CloseAll), Tone::Blue).clicked() {
                            self.engine.send(Command::CloseAll);
                        }
                    });
                }
            });
        });
    }

    /// The segmented Auto / Manual switch.
    fn mode_switch(&mut self, ui: &mut Ui) {
        let mut mode: Mode = self.settings.mode;
        Frame::new()
            .fill(theme::palette(ui.ctx()).well)
            .stroke(Stroke::new(1.0, theme::palette(ui.ctx()).line))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::same(3))
            .show(ui, |ui: &mut Ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (option, label) in [(Mode::Auto, Text::ModeAuto), (Mode::Manual, Text::ModeManual)] {
                    let selected: bool = mode == option;
                    let text: RichText = if selected {
                        RichText::new(self.text(label)).font(theme::strong(14.5)).color(theme::palette(ui.ctx()).text)
                    } else {
                        RichText::new(self.text(label)).color(theme::palette(ui.ctx()).muted)
                    };
                    // The chosen segment stands up from the well: a raised plate with a rim.
                    let palette: &theme::Palette = theme::palette(ui.ctx());
                    let (fill, rim): (Color32, Stroke) = if selected {
                        (palette.raised, Stroke::new(1.0, palette.line))
                    } else {
                        (Color32::TRANSPARENT, Stroke::NONE)
                    };
                    let button: egui::Button<'_> = egui::Button::new(text)
                        .fill(fill)
                        .stroke(rim)
                        .corner_radius(CornerRadius::same(theme::RADIUS))
                        .min_size(Vec2::new(92.0, 28.0))
                        .selected(selected);
                    if ui.add(button).clicked() {
                        mode = option;
                    }
                }
            });
        self.set_mode(mode);
    }
}

//! The state: the glowing dot and status line, the memory bar with its legend, the problem banner.

use std::time::Instant;

use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2,
};

use super::GameFocusApp;
use crate::engine::watcher::Mode;
use crate::i18n::{Text, fill};
use crate::ui::glyphs::{self, Glyph, Tone};
use crate::ui::theme;

/// Height of the memory bar, in points.
const BAR_HEIGHT: f32 = 12.0;

/// Corner radius of the memory bar, in points.
const BAR_RADIUS: u8 = 6;

/// Blur of the neon glow of the memory bar and the state dot, in points.
const GLOW_BLUR: u8 = 16;

/// How a legend item shows its part of the memory bar.
#[derive(Debug, Clone, Copy)]
enum Swatch {
    /// A filled square, like a filled part.
    Fill(Color32),
    /// An outlined square, like the freed part and the free track.
    Outline(Color32),
}

impl GameFocusApp {
    /// The state: a glowing dot and the state line, what the mode does, the memory bar, a problem.
    pub(super) fn state(&mut self, ui: &mut Ui) {
        let color: Color32 = self.state_color(ui.ctx());
        ui.horizontal(|ui: &mut Ui| {
            let (dot, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            let painter: &egui::Painter = ui.painter();
            painter.add(
                theme::glow(theme::palette(ui.ctx()), color, GLOW_BLUR)
                    .as_shape(Rect::from_center_size(dot.center(), Vec2::splat(12.0)), 6),
            );
            painter.circle_filled(dot.center(), 6.0, color);
            ui.label(
                RichText::new(self.status_text(Instant::now()))
                    .font(theme::display(28.0))
                    .color(theme::palette(ui.ctx()).text),
            );
        });
        let hint: Text = match self.settings.mode {
            Mode::Auto => Text::ModeAutoHint,
            Mode::Manual => Text::ModeManualHint,
        };
        ui.label(RichText::new(self.text(hint)).color(theme::palette(ui.ctx()).muted));
        ui.add_space(18.0);
        self.memory_bar(ui);
        if let Some(problem) = self.problem.clone() {
            ui.add_space(12.0);
            Frame::new()
                .fill(theme::palette(ui.ctx()).red.gamma_multiply(0.12))
                .stroke(Stroke::new(1.0, theme::palette(ui.ctx()).red.gamma_multiply(0.6)))
                .corner_radius(CornerRadius::same(theme::RADIUS))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui: &mut Ui| {
                    ui.horizontal(|ui: &mut Ui| {
                        let text: String = fill(self.language().text(Text::Problem), &[&problem]);
                        ui.label(RichText::new(text).color(theme::palette(ui.ctx()).red));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                            if glyphs::button(ui, Glyph::Cross, self.text(Text::Dismiss), Tone::Normal).clicked() {
                                self.problem = None;
                            }
                        });
                    });
                });
        }
    }

    /// The memory bar and its legend: Windows and the other apps, the running background apps (blue, glowing), and
    /// while apps are closed what closing them freed (lime outline), then the free memory. Each part tells its name
    /// and size on hover, and the legend below names them all, as the parts may be too narrow for text.
    fn memory_bar(&self, ui: &mut Ui) {
        let palette: &theme::Palette = theme::palette(ui.ctx());
        let total: u64 = self.status.memory.total.max(1);
        let used: u64 = self.status.memory.used.min(total);
        let held: u64 = self.background_bytes().min(used);
        let other: u64 = used.saturating_sub(held);
        let freed: u64 = self.status.freed.min(total.saturating_sub(used));
        let free: u64 = total.saturating_sub(used);
        let width: f32 = ui.available_width();
        let (bar, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::new(width, BAR_HEIGHT), Sense::hover());
        let fraction = |bytes: u64| -> f32 { bar.width() * (bytes as f64 / total as f64) as f32 };
        let radius: CornerRadius = CornerRadius::same(BAR_RADIUS);
        // 1. The parts, left to right.
        let other_end: f32 = bar.min.x + fraction(other);
        let used_end: f32 = bar.min.x + fraction(used);
        let freed_end: f32 = (used_end + fraction(freed)).min(bar.max.x);
        let span =
            |from: f32, to: f32| -> Rect { Rect::from_min_max(egui::pos2(from, bar.min.y), egui::pos2(to, bar.max.y)) };
        let painter: &egui::Painter = ui.painter();
        painter.rect_filled(bar, radius, palette.track);
        painter.rect_filled(span(bar.min.x, used_end), radius, palette.memory);
        // A part narrower than its rounded ends would read as a dot.
        let wide_enough = |part: f32| -> bool { part >= f32::from(BAR_RADIUS) * 2.0 };
        if wide_enough(used_end - other_end) {
            let part: Rect = span(other_end, used_end);
            painter.add(theme::glow(palette, palette.blue, GLOW_BLUR).as_shape(part, radius));
            painter.rect_filled(part, radius, palette.blue);
        }
        if wide_enough(freed_end - used_end) {
            let part: Rect = span(used_end, freed_end);
            painter.add(theme::glow(palette, palette.lime, GLOW_BLUR).as_shape(part, radius));
            painter.rect_stroke(part.shrink(1.0), radius, Stroke::new(2.0, palette.lime), egui::StrokeKind::Inside);
        }
        // 2. Their names and sizes on hover.
        let parts: [(Rect, Text, u64); 4] = [
            (span(bar.min.x, other_end), Text::LegendOther, other),
            (span(other_end, used_end), Text::LegendBackground, held),
            (span(used_end, freed_end), Text::LegendFreed, freed),
            (span(freed_end, bar.max.x), Text::LegendFree, free.saturating_sub(freed)),
        ];
        for (index, (rect, name, bytes)) in parts.into_iter().enumerate() {
            if rect.width() > 0.0 && bytes > 0 {
                let id: egui::Id = ui.scope_id().with(("memory part", index));
                ui.interact(rect, id, Sense::hover()).on_hover_text(format!(
                    "{}: {}",
                    self.text(name),
                    self.size_text(bytes)
                ));
            }
        }
        // 3. The legend, and the total on the right.
        ui.add_space(10.0);
        ui.horizontal(|ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            self.legend_item(ui, Swatch::Fill(palette.memory), Text::LegendOther, other);
            if self.status.freed > 0 {
                self.legend_item(ui, Swatch::Outline(palette.lime), Text::LegendFreed, self.status.freed);
            } else {
                self.legend_item(ui, Swatch::Fill(palette.blue), Text::LegendBackground, held);
            }
            self.legend_item(ui, Swatch::Outline(palette.muted), Text::LegendFree, free);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                let in_use: String =
                    fill(self.text(Text::MemoryInUse), &[&self.size_text(used), &self.size_text(total)]);
                ui.label(RichText::new(in_use).font(theme::display(16.0)).color(palette.text));
            });
        });
    }

    /// One item of the memory legend: its swatch, its name and its size.
    fn legend_item(&self, ui: &mut Ui, swatch: Swatch, name: Text, bytes: u64) {
        let (rect, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
        let corner: CornerRadius = CornerRadius::same(3);
        match swatch {
            Swatch::Fill(color) => {
                ui.painter().rect_filled(rect, corner, color);
            }
            Swatch::Outline(color) => {
                ui.painter()
                    .rect_stroke(rect.shrink(0.75), corner, Stroke::new(1.5, color), egui::StrokeKind::Inside);
            }
        }
        let palette: &theme::Palette = theme::palette(ui.ctx());
        ui.label(RichText::new(self.text(name)).color(palette.muted));
        ui.label(RichText::new(self.size_text(bytes)).font(theme::display(15.0)).color(palette.text));
        ui.add_space(14.0);
    }
}

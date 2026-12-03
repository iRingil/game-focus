//! The two lists in sunken wells: rows with icon, name, memory or state, Play, rename and remove.

use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, TextureHandle, Ui, Vec2,
};

use super::{Browse, GameFocusApp, ICON_SIZE, dialog_buttons, dialog_frame};
use crate::engine::Command;
use crate::engine::apps::{App, AppId, AppKind};
use crate::engine::store::StoredName;
use crate::i18n::{Text, fill};
use crate::ui::glyphs::{self, Glyph, Tone};
use crate::ui::theme;

/// Height of the content of a list row, in points.
const ROW_CONTENT_HEIGHT: f32 = 30.0;

/// A row of a list or of the picker, as drawn: the row's rect is known only after it was laid out, so hovering shows
/// at the next frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum RowKey {
    /// A row of a list.
    App(AppId),
    /// A row of the picker, by its position in the candidates.
    Candidate(usize),
}

/// The frame of a row in `palette`: raised, lighter and rimmed while hovered.
pub(super) fn row_frame(palette: &theme::Palette, hovered: bool) -> Frame {
    let (fill, rim): (Color32, Color32) =
        if hovered { (palette.hover, palette.line) } else { (palette.raised, Color32::TRANSPARENT) };
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, rim))
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(12, 6))
}

/// A small action of a row (`glyph`: remove, rename) named `label`: shown while the row is hovered (`row_hovered`)
/// or the action has the keyboard focus, its place kept while hidden; usable while `enabled`. A `destructive` one
/// turns red under the pointer.
fn row_action(
    ui: &mut Ui,
    row_hovered: bool,
    enabled: bool,
    glyph: Glyph,
    destructive: bool,
    label: &str,
) -> egui::Response {
    let palette: &theme::Palette = theme::palette(ui.ctx());
    let sense: Sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(24.0), sense);
    if !enabled {
        return response;
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let focused: bool = response.has_focus();
    if row_hovered || focused {
        let accent: Color32 = if destructive { palette.red } else { palette.blue };
        let active: bool = response.hovered() || focused;
        if active {
            ui.painter().rect_filled(rect, CornerRadius::same(6), accent.gamma_multiply(0.15));
        }
        glyphs::paint(ui.painter(), rect.center(), glyph, if active { accent } else { palette.muted });
    }
    if focused {
        glyphs::focus_ring(ui, rect, 6);
    }
    response.on_hover_text(label).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// An app icon, or (when the exe has none) the first letter of the app's `name` in a square of the icon's size.
pub(super) fn icon_image(ui: &mut Ui, icon: Option<&TextureHandle>, name: &str) {
    match icon {
        Some(texture) => {
            ui.add(egui::Image::from_texture((texture.id(), Vec2::splat(ICON_SIZE))));
        }
        None => {
            let (rect, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(ICON_SIZE), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(5), theme::palette(ui.ctx()).memory);
            let letter: String =
                name.chars().next().map(|first: char| first.to_uppercase().collect()).unwrap_or_default();
            glyphs::centered_text(ui.painter(), rect, letter, theme::strong(12.0), theme::palette(ui.ctx()).text);
        }
    }
}

/// A small colored label with a tinted background.
fn chip(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.14))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(9, 2))
        .show(ui, |ui: &mut Ui| {
            ui.label(RichText::new(text).color(color).small());
        });
}

impl GameFocusApp {
    /// One list: a heading with the add buttons, and below it a sunken well that takes up the rest of the column and
    /// holds the rows (or, while there are none, what to do).
    pub(super) fn list(&mut self, ui: &mut Ui, kind: AppKind) {
        let (title, empty): (Text, Text) = match kind {
            AppKind::Background => (Text::BackgroundApps, Text::NoBackgroundApps),
            AppKind::Game => (Text::Games, Text::NoGames),
        };
        let rows: Vec<App> = self.apps.iter().filter(|app: &&App| app.kind == kind).cloned().collect();
        ui.horizontal(|ui: &mut Ui| {
            ui.label(RichText::new(self.text(title)).font(theme::strong(17.0)));
            if !rows.is_empty() {
                ui.label(
                    RichText::new(rows.len().to_string())
                        .font(theme::strong(15.0))
                        .color(theme::palette(ui.ctx()).muted),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                if glyphs::button(ui, Glyph::Folder, self.text(Text::ChooseExe), Tone::Normal).clicked() {
                    self.browse_for = Some(match kind {
                        AppKind::Background => Browse::Background,
                        AppKind::Game => Browse::Game,
                    });
                }
                // Games are described in the game dialog (exe, launcher): Browse only.
                if kind == AppKind::Background
                    && glyphs::button(ui, Glyph::Plus, self.text(Text::AddRunning), Tone::Normal).clicked()
                {
                    self.open_picker();
                }
            });
        });
        ui.add_space(8.0);
        let height: f32 = ui.available_height();
        Frame::new()
            .fill(theme::palette(ui.ctx()).well)
            .stroke(Stroke::new(1.0, theme::palette(ui.ctx()).line))
            .corner_radius(CornerRadius::same(theme::BIG_RADIUS))
            .inner_margin(Margin::same(8))
            .show(ui, |ui: &mut Ui| {
                ui.set_min_size(Vec2::new(ui.available_width(), (height - 18.0).max(0.0)));
                if rows.is_empty() {
                    ui.add_space(10.0);
                    // Wrapped at the well's width: a row (`horizontal`) would cut it off.
                    Frame::new().inner_margin(Margin::symmetric(8, 0)).show(ui, |ui: &mut Ui| {
                        let hint: RichText = RichText::new(self.text(empty)).color(theme::palette(ui.ctx()).muted);
                        ui.add(egui::Label::new(hint).wrap());
                    });
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt(kind.key())
                    .auto_shrink([false, false])
                    .show(ui, |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for app in &rows {
                            self.app_row(ui, app);
                        }
                    });
            });
    }

    /// One row of a list: icon, name, and on the right what it does now (memory, closed, not running) and its
    /// buttons; the remove cross shows on hover and keeps its place while hidden.
    fn app_row(&mut self, ui: &mut Ui, app: &App) {
        let key: RowKey = RowKey::App(app.id);
        let hovered: bool = self.hovered == Some(key);
        let icon: Option<TextureHandle> = self.icon(ui.ctx(), &app.exe_path);
        let response: egui::InnerResponse<()> = row_frame(theme::palette(ui.ctx()), hovered).show(ui, |ui: &mut Ui| {
            let size: Vec2 = Vec2::new(ui.available_width(), ROW_CONTENT_HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui: &mut Ui| {
                icon_image(ui, icon.as_ref(), &app.name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    // 1. Play, at the right edge, for a game that is not running.
                    let running: Option<u64> = self.status.memory_of(app.id);
                    if app.kind == AppKind::Game
                        && running.is_none()
                        && glyphs::button(ui, Glyph::Play, self.text(Text::Play), Tone::Blue).clicked()
                    {
                        self.engine.send(Command::Play(app.id));
                    }
                    // 2. What the app does now, at the right edge (or left of Play): the values of the rows line up.
                    if self.status.closed.contains(&app.id) {
                        chip(ui, self.text(Text::ClosedByUs), theme::palette(ui.ctx()).amber);
                    } else if let Some(bytes) = running {
                        let color: Color32 = theme::palette(ui.ctx()).text;
                        ui.label(RichText::new(self.size_text(bytes)).font(theme::display(15.5)).color(color));
                    } else if app.kind == AppKind::Background {
                        // A game that doesn't run shows Play instead: the name gets the room.
                        ui.label(RichText::new(self.text(Text::NotRunning)).color(theme::palette(ui.ctx()).muted));
                    }
                    // 3. Remove (after a question) and rename, shown on hover or keyboard focus, their places kept.
                    if row_action(ui, hovered, true, Glyph::Cross, true, self.text(Text::RemoveHint)).clicked() {
                        self.removing = Some(app.id);
                    }
                    let renaming: bool = self.renaming.as_ref().is_some_and(|(id, _)| *id == app.id);
                    let pencil: egui::Response =
                        row_action(ui, hovered, !renaming, Glyph::Pencil, false, self.text(Text::RenameHint));
                    if pencil.clicked() {
                        self.renaming = Some((app.id, app.name.clone()));
                    }
                    // 4. The name, or its edit field while renaming.
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui: &mut Ui| {
                        if renaming {
                            self.rename_field(ui, app.id);
                        } else {
                            ui.add(egui::Label::new(RichText::new(&app.name).font(theme::strong(14.5))).truncate())
                                .on_hover_text(app.exe_path.display().to_string());
                        }
                    });
                });
            });
        });
        self.track_hover(ui, key, response.response.rect);
    }

    /// The question before removing an app from its list, while asked: Remove removes it, Cancel or Esc keeps it.
    pub(super) fn remove_dialog(&mut self, ctx: &egui::Context) {
        let Some(id) = self.removing else { return };
        let Some(name) = self.apps.iter().find(|app: &&App| app.id == id).map(|app: &App| app.name.clone()) else {
            self.removing = None;
            return;
        };
        let (mut remove, mut cancel): (bool, bool) = (false, false);
        let response: egui::ModalResponse<()> = egui::Modal::new(egui::Id::unique("remove-app"))
            .frame(dialog_frame(theme::palette(ctx)))
            .show(ctx, |ui: &mut Ui| {
                ui.label(RichText::new(fill(self.text(Text::RemoveQuestion), &[&name])).font(theme::strong(17.0)));
                ui.add_space(16.0);
                dialog_buttons(ui, |ui: &mut Ui| {
                    if glyphs::button(ui, Glyph::Cross, self.text(Text::Remove), Tone::Blue).clicked() {
                        remove = true;
                    }
                    if glyphs::button(ui, Glyph::Cross, self.text(Text::Cancel), Tone::Normal).clicked() {
                        cancel = true;
                    }
                });
            });
        if remove {
            self.remove(id);
        }
        if remove || cancel || response.should_close() {
            self.removing = None;
        }
    }

    /// The edit field of the name of the app `id` being renamed: Enter (or clicking elsewhere) saves a non-empty name,
    /// Esc cancels.
    fn rename_field(&mut self, ui: &mut Ui, id: AppId) {
        let Some((_, text)) = &mut self.renaming else { return };
        let field: egui::Response =
            ui.add(egui::TextEdit::singleline(text).font(theme::strong(14.5)).desired_width(ui.available_width()));
        if !field.has_focus() && !field.lost_focus() {
            field.request_focus();
        }
        let canceled: bool = ui.input(|input: &egui::InputState| input.key_pressed(egui::Key::Escape));
        if canceled {
            self.renaming = None;
        } else if field.lost_focus() {
            let name: String = text.trim().to_owned();
            self.renaming = None;
            if !name.is_empty() {
                match self.store.rename_app(id, &name) {
                    Ok(()) => {
                        if let Some(app) = self.apps.iter_mut().find(|app: &&mut App| app.id == id) {
                            app.name = name;
                        }
                        self.engine.send(Command::Apps(self.apps.clone()));
                    }
                    Err(error) => self.problem(Text::ProblemListNotChanged, vec![error.to_string()]),
                }
            }
        }
    }

    /// Remembers whether the pointer is over the row `key` drawn in `rect`.
    pub(super) fn track_hover(&mut self, ui: &Ui, key: RowKey, rect: Rect) {
        if ui.rect_contains_pointer(rect) {
            if self.hovered != Some(key) {
                self.hovered = Some(key);
                ui.ctx().request_repaint();
            }
        } else if self.hovered == Some(key) {
            self.hovered = None;
            ui.ctx().request_repaint();
        }
    }
}

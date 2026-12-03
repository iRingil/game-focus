//! The picker of running background apps (heaviest first, with search) and the exe file dialog.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Align, Layout, Margin, Rect, RichText, Sense, TextureHandle, Ui, Vec2};

use super::game_form::GameForm;
use super::lists::{RowKey, icon_image, row_frame};
use super::{Browse, GameFocusApp, dialog_frame};
use crate::engine::apps::{App, AppKind, CaptureError, NewApp, display_name};
use crate::i18n::Text;
use crate::system::autostart::{AutostartEntry, same_file};
use crate::system::control::StartError;
use crate::system::process::ExeGroup;
use crate::ui::glyphs::{self, Glyph, Tone};
use crate::ui::theme;

/// Tallest the picker's list gets, in points.
const PICKER_MAX_LIST: f32 = 420.0;

/// Smallest height of the picker's list, in points.
const PICKER_MIN_LIST: f32 = 120.0;

/// Widest the picker gets, in points.
const PICKER_WIDTH: f32 = 600.0;

/// A running app offered in the picker.
#[derive(Debug, Clone)]
pub(super) struct Candidate {
    /// Its processes.
    group: ExeGroup,
    /// Its name.
    name: String,
    /// The memory it holds, in bytes.
    bytes: u64,
}

/// The picker of running apps, adding background apps.
#[derive(Debug)]
pub(super) struct Picker {
    /// The running apps not in any list yet, heaviest first.
    candidates: Vec<Candidate>,
    /// The search text.
    search: String,
    /// The autostart entries, read once when the picker opened.
    autostart: Vec<AutostartEntry>,
    /// Whether the search field got the focus already.
    focused: bool,
}

/// Whether `path` lies in the folder `folder` (ignoring case).
fn is_under(path: &Path, folder: Option<&Path>) -> bool {
    folder.is_some_and(|folder: &Path| {
        let folder: String = folder.to_string_lossy().to_lowercase();
        path.to_string_lossy().to_lowercase().starts_with(&format!("{}\\", folder.trim_end_matches('\\')))
    })
}

impl GameFocusApp {
    /// Opens the picker of running apps.
    pub(super) fn open_picker(&mut self) {
        let own_exe: Option<PathBuf> = std::env::current_exe().ok();
        let windows: Option<PathBuf> = std::env::var_os("SystemRoot").map(PathBuf::from);
        let groups: Vec<ExeGroup> = ExeGroup::running_in_own_session().unwrap_or_default();
        let mut candidates: Vec<Candidate> = groups
            .into_iter()
            .filter(|group: &ExeGroup| !is_under(&group.exe_path, windows.as_deref()))
            .filter(|group: &ExeGroup| own_exe.as_deref().is_none_or(|own: &Path| !same_file(own, &group.exe_path)))
            .filter(|group: &ExeGroup| !self.apps.iter().any(|app: &App| same_file(&app.exe_path, &group.exe_path)))
            .map(|group: ExeGroup| Candidate {
                name: display_name(&group.exe_path),
                bytes: group.private_bytes(),
                group,
            })
            .collect();
        candidates.sort_by_key(|candidate: &Candidate| std::cmp::Reverse(candidate.bytes));
        self.picker =
            Some(Picker { candidates, search: String::new(), autostart: AutostartEntry::list_all(), focused: false });
    }

    /// Chooses an exe file for `target`, in a dialog owned by the window `frame` (so it stays above it; the window
    /// waits while it is open): a background app is added at once; a game's exe or launcher goes into the game
    /// dialog, which a game's exe opens (and a cancelled first choice closes again).
    pub(super) fn browse(&mut self, target: Browse, frame: &eframe::Frame) {
        let picked: Option<PathBuf> = rfd::FileDialog::new().set_parent(frame).add_filter("exe", &["exe"]).pick_file();
        match target {
            Browse::Background => {
                let Some(exe) = picked else { return };
                if self.apps.iter().any(|app: &App| same_file(&app.exe_path, &exe)) {
                    return;
                }
                let new: NewApp = NewApp::from_file(AppKind::Background, &exe, &AutostartEntry::list_all());
                self.add(&new);
            }
            Browse::Game | Browse::Launcher => {
                let form: &mut GameForm = self.game_form.get_or_insert_with(GameForm::default);
                match picked {
                    Some(exe) => form.set(target, &exe),
                    None if form.is_empty() => self.game_form = None,
                    None => {}
                }
            }
        }
    }

    /// The picker of running apps, while open.
    pub(super) fn picker_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.picker.take() else { return };
        let screen: Rect = ctx.content_rect();
        let width: f32 = PICKER_WIDTH.min(screen.width() - 80.0).max(200.0);
        let list_height: f32 = (screen.height() - 260.0).clamp(PICKER_MIN_LIST, PICKER_MAX_LIST);
        let mut picked: Option<usize> = None;
        let mut close: bool = false;
        let response: egui::ModalResponse<()> = egui::Modal::new(egui::Id::unique("picker"))
            .frame(dialog_frame(theme::palette(ctx)))
            .show(ctx, |ui: &mut Ui| {
                ui.set_width(width);
                ui.label(RichText::new(self.text(Text::PickBackground)).font(theme::strong(19.0)));
                ui.label(RichText::new(self.text(Text::PickerHint)).color(theme::palette(ui.ctx()).muted));
                ui.add_space(10.0);
                let search: egui::Response = ui.add(
                    egui::TextEdit::singleline(&mut picker.search)
                        .hint_text(self.text(Text::Search))
                        .desired_width(f32::INFINITY)
                        .margin(Margin::symmetric(10, 7)),
                );
                if !std::mem::replace(&mut picker.focused, true) {
                    search.request_focus();
                }
                ui.add_space(10.0);
                let needle: String = picker.search.to_lowercase();
                let shown: Vec<usize> = picker
                    .candidates
                    .iter()
                    .enumerate()
                    .filter(|(_, candidate)| {
                        needle.is_empty()
                            || candidate.name.to_lowercase().contains(&needle)
                            || candidate.group.exe_path.to_string_lossy().to_lowercase().contains(&needle)
                    })
                    .map(|(index, _)| index)
                    .collect();
                egui::ScrollArea::vertical()
                    .min_scrolled_height(list_height)
                    .max_height(list_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        if shown.is_empty() {
                            ui.label(
                                RichText::new(self.text(Text::NothingFound)).color(theme::palette(ui.ctx()).muted),
                            );
                        }
                        for index in shown {
                            let Some(candidate) = picker.candidates.get(index).cloned() else { continue };
                            if self.candidate_row(ui, index, &candidate) {
                                picked = Some(index);
                            }
                        }
                    });
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    if glyphs::button(ui, Glyph::Cross, self.text(Text::Close), Tone::Normal).clicked() {
                        close = true;
                    }
                });
            });
        if response.should_close() {
            close = true;
        }
        if let Some(index) = picked
            && index < picker.candidates.len()
        {
            let candidate: Candidate = picker.candidates.remove(index);
            let added: Result<NewApp, CaptureError> =
                NewApp::from_running(AppKind::Background, &candidate.group, &picker.autostart);
            match added {
                Ok(app) => {
                    self.add(&app);
                    // Ready for the next one: the search starts over, with the focus in it.
                    picker.search.clear();
                    picker.focused = false;
                }
                Err(error) => {
                    let reason: String = match error {
                        CaptureError::Process(error) => error.reason(),
                        CaptureError::Launch(StartError::NoExePath) => self.text(Text::ExePathUnreadable).to_owned(),
                        CaptureError::Launch(error) => error.to_string(),
                    };
                    self.problem(Text::ProblemNotAdded, vec![candidate.name, reason]);
                }
            }
        }
        if !close {
            self.picker = Some(picker);
        }
    }

    /// One row of the picker: icon, name, path, memory; the whole row adds the app. Returns whether it was clicked.
    fn candidate_row(&mut self, ui: &mut Ui, index: usize, candidate: &Candidate) -> bool {
        let key: RowKey = RowKey::Candidate(index);
        let hovered: bool = self.hovered == Some(key);
        // The row's id, so its keyboard focus is known before it is drawn.
        let id: egui::Id = ui.scope_id().with(("candidate", index));
        let focused: bool = ui.memory(|memory: &egui::Memory| memory.has_focus(id));
        let icon: Option<TextureHandle> = self.icon(ui.ctx(), &candidate.group.exe_path);
        let response: egui::InnerResponse<()> = row_frame(theme::palette(ui.ctx()), hovered).show(ui, |ui: &mut Ui| {
            ui.horizontal(|ui: &mut Ui| {
                icon_image(ui, icon.as_ref(), &candidate.name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    // A plus at the right end while hovered or focused: the row adds the app.
                    let (slot, _): (Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                    if hovered || focused {
                        glyphs::paint(ui.painter(), slot.center(), Glyph::Plus, theme::palette(ui.ctx()).blue);
                    }
                    ui.label(RichText::new(self.size_text(candidate.bytes)).font(theme::display(15.5)));
                    ui.with_layout(Layout::top_down(Align::Min), |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(RichText::new(&candidate.name).font(theme::strong(14.5))).truncate());
                        let path: String = candidate.group.exe_path.display().to_string();
                        ui.add(
                            egui::Label::new(RichText::new(path).small().color(theme::palette(ui.ctx()).muted))
                                .truncate(),
                        );
                    });
                });
            });
        });
        let rect: Rect = response.response.rect;
        self.track_hover(ui, key, rect);
        let row: egui::Response = ui.interact(rect, id, Sense::click());
        let label: String = format!("{} {}", candidate.name, self.size_text(candidate.bytes));
        row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        if row.has_focus() {
            // Inside the row: the list clips what lies outside it.
            glyphs::focus_ring(ui, rect.shrink(2.0), theme::RADIUS.saturating_sub(2));
        }
        let clicked: bool = row.clicked();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        clicked
    }
}

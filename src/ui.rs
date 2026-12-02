//! The window: the state with the memory bar, the two lists, the settings dialog, and the picker of running apps.
//!
//! Closing the window hides it to the tray; the tray's Exit quits. The window's thread also keeps the tray icon up to
//! date, even while the window is hidden.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, TextureHandle, Ui, Vec2,
};

use crate::APP_NAME;
use crate::apps::{App, AppId, AppKind, CaptureError, NewApp, display_name};
use crate::autostart::{AutostartEntry, same_file};
use crate::engine::{Busy, Command, Engine, Status};
use crate::i18n::{Language, Text, fill};
use crate::icons::exe_icon;
use crate::process::ExeGroup;
use crate::sign_in::SignInTask;
use crate::store::{MAX_RESTORE_DELAY_SECONDS, Settings, Store};
use crate::theme;
use crate::tray::{Tray, TrayCommand, TrayLook};
use crate::watcher::Mode;

/// How often the window redraws while it counts down or works, even without input.
const REFRESH: Duration = Duration::from_secs(1);

/// How long after its first frame was drawn a window started to the tray hides itself (eframe shows it right after).
const HIDE_AFTER_FIRST_FRAME: Duration = Duration::from_millis(100);

/// How often the hiding thread looks whether the first frame was drawn.
const FIRST_FRAME_POLL: Duration = Duration::from_millis(20);

/// How long the hiding thread waits for the first frame at most.
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(10);

/// Size of app icons as read from the exe, in pixels (drawn smaller, sharp on high-DPI screens).
const ICON_PIXELS: u32 = 32;

/// Size of app icons in the lists, in points.
const ICON_SIZE: f32 = 20.0;

/// Height of a list row, in points.
const ROW_HEIGHT: f32 = 38.0;

/// Height of the memory bar, in points.
const BAR_HEIGHT: f32 = 10.0;

/// Corner radius of the memory bar, in points.
const BAR_RADIUS: u8 = 5;

/// Tallest the picker's list gets, in points.
const PICKER_MAX_LIST: f32 = 420.0;

/// Smallest height of the picker's list, in points.
const PICKER_MIN_LIST: f32 = 120.0;

/// Widest the picker gets, in points.
const PICKER_WIDTH: f32 = 600.0;

/// Bytes in a megabyte.
const MEGABYTE: u64 = 1024 * 1024;

/// Bytes in a gigabyte.
const GIGABYTE: u64 = 1024 * MEGABYTE;

/// A running app offered in the picker.
#[derive(Debug, Clone)]
struct Candidate {
    /// Its processes.
    group: ExeGroup,
    /// Its name.
    name: String,
    /// The memory it holds, in bytes.
    bytes: u64,
}

/// The picker of running apps, open for one list.
#[derive(Debug)]
struct Picker {
    /// The list the picked apps go into.
    kind: AppKind,
    /// The running apps not in any list yet, heaviest first.
    candidates: Vec<Candidate>,
    /// The search text.
    search: String,
    /// The autostart entries, read once when the picker opened.
    autostart: Vec<AutostartEntry>,
    /// Whether the search field got the focus already.
    focused: bool,
}

/// A row of a list or of the picker, as drawn: the row's rect is known only after it was laid out, so hovering shows
/// at the next frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RowKey {
    /// A row of a list.
    App(AppId),
    /// A row of the picker, by its position in the candidates.
    Candidate(usize),
}

/// The app behind the window.
pub(crate) struct GameFocusApp {
    /// The settings database.
    store: Store,
    /// The worker.
    engine: Engine,
    /// The tray icon, if it could be made.
    tray: Option<Tray>,
    /// The settings.
    settings: Settings,
    /// Both lists.
    apps: Vec<App>,
    /// The worker's latest status.
    status: Status,
    /// Whether GameFocus starts with Windows.
    starts_with_windows: bool,
    /// The picker, while open.
    picker: Option<Picker>,
    /// Whether the settings dialog is open.
    settings_open: bool,
    /// The last problem to show, if any.
    problem: Option<String>,
    /// Whether the tray's Exit was chosen: closing the window then quits.
    quitting: bool,
    /// Set once the first frame was drawn (a window started to the tray hides itself after it).
    drawn: Arc<AtomicBool>,
    /// App icons by exe path, loaded once (`None`: the exe has none).
    icons: HashMap<PathBuf, Option<TextureHandle>>,
    /// The row under the pointer at the last frame.
    hovered: Option<RowKey>,
}

/// What [`GameFocusApp::new`] needs.
pub(crate) struct AppParts {
    /// The settings database.
    pub(crate) store: Store,
    /// The worker, already running.
    pub(crate) engine: Engine,
    /// The tray icon, if it could be made.
    pub(crate) tray: Option<Tray>,
    /// The settings.
    pub(crate) settings: Settings,
    /// Both lists.
    pub(crate) apps: Vec<App>,
    /// Whether to start hidden to the tray.
    pub(crate) in_tray: bool,
}

impl GameFocusApp {
    /// The app from its `parts`; started to the tray, the window hides itself right after it first shows.
    pub(crate) fn new(ctx: &egui::Context, parts: AppParts) -> Self {
        theme::apply(ctx);
        let drawn: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
        // Without a tray icon nothing could bring a hidden window back: it stays shown then.
        if parts.in_tray && parts.tray.is_some() {
            hide_after_first_frame(ctx, Arc::clone(&drawn));
        }
        Self {
            store: parts.store,
            engine: parts.engine,
            tray: parts.tray,
            settings: parts.settings,
            apps: parts.apps,
            status: Status::default(),
            starts_with_windows: SignInTask::exists(),
            picker: None,
            settings_open: false,
            problem: None,
            quitting: false,
            drawn,
            icons: HashMap::new(),
            hovered: None,
        }
    }

    /// The interface language.
    fn language(&self) -> Language {
        self.settings.language
    }

    /// The text `text` in the interface language.
    fn text(&self, text: Text) -> &'static str {
        self.settings.language.text(text)
    }

    /// The name of the app `id`, or an empty string.
    fn name_of(&self, id: AppId) -> &str {
        self.apps.iter().find(|app: &&App| app.id == id).map_or("", |app: &App| app.name.as_str())
    }

    /// The color of the state: green while apps are closed, else blue in Auto mode and gray in Manual mode.
    fn state_color(&self) -> Color32 {
        match self.tray_look() {
            TrayLook::AppsClosed => theme::GREEN,
            TrayLook::Watching => theme::BLUE,
            TrayLook::Manual => theme::GRAY,
        }
    }

    /// The state line.
    fn status_text(&self, now: Instant) -> String {
        let closed: String = self.status.closed.len().to_string();
        match self.status.busy {
            Some(Busy::Closing) => return self.text(Text::StatusClosing).to_owned(),
            Some(Busy::Starting) => return self.text(Text::StatusStarting).to_owned(),
            None => {}
        }
        if let Some(game) = self.status.game {
            return fill(self.text(Text::StatusPlaying), &[self.name_of(game), &closed]);
        }
        if let Some(at) = self.status.restore_at {
            let seconds: u64 = at.saturating_duration_since(now).as_secs_f32().ceil() as u64;
            return fill(self.text(Text::StatusRestoring), &[&seconds.to_string()]);
        }
        if !self.status.closed.is_empty() {
            return fill(self.text(Text::StatusClosed), &[&closed]);
        }
        match self.settings.mode {
            Mode::Auto => self.text(Text::StatusWatching).to_owned(),
            Mode::Manual => self.text(Text::StatusManual).to_owned(),
        }
    }

    /// What the tray icon shows.
    fn tray_look(&self) -> TrayLook {
        if !self.status.closed.is_empty() {
            TrayLook::AppsClosed
        } else if self.settings.mode == Mode::Auto {
            TrayLook::Watching
        } else {
            TrayLook::Manual
        }
    }

    /// `bytes` as people read it: megabytes under a gigabyte, gigabytes with one decimal above (with the language's
    /// decimal mark).
    fn size_text(&self, bytes: u64) -> String {
        if bytes >= GIGABYTE {
            let number: String = format!("{:.1}", bytes as f64 / GIGABYTE as f64);
            format!("{} {}", number.replace('.', self.language().decimal_mark()), self.text(Text::Gigabytes))
        } else {
            format!("{} {}", bytes / MEGABYTE, self.text(Text::Megabytes))
        }
    }

    /// The memory the running background apps hold, in bytes.
    fn background_bytes(&self) -> u64 {
        self.apps
            .iter()
            .filter(|app: &&App| app.kind == AppKind::Background)
            .filter_map(|app: &App| self.status.memory_of(app.id))
            .fold(0, u64::saturating_add)
    }

    /// Saves the settings; a failure is shown.
    fn save_settings(&mut self) {
        if let Err(error) = self.store.save_settings(&self.settings) {
            self.problem = Some(error.to_string());
        }
    }

    /// Switches to `mode`.
    fn set_mode(&mut self, mode: Mode) {
        if self.settings.mode == mode {
            return;
        }
        self.settings.mode = mode;
        self.save_settings();
        self.engine.send(Command::Mode(mode));
        if let Some(tray) = &self.tray {
            tray.set_mode(mode);
        }
    }

    /// Switches to `language`.
    fn set_language(&mut self, language: Language) {
        self.settings.language = language;
        self.save_settings();
        self.engine.send(Command::Language(language));
        if let Some(tray) = &self.tray {
            tray.set_language(language);
        }
    }

    /// Adds `app` to its list.
    fn add(&mut self, app: &NewApp) {
        match self.store.add_app(app) {
            Ok(added) => {
                self.apps.push(added);
                self.engine.send(Command::Apps(self.apps.clone()));
            }
            Err(error) => self.problem = Some(error.to_string()),
        }
    }

    /// Removes the app `id` from its list.
    fn remove(&mut self, id: AppId) {
        match self.store.remove_app(id) {
            Ok(()) => {
                self.apps.retain(|app: &App| app.id != id);
                self.engine.send(Command::Apps(self.apps.clone()));
            }
            Err(error) => self.problem = Some(error.to_string()),
        }
    }

    /// Opens the picker of running apps for the list `kind`.
    fn open_picker(&mut self, kind: AppKind) {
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
        self.picker = Some(Picker {
            kind,
            candidates,
            search: String::new(),
            autostart: AutostartEntry::list_all(),
            focused: false,
        });
    }

    /// Adds a game chosen by its exe file.
    fn choose_game_file(&mut self) {
        let picked: Option<PathBuf> = rfd::FileDialog::new().add_filter("exe", &["exe"]).pick_file();
        if let Some(exe) = picked {
            if self.apps.iter().any(|app: &App| same_file(&app.exe_path, &exe)) {
                return;
            }
            let new: NewApp = NewApp::from_file(AppKind::Game, &exe, &AutostartEntry::list_all());
            self.add(&new);
        }
    }

    /// The icon of the exe `path`, loaded at the first use.
    fn icon(&mut self, ctx: &egui::Context, path: &Path) -> Option<TextureHandle> {
        self.icons
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                exe_icon(path, ICON_PIXELS).map(|rgba: Vec<u8>| {
                    let side: usize = ICON_PIXELS as usize;
                    let image: egui::ColorImage = egui::ColorImage::from_rgba_unmultiplied([side, side], &rgba);
                    ctx.load_texture(path.display().to_string(), image, egui::TextureOptions::LINEAR)
                })
            })
            .clone()
    }

    /// Handles the commands of the tray icon.
    fn handle_tray(&mut self, ctx: &egui::Context) {
        let commands: Vec<TrayCommand> = self
            .tray
            .as_ref()
            .map(|tray: &Tray| std::iter::from_fn(|| tray.poll()).collect())
            .unwrap_or_default();
        for command in commands {
            match command {
                TrayCommand::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    self.engine.send(Command::Refresh);
                }
                TrayCommand::Mode(mode) => self.set_mode(mode),
                TrayCommand::CloseAll => self.engine.send(Command::CloseAll),
                TrayCommand::StartAll => self.engine.send(Command::StartAll),
                TrayCommand::Exit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    /// The bar on top: the mode switch and the settings button.
    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui: &mut Ui| {
            let mut mode: Mode = self.settings.mode;
            Frame::new()
                .fill(theme::RAISED)
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(3))
                .show(ui, |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (option, label) in [(Mode::Auto, Text::ModeAuto), (Mode::Manual, Text::ModeManual)] {
                        let selected: bool = mode == option;
                        let text: RichText = if selected {
                            RichText::new(self.text(label)).font(theme::strong(14.5)).color(theme::TEXT)
                        } else {
                            RichText::new(self.text(label)).color(theme::MUTED)
                        };
                        let fill: Color32 = if selected { theme::HOVER } else { Color32::TRANSPARENT };
                        let button: egui::Button<'_> = egui::Button::new(text)
                            .fill(fill)
                            .corner_radius(CornerRadius::same(6))
                            .min_size(Vec2::new(84.0, 26.0));
                        if ui.add(button).clicked() {
                            mode = option;
                        }
                    }
                });
            self.set_mode(mode);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                if ui.button(self.text(Text::Settings)).clicked() {
                    self.settings_open = true;
                }
            });
        });
    }

    /// The state: a colored dot and line, what the mode does, the memory bar, the buttons of Manual mode, a problem.
    fn state(&mut self, ui: &mut Ui) {
        let color: Color32 = self.state_color();
        ui.horizontal(|ui: &mut Ui| {
            let (dot, _): (egui::Rect, egui::Response) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 6.0, color);
            ui.label(RichText::new(self.status_text(Instant::now())).font(theme::display(26.0)).color(theme::TEXT));
        });
        let hint: Text = match self.settings.mode {
            Mode::Auto => Text::ModeAutoHint,
            Mode::Manual => Text::ModeManualHint,
        };
        ui.label(RichText::new(self.text(hint)).color(theme::MUTED));
        ui.add_space(14.0);
        self.memory_bar(ui, color);
        if self.settings.mode == Mode::Manual {
            ui.add_space(12.0);
            ui.horizontal(|ui: &mut Ui| {
                let idle: bool = self.status.busy.is_none();
                let close: egui::Button<'_> =
                    egui::Button::new(RichText::new(self.text(Text::CloseAll)).color(theme::BACKGROUND).strong())
                        .fill(theme::GREEN);
                if ui.add_enabled(idle, close).clicked() {
                    self.engine.send(Command::CloseAll);
                }
                if ui.add_enabled(idle, egui::Button::new(self.text(Text::StartAll))).clicked() {
                    self.engine.send(Command::StartAll);
                }
            });
        }
        if let Some(problem) = self.problem.clone() {
            ui.add_space(10.0);
            Frame::new()
                .fill(theme::RED.gamma_multiply(0.15))
                .stroke(Stroke::new(1.0, theme::RED.gamma_multiply(0.5)))
                .corner_radius(CornerRadius::same(theme::RADIUS))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui: &mut Ui| {
                    ui.horizontal(|ui: &mut Ui| {
                        let text: String = fill(self.language().text(Text::Problem), &[&problem]);
                        ui.label(RichText::new(text).color(theme::RED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                            if ui.small_button(self.text(Text::Dismiss)).clicked() {
                                self.problem = None;
                            }
                        });
                    });
                });
        }
    }

    /// The memory bar: the RAM in use, the part of it held by the running background apps in the state color.
    fn memory_bar(&self, ui: &mut Ui, color: Color32) {
        let total: u64 = self.status.memory.total.max(1);
        let used: u64 = self.status.memory.used.min(total);
        let held: u64 = self.background_bytes().min(used);
        let width: f32 = ui.available_width();
        let (bar, _): (egui::Rect, egui::Response) =
            ui.allocate_exact_size(Vec2::new(width, BAR_HEIGHT), Sense::hover());
        let painter: &egui::Painter = ui.painter();
        let radius: CornerRadius = CornerRadius::same(BAR_RADIUS);
        painter.rect_filled(bar, radius, theme::RAISED);
        let used_width: f32 = bar.width() * (used as f64 / total as f64) as f32;
        let held_width: f32 = bar.width() * (held as f64 / total as f64) as f32;
        let used_rect: egui::Rect = egui::Rect::from_min_size(bar.min, Vec2::new(used_width, bar.height()));
        painter.rect_filled(used_rect, radius, theme::MEMORY);
        // Narrower than its rounded ends, the part would read as a dot.
        if held_width >= f32::from(BAR_RADIUS) * 2.0 {
            let held_rect: egui::Rect = egui::Rect::from_min_max(
                egui::pos2(used_rect.max.x - held_width, bar.min.y),
                egui::pos2(used_rect.max.x, bar.max.y),
            );
            painter.rect_filled(held_rect, radius, color);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui: &mut Ui| {
            let in_use: String = fill(self.text(Text::MemoryInUse), &[&self.size_text(used), &self.size_text(total)]);
            ui.label(RichText::new(in_use).font(theme::display(15.0)).color(theme::TEXT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                // While apps are closed: what closing them freed; else what the running ones hold.
                let note: Option<String> = if self.status.freed > 0 {
                    Some(fill(self.text(Text::Freed), &[&self.size_text(self.status.freed)]))
                } else if held > 0 {
                    Some(fill(self.text(Text::HeldByApps), &[&self.size_text(held)]))
                } else {
                    None
                };
                if let Some(note) = note {
                    ui.label(RichText::new(note).font(theme::display(15.0)).color(color));
                }
            });
        });
    }

    /// One list: its heading with the add buttons, its rows, or what to do while it is empty.
    fn list(&mut self, ui: &mut Ui, kind: AppKind) {
        let (title, empty): (Text, Text) = match kind {
            AppKind::Background => (Text::BackgroundApps, Text::NoBackgroundApps),
            AppKind::Game => (Text::Games, Text::NoGames),
        };
        let rows: Vec<App> = self.apps.iter().filter(|app: &&App| app.kind == kind).cloned().collect();
        ui.horizontal(|ui: &mut Ui| {
            ui.label(RichText::new(self.text(title)).font(theme::strong(17.0)));
            if !rows.is_empty() {
                ui.label(RichText::new(rows.len().to_string()).color(theme::MUTED));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                if kind == AppKind::Game && ui.button(self.text(Text::ChooseExe)).clicked() {
                    self.choose_game_file();
                }
                if ui.button(self.text(Text::AddRunning)).clicked() {
                    self.open_picker(kind);
                }
            });
        });
        ui.add_space(6.0);
        if rows.is_empty() {
            ui.label(RichText::new(self.text(empty)).color(theme::MUTED));
            return;
        }
        egui::ScrollArea::vertical().id_salt(kind.key()).auto_shrink([false, true]).show(ui, |ui: &mut Ui| {
            for app in &rows {
                self.app_row(ui, app);
            }
        });
    }

    /// One row of a list: icon, name, and on the right what it does now (memory, closed, not running) and its
    /// buttons; the remove button shows on hover.
    fn app_row(&mut self, ui: &mut Ui, app: &App) {
        let key: RowKey = RowKey::App(app.id);
        let hovered: bool = self.hovered == Some(key);
        let icon: Option<TextureHandle> = self.icon(ui.ctx(), &app.exe_path);
        let response: egui::InnerResponse<()> = row_frame(hovered).show(ui, |ui: &mut Ui| {
            let size: Vec2 = Vec2::new(ui.available_width(), ROW_HEIGHT - 12.0);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui: &mut Ui| {
                icon_image(ui, icon.as_ref(), &app.name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    // The remove button keeps its place while hidden, so the row neither grows nor shifts on hover.
                    let cross: egui::Button<'_> =
                        egui::Button::new(RichText::new("×").size(15.0).color(theme::MUTED)).frame(false);
                    let remove: egui::Response = ui
                        .scope(|ui: &mut Ui| {
                            ui.spacing_mut().button_padding = Vec2::new(4.0, 0.0);
                            ui.add_visible(hovered, cross)
                        })
                        .inner
                        .on_hover_text(self.text(Text::RemoveHint));
                    if remove.clicked() {
                        self.remove(app.id);
                    }
                    if app.kind == AppKind::Game && self.status.memory_of(app.id).is_none() {
                        let play: egui::Button<'_> =
                            egui::Button::new(RichText::new(self.text(Text::Play)).color(theme::BACKGROUND).strong())
                                .fill(theme::BLUE);
                        if ui.add(play).clicked() {
                            self.engine.send(Command::Play(app.id));
                        }
                    }
                    if self.status.closed.contains(&app.id) {
                        chip(ui, self.text(Text::ClosedByUs), theme::AMBER);
                    } else if let Some(bytes) = self.status.memory_of(app.id) {
                        let color: Color32 = if app.kind == AppKind::Game { theme::GREEN } else { theme::TEXT };
                        ui.label(RichText::new(self.size_text(bytes)).font(theme::display(15.0)).color(color));
                    } else {
                        ui.label(RichText::new(self.text(Text::NotRunning)).color(theme::MUTED));
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui: &mut Ui| {
                        ui.add(egui::Label::new(RichText::new(&app.name).font(theme::strong(14.5))).truncate())
                            .on_hover_text(app.exe_path.display().to_string());
                    });
                });
            });
        });
        self.track_hover(ui, key, response.response.rect);
        ui.add_space(4.0);
    }

    /// Remembers whether the pointer is over the row `key` drawn in `rect`.
    fn track_hover(&mut self, ui: &Ui, key: RowKey, rect: egui::Rect) {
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

    /// The settings dialog, while open.
    fn settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut close: bool = false;
        let response: egui::ModalResponse<()> =
            egui::Modal::new(egui::Id::unique("settings")).frame(dialog_frame()).show(ctx, |ui: &mut Ui| {
                ui.set_width(420.0_f32.min(ctx.content_rect().width() - 80.0));
                ui.label(RichText::new(self.text(Text::Settings)).font(theme::strong(18.0)));
                ui.add_space(12.0);
                ui.label(self.text(Text::RestoreDelay));
                let mut seconds: u64 = self.settings.restore_delay.as_secs();
                let suffix: String = format!(" {}", self.text(Text::Seconds));
                let delay: egui::DragValue<'_> =
                    egui::DragValue::new(&mut seconds).range(0..=MAX_RESTORE_DELAY_SECONDS).suffix(suffix);
                if ui.add(delay).changed() {
                    self.settings.restore_delay = Duration::from_secs(seconds);
                    self.save_settings();
                    self.engine.send(Command::RestoreDelay(self.settings.restore_delay));
                }
                ui.add_space(12.0);
                ui.label(self.text(Text::Language));
                let mut language: Language = self.settings.language;
                egui::ComboBox::from_id_salt("language").selected_text(language.native_name()).show_ui(
                    ui,
                    |ui: &mut Ui| {
                        for option in Language::ALL {
                            ui.selectable_value(&mut language, option, option.native_name());
                        }
                    },
                );
                if language != self.settings.language {
                    self.set_language(language);
                }
                ui.add_space(12.0);
                let mut starts: bool = self.starts_with_windows;
                if ui.checkbox(&mut starts, self.text(Text::StartWithWindows)).changed() {
                    match SignInTask::set(starts) {
                        Ok(()) => self.starts_with_windows = starts,
                        Err(error) => self.problem = Some(error.to_string()),
                    }
                }
                ui.label(RichText::new(self.text(Text::StartWithWindowsHint)).small().color(theme::MUTED));
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    if ui.button(self.text(Text::Close)).clicked() {
                        close = true;
                    }
                });
            });
        if close || response.should_close() {
            self.settings_open = false;
        }
    }

    /// The picker of running apps, while open.
    fn picker_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.picker.take() else { return };
        let title: Text = match picker.kind {
            AppKind::Background => Text::PickBackground,
            AppKind::Game => Text::PickGame,
        };
        let screen: egui::Rect = ctx.content_rect();
        let width: f32 = PICKER_WIDTH.min(screen.width() - 80.0).max(200.0);
        let list_height: f32 = (screen.height() - 260.0).clamp(PICKER_MIN_LIST, PICKER_MAX_LIST);
        let mut picked: Option<usize> = None;
        let mut close: bool = false;
        let response: egui::ModalResponse<()> =
            egui::Modal::new(egui::Id::unique("picker")).frame(dialog_frame()).show(ctx, |ui: &mut Ui| {
                ui.set_width(width);
                ui.label(RichText::new(self.text(title)).font(theme::strong(18.0)));
                ui.label(RichText::new(self.text(Text::PickerHint)).color(theme::MUTED));
                ui.add_space(8.0);
                let search: egui::Response = ui.add(
                    egui::TextEdit::singleline(&mut picker.search)
                        .hint_text(self.text(Text::Search))
                        .desired_width(f32::INFINITY),
                );
                if !std::mem::replace(&mut picker.focused, true) {
                    search.request_focus();
                }
                ui.add_space(8.0);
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
                        if shown.is_empty() {
                            ui.label(RichText::new(self.text(Text::NothingFound)).color(theme::MUTED));
                        }
                        for index in shown {
                            let Some(candidate) = picker.candidates.get(index).cloned() else { continue };
                            if self.candidate_row(ui, index, &candidate) {
                                picked = Some(index);
                            }
                        }
                    });
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    if ui.button(self.text(Text::Close)).clicked() {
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
                NewApp::from_running(picker.kind, &candidate.group, &picker.autostart);
            // One game is picked at a time; background apps are picked one after another.
            if picker.kind == AppKind::Game {
                close = true;
            }
            match added {
                Ok(app) => {
                    self.add(&app);
                    // Ready for the next one: the search starts over, with the focus in it.
                    picker.search.clear();
                    picker.focused = false;
                }
                Err(error) => self.problem = Some(format!("{}: {error}", candidate.name)),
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
        let icon: Option<TextureHandle> = self.icon(ui.ctx(), &candidate.group.exe_path);
        let response: egui::InnerResponse<()> = row_frame(hovered).show(ui, |ui: &mut Ui| {
            ui.horizontal(|ui: &mut Ui| {
                icon_image(ui, icon.as_ref(), &candidate.name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui: &mut Ui| {
                    ui.label(RichText::new(self.size_text(candidate.bytes)).font(theme::display(15.0)));
                    ui.with_layout(Layout::top_down(Align::Min), |ui: &mut Ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(egui::Label::new(RichText::new(&candidate.name).font(theme::strong(14.5))).truncate());
                        let path: String = candidate.group.exe_path.display().to_string();
                        ui.add(egui::Label::new(RichText::new(path).small().color(theme::MUTED)).truncate());
                    });
                });
            });
        });
        let rect: egui::Rect = response.response.rect;
        self.track_hover(ui, key, rect);
        ui.add_space(4.0);
        let clicked: bool = ui.interact(rect, ui.scope_id().with(("candidate", index)), Sense::click()).clicked();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        clicked
    }
}

/// The frame of the dialogs.
fn dialog_frame() -> Frame {
    Frame::new()
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::LINE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(24))
}

/// The frame of a row: raised, lighter while hovered.
fn row_frame(hovered: bool) -> Frame {
    Frame::new()
        .fill(if hovered { theme::HOVER } else { theme::RAISED })
        .corner_radius(CornerRadius::same(theme::RADIUS))
        .inner_margin(Margin::symmetric(12, 6))
}

/// An app icon, or (when the exe has none) the first letter of the app's `name` in a square of the icon's size.
fn icon_image(ui: &mut Ui, icon: Option<&TextureHandle>, name: &str) {
    match icon {
        Some(texture) => {
            ui.add(egui::Image::from_texture((texture.id(), Vec2::splat(ICON_SIZE))));
        }
        None => {
            let (rect, _): (egui::Rect, egui::Response) =
                ui.allocate_exact_size(Vec2::splat(ICON_SIZE), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(5), theme::MEMORY);
            let letter: String =
                name.chars().next().map(|first: char| first.to_uppercase().collect()).unwrap_or_default();
            ui.painter()
                .text(rect.center(), egui::Align2::CENTER_CENTER, letter, theme::strong(12.0), theme::TEXT);
        }
    }
}

/// A small colored label with a tinted background.
fn chip(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.16))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui: &mut Ui| {
            ui.label(RichText::new(text).color(color).small());
        });
}

/// Hides the window once eframe has shown it: eframe makes it visible after painting the first frame, whatever it was
/// told during that frame, and draws no further frame by itself; a command from another thread with a repaint gets
/// through, as the tray's and a second start's do.
fn hide_after_first_frame(ctx: &egui::Context, drawn: Arc<AtomicBool>) {
    let ctx: egui::Context = ctx.clone();
    let spawned: std::io::Result<std::thread::JoinHandle<()>> =
        std::thread::Builder::new().name(String::from("hide-at-start")).spawn(move || {
            let started: Instant = Instant::now();
            while !drawn.load(Ordering::Acquire) && started.elapsed() < FIRST_FRAME_TIMEOUT {
                std::thread::sleep(FIRST_FRAME_POLL);
            }
            std::thread::sleep(HIDE_AFTER_FIRST_FRAME);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            ctx.request_repaint();
        });
    if let Err(error) = spawned {
        log::warn!("cannot hide the window at start: {error}");
    }
}

/// Whether `path` lies in the folder `folder` (ignoring case).
fn is_under(path: &Path, folder: Option<&Path>) -> bool {
    folder.is_some_and(|folder: &Path| {
        let folder: String = folder.to_string_lossy().to_lowercase();
        path.to_string_lossy().to_lowercase().starts_with(&format!("{}\\", folder.trim_end_matches('\\')))
    })
}

impl eframe::App for GameFocusApp {
    /// Takes the worker's status and the tray's commands, and keeps the tray icon current; runs even while the window
    /// is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(status) = self.engine.latest_status() {
            self.status = status;
        }
        self.handle_tray(ctx);
        let look: TrayLook = self.tray_look();
        let tooltip: String = format!("{APP_NAME}: {}", self.status_text(Instant::now()));
        if let Some(tray) = &mut self.tray {
            tray.show(look, &tooltip);
        }
        // The close button hides the window to the tray, unless the tray's Exit asked to quit or there is no tray.
        let closing: bool = ctx.input(|input: &egui::InputState| input.viewport().close_requested());
        if closing && !self.quitting && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        if self.status.restore_at.is_some() || self.status.busy.is_some() {
            ctx.request_repaint_after(REFRESH);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.drawn.store(true, Ordering::Release);
        let bar: Frame = Frame::new().fill(theme::SURFACE).inner_margin(Margin::symmetric(20, 10));
        egui::Panel::top("bar")
            .frame(bar)
            .show_separator_line(false)
            .show(ui, |ui: &mut Ui| self.top_bar(ui));
        let state: Frame =
            Frame::new().fill(theme::SURFACE).inner_margin(Margin { left: 20, right: 20, top: 8, bottom: 20 });
        egui::Panel::top("state")
            .frame(state)
            .show_separator_line(false)
            .show(ui, |ui: &mut Ui| self.state(ui));
        let lists: Frame = Frame::new().fill(theme::BACKGROUND).inner_margin(Margin::same(20));
        egui::CentralPanel::default_margins().frame(lists).show(ui, |ui: &mut Ui| {
            ui.columns(2, |columns: &mut [Ui]| {
                if let [left, right] = columns {
                    // Left-aligned, not justified: columns stretch wrapped text to their width otherwise.
                    let layout: Layout = Layout::top_down(Align::Min);
                    // A gutter between the two lists.
                    let gutter: i8 = 14;
                    let (left_margin, right_margin): (Margin, Margin) =
                        (Margin { right: gutter, ..Margin::ZERO }, Margin { left: gutter, ..Margin::ZERO });
                    left.with_layout(layout, |ui: &mut Ui| {
                        Frame::new()
                            .inner_margin(left_margin)
                            .show(ui, |ui: &mut Ui| self.list(ui, AppKind::Background));
                    });
                    right.with_layout(layout, |ui: &mut Ui| {
                        Frame::new().inner_margin(right_margin).show(ui, |ui: &mut Ui| self.list(ui, AppKind::Game));
                    });
                }
            });
        });
        let ctx: egui::Context = ui.ctx().clone();
        self.picker_dialog(&ctx);
        self.settings_dialog(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.stop();
    }
}

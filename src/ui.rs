//! The window: the mode, the two lists, the settings, and the picker of running apps.
//!
//! Closing the window hides it to the tray; the tray's Exit quits. The window's thread also keeps the tray icon up to
//! date, even while the window is hidden.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, RichText, Ui};

use crate::APP_NAME;
use crate::apps::{App, AppId, AppKind, NewApp, display_name};
use crate::autostart::{AutostartEntry, same_file};
use crate::engine::{Busy, Command, Engine, Status};
use crate::i18n::{Language, Text, fill};
use crate::process::ExeGroup;
use crate::sign_in::SignInTask;
use crate::store::{MAX_RESTORE_DELAY_SECONDS, Settings, Store};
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

/// Color of the "running" mark.
const RUNNING_COLOR: Color32 = Color32::from_rgb(0x3F, 0xC2, 0x5A);

/// Color of the "closed" mark.
const CLOSED_COLOR: Color32 = Color32::from_rgb(0xE0, 0xA0, 0x40);

/// A running app offered in the picker.
#[derive(Debug, Clone)]
struct Candidate {
    /// Its processes.
    group: ExeGroup,
    /// Its name.
    name: String,
}

/// The picker of running apps, open for one list.
#[derive(Debug)]
struct Picker {
    /// The list the picked apps go into.
    kind: AppKind,
    /// The running apps not in any list yet.
    candidates: Vec<Candidate>,
    /// The search text.
    search: String,
    /// The autostart entries, read once when the picker opened.
    autostart: Vec<AutostartEntry>,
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
    /// The last problem to show, if any.
    problem: Option<String>,
    /// Whether the tray's Exit was chosen: closing the window then quits.
    quitting: bool,
    /// Set once the first frame was drawn (a window started to the tray hides itself after it).
    drawn: Arc<AtomicBool>,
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
        // Without a tray icon nothing could bring a hidden window back: it stays shown then.
        let drawn: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
        if parts.in_tray && parts.tray.is_some() {
            hide_after_first_frame(ctx, Arc::clone(&drawn));
        }
        Self {
            store: parts.store,
            engine: parts.engine,
            // Without a tray icon nothing could bring a hidden window back: it starts shown then.
            tray: parts.tray,
            settings: parts.settings,
            apps: parts.apps,
            status: Status::default(),
            starts_with_windows: SignInTask::exists(),
            picker: None,
            problem: None,
            quitting: false,
            drawn,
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

    /// The status line.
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
            .map(|group: ExeGroup| Candidate { name: display_name(&group.exe_path), group })
            .collect();
        candidates.sort_by_key(|candidate: &Candidate| candidate.name.to_lowercase());
        self.picker = Some(Picker { kind, candidates, search: String::new(), autostart: AutostartEntry::list_all() });
    }

    /// Adds a game chosen by its exe file.
    fn choose_game_file(&mut self) {
        let picked: Option<PathBuf> = rfd::FileDialog::new().add_filter("exe", &["exe"]).pick_file();
        if let Some(exe) = picked {
            let new: NewApp = NewApp::from_file(AppKind::Game, &exe, &AutostartEntry::list_all());
            self.add(&new);
        }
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

    /// The top: mode, its hint, the buttons of Manual mode, the status.
    fn mode_bar(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui: &mut Ui| {
            ui.label(RichText::new(self.text(Text::Mode)).strong());
            let mut mode: Mode = self.settings.mode;
            ui.selectable_value(&mut mode, Mode::Auto, self.text(Text::ModeAuto));
            ui.selectable_value(&mut mode, Mode::Manual, self.text(Text::ModeManual));
            self.set_mode(mode);
            if self.settings.mode == Mode::Manual {
                ui.separator();
                let idle: bool = self.status.busy.is_none();
                if ui.add_enabled(idle, egui::Button::new(self.text(Text::CloseAll))).clicked() {
                    self.engine.send(Command::CloseAll);
                }
                if ui.add_enabled(idle, egui::Button::new(self.text(Text::StartAll))).clicked() {
                    self.engine.send(Command::StartAll);
                }
            }
        });
        let hint: Text = match self.settings.mode {
            Mode::Auto => Text::ModeAutoHint,
            Mode::Manual => Text::ModeManualHint,
        };
        ui.label(RichText::new(self.text(hint)).weak());
        ui.add_space(4.0);
        ui.label(RichText::new(self.status_text(Instant::now())).heading());
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, fill(self.language().text(Text::Problem), &[problem]));
        }
        ui.add_space(8.0);
    }

    /// One list: its rows and its add buttons.
    fn list(&mut self, ui: &mut Ui, kind: AppKind) {
        let (title, empty): (Text, Text) = match kind {
            AppKind::Background => (Text::BackgroundApps, Text::NoBackgroundApps),
            AppKind::Game => (Text::Games, Text::NoGames),
        };
        ui.horizontal(|ui: &mut Ui| {
            ui.label(RichText::new(self.text(title)).strong().size(16.0));
            if ui.button(self.text(Text::AddRunning)).clicked() {
                self.open_picker(kind);
            }
            if kind == AppKind::Game && ui.button(self.text(Text::ChooseExe)).clicked() {
                self.choose_game_file();
            }
        });
        ui.add_space(4.0);
        let rows: Vec<App> = self.apps.iter().filter(|app: &&App| app.kind == kind).cloned().collect();
        if rows.is_empty() {
            ui.label(RichText::new(self.text(empty)).weak());
            return;
        }
        let mut removed: Option<AppId> = None;
        egui::ScrollArea::vertical().id_salt(kind.key()).auto_shrink([false, true]).show(ui, |ui: &mut Ui| {
            for app in &rows {
                ui.horizontal(|ui: &mut Ui| {
                    if kind == AppKind::Game && ui.button(self.text(Text::Play)).clicked() {
                        self.engine.send(Command::Play(app.id));
                    }
                    ui.label(&app.name).on_hover_text(app.exe_path.display().to_string());
                    if self.status.closed.contains(&app.id) {
                        ui.colored_label(CLOSED_COLOR, self.text(Text::ClosedByUs));
                    } else if self.status.running.contains(&app.id) {
                        ui.colored_label(RUNNING_COLOR, self.text(Text::Running));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui: &mut Ui| {
                        if ui.small_button(self.text(Text::Remove)).clicked() {
                            removed = Some(app.id);
                        }
                    });
                });
            }
        });
        if let Some(id) = removed {
            self.remove(id);
        }
    }

    /// The settings: restore delay, language, start with Windows.
    fn settings_panel(&mut self, ui: &mut Ui) {
        ui.add_space(6.0);
        ui.label(RichText::new(self.text(Text::Settings)).strong());
        ui.horizontal(|ui: &mut Ui| {
            ui.label(self.text(Text::RestoreDelay));
            let mut seconds: u64 = self.settings.restore_delay.as_secs();
            let changed: bool =
                ui.add(egui::DragValue::new(&mut seconds).range(0..=MAX_RESTORE_DELAY_SECONDS)).changed();
            if changed {
                self.settings.restore_delay = Duration::from_secs(seconds);
                self.save_settings();
                self.engine.send(Command::RestoreDelay(self.settings.restore_delay));
            }
        });
        ui.horizontal(|ui: &mut Ui| {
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
        });
        let mut starts: bool = self.starts_with_windows;
        if ui.checkbox(&mut starts, self.text(Text::StartWithWindows)).changed() {
            match SignInTask::set(starts) {
                Ok(()) => self.starts_with_windows = starts,
                Err(error) => self.problem = Some(error.to_string()),
            }
        }
        ui.add_space(6.0);
    }

    /// The picker of running apps, while open.
    fn picker_dialog(&mut self, ctx: &egui::Context) {
        let Some(picker) = &mut self.picker else { return };
        let language: Language = self.settings.language;
        let title: Text = match picker.kind {
            AppKind::Background => Text::PickBackground,
            AppKind::Game => Text::PickGame,
        };
        let mut picked: Option<usize> = None;
        let mut close: bool = false;
        let response: egui::ModalResponse<()> =
            egui::Modal::new(egui::Id::unique("picker")).show(ctx, |ui: &mut Ui| {
                ui.set_width(560.0);
                ui.heading(language.text(title));
                ui.add(egui::TextEdit::singleline(&mut picker.search).hint_text(language.text(Text::Search)));
                ui.add_space(4.0);
                let search: String = picker.search.to_lowercase();
                let shown: Vec<usize> = picker
                    .candidates
                    .iter()
                    .enumerate()
                    .filter(|(_, candidate)| {
                        search.is_empty()
                            || candidate.name.to_lowercase().contains(&search)
                            || candidate.group.exe_path.to_string_lossy().to_lowercase().contains(&search)
                    })
                    .map(|(index, _)| index)
                    .collect();
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui: &mut Ui| {
                    if shown.is_empty() {
                        ui.label(RichText::new(language.text(Text::NothingFound)).weak());
                    }
                    for index in shown {
                        let Some(candidate) = picker.candidates.get(index) else { continue };
                        ui.horizontal(|ui: &mut Ui| {
                            if ui.button(language.text(Text::Add)).clicked() {
                                picked = Some(index);
                            }
                            ui.label(&candidate.name);
                            ui.label(RichText::new(candidate.group.exe_path.display().to_string()).weak().small());
                        });
                    }
                });
                ui.add_space(6.0);
                if ui.button(language.text(Text::Close)).clicked() {
                    close = true;
                }
            });
        if response.should_close() {
            close = true;
        }
        if let Some(index) = picked
            && index < picker.candidates.len()
        {
            let candidate: Candidate = picker.candidates.remove(index);
            let added: Result<NewApp, crate::apps::CaptureError> =
                NewApp::from_running(picker.kind, &candidate.group, &picker.autostart);
            // One game is picked at a time; background apps are picked one after another.
            if picker.kind == AppKind::Game {
                close = true;
            }
            match added {
                Ok(app) => self.add(&app),
                Err(error) => self.problem = Some(format!("{}: {error}", candidate.name)),
            }
        }
        if close {
            self.picker = None;
        }
    }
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
        egui::Panel::top("mode").show(ui, |ui: &mut Ui| self.mode_bar(ui));
        egui::Panel::bottom("settings").show(ui, |ui: &mut Ui| self.settings_panel(ui));
        egui::CentralPanel::default_margins().show(ui, |ui: &mut Ui| {
            ui.columns(2, |columns: &mut [Ui]| {
                if let [left, right] = columns {
                    // Left-aligned, not justified: columns stretch wrapped text to their width otherwise.
                    let layout: egui::Layout = egui::Layout::top_down(egui::Align::Min);
                    left.with_layout(layout, |ui: &mut Ui| self.list(ui, AppKind::Background));
                    right.with_layout(layout, |ui: &mut Ui| self.list(ui, AppKind::Game));
                }
            });
        });
        let ctx: egui::Context = ui.ctx().clone();
        self.picker_dialog(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.engine.stop();
    }
}
